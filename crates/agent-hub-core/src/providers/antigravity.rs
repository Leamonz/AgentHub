//! Antigravity local provider:
//! - Live official quota via `agy usage --json` (with 120s TTL cache)
//! - Conversations & real-time status from `<antigravity_home>/conversation_summaries.db`
//! - Local activity stats preserved alongside live coding plan quota windows
//! - Optional informational `agy` hub PID lookup (always `can_stop: false`)

use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::{
    DateTime, Datelike, Duration as ChronoDuration, Local, NaiveDateTime, SecondsFormat, TimeZone,
    Utc,
};
use rusqlite::{types::Value, Connection, OpenFlags};
use serde::Deserialize;

use crate::models::{
    ActivityStats, AgentQuotaSummary, QuotaKind, QuotaStatus, QuotaWindow, SessionStatus,
    WorkingSession, AGENT_ANTIGRAVITY,
};
use crate::providers::cache::{self, CachedAntigravityEntry, ANTIGRAVITY_CACHE_TTL_SECS};
use crate::providers::{
    configure_hidden_window, normalize_slashes, resolve_cli_binary, ProcessSnapshot,
};

const MAX_CONVERSATIONS: usize = 60;
const AGY_LIVE_QUOTA_TTL: Duration = Duration::from_secs(ANTIGRAVITY_CACHE_TTL_SECS as u64);
const AGY_CLI_TIMEOUT: Duration = Duration::from_secs(12);
const STATUS_MSG_LIVE_AGY: &str = "实时来自官方 agy usage";

static AGY_LIVE_QUOTA_CACHE: Mutex<Option<CachedAgyQuota>> = Mutex::new(None);

#[derive(Debug, Clone)]
pub(crate) struct AgyLiveQuota {
    pub windows: Vec<QuotaWindow>,
    pub updated_at: String,
}

#[derive(Debug, Clone)]
struct CachedAgyQuota {
    fetched_at: Instant,
    result: Result<AgyLiveQuota, AgyLiveError>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AgyLiveError {
    BinaryNotFound,
    NotSignedIn,
    Failed(String),
}

struct ChildReaper(Option<Child>);

impl Drop for ChildReaper {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

enum LocalDbState {
    Ok,
    Missing,
    OpenError,
}

#[derive(Debug, Deserialize)]
struct AgyUsageEnvelope {
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    response: Option<String>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    command: Option<AgyUsageCommand>,
}

#[derive(Debug, Deserialize)]
struct AgyUsageCommand {
    #[serde(default)]
    data: Option<AgyUsageData>,
}

#[derive(Debug, Deserialize)]
struct AgyUsageData {
    #[serde(default)]
    groups: Vec<AgyUsageGroup>,
}

#[derive(Debug, Deserialize)]
struct AgyUsageGroup {
    #[serde(default)]
    name: String,
    #[serde(default)]
    buckets: Vec<AgyUsageBucket>,
}

#[derive(Debug, Deserialize)]
struct AgyUsageBucket {
    #[serde(default)]
    name: String,
    #[serde(default)]
    window: String,
    #[serde(default)]
    remaining_fraction: Option<f64>,
    #[serde(default)]
    reset_time: Option<String>,
}

/// Collect Antigravity live quota (via `agy usage --json`, 120s L1/L2 TTL cache) plus local
/// activity summary and working sessions synchronously (intended to run inside `spawn_blocking`).
pub fn collect_antigravity(
    antigravity_home: &Path,
    force_refresh: bool,
) -> (AgentQuotaSummary, Vec<WorkingSession>) {
    let snapshot = ProcessSnapshot::capture();
    collect_antigravity_with_snapshot(antigravity_home, force_refresh, &snapshot)
}

/// Collect Antigravity quota and sessions using a pre-captured `ProcessSnapshot`.
pub(crate) fn collect_antigravity_with_snapshot(
    antigravity_home: &Path,
    force_refresh: bool,
    snapshot: &ProcessSnapshot,
) -> (AgentQuotaSummary, Vec<WorkingSession>) {
    let cache_path = cache::cache_file_path();
    let live_quota = fetch_agy_live_quota_cached_with_path(force_refresh, &cache_path);
    collect_antigravity_with_live_and_snapshot(antigravity_home, live_quota, snapshot)
}

/// Collect only local Antigravity sessions (SQLite + optional hub PID) with zero `agy usage` calls.
pub(crate) fn collect_antigravity_sessions_only(
    antigravity_home: &Path,
    snapshot: &ProcessSnapshot,
) -> Vec<WorkingSession> {
    let now = Utc::now();
    let now_rfc3339 = format_rfc3339_utc(now);
    let (_db_state, _activity, sessions) =
        collect_local_antigravity_db(antigravity_home, now, &now_rfc3339, snapshot);
    sessions
}

#[cfg(test)]
pub(crate) fn collect_antigravity_with_live(
    antigravity_home: &Path,
    live_quota: Result<Vec<QuotaWindow>, AgyLiveError>,
) -> (AgentQuotaSummary, Vec<WorkingSession>) {
    let now_rfc3339 = format_rfc3339_utc(Utc::now());
    let wrapped = live_quota.map(|windows| AgyLiveQuota {
        windows,
        updated_at: now_rfc3339,
    });
    let snapshot = ProcessSnapshot::default();
    collect_antigravity_with_live_and_snapshot(antigravity_home, wrapped, &snapshot)
}

pub(crate) fn collect_antigravity_with_live_and_snapshot(
    antigravity_home: &Path,
    live_quota: Result<AgyLiveQuota, AgyLiveError>,
    snapshot: &ProcessSnapshot,
) -> (AgentQuotaSummary, Vec<WorkingSession>) {
    let now = Utc::now();
    let now_rfc3339 = format_rfc3339_utc(now);

    let (db_state, activity, sessions) =
        collect_local_antigravity_db(antigravity_home, now, &now_rfc3339, snapshot);

    if let Ok(live) = live_quota {
        if !live.windows.is_empty() {
            let summary = AgentQuotaSummary {
                agent_id: AGENT_ANTIGRAVITY.to_string(),
                display_name: "Antigravity".to_string(),
                kind: QuotaKind::CodingPlan,
                plan_name: Some("Antigravity Plan".to_string()),
                status: QuotaStatus::Ok,
                status_message: Some(STATUS_MSG_LIVE_AGY.to_string()),
                windows: live.windows,
                balance: None,
                activity,
                updated_at: live.updated_at,
            };
            return (summary, sessions);
        }
    } else if let Err(err) = live_quota {
        return (
            build_degraded_summary(db_state, activity, Some(err), now_rfc3339),
            sessions,
        );
    }

    (
        build_degraded_summary(db_state, activity, None, now_rfc3339),
        sessions,
    )
}

fn build_degraded_summary(
    db_state: LocalDbState,
    activity: Option<ActivityStats>,
    err: Option<AgyLiveError>,
    updated_at: String,
) -> AgentQuotaSummary {
    let (status, status_message) = match db_state {
        LocalDbState::Ok => {
            let msg = match err {
                Some(AgyLiveError::NotSignedIn) => {
                    "展示本地实时会话统计；执行 agy login 登录后可显示实时配额".to_string()
                }
                Some(AgyLiveError::BinaryNotFound) => {
                    "展示本地实时会话统计；安装并执行 agy login 可启用实时配额显示".to_string()
                }
                _ => "实时查询 agy usage 暂不可用，展示本地统计；请确认已执行 agy login".to_string(),
            };
            (QuotaStatus::Ok, Some(msg))
        }
        LocalDbState::Missing => (
            QuotaStatus::Unavailable,
            Some("未找到 Antigravity 本地数据库；执行 agy login 可启用实时配额显示".to_string()),
        ),
        LocalDbState::OpenError => (
            QuotaStatus::Error,
            Some("无法以只读方式打开 Antigravity 本地数据库；执行 agy login 可启用实时配额显示".to_string()),
        ),
    };

    AgentQuotaSummary {
        agent_id: AGENT_ANTIGRAVITY.to_string(),
        display_name: "Antigravity".to_string(),
        kind: QuotaKind::ActivityOnly,
        plan_name: Some("Antigravity".to_string()),
        status,
        status_message,
        windows: Vec::new(),
        balance: None,
        activity,
        updated_at,
    }
}

fn collect_local_antigravity_db(
    antigravity_home: &Path,
    now: DateTime<Utc>,
    now_rfc3339: &str,
    snapshot: &ProcessSnapshot,
) -> (LocalDbState, Option<ActivityStats>, Vec<WorkingSession>) {
    let db_path = antigravity_home.join("conversation_summaries.db");

    if !db_path.exists() {
        return (
            LocalDbState::Missing,
            Some(ActivityStats {
                running_sessions: 0,
                sessions_today: 0,
                sessions_7d: 0,
                total_steps: 0,
                total_tokens: 0,
            }),
            Vec::new(),
        );
    }

    let conn = match open_sqlite_readonly(&db_path) {
        Ok(c) => c,
        Err(_) => {
            return (LocalDbState::OpenError, None, Vec::new());
        }
    };

    let agy_pid = find_agy_hub_pid(snapshot);
    let today_start = start_of_local_today_utc(now);
    let seven_days_ago = now - ChronoDuration::days(7);

    let columns = get_table_columns(&conn, "conversation_summaries");
    let has_parent_col = columns.contains("parent_conversation_id");
    let has_depth_col = columns.contains("nesting_depth");

    let mut top_level_conds = vec!["killed = 0"];
    if has_parent_col {
        top_level_conds.push("(parent_conversation_id IS NULL OR parent_conversation_id = '')");
    }
    if has_depth_col {
        top_level_conds.push("(nesting_depth IS NULL OR nesting_depth = 0)");
    }
    let top_level_where = top_level_conds.join(" AND ");

    // Roll up running subagents/children onto their top-level parent conversation.
    let mut active_parent_ids: HashSet<String> = HashSet::new();
    if has_parent_col {
        if let Ok(mut stmt) = conn.prepare(
            "SELECT DISTINCT parent_conversation_id \
             FROM conversation_summaries \
             WHERE killed = 0 \
               AND parent_conversation_id IS NOT NULL \
               AND parent_conversation_id != '' \
               AND (status = 'CASCADE_RUN_STATUS_RUNNING' OR not_fully_idle != 0)",
        ) {
            if let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(0)) {
                for parent_id in rows.flatten() {
                    let trimmed = parent_id.trim();
                    if !trimmed.is_empty() {
                        active_parent_ids.insert(trimmed.to_string());
                    }
                }
            }
        }
    }

    let mut running_sessions: u32 = 0;
    let mut sessions_today: u32 = 0;
    let mut sessions_7d: u32 = 0;
    let mut total_steps: u64 = 0;

    // Aggregate activity metrics across all non-killed top-level conversations.
    let stats_query = format!(
        "SELECT conversation_id, step_count, last_modified_time, status, not_fully_idle \
         FROM conversation_summaries \
         WHERE {top_level_where}"
    );
    if let Ok(mut stmt) = conn.prepare(&stats_query) {
        if let Ok(rows) = stmt.query_map([], |row| {
            let conversation_id: String = row.get(0)?;
            let steps: i64 = row.get(1).unwrap_or(0);
            let modified_raw: Option<String> = row.get(2).ok();
            let status_raw: Option<String> = row.get(3).ok();
            let not_fully_idle_val: Value = row.get(4).unwrap_or(Value::Integer(0));
            Ok((
                conversation_id,
                steps,
                modified_raw,
                status_raw,
                not_fully_idle_val,
            ))
        }) {
            for (conversation_id, steps, modified_raw, status_raw, not_fully_idle_val) in
                rows.flatten()
            {
                if steps > 0 {
                    total_steps = total_steps.saturating_add(steps as u64);
                }
                let not_fully_idle = sqlite_value_is_truthy(&not_fully_idle_val);
                let is_running = map_antigravity_status(
                    status_raw.as_deref().unwrap_or(""),
                    not_fully_idle,
                ) == SessionStatus::Running
                    || active_parent_ids.contains(&conversation_id);
                if is_running {
                    running_sessions += 1;
                }
                if let Some(dt) = modified_raw
                    .as_deref()
                    .and_then(parse_antigravity_timestamp)
                {
                    if dt >= today_start {
                        sessions_today += 1;
                    }
                    if dt >= seven_days_ago {
                        sessions_7d += 1;
                    }
                }
            }
        }
    }

    let running_order_expr = if has_parent_col {
        "CASE WHEN status = 'CASCADE_RUN_STATUS_RUNNING' OR not_fully_idle != 0 \
         OR conversation_id IN ( \
             SELECT DISTINCT parent_conversation_id \
             FROM conversation_summaries \
             WHERE killed = 0 \
               AND parent_conversation_id IS NOT NULL \
               AND parent_conversation_id != '' \
               AND (status = 'CASCADE_RUN_STATUS_RUNNING' OR not_fully_idle != 0) \
         ) THEN 0 ELSE 1 END"
    } else {
        "CASE WHEN status = 'CASCADE_RUN_STATUS_RUNNING' OR not_fully_idle != 0 THEN 0 ELSE 1 END"
    };

    let query = format!(
        "SELECT conversation_id, title, preview, step_count, last_modified_time, workspace_uris, status, not_fully_idle, killed, last_user_input_time \
         FROM conversation_summaries \
         WHERE {top_level_where} \
         ORDER BY ({running_order_expr}) ASC, last_modified_time DESC \
         LIMIT {MAX_CONVERSATIONS}"
    );

    let mut sessions = Vec::new();
    if let Ok(mut stmt) = conn.prepare(&query) {
        if let Ok(rows) = stmt.query_map([], |row| {
            let conversation_id: String = row.get(0)?;
            let title: Option<String> = row.get(1).ok();
            let preview: Option<String> = row.get(2).ok();
            let step_count: Option<i64> = row.get(3).ok();
            let last_modified_time: Option<String> = row.get(4).ok();
            let workspace_uris: Option<String> = row.get(5).ok();
            let status: Option<String> = row.get(6).ok();
            let not_fully_idle: Value = row.get(7).unwrap_or(Value::Integer(0));
            let _killed: Value = row.get(8).unwrap_or(Value::Integer(0));
            let last_user_input_time: Option<String> = row.get(9).ok();
            Ok((
                conversation_id,
                title,
                preview,
                step_count,
                last_modified_time,
                workspace_uris,
                status,
                not_fully_idle,
                last_user_input_time,
            ))
        }) {
            for entry in rows.flatten() {
                let (
                    conversation_id,
                    title,
                    preview,
                    step_count,
                    last_modified_time,
                    workspace_uris,
                    status_raw,
                    not_fully_idle_val,
                    last_user_input_time,
                ) = entry;

                let not_fully_idle = sqlite_value_is_truthy(&not_fully_idle_val);
                let base_status =
                    map_antigravity_status(status_raw.as_deref().unwrap_or(""), not_fully_idle);
                let mapped_status = if active_parent_ids.contains(&conversation_id) {
                    SessionStatus::Running
                } else {
                    base_status
                };

                let cwd = workspace_uris
                    .as_deref()
                    .and_then(parse_workspace_uris);

                let updated_at = last_modified_time
                    .as_deref()
                    .and_then(parse_antigravity_timestamp)
                    .map(format_rfc3339_utc)
                    .unwrap_or_else(|| now_rfc3339.to_string());

                let created_at = last_user_input_time
                    .as_deref()
                    .and_then(parse_antigravity_timestamp)
                    .map(format_rfc3339_utc);

                let clean_preview = preview
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| truncate_chars(s, 240));

                let resolved_title = title
                    .as_deref()
                    .map(collapse_whitespace)
                    .filter(|s| !s.is_empty())
                    .map(|s| truncate_chars(&s, 80))
                    .or_else(|| {
                        preview
                            .as_deref()
                            .and_then(|p| {
                                p.lines()
                                    .map(collapse_whitespace)
                                    .find(|l| !l.is_empty())
                            })
                            .map(|l| truncate_chars(&l, 80))
                    })
                    .or_else(|| {
                        cwd.as_deref()
                            .and_then(|c| Path::new(c).file_name())
                            .and_then(|n| n.to_str())
                            .filter(|n| !n.is_empty())
                            .map(|folder| format!("Antigravity ({folder})"))
                    })
                    .unwrap_or_else(|| {
                        let short: String = conversation_id.chars().take(8).collect();
                        format!("Antigravity Session {short}")
                    });

                let pid = if mapped_status == SessionStatus::Running {
                    agy_pid
                } else {
                    None
                };

                sessions.push(WorkingSession {
                    id: conversation_id,
                    agent_id: AGENT_ANTIGRAVITY.to_string(),
                    agent_name: "Antigravity".to_string(),
                    title: resolved_title,
                    preview: clean_preview,
                    status: mapped_status,
                    cwd,
                    model: None,
                    git_branch: None,
                    tokens_used: None,
                    step_count: step_count.and_then(|v| u64::try_from(v).ok()),
                    pid,
                    updated_at,
                    created_at,
                    // Never allow killing the Antigravity host hub process.
                    can_stop: false,
                });
            }
        }
    }

    (
        LocalDbState::Ok,
        Some(ActivityStats {
            running_sessions,
            sessions_today,
            sessions_7d,
            total_steps,
            total_tokens: 0,
        }),
        sessions,
    )
}

/// Discover the official `agy` CLI binary across `PATH` and platform-specific locations.
pub(crate) fn discover_agy_binary() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    let home = dirs::home_dir();

    #[cfg(target_os = "macos")]
    {
        candidates.push(PathBuf::from(
            "/Applications/Gemini.app/Contents/Helpers/agy",
        ));
        candidates.push(PathBuf::from(
            "/Applications/Antigravity.app/Contents/Helpers/agy",
        ));
        if let Some(ref h) = home {
            candidates.push(h.join(".gemini/antigravity/bin/agy"));
            candidates.push(h.join(".local/bin/agy"));
        }
        candidates.push(PathBuf::from("/usr/local/bin/agy"));
        candidates.push(PathBuf::from("/opt/homebrew/bin/agy"));
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(ref h) = home {
            candidates.push(h.join(".gemini/antigravity/bin/agy"));
            candidates.push(h.join(".local/bin/agy"));
        }
        candidates.push(PathBuf::from("/usr/local/bin/agy"));
        candidates.push(PathBuf::from("/usr/bin/agy"));
    }

    #[cfg(windows)]
    {
        let user_profile = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .or_else(|| home.clone());
        if let Some(up) = user_profile {
            candidates.push(up.join(".gemini").join("antigravity").join("bin").join("agy.exe"));
            candidates.push(up.join(".local").join("bin").join("agy.exe"));
        }
        if let Some(local_appdata) = std::env::var_os("LOCALAPPDATA") {
            let programs = PathBuf::from(local_appdata).join("Programs");
            candidates.push(programs.join("Antigravity").join("agy.exe"));
            candidates.push(programs.join("Gemini").join("agy.exe"));
        }
    }

    resolve_cli_binary("agy", &candidates)
}

fn check_agy_cache(force_refresh: bool, cache_path: &Path) -> Option<AgyLiveQuota> {
    if force_refresh {
        return None;
    }

    // L1 in-memory cache
    {
        let guard = AGY_LIVE_QUOTA_CACHE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(ref entry) = *guard {
            if entry.fetched_at.elapsed() < AGY_LIVE_QUOTA_TTL {
                if let Ok(ref live) = entry.result {
                    if !live.windows.is_empty() {
                        return Some(live.clone());
                    }
                }
            }
        }
    }

    // L2 disk cache
    let now_unix = Utc::now().timestamp();
    if let Some(disk_entry) = cache::read_antigravity_if_fresh_from(cache_path, now_unix) {
        let live = AgyLiveQuota {
            windows: disk_entry.windows,
            updated_at: disk_entry.updated_at,
        };
        let age_secs = now_unix
            .saturating_sub(disk_entry.fetched_at_unix_secs)
            .max(0) as u64;
        let fetched_at = Instant::now()
            .checked_sub(Duration::from_secs(age_secs))
            .unwrap_or_else(Instant::now);

        let mut guard = AGY_LIVE_QUOTA_CACHE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guard = Some(CachedAgyQuota {
            fetched_at,
            result: Ok(live.clone()),
        });
        return Some(live);
    }

    None
}

fn fetch_agy_live_quota_cached_with_path(
    force_refresh: bool,
    cache_path: &Path,
) -> Result<AgyLiveQuota, AgyLiveError> {
    if let Some(cached) = check_agy_cache(force_refresh, cache_path) {
        return Ok(cached);
    }

    let windows = fetch_agy_live_quota()?;
    if windows.is_empty() {
        return Err(AgyLiveError::Failed("no quota windows in agy output".to_string()));
    }

    let now = Utc::now();
    let live = AgyLiveQuota {
        windows: windows.clone(),
        updated_at: format_rfc3339_utc(now),
    };

    {
        let mut guard = AGY_LIVE_QUOTA_CACHE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guard = Some(CachedAgyQuota {
            fetched_at: Instant::now(),
            result: Ok(live.clone()),
        });
    }

    let _ = cache::write_antigravity_to(
        cache_path,
        CachedAntigravityEntry {
            fetched_at_unix_secs: now.timestamp(),
            windows,
            updated_at: live.updated_at.clone(),
        },
    );

    Ok(live)
}

fn fetch_agy_live_quota() -> Result<Vec<QuotaWindow>, AgyLiveError> {
    let Some(agy_bin) = discover_agy_binary() else {
        return Err(AgyLiveError::BinaryNotFound);
    };

    let mut cmd = Command::new(&agy_bin);
    cmd.args(["usage", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_hidden_window(&mut cmd);

    let mut child = cmd
        .spawn()
        .map_err(|e| AgyLiveError::Failed(format!("spawn failed: {e}")))?;

    let mut stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| AgyLiveError::Failed("missing stdout".to_string()))?;
    let mut stderr_pipe = child
        .stderr
        .take()
        .ok_or_else(|| AgyLiveError::Failed("missing stderr".to_string()))?;

    let stdout_thread = std::thread::spawn(move || {
        let mut buf = String::new();
        let _ = stdout_pipe.read_to_string(&mut buf);
        buf
    });
    let stderr_thread = std::thread::spawn(move || {
        let mut buf = String::new();
        let _ = stderr_pipe.read_to_string(&mut buf);
        buf
    });

    let mut reaper = ChildReaper(Some(child));
    let deadline = Instant::now() + AGY_CLI_TIMEOUT;

    let exit_status = loop {
        let Some(child_ref) = reaper.0.as_mut() else {
            return Err(AgyLiveError::Failed("missing child".to_string()));
        };
        match child_ref.try_wait() {
            Ok(Some(status)) => {
                // Child already reaped; disarm reaper so Drop does not kill again.
                reaper.0 = None;
                break status;
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    drop(reaper);
                    let _ = stdout_thread.join();
                    let _ = stderr_thread.join();
                    return Err(AgyLiveError::Failed("timeout".to_string()));
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => {
                drop(reaper);
                let _ = stdout_thread.join();
                let _ = stderr_thread.join();
                return Err(AgyLiveError::Failed(format!("wait failed: {e}")));
            }
        }
    };

    let stdout = stdout_thread.join().unwrap_or_default();
    let stderr = stderr_thread.join().unwrap_or_default();

    if contains_sign_in_prompt(&stdout) || contains_sign_in_prompt(&stderr) {
        return Err(AgyLiveError::NotSignedIn);
    }

    if !exit_status.success() {
        return Err(AgyLiveError::Failed(format!(
            "agy exited with status {exit_status}"
        )));
    }

    parse_agy_usage_json(&stdout)
}

fn contains_sign_in_prompt(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("please sign in")
        || lower.contains("not signed in")
        || lower.contains("unauthenticated")
        || lower.contains("agy login")
}

fn shorten_agy_group_name(name: &str) -> String {
    let trimmed = name.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "gemini models" => "Gemini".to_string(),
        "claude and gpt models" => "Claude / GPT".to_string(),
        _ => trimmed.to_string(),
    }
}

fn agy_window_sort_rank(window: &str) -> u8 {
    match window.trim().to_ascii_lowercase().as_str() {
        "5h" => 0,
        "weekly" => 1,
        _ => 2,
    }
}

/// Parse official `agy usage --json` output into `Vec<QuotaWindow>`.
/// Orders `5h` before `weekly` within each model group.
pub(crate) fn parse_agy_usage_json(raw: &str) -> Result<Vec<QuotaWindow>, AgyLiveError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AgyLiveError::Failed("empty output".to_string()));
    }

    let envelope: AgyUsageEnvelope = match serde_json::from_str(trimmed) {
        Ok(env) => env,
        Err(err) => {
            if contains_sign_in_prompt(trimmed) {
                return Err(AgyLiveError::NotSignedIn);
            }
            return Err(AgyLiveError::Failed(format!("invalid json: {err}")));
        }
    };

    let is_success = envelope
        .status
        .as_deref()
        .map(|s| s.eq_ignore_ascii_case("SUCCESS"))
        .unwrap_or(false);

    if !is_success {
        if envelope
            .response
            .as_deref()
            .is_some_and(contains_sign_in_prompt)
            || envelope
                .error
                .as_deref()
                .is_some_and(contains_sign_in_prompt)
        {
            return Err(AgyLiveError::NotSignedIn);
        }
        return Err(AgyLiveError::Failed(format!(
            "agy status: {}",
            envelope.status.as_deref().unwrap_or("unknown")
        )));
    }

    let groups = envelope
        .command
        .and_then(|c| c.data)
        .map(|d| d.groups)
        .unwrap_or_default();

    let mut windows = Vec::new();
    for group in groups {
        let short_group = shorten_agy_group_name(&group.name);
        let mut buckets = group.buckets;
        buckets.sort_by_key(|b| agy_window_sort_rank(&b.window));

        for bucket in buckets {
            let Some(remaining_fraction) = bucket.remaining_fraction else {
                continue;
            };
            let clamped = remaining_fraction.clamp(0.0, 1.0);
            let mut used_percent = ((1.0 - clamped) * 100.0 * 10.0).round() / 10.0;
            if used_percent == 0.0 {
                used_percent = 0.0;
            }

            let win_norm = bucket.window.trim().to_ascii_lowercase();
            let window_minutes = match win_norm.as_str() {
                "5h" => 300,
                "weekly" => 10080,
                _ => 0,
            };
            let win_label = match win_norm.as_str() {
                "5h" => "5h 窗口",
                "weekly" => "周窗口",
                _ => {
                    let fallback = bucket.window.trim();
                    if !fallback.is_empty() {
                        fallback
                    } else {
                        bucket.name.trim()
                    }
                }
            };

            let label = if short_group.is_empty() {
                win_label.to_string()
            } else {
                format!("{short_group} · {win_label}")
            };

            let resets_at = bucket
                .reset_time
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned);

            windows.push(QuotaWindow {
                label,
                used_percent,
                window_minutes,
                resets_at,
            });
        }
    }

    if windows.is_empty() {
        return Err(AgyLiveError::Failed("no quota windows in agy output".to_string()));
    }

    Ok(windows)
}

fn get_table_columns(conn: &Connection, table: &str) -> HashSet<String> {
    let mut cols = HashSet::new();
    let pragma = format!("PRAGMA table_info({table})");
    if let Ok(mut stmt) = conn.prepare(&pragma) {
        if let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(1)) {
            for name in rows.flatten() {
                cols.insert(name.to_ascii_lowercase());
            }
        }
    }
    cols
}

fn open_sqlite_readonly(path: &Path) -> Result<Connection, rusqlite::Error> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = match Connection::open_with_flags(path, flags) {
        Ok(c) => c,
        Err(_) => {
            let uri = format!(
                "file:{}?mode=ro&immutable=1",
                path.to_string_lossy()
                    .replace('?', "%3f")
                    .replace('#', "%23")
            );
            Connection::open_with_flags(uri, flags | OpenFlags::SQLITE_OPEN_URI)?
        }
    };
    let _ = conn.busy_timeout(Duration::from_millis(1000));
    let _ = conn.execute_batch("PRAGMA busy_timeout = 1000; PRAGMA query_only = ON;");
    Ok(conn)
}

fn sqlite_value_is_truthy(val: &Value) -> bool {
    match val {
        Value::Integer(n) => *n != 0,
        Value::Real(f) => *f != 0.0,
        Value::Text(s) => matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"),
        _ => false,
    }
}

/// Map Antigravity's `status` + `not_fully_idle` fields to `SessionStatus`.
pub(crate) fn map_antigravity_status(status: &str, not_fully_idle: bool) -> SessionStatus {
    let normalized = status.trim();
    if normalized == "CASCADE_RUN_STATUS_RUNNING" || not_fully_idle {
        SessionStatus::Running
    } else if normalized.contains("ERROR") || normalized.contains("FAILED") {
        SessionStatus::Error
    } else {
        SessionStatus::Idle
    }
}

/// Parse Antigravity timestamps (e.g. `2026-12-22 03:25:20.071796+00:00` or RFC3339)
/// into UTC `DateTime`. Rejects Go zero-time sentinels (`0001-01-01...`).
pub(crate) fn parse_antigravity_timestamp(raw: &str) -> Option<DateTime<Utc>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let parsed = DateTime::parse_from_rfc3339(trimmed)
        .map(|dt| dt.with_timezone(&Utc))
        .ok()
        .or_else(|| {
            // Handle space between date and time, e.g. "2026-12-22 03:25:20.071796+00:00"
            let t_sep = trimmed.replacen(' ', "T", 1);
            DateTime::parse_from_rfc3339(&t_sep)
                .map(|dt| dt.with_timezone(&Utc))
                .ok()
        })
        .or_else(|| {
            DateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M:%S%.f%#z")
                .map(|dt| dt.with_timezone(&Utc))
                .ok()
        })
        .or_else(|| {
            DateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M:%S%#z")
                .map(|dt| dt.with_timezone(&Utc))
                .ok()
        })
        .or_else(|| {
            NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M:%S%.f")
                .ok()
                .map(|ndt| Utc.from_utc_datetime(&ndt))
        })
        .or_else(|| {
            NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M:%S")
                .ok()
                .map(|ndt| Utc.from_utc_datetime(&ndt))
        })?;

    // Reject zero/sentinel timestamps such as Go's `0001-01-01 00:00:00+00:00`.
    if parsed.year() < 1971 {
        return None;
    }

    Some(parsed)
}

/// Extract the first local filesystem path from `workspace_uris`.
/// Supports empty strings, JSON arrays, newline/comma-separated URIs, `file://` URIs,
/// and percent-encoded paths (`%20`, UTF-8 sequences, etc.).
pub(crate) fn parse_workspace_uris(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // 1. JSON array of strings, e.g. `["file:///Users/a/my%20app"]`
    if trimmed.starts_with('[') {
        if let Ok(items) = serde_json::from_str::<Vec<String>>(trimmed) {
            for item in items {
                if let Some(path) = normalize_uri_to_local_path(&item) {
                    return Some(path);
                }
            }
            return None;
        }
    }

    // 2. Single URI or newline / comma separated entries
    for part in trimmed.split(|c| c == '\n' || c == '\r' || c == ',') {
        if let Some(path) = normalize_uri_to_local_path(part) {
            return Some(path);
        }
    }

    None
}

fn normalize_uri_to_local_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('"').trim_matches('\'');
    if trimmed.is_empty() {
        return None;
    }

    let without_scheme = if let Some(rest) = trimmed.strip_prefix("file://localhost") {
        rest
    } else if let Some(rest) = trimmed.strip_prefix("file://") {
        rest
    } else if trimmed.starts_with('/') || trimmed.starts_with('~') {
        trimmed
    } else {
        // Ignore non-file schemes like https:// or vscode-remote://
        return None;
    };

    let decoded = percent_decode(without_scheme);
    let cleaned = decoded.trim().to_string();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn find_agy_hub_pid(snapshot: &ProcessSnapshot) -> Option<u32> {
    for proc_info in &snapshot.processes {
        let name = proc_info.name.to_ascii_lowercase();
        let exe_norm = normalize_slashes(
            &proc_info
                .exe
                .as_deref()
                .unwrap_or("")
                .to_ascii_lowercase(),
        );
        let exe_base = exe_norm.rsplit('/').next().unwrap_or("");
        if matches!(name.as_str(), "agy" | "agy.exe") || matches!(exe_base, "agy" | "agy.exe") {
            return Some(proc_info.pid);
        }
    }
    None
}

fn format_rfc3339_utc(dt: DateTime<Utc>) -> String {
    dt.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn start_of_local_today_utc(now: DateTime<Utc>) -> DateTime<Utc> {
    let today_naive = Local::now().date_naive();
    today_naive
        .and_hms_opt(0, 0, 0)
        .and_then(|naive| Local.from_local_datetime(&naive).earliest())
        .map(|local_dt| local_dt.with_timezone(&Utc))
        .unwrap_or_else(|| now - ChronoDuration::hours(24))
}

fn collapse_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (idx, ch) in s.chars().enumerate() {
        if idx >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_antigravity_timestamps() {
        let dt = parse_antigravity_timestamp("2026-12-22 03:25:20.071796+00:00")
            .expect("should parse space-separated timestamp with offset");
        assert_eq!(format_rfc3339_utc(dt), "2026-12-22T03:25:20Z");

        let dt2 = parse_antigravity_timestamp("2026-12-22T11:25:20+08:00")
            .expect("should parse RFC3339 with timezone");
        assert_eq!(format_rfc3339_utc(dt2), "2026-12-22T03:25:20Z");

        let dt3 = parse_antigravity_timestamp("2026-12-22 03:25:20")
            .expect("should parse naive UTC timestamp");
        assert_eq!(format_rfc3339_utc(dt3), "2026-12-22T03:25:20Z");

        // Go zero timestamp should be ignored
        assert!(parse_antigravity_timestamp("0001-01-01 00:00:00+00:00").is_none());
        assert!(parse_antigravity_timestamp("").is_none());
    }

    #[test]
    fn parses_workspace_uris_variants() {
        assert_eq!(parse_workspace_uris(""), None);
        assert_eq!(parse_workspace_uris("   "), None);

        assert_eq!(
            parse_workspace_uris("file:///Users/alice/My%20Projects/agent-hub"),
            Some("/Users/alice/My Projects/agent-hub".to_string())
        );

        assert_eq!(
            parse_workspace_uris("file://localhost/Users/alice/%E9%A1%B9%E7%9B%AE/app"),
            Some("/Users/alice/项目/app".to_string())
        );

        assert_eq!(
            parse_workspace_uris(r#"["file:///Users/alice/first%20repo","file:///Users/alice/second"]"#),
            Some("/Users/alice/first repo".to_string())
        );

        assert_eq!(
            parse_workspace_uris("file:///Users/alice/one\nfile:///Users/alice/two"),
            Some("/Users/alice/one".to_string())
        );

        assert_eq!(
            parse_workspace_uris("file:///Users/alice/a,file:///Users/alice/b"),
            Some("/Users/alice/a".to_string())
        );

        assert_eq!(
            parse_workspace_uris("https://example.com/not-local"),
            None
        );
    }

    #[test]
    fn maps_running_and_idle_status() {
        assert_eq!(
            map_antigravity_status("CASCADE_RUN_STATUS_RUNNING", false),
            SessionStatus::Running
        );
        assert_eq!(
            map_antigravity_status("CASCADE_RUN_STATUS_IDLE", true),
            SessionStatus::Running
        );
        assert_eq!(
            map_antigravity_status("CASCADE_RUN_STATUS_IDLE", false),
            SessionStatus::Idle
        );
        assert_eq!(
            map_antigravity_status("CASCADE_RUN_STATUS_ERROR", false),
            SessionStatus::Error
        );
    }

    #[test]
    fn reads_conversations_and_stats_from_temp_antigravity_home() {
        use std::time::{SystemTime, UNIX_EPOCH};

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("agent_hub_agy_e2e_{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("conversation_summaries.db");

        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE conversation_summaries (
                    conversation_id TEXT PRIMARY KEY,
                    title TEXT,
                    preview TEXT,
                    step_count INTEGER,
                    last_modified_time TEXT,
                    workspace_uris TEXT,
                    status TEXT,
                    not_fully_idle INTEGER,
                    killed INTEGER,
                    last_user_input_time TEXT
                );",
            )
            .unwrap();
            let now_str = Utc::now().format("%Y-%m-%d %H:%M:%S.123456+00:00").to_string();
            conn.execute(
                "INSERT INTO conversation_summaries VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                rusqlite::params![
                    "conv-run",
                    "Build Agent Hub",
                    "Preview body",
                    42_i64,
                    &now_str,
                    "file:///Users/alice/my%20app",
                    "CASCADE_RUN_STATUS_RUNNING",
                    1_i64,
                    0_i64,
                    "0001-01-01 00:00:00+00:00"
                ],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO conversation_summaries VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                rusqlite::params![
                    "conv-killed",
                    "Killed",
                    "",
                    10_i64,
                    &now_str,
                    "",
                    "CASCADE_RUN_STATUS_IDLE",
                    0_i64,
                    1_i64,
                    &now_str
                ],
            )
            .unwrap();
        }

        // 1. Degraded mode (agy not signed in) -> ActivityOnly + local stats + agy login hint
        let (summary, sessions) =
            collect_antigravity_with_live(&dir, Err(AgyLiveError::NotSignedIn));
        assert_eq!(summary.status, QuotaStatus::Ok);
        assert_eq!(summary.kind, QuotaKind::ActivityOnly);
        assert!(summary.windows.is_empty());
        assert!(summary
            .status_message
            .as_deref()
            .unwrap_or("")
            .contains("agy login"));
        let activity = summary.activity.expect("should have activity stats");
        assert_eq!(activity.running_sessions, 1);
        assert_eq!(activity.total_steps, 42);
        assert_eq!(activity.total_tokens, 0);

        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, "conv-run");
        assert_eq!(sessions[0].status, SessionStatus::Running);
        assert_eq!(sessions[0].cwd.as_deref(), Some("/Users/alice/my app"));
        assert_eq!(sessions[0].created_at, None);
        assert!(!sessions[0].can_stop);

        // 2. Live quota mode -> CodingPlan + windows AND preserved local activity stats
        let live_windows = vec![QuotaWindow {
            label: "Gemini · 5h 窗口".into(),
            used_percent: 7.0,
            window_minutes: 300,
            resets_at: Some("2026-12-22T08:19:40Z".into()),
        }];
        let (live_summary, live_sessions) =
            collect_antigravity_with_live(&dir, Ok(live_windows));
        assert_eq!(live_summary.kind, QuotaKind::CodingPlan);
        assert_eq!(live_summary.status, QuotaStatus::Ok);
        assert_eq!(
            live_summary.plan_name.as_deref(),
            Some("Antigravity Plan")
        );
        assert_eq!(
            live_summary.status_message.as_deref(),
            Some("实时来自官方 agy usage")
        );
        assert_eq!(live_summary.windows.len(), 1);
        let live_activity = live_summary
            .activity
            .expect("live CodingPlan summary must still retain local activity stats");
        assert_eq!(live_activity.running_sessions, 1);
        assert_eq!(live_activity.total_steps, 42);
        assert_eq!(live_sessions.len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_real_agy_usage_json_multi_group_payload() {
        let raw = r#"{
          "conversation_id": "",
          "status": "SUCCESS",
          "command": {
            "name": "usage",
            "data": {
              "groups": [
                {
                  "name": "Gemini Models",
                  "buckets": [
                    {
                      "id": "gemini-weekly",
                      "name": "Weekly Limit Remaining",
                      "window": "weekly",
                      "remaining_fraction": 0.9388682842254639,
                      "reset_time": "2026-12-22T15:28:36Z"
                    },
                    {
                      "id": "gemini-5h",
                      "name": "Five Hour Limit Remaining",
                      "window": "5h",
                      "remaining_fraction": 0.9301440119743347,
                      "reset_time": "2026-12-22T08:19:40Z"
                    }
                  ]
                },
                {
                  "name": "Claude and GPT models",
                  "buckets": [
                    {
                      "id": "3p-weekly",
                      "name": "Weekly Limit Remaining",
                      "window": "weekly",
                      "remaining_fraction": 1
                    },
                    {
                      "id": "3p-5h",
                      "name": "Five Hour Limit Remaining",
                      "window": "5h",
                      "remaining_fraction": 1
                    }
                  ]
                }
              ]
            }
          }
        }"#;

        let windows = parse_agy_usage_json(raw).expect("should parse real agy usage JSON");
        assert_eq!(windows.len(), 4);

        // Within each group: 5h first, then weekly
        assert_eq!(windows[0].label, "Gemini · 5h 窗口");
        assert!((windows[0].used_percent - 7.0).abs() < 1e-6);
        assert_eq!(windows[0].window_minutes, 300);
        assert_eq!(
            windows[0].resets_at.as_deref(),
            Some("2026-12-22T08:19:40Z")
        );

        assert_eq!(windows[1].label, "Gemini · 周窗口");
        assert!((windows[1].used_percent - 6.1).abs() < 1e-6);
        assert_eq!(windows[1].window_minutes, 10080);
        assert_eq!(
            windows[1].resets_at.as_deref(),
            Some("2026-12-22T15:28:36Z")
        );

        assert_eq!(windows[2].label, "Claude / GPT · 5h 窗口");
        assert!((windows[2].used_percent - 0.0).abs() < 1e-6);
        assert_eq!(windows[2].window_minutes, 300);
        assert_eq!(windows[2].resets_at, None);

        assert_eq!(windows[3].label, "Claude / GPT · 周窗口");
        assert!((windows[3].used_percent - 0.0).abs() < 1e-6);
        assert_eq!(windows[3].window_minutes, 10080);
        assert_eq!(windows[3].resets_at, None);
    }

    #[test]
    fn handles_agy_usage_errors_and_unauthenticated_output() {
        assert_eq!(
            parse_agy_usage_json("Please sign in using `agy login` first.").unwrap_err(),
            AgyLiveError::NotSignedIn
        );
        assert_eq!(
            parse_agy_usage_json(r#"{"status":"ERROR","response":"Please sign in to continue"}"#)
                .unwrap_err(),
            AgyLiveError::NotSignedIn
        );
        assert!(matches!(
            parse_agy_usage_json(r#"{"status":"ERROR","response":"network timeout"}"#),
            Err(AgyLiveError::Failed(_))
        ));
        assert!(matches!(
            parse_agy_usage_json(""),
            Err(AgyLiveError::Failed(_))
        ));

        // Missing DB + missing agy binary degrades cleanly to Unavailable with agy login hint
        let missing_dir = std::env::temp_dir().join("agent_hub_agy_nonexistent_dir_xyz");
        let (summary, sessions) =
            collect_antigravity_with_live(&missing_dir, Err(AgyLiveError::BinaryNotFound));
        assert_eq!(summary.kind, QuotaKind::ActivityOnly);
        assert_eq!(summary.status, QuotaStatus::Unavailable);
        assert!(summary
            .status_message
            .as_deref()
            .unwrap_or("")
            .contains("agy login"));
        assert!(sessions.is_empty());
    }

    #[test]
    fn find_agy_hub_pid_matches_unix_and_windows_binaries() {
        use crate::providers::ProcessInfo;
        let snap = ProcessSnapshot {
            processes: vec![
                ProcessInfo {
                    pid: 42,
                    name: "other.exe".into(),
                    exe: Some(r"C:\Windows\System32\other.exe".into()),
                    cmd: vec![],
                    cwd: None,
                },
                ProcessInfo {
                    pid: 777,
                    name: "agy.exe".into(),
                    exe: Some(r"C:\Users\dev\.gemini\antigravity\bin\agy.exe".into()),
                    cmd: vec![],
                    cwd: None,
                },
            ],
        };
        assert_eq!(find_agy_hub_pid(&snap), Some(777));
    }

    #[test]
    fn agy_ttl_cache_returns_fresh_entry_without_refetching() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("agent_hub_agy_cache_{nanos}"));
        let cache_path = dir.join("quota-cache.json");

        let cached_windows = vec![QuotaWindow {
            label: "Gemini · 5h 窗口".into(),
            used_percent: 7.0,
            window_minutes: 300,
            resets_at: Some("2026-12-22T08:19:40Z".into()),
        }];

        // 1. L1 cache hit
        {
            let mut guard = AGY_LIVE_QUOTA_CACHE
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            *guard = Some(CachedAgyQuota {
                fetched_at: Instant::now(),
                result: Ok(AgyLiveQuota {
                    windows: cached_windows.clone(),
                    updated_at: "2026-12-22T08:00:00Z".into(),
                }),
            });
        }

        let hit = fetch_agy_live_quota_cached_with_path(false, &cache_path)
            .expect("should hit warm agy L1 TTL cache");
        assert_eq!(hit.windows.len(), 1);
        assert_eq!(hit.windows[0].label, "Gemini · 5h 窗口");
        assert_eq!(hit.updated_at, "2026-12-22T08:00:00Z");
        assert!((hit.windows[0].used_percent - 7.0).abs() < 1e-6);

        // 2. Clear L1 and verify L2 disk cache hit populates L1 and preserves updated_at
        {
            let mut guard = AGY_LIVE_QUOTA_CACHE
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            *guard = None;
        }
        cache::write_antigravity_to(
            &cache_path,
            CachedAntigravityEntry {
                fetched_at_unix_secs: Utc::now().timestamp(),
                windows: cached_windows,
                updated_at: "2026-12-22T07:55:00Z".into(),
            },
        )
        .unwrap();

        let l2_hit = check_agy_cache(false, &cache_path).expect("should hit fresh agy L2 cache");
        assert_eq!(l2_hit.updated_at, "2026-12-22T07:55:00Z");
        assert!(check_agy_cache(true, &cache_path).is_none());

        // Clean up global cache state and temp dir after test
        let mut guard = AGY_LIVE_QUOTA_CACHE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guard = None;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn filters_subagents_rolls_up_running_status_and_sanitizes_titles() {
        use std::time::{SystemTime, UNIX_EPOCH};

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("agent_hub_agy_rollup_{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("conversation_summaries.db");

        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE conversation_summaries (
                    conversation_id TEXT PRIMARY KEY,
                    title TEXT,
                    preview TEXT,
                    step_count INTEGER,
                    last_modified_time TEXT,
                    workspace_uris TEXT,
                    status TEXT,
                    not_fully_idle INTEGER,
                    killed INTEGER,
                    last_user_input_time TEXT,
                    parent_conversation_id TEXT,
                    nesting_depth INTEGER
                );",
            )
            .unwrap();

            let older = (Utc::now() - ChronoDuration::minutes(30))
                .format("%Y-%m-%d %H:%M:%S.000000+00:00")
                .to_string();
            let newer = (Utc::now() - ChronoDuration::minutes(5))
                .format("%Y-%m-%d %H:%M:%S.000000+00:00")
                .to_string();
            let newest = Utc::now()
                .format("%Y-%m-%d %H:%M:%S.000000+00:00")
                .to_string();

            // Older top-level parent that is itself IDLE, but has an actively running child subagent.
            conn.execute(
                "INSERT INTO conversation_summaries VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                rusqlite::params![
                    "parent-with-active-child",
                    "  Agent   Management\n\tApp   Planning  ",
                    "Parent preview",
                    25_i64,
                    &older,
                    "file:///Users/alice/agent-hub",
                    "CASCADE_RUN_STATUS_IDLE",
                    0_i64,
                    0_i64,
                    &older,
                    "",
                    0_i64
                ],
            )
            .unwrap();

            // Active child subagent (must be excluded from Working Sessions, but rolls up Running to parent).
            conn.execute(
                "INSERT INTO conversation_summaries VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                rusqlite::params![
                    "child-worker-running",
                    "",
                    "You have just started. Your assignment...",
                    99_i64,
                    &newest,
                    "file:///Users/alice/agent-hub",
                    "CASCADE_RUN_STATUS_RUNNING",
                    1_i64,
                    0_i64,
                    &newest,
                    "parent-with-active-child",
                    1_i64
                ],
            )
            .unwrap();

            // Another nested child with nesting_depth > 0 and empty parent_conversation_id (must still be excluded).
            conn.execute(
                "INSERT INTO conversation_summaries VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                rusqlite::params![
                    "orphan-nested-child",
                    "Subagent Task",
                    "",
                    50_i64,
                    &newest,
                    "",
                    "CASCADE_RUN_STATUS_RUNNING",
                    1_i64,
                    0_i64,
                    &newest,
                    "",
                    2_i64
                ],
            )
            .unwrap();

            // Newer idle top-level conversation with empty title -> falls back to sanitized preview first line.
            conn.execute(
                "INSERT INTO conversation_summaries VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                rusqlite::params![
                    "top-idle-newer",
                    "   \n  ",
                    "\n   First   preview\tline  \nSecond line",
                    15_i64,
                    &newer,
                    "file:///Users/alice/other",
                    "CASCADE_RUN_STATUS_IDLE",
                    0_i64,
                    0_i64,
                    &newer,
                    Option::<String>::None,
                    0_i64
                ],
            )
            .unwrap();
        }

        let (summary, sessions) =
            collect_antigravity_with_live(&dir, Err(AgyLiveError::NotSignedIn));

        // Only the 2 top-level user conversations remain (children excluded).
        assert_eq!(sessions.len(), 2);

        // Running parent (via rolled-up child) sorts first ahead of newer idle session.
        assert_eq!(sessions[0].id, "parent-with-active-child");
        assert_eq!(sessions[0].status, SessionStatus::Running);
        assert_eq!(sessions[0].title, "Agent Management App Planning");

        assert_eq!(sessions[1].id, "top-idle-newer");
        assert_eq!(sessions[1].status, SessionStatus::Idle);
        assert_eq!(sessions[1].title, "First preview line");

        // Activity stats reflect ONLY top-level conversations (25 + 15 = 40 steps, 1 running via rollup).
        let activity = summary.activity.expect("should include activity stats");
        assert_eq!(activity.running_sessions, 1);
        assert_eq!(activity.sessions_today, 2);
        assert_eq!(activity.sessions_7d, 2);
        assert_eq!(activity.total_steps, 40);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
