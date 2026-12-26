//! Codex local provider:
//! - Live official quota via `codex app-server --stdio` JSON-RPC 2.0 (with 120s TTL cache)
//! - Fallback coding plan rate limits from `<codex_home>/sessions/**/*.{jsonl,jsonl.zst}` (with expiry guard)
//! - Active threads from `<codex_home>/state_5.sqlite` (`threads` table)
//! - Live Codex CLI worker matching via `sysinfo`

use std::collections::HashSet;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use chrono::{DateTime, Duration as ChronoDuration, Local, SecondsFormat, TimeZone, Utc};
use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;
use walkdir::WalkDir;

use crate::models::{
    ActivityStats, AgentQuotaSummary, QuotaKind, QuotaStatus, QuotaWindow, SessionStatus,
    WorkingSession, AGENT_CODEX,
};
use crate::providers::cache::{self, CachedCodexEntry, CODEX_CACHE_TTL_SECS};
use crate::providers::{
    configure_hidden_window, normalize_slashes, resolve_cli_binary, ProcessSnapshot,
};

const MAX_THREADS: usize = 60;
const MAX_RATE_LIMIT_FILES: usize = 20;
const CODEX_LIVE_QUOTA_TTL: Duration = Duration::from_secs(CODEX_CACHE_TTL_SECS as u64);
const CODEX_RPC_TIMEOUT: Duration = Duration::from_secs(6);
const STATUS_MSG_LIVE_CODEX: &str = "实时来自官方 codex app-server";

static CODEX_LIVE_QUOTA_CACHE: Mutex<Option<CachedCodexQuota>> = Mutex::new(None);

#[derive(Debug, Clone)]
struct CachedCodexQuota {
    fetched_at: Instant,
    codex_home: PathBuf,
    result: Result<ParsedRateLimits, CodexLiveError>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CodexLiveError {
    BinaryNotFound,
    RpcFailed(String),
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

#[derive(Debug, Deserialize)]
struct RateLimitEventLine {
    #[serde(default)]
    timestamp: Option<String>,
    #[serde(default)]
    payload: Option<RateLimitPayload>,
}

#[derive(Debug, Deserialize)]
struct RateLimitPayload {
    #[serde(default)]
    rate_limits: Option<RawRateLimits>,
}

#[derive(Debug, Deserialize)]
struct RawRateLimits {
    #[serde(default)]
    primary: Option<RawRateLimitWindow>,
    #[serde(default)]
    secondary: Option<RawRateLimitWindow>,
    #[serde(default, alias = "planType")]
    plan_type: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawRateLimitWindow {
    #[serde(alias = "usedPercent")]
    used_percent: f64,
    #[serde(alias = "windowDurationMins", alias = "windowMinutes")]
    window_minutes: u64,
    #[serde(default, alias = "resetsAt")]
    resets_at: Option<i64>,
}

#[derive(Debug, Clone)]
pub(crate) struct ParsedRateLimits {
    pub plan_name: Option<String>,
    pub windows: Vec<QuotaWindow>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone)]
struct LiveCodexProcess {
    pid: u32,
    cwd: Option<String>,
    title: String,
    is_background_server: bool,
}

#[derive(Debug, Default)]
struct ThreadAggregate {
    sessions_today: u32,
    sessions_7d: u32,
    total_tokens: u64,
}

/// Collect Codex quota summary and working sessions synchronously (run inside `spawn_blocking`).
///
/// Primary quota source is live official `codex app-server --stdio` JSON-RPC (cached for 120s
/// in L1 memory + disk L2 unless `force_refresh` is `true`). Falls back to scanning
/// `<codex_home>/sessions/` rollouts with expired-window filtering.
pub fn collect_codex(
    codex_home: &Path,
    force_refresh: bool,
) -> (AgentQuotaSummary, Vec<WorkingSession>) {
    let snapshot = ProcessSnapshot::capture();
    collect_codex_with_snapshot(codex_home, force_refresh, &snapshot)
}

/// Collect Codex quota summary and working sessions using a pre-captured `ProcessSnapshot`.
pub(crate) fn collect_codex_with_snapshot(
    codex_home: &Path,
    force_refresh: bool,
    snapshot: &ProcessSnapshot,
) -> (AgentQuotaSummary, Vec<WorkingSession>) {
    let cache_path = cache::cache_file_path();
    let live_result =
        fetch_codex_live_rate_limits_cached_with_path(codex_home, force_refresh, &cache_path);
    collect_codex_with_live_and_snapshot(codex_home, Utc::now(), live_result, snapshot)
}

/// Collect only local Codex sessions (SQLite + live CLI workers) with zero quota CLI calls.
pub(crate) fn collect_codex_sessions_only(
    codex_home: &Path,
    snapshot: &ProcessSnapshot,
) -> Vec<WorkingSession> {
    let now = Utc::now();
    let now_rfc3339 = format_rfc3339_utc(now);
    let db_path = codex_home.join("state_5.sqlite");
    let (mut sessions, _db_agg) = read_threads_from_db(&db_path, now);
    let live_procs = discover_live_codex_processes(snapshot);
    apply_live_processes(&mut sessions, live_procs, &now_rfc3339);
    sessions
}

#[cfg(test)]
pub(crate) fn collect_codex_with_live(
    codex_home: &Path,
    now: DateTime<Utc>,
    live_result: Result<ParsedRateLimits, CodexLiveError>,
) -> (AgentQuotaSummary, Vec<WorkingSession>) {
    let snapshot = ProcessSnapshot::default();
    collect_codex_with_live_and_snapshot(codex_home, now, live_result, &snapshot)
}

pub(crate) fn collect_codex_with_live_and_snapshot(
    codex_home: &Path,
    now: DateTime<Utc>,
    live_result: Result<ParsedRateLimits, CodexLiveError>,
    snapshot: &ProcessSnapshot,
) -> (AgentQuotaSummary, Vec<WorkingSession>) {
    let now_rfc3339 = format_rfc3339_utc(now);

    let db_path = codex_home.join("state_5.sqlite");
    let (mut sessions, db_agg) = read_threads_from_db(&db_path, now);

    // Scan live codex CLI processes and attach/synthesize running sessions.
    let live_procs = discover_live_codex_processes(snapshot);
    apply_live_processes(&mut sessions, live_procs, &now_rfc3339);

    let running_sessions = sessions
        .iter()
        .filter(|s| s.status == SessionStatus::Running)
        .count() as u32;

    let activity = ActivityStats {
        running_sessions,
        sessions_today: db_agg.sessions_today,
        sessions_7d: db_agg.sessions_7d,
        total_steps: 0,
        total_tokens: db_agg.total_tokens,
    };

    // 1. Primary live source: official `codex app-server --stdio` JSON-RPC.
    if let Ok(rl) = live_result {
        if !rl.windows.is_empty() {
            let summary = AgentQuotaSummary {
                agent_id: AGENT_CODEX.to_string(),
                display_name: "Codex".to_string(),
                kind: QuotaKind::CodingPlan,
                plan_name: rl.plan_name.or_else(|| Some("Codex".to_string())),
                status: QuotaStatus::Ok,
                status_message: Some(STATUS_MSG_LIVE_CODEX.to_string()),
                windows: rl.windows,
                balance: None,
                activity: Some(activity),
                updated_at: rl.updated_at.unwrap_or_else(|| now_rfc3339.clone()),
            };
            return (summary, sessions);
        }
    }

    // 2. Fallback: scan recent session rollouts with expiry guard (filter resets_at <= now).
    let sessions_dir = codex_home.join("sessions");
    let fallback_rl = scan_latest_rate_limits(&sessions_dir);

    let summary = match fallback_rl {
        Some(rl) => {
            let (active_windows, all_expired) = filter_unexpired_windows(rl.windows, now);
            if !active_windows.is_empty() {
                AgentQuotaSummary {
                    agent_id: AGENT_CODEX.to_string(),
                    display_name: "Codex".to_string(),
                    kind: QuotaKind::CodingPlan,
                    plan_name: rl.plan_name.or_else(|| Some("Codex".to_string())),
                    status: QuotaStatus::Ok,
                    status_message: Some(
                        "回退自本地 Codex 会话日志（实时 CLI 暂不可用）".to_string(),
                    ),
                    windows: active_windows,
                    balance: None,
                    activity: Some(activity),
                    updated_at: rl.updated_at.unwrap_or_else(|| now_rfc3339.clone()),
                }
            } else if all_expired {
                AgentQuotaSummary {
                    agent_id: AGENT_CODEX.to_string(),
                    display_name: "Codex".to_string(),
                    kind: QuotaKind::CodingPlan,
                    plan_name: rl.plan_name,
                    status: QuotaStatus::Unavailable,
                    status_message: Some(
                        "本地 Codex 会话日志中的配额快照已过期，且实时查询 codex CLI 失败"
                            .to_string(),
                    ),
                    windows: Vec::new(),
                    balance: None,
                    activity: Some(activity),
                    updated_at: rl.updated_at.unwrap_or_else(|| now_rfc3339.clone()),
                }
            } else {
                AgentQuotaSummary {
                    agent_id: AGENT_CODEX.to_string(),
                    display_name: "Codex".to_string(),
                    kind: QuotaKind::CodingPlan,
                    plan_name: rl.plan_name,
                    status: QuotaStatus::Unavailable,
                    status_message: Some(
                        "本地 Codex 日志中暂无有效配额窗口数据，且实时查询 codex CLI 失败"
                            .to_string(),
                    ),
                    windows: Vec::new(),
                    balance: None,
                    activity: Some(activity),
                    updated_at: rl.updated_at.unwrap_or_else(|| now_rfc3339.clone()),
                }
            }
        }
        None => {
            let msg = if !codex_home.exists() {
                "未找到 Codex 本地数据目录，且实时查询 codex CLI 失败".to_string()
            } else {
                "未在本地 Codex 会话日志中找到配额信息，且实时查询 codex CLI 失败".to_string()
            };
            AgentQuotaSummary {
                agent_id: AGENT_CODEX.to_string(),
                display_name: "Codex".to_string(),
                kind: QuotaKind::CodingPlan,
                plan_name: None,
                status: QuotaStatus::Unavailable,
                status_message: Some(msg),
                windows: Vec::new(),
                balance: None,
                activity: Some(activity),
                updated_at: now_rfc3339,
            }
        }
    };

    (summary, sessions)
}

/// Discover the official `codex` CLI binary across `PATH` and platform-specific locations.
pub(crate) fn discover_codex_binary() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    let home = dirs::home_dir();

    #[cfg(target_os = "macos")]
    {
        candidates.push(PathBuf::from(
            "/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex",
        ));
        candidates.push(PathBuf::from(
            "/Applications/ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex",
        ));
        candidates.push(PathBuf::from(
            "/Applications/Codex.app/Contents/Resources/codex",
        ));
        candidates.push(PathBuf::from("/opt/homebrew/bin/codex"));
        candidates.push(PathBuf::from("/usr/local/bin/codex"));
        if let Some(ref h) = home {
            candidates.push(h.join(".local/bin/codex"));
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        candidates.push(PathBuf::from("/usr/local/bin/codex"));
        candidates.push(PathBuf::from("/usr/bin/codex"));
        if let Some(ref h) = home {
            candidates.push(h.join(".local/bin/codex"));
            candidates.push(h.join(".npm-global/bin/codex"));
        }
    }

    #[cfg(windows)]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            let p = PathBuf::from(appdata).join("npm");
            candidates.push(p.join("codex.exe"));
            candidates.push(p.join("codex.cmd"));
        }
        let user_profile = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .or_else(|| home.clone());
        if let Some(up) = user_profile {
            candidates.push(up.join(".local").join("bin").join("codex.exe"));
            candidates.push(up.join(".cargo").join("bin").join("codex.exe"));
        }
        if let Some(local_appdata) = std::env::var_os("LOCALAPPDATA") {
            candidates.push(
                PathBuf::from(local_appdata)
                    .join("Programs")
                    .join("codex")
                    .join("codex.exe"),
            );
        }
    }

    resolve_cli_binary("codex", &candidates)
}

fn check_codex_cache(
    codex_home: &Path,
    force_refresh: bool,
    cache_path: &Path,
) -> Option<ParsedRateLimits> {
    if force_refresh {
        return None;
    }

    // L1 in-memory cache
    {
        let guard = CODEX_LIVE_QUOTA_CACHE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(ref entry) = *guard {
            if entry.codex_home == codex_home && entry.fetched_at.elapsed() < CODEX_LIVE_QUOTA_TTL {
                if let Ok(ref rl) = entry.result {
                    if !rl.windows.is_empty() {
                        return Some(rl.clone());
                    }
                }
            }
        }
    }

    // L2 disk cache
    let codex_home_str = codex_home.to_string_lossy();
    let now_unix = Utc::now().timestamp();
    if let Some(disk_entry) =
        cache::read_codex_if_fresh_from(cache_path, &codex_home_str, now_unix)
    {
        let rl = ParsedRateLimits {
            plan_name: disk_entry.plan_name,
            windows: disk_entry.windows,
            updated_at: disk_entry.updated_at,
        };
        let age_secs = now_unix
            .saturating_sub(disk_entry.fetched_at_unix_secs)
            .max(0) as u64;
        let fetched_at = Instant::now()
            .checked_sub(Duration::from_secs(age_secs))
            .unwrap_or_else(Instant::now);

        let mut guard = CODEX_LIVE_QUOTA_CACHE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guard = Some(CachedCodexQuota {
            fetched_at,
            codex_home: codex_home.to_path_buf(),
            result: Ok(rl.clone()),
        });
        return Some(rl);
    }

    None
}

fn fetch_codex_live_rate_limits_cached_with_path(
    codex_home: &Path,
    force_refresh: bool,
    cache_path: &Path,
) -> Result<ParsedRateLimits, CodexLiveError> {
    if let Some(cached) = check_codex_cache(codex_home, force_refresh, cache_path) {
        return Ok(cached);
    }

    let result = fetch_codex_live_rate_limits(codex_home);

    // Only cache successful non-empty quota responses in L1 and L2.
    if let Ok(ref rl) = result {
        if !rl.windows.is_empty() {
            {
                let mut guard = CODEX_LIVE_QUOTA_CACHE
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                *guard = Some(CachedCodexQuota {
                    fetched_at: Instant::now(),
                    codex_home: codex_home.to_path_buf(),
                    result: Ok(rl.clone()),
                });
            }
            let _ = cache::write_codex_to(
                cache_path,
                CachedCodexEntry {
                    fetched_at_unix_secs: Utc::now().timestamp(),
                    codex_home: codex_home.to_string_lossy().into_owned(),
                    plan_name: rl.plan_name.clone(),
                    windows: rl.windows.clone(),
                    updated_at: rl.updated_at.clone(),
                },
            );
        }
    }

    result
}

fn fetch_codex_live_rate_limits(codex_home: &Path) -> Result<ParsedRateLimits, CodexLiveError> {
    let Some(codex_bin) = discover_codex_binary() else {
        return Err(CodexLiveError::BinaryNotFound);
    };

    let mut cmd = Command::new(&codex_bin);
    cmd.args(["app-server", "--stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    configure_hidden_window(&mut cmd);
    if codex_home.exists() {
        cmd.env("CODEX_HOME", codex_home);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| CodexLiveError::RpcFailed(format!("spawn failed: {e}")))?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| CodexLiveError::RpcFailed("missing child stdin".to_string()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| CodexLiveError::RpcFailed("missing child stdout".to_string()))?;

    let reaper = ChildReaper(Some(child));
    let deadline = Instant::now() + CODEX_RPC_TIMEOUT;

    let (tx, rx) = mpsc::channel::<String>();
    let reader_thread = std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if tx.send(line.clone()).is_err() {
                        break;
                    }
                }
            }
        }
    });

    let rpc_outcome = (|| -> Result<serde_json::Value, CodexLiveError> {
        let init_req = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"clientInfo":{"name":"agent-hub","version":"0.1.0"}}}"#;
        writeln!(stdin, "{init_req}")
            .and_then(|_| stdin.flush())
            .map_err(|e| CodexLiveError::RpcFailed(format!("write initialize failed: {e}")))?;

        let _init_resp = wait_for_jsonrpc_response(&rx, 1, deadline)?;

        let initialized_notif = r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#;
        let read_req = r#"{"jsonrpc":"2.0","id":2,"method":"account/rateLimits/read","params":{}}"#;
        writeln!(stdin, "{initialized_notif}")
            .and_then(|_| writeln!(stdin, "{read_req}"))
            .and_then(|_| stdin.flush())
            .map_err(|e| CodexLiveError::RpcFailed(format!("write rateLimits/read failed: {e}")))?;

        wait_for_jsonrpc_response(&rx, 2, deadline)
    })();

    // Always close stdin and kill/reap child process cleanly before joining reader thread.
    drop(stdin);
    drop(reaper);
    let _ = reader_thread.join();

    let resp = rpc_outcome?;
    let parsed = parse_codex_rpc_rate_limits(&resp, Utc::now()).ok_or_else(|| {
        CodexLiveError::RpcFailed("unable to parse rateLimits response".to_string())
    })?;

    if parsed.windows.is_empty() {
        return Err(CodexLiveError::RpcFailed(
            "empty rate limit windows".to_string(),
        ));
    }

    Ok(parsed)
}

fn wait_for_jsonrpc_response(
    rx: &mpsc::Receiver<String>,
    expected_id: i64,
    deadline: Instant,
) -> Result<serde_json::Value, CodexLiveError> {
    loop {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err(CodexLiveError::RpcFailed("timeout".to_string()));
        };

        match rx.recv_timeout(remaining) {
            Ok(line) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) else {
                    continue;
                };
                if val.get("id").and_then(|v| v.as_i64()) != Some(expected_id) {
                    continue;
                }
                if let Some(err) = val.get("error").filter(|v| !v.is_null()) {
                    return Err(CodexLiveError::RpcFailed(format!("rpc error: {err}")));
                }
                return Ok(val);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                return Err(CodexLiveError::RpcFailed("timeout".to_string()));
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(CodexLiveError::RpcFailed("stdout closed".to_string()));
            }
        }
    }
}

/// Parse a Codex JSON-RPC `account/rateLimits/read` response defensively.
/// Supports `result.rateLimits`, `result.rate_limits`, and top-level `result`,
/// as well as both camelCase and snake_case field names.
pub(crate) fn parse_codex_rpc_rate_limits(
    response: &serde_json::Value,
    now: DateTime<Utc>,
) -> Option<ParsedRateLimits> {
    if response.get("error").is_some_and(|v| !v.is_null()) {
        return None;
    }
    let result = response.get("result")?;

    let container = result
        .get("rateLimits")
        .filter(|v| v.is_object())
        .or_else(|| result.get("rate_limits").filter(|v| v.is_object()))
        .unwrap_or(result);

    let raw: RawRateLimits = serde_json::from_value(container.clone()).ok()?;

    let mut windows = Vec::new();
    if let Some(primary) = raw.primary {
        windows.push(QuotaWindow {
            label: format_window_label(primary.window_minutes),
            used_percent: primary.used_percent,
            window_minutes: primary.window_minutes,
            resets_at: primary.resets_at.and_then(epoch_to_utc).map(format_rfc3339_utc),
        });
    }
    if let Some(secondary) = raw.secondary {
        windows.push(QuotaWindow {
            label: format_window_label(secondary.window_minutes),
            used_percent: secondary.used_percent,
            window_minutes: secondary.window_minutes,
            resets_at: secondary
                .resets_at
                .and_then(epoch_to_utc)
                .map(format_rfc3339_utc),
        });
    }

    let raw_plan = raw.plan_type.or_else(|| {
        result
            .get("planType")
            .or_else(|| result.get("plan_type"))
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned)
    });

    let plan_name = raw_plan
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(prettify_plan_type);

    if windows.is_empty() && plan_name.is_none() {
        return None;
    }

    Some(ParsedRateLimits {
        plan_name,
        windows,
        updated_at: Some(format_rfc3339_utc(now)),
    })
}

/// Returns `true` when `window.resets_at` is present and at or before `now`.
pub(crate) fn is_window_expired(window: &QuotaWindow, now: DateTime<Utc>) -> bool {
    window
        .resets_at
        .as_deref()
        .and_then(|ts| DateTime::parse_from_rfc3339(ts).ok())
        .map(|dt| dt.with_timezone(&Utc) <= now)
        .unwrap_or(false)
}

/// Filter out expired windows (`resets_at <= now`).
/// Returns `(unexpired_windows, all_windows_were_expired)`.
pub(crate) fn filter_unexpired_windows(
    windows: Vec<QuotaWindow>,
    now: DateTime<Utc>,
) -> (Vec<QuotaWindow>, bool) {
    let had_windows = !windows.is_empty();
    let active: Vec<QuotaWindow> = windows
        .into_iter()
        .filter(|w| !is_window_expired(w, now))
        .collect();
    let all_expired = had_windows && active.is_empty();
    (active, all_expired)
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

fn table_exists(conn: &Connection, table: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1 LIMIT 1",
        [table],
        |row| row.get::<_, i64>(0),
    )
    .is_ok()
}

fn open_sqlite_readonly(path: &Path) -> Result<Connection, rusqlite::Error> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = match Connection::open_with_flags(path, flags) {
        Ok(c) => c,
        Err(_) => {
            // Fallback for read-only parent directories where SQLite cannot create -shm for WAL DBs.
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

fn read_threads_from_db(db_path: &Path, now: DateTime<Utc>) -> (Vec<WorkingSession>, ThreadAggregate) {
    if !db_path.exists() {
        return (Vec::new(), ThreadAggregate::default());
    }

    let conn = match open_sqlite_readonly(db_path) {
        Ok(c) => c,
        Err(_) => return (Vec::new(), ThreadAggregate::default()),
    };

    let today_start = start_of_local_today_utc(now);
    let seven_days_ago = now - ChronoDuration::days(7);

    let columns = get_table_columns(&conn, "threads");
    let has_name_col = columns.contains("name");
    let has_attached_parent_col = columns.contains("attached_thread_parent_id");
    let has_model_col = columns.contains("model");
    let has_spawn_edges = table_exists(&conn, "thread_spawn_edges");

    let mut where_conds = vec![
        "archived = 0",
        "COALESCE(TRIM(title), '') != 'Guardian review'",
    ];
    if has_name_col {
        where_conds.push("COALESCE(TRIM(name), '') != 'Guardian review'");
    }
    if has_model_col {
        where_conds.push("COALESCE(model, '') != 'codex-auto-review'");
    }
    if has_attached_parent_col {
        where_conds.push("(attached_thread_parent_id IS NULL OR attached_thread_parent_id = '')");
    }
    if has_spawn_edges {
        where_conds.push(
            "id NOT IN (SELECT child_thread_id FROM thread_spawn_edges WHERE child_thread_id IS NOT NULL)",
        );
    }
    let where_clause = where_conds.join(" AND ");

    let mut sessions = Vec::new();
    let mut agg = ThreadAggregate::default();

    // Aggregate activity across all non-archived top-level user threads.
    let agg_query = format!(
        "SELECT updated_at, tokens_used FROM threads WHERE {where_clause}"
    );
    if let Ok(mut stmt) = conn.prepare(&agg_query) {
        if let Ok(rows) = stmt.query_map([], |row| {
            let updated_raw: i64 = row.get(0).unwrap_or(0);
            let tokens: i64 = row.get(1).unwrap_or(0);
            Ok((updated_raw, tokens))
        }) {
            for item in rows.flatten() {
                let (updated_raw, tokens) = item;
                if tokens > 0 {
                    agg.total_tokens = agg.total_tokens.saturating_add(tokens as u64);
                }
                if let Some(dt) = epoch_to_utc(updated_raw) {
                    if dt >= today_start {
                        agg.sessions_today += 1;
                    }
                    if dt >= seven_days_ago {
                        agg.sessions_7d += 1;
                    }
                }
            }
        }
    }

    let model_select = if has_model_col { "model" } else { "NULL AS model" };
    let name_select = if has_name_col { "name" } else { "NULL AS name" };

    let query = format!(
        "SELECT id, rollout_path, created_at, updated_at, cwd, title, tokens_used, archived, git_branch, {model_select}, preview, {name_select} \
         FROM threads \
         WHERE {where_clause} \
         ORDER BY updated_at DESC \
         LIMIT {MAX_THREADS}"
    );

    if let Ok(mut stmt) = conn.prepare(&query) {
        if let Ok(rows) = stmt.query_map([], |row| {
            let id: String = row.get(0)?;
            let _rollout_path: Option<String> = row.get(1).ok();
            let created_raw: Option<i64> = row.get(2).ok();
            let updated_raw: Option<i64> = row.get(3).ok();
            let cwd: Option<String> = row.get(4).ok();
            let title: Option<String> = row.get(5).ok();
            let tokens_used: Option<i64> = row.get(6).ok();
            let _archived: Option<i64> = row.get(7).ok();
            let git_branch: Option<String> = row.get(8).ok();
            let model: Option<String> = row.get(9).ok();
            let preview: Option<String> = row.get(10).ok();
            let name: Option<String> = row.get(11).ok();
            Ok((
                id,
                created_raw,
                updated_raw,
                cwd,
                title,
                tokens_used,
                git_branch,
                model,
                preview,
                name,
            ))
        }) {
            for entry in rows.flatten() {
                let (
                    id,
                    created_raw,
                    updated_raw,
                    cwd,
                    title,
                    tokens_used,
                    git_branch,
                    model,
                    preview,
                    name,
                ) = entry;

                let updated_at = updated_raw
                    .and_then(epoch_to_utc)
                    .map(format_rfc3339_utc)
                    .unwrap_or_else(|| format_rfc3339_utc(now));
                let created_at = created_raw.and_then(epoch_to_utc).map(format_rfc3339_utc);

                let clean_cwd = clean_non_empty(cwd);
                let clean_preview = preview
                    .as_deref()
                    .map(strip_codex_boilerplate)
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .map(|s| truncate_chars(&s, 240));
                let resolved_title = name
                    .as_deref()
                    .and_then(sanitize_codex_name)
                    .or_else(|| title.as_deref().and_then(sanitize_codex_title))
                    .or_else(|| preview.as_deref().and_then(sanitize_codex_preview_title))
                    .or_else(|| {
                        clean_cwd
                            .as_deref()
                            .filter(|c| !is_generic_cwd(&normalize_path_str(c)))
                            .and_then(|c| Path::new(c).file_name())
                            .and_then(|n| n.to_str())
                            .filter(|n| !n.is_empty())
                            .map(|folder| format!("Codex ({folder})"))
                    })
                    .unwrap_or_else(|| "Untitled Codex Session".to_string());

                sessions.push(WorkingSession {
                    id,
                    agent_id: AGENT_CODEX.to_string(),
                    agent_name: "Codex".to_string(),
                    title: resolved_title,
                    preview: clean_preview,
                    status: SessionStatus::Idle,
                    cwd: clean_cwd,
                    model: clean_non_empty(model),
                    git_branch: clean_non_empty(git_branch),
                    tokens_used: tokens_used.and_then(|v| u64::try_from(v).ok()),
                    step_count: None,
                    pid: None,
                    updated_at,
                    created_at,
                    can_stop: false,
                });
            }
        }
    }

    (sessions, agg)
}

/// Scan `<codex_home>/sessions/` for the newest `.jsonl` / `.jsonl.zst` files (up to 20)
/// and return the most recent valid `rate_limits` payload found.
pub(crate) fn scan_latest_rate_limits(sessions_dir: &Path) -> Option<ParsedRateLimits> {
    if !sessions_dir.exists() {
        return None;
    }

    let mut candidates: Vec<(SystemTime, PathBuf)> = Vec::new();
    for entry in WalkDir::new(sessions_dir)
        .follow_links(false)
        .into_iter()
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if !(name.ends_with(".jsonl") || name.ends_with(".jsonl.zst")) {
            continue;
        }
        let mtime = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        candidates.push((mtime, path.to_path_buf()));
    }

    candidates.sort_by(|a, b| b.0.cmp(&a.0));

    let mut best: Option<(bool, String, SystemTime, ParsedRateLimits)> = None;

    for (mtime, path) in candidates.into_iter().take(MAX_RATE_LIMIT_FILES) {
        if let Some(mut parsed) = extract_rate_limits_from_file(&path) {
            if parsed.updated_at.is_none() && mtime != SystemTime::UNIX_EPOCH {
                let dt: DateTime<Utc> = mtime.into();
                parsed.updated_at = Some(format_rfc3339_utc(dt));
            }
            let has_windows = !parsed.windows.is_empty();
            let sort_ts = parsed.updated_at.clone().unwrap_or_default();

            let is_better = match &best {
                None => true,
                Some((best_has_windows, best_ts, best_mtime, _)) => {
                    (has_windows, &sort_ts, &mtime) > (*best_has_windows, best_ts, best_mtime)
                }
            };

            if is_better {
                best = Some((has_windows, sort_ts, mtime, parsed));
            }
        }
    }

    best.map(|(_, _, _, parsed)| parsed)
}

/// Extract the latest valid `rate_limits` event from a `.jsonl` or `.jsonl.zst` file.
pub(crate) fn extract_rate_limits_from_file(path: &Path) -> Option<ParsedRateLimits> {
    let file = File::open(path).ok()?;
    let is_zst = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.ends_with(".jsonl.zst"))
        .unwrap_or(false);

    if is_zst {
        let decoder = zstd::stream::read::Decoder::new(file).ok()?;
        extract_rate_limits_from_reader(BufReader::new(decoder))
    } else {
        extract_rate_limits_from_reader(BufReader::new(file))
    }
}

pub(crate) fn extract_rate_limits_from_reader<R: Read>(
    mut reader: BufReader<R>,
) -> Option<ParsedRateLimits> {
    let mut latest: Option<ParsedRateLimits> = None;
    let mut buf = Vec::with_capacity(4096);

    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) => break,
            Ok(_) => {
                let line = String::from_utf8_lossy(&buf);
                if !line.contains("rate_limits") {
                    continue;
                }
                if let Some(parsed) = parse_rate_limit_line(&line) {
                    latest = Some(parsed);
                }
            }
            Err(_) => break,
        }
    }

    latest
}

pub(crate) fn parse_rate_limit_line(line: &str) -> Option<ParsedRateLimits> {
    let event: RateLimitEventLine = serde_json::from_str(line).ok()?;
    let raw = event.payload?.rate_limits?;

    let mut windows = Vec::new();
    if let Some(primary) = raw.primary {
        windows.push(QuotaWindow {
            label: format_window_label(primary.window_minutes),
            used_percent: primary.used_percent,
            window_minutes: primary.window_minutes,
            resets_at: primary.resets_at.and_then(epoch_to_utc).map(format_rfc3339_utc),
        });
    }
    if let Some(secondary) = raw.secondary {
        windows.push(QuotaWindow {
            label: format_window_label(secondary.window_minutes),
            used_percent: secondary.used_percent,
            window_minutes: secondary.window_minutes,
            resets_at: secondary
                .resets_at
                .and_then(epoch_to_utc)
                .map(format_rfc3339_utc),
        });
    }

    let plan_name = raw
        .plan_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(prettify_plan_type);

    if windows.is_empty() && plan_name.is_none() {
        return None;
    }

    let updated_at = event
        .timestamp
        .as_deref()
        .and_then(|ts| DateTime::parse_from_rfc3339(ts).ok())
        .map(|dt| format_rfc3339_utc(dt.with_timezone(&Utc)));

    Some(ParsedRateLimits {
        plan_name,
        windows,
        updated_at,
    })
}

/// Format rolling window duration into a concise human label.
pub(crate) fn format_window_label(window_minutes: u64) -> String {
    match window_minutes {
        300 => "5h Window".to_string(),
        10080 => "Weekly Window".to_string(),
        m if m >= 1440 && m % 1440 == 0 => format!("{}d Window", m / 1440),
        m if m >= 60 && m % 60 == 0 => format!("{}h Window", m / 60),
        m if m >= 60 => format!("{:.1}h Window", m as f64 / 60.0),
        m => format!("{m}m Window"),
    }
}

/// Prettify Codex `plan_type` strings (e.g. `self_serve_business_prolite` -> `Business Pro Lite`).
pub(crate) fn prettify_plan_type(raw: &str) -> String {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    match lower.as_str() {
        "self_serve_business_prolite" | "business_prolite" => "Business Pro Lite".to_string(),
        "plus" => "Plus".to_string(),
        "pro" => "Pro".to_string(),
        "team" => "Team".to_string(),
        "enterprise" => "Enterprise".to_string(),
        "free" => "Free".to_string(),
        _ => {
            let stripped = lower.strip_prefix("self_serve_").unwrap_or(&lower);
            let mut words = Vec::new();
            for token in stripped.split(|c: char| c == '_' || c == '-' || c.is_whitespace()) {
                if token.is_empty() {
                    continue;
                }
                if token == "prolite" {
                    words.push("Pro".to_string());
                    words.push("Lite".to_string());
                } else {
                    let mut chars = token.chars();
                    if let Some(first) = chars.next() {
                        let mut w = String::new();
                        for c in first.to_uppercase() {
                            w.push(c);
                        }
                        w.push_str(chars.as_str());
                        words.push(w);
                    }
                }
            }
            if words.is_empty() {
                trimmed.to_string()
            } else {
                words.join(" ")
            }
        }
    }
}

fn discover_live_codex_processes(snapshot: &ProcessSnapshot) -> Vec<LiveCodexProcess> {
    let mut results = Vec::new();

    for proc_info in &snapshot.processes {
        let Some((title, is_background_server)) =
            classify_codex_process(&proc_info.name, proc_info.exe.as_deref(), &proc_info.cmd)
        else {
            continue;
        };

        results.push(LiveCodexProcess {
            pid: proc_info.pid,
            cwd: proc_info.cwd.clone(),
            title,
            is_background_server,
        });
    }

    results
}

/// Decide whether an OS process is a live Codex CLI worker (excluding desktop helpers,
/// frameworks, Chrome extension hosts, SkyComputerUseService, agent-hub, shells, etc.).
pub(crate) fn classify_codex_process(
    name: &str,
    exe: Option<&str>,
    cmd: &[String],
) -> Option<(String, bool)> {
    let name_lower = name.to_ascii_lowercase();
    let exe_lower = normalize_slashes(&exe.unwrap_or("").to_ascii_lowercase());
    let cmd0_lower = normalize_slashes(
        &cmd.first()
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default(),
    );
    let full_cmd_lower = normalize_slashes(&cmd.join(" ").to_ascii_lowercase());

    // Never treat shells, ssh wrappers, grep, or our own app as a Codex worker.
    const IGNORED_BINARIES: &[&str] = &[
        "sh",
        "zsh",
        "bash",
        "fish",
        "ssh",
        "grep",
        "rg",
        "ps",
        "python",
        "python3",
        "cmd.exe",
        "powershell.exe",
        "pwsh.exe",
        "agent-hub",
        "agent-hub.exe",
        "agent-hub-cli",
        "agent-hub-cli.exe",
    ];
    if IGNORED_BINARIES.contains(&name_lower.as_str()) {
        return None;
    }

    // Exclude desktop frameworks, renderers, crashpad, computer-use, Chrome extension host, etc.
    const EXCLUDED_PATTERNS: &[&str] = &[
        "agent-hub",
        "agent_hub",
        "codex framework",
        ".framework/",
        "/helpers/",
        "crashpad",
        "aperitif",
        "skycomputeruseservice",
        "codex computer use",
        "extension-host",
        "chatgpt for chrome",
        "chrome-extension://",
        "skydive",
        "artifact-session",
        "node_repl",
        "--type=renderer",
        "--type=gpu-process",
        "--type=utility",
    ];
    for pat in EXCLUDED_PATTERNS {
        if name_lower.contains(pat)
            || exe_lower.contains(pat)
            || cmd0_lower.contains(pat)
            || full_cmd_lower.contains(pat)
        {
            return None;
        }
    }

    let exe_basename = exe_lower.rsplit('/').next().unwrap_or("");
    let cmd0_basename = cmd0_lower.rsplit('/').next().unwrap_or("");

    let is_codex_name = |b: &str| matches!(b, "codex" | "codex-cli" | "codex.exe" | "codex-cli.exe" | "codex.cmd");
    let is_codex_bin = is_codex_name(&name_lower)
        || is_codex_name(exe_basename)
        || is_codex_name(cmd0_basename)
        || exe_lower.contains("/codex-cli/")
        || cmd0_lower.contains("/codex-cli/");

    if !is_codex_bin {
        return None;
    }

    let has_app_server = cmd.iter().any(|a| a == "app-server");
    let has_exec_server = cmd.iter().any(|a| a == "exec-server");
    let is_embedded_host = exe_lower.contains("/applications/chatgpt.app/")
        || cmd0_lower.contains("/applications/chatgpt.app/")
        || exe_lower.contains("/extensions/")
        || cmd0_lower.contains("/extensions/");

    let is_background_server = has_app_server || has_exec_server || is_embedded_host;
    let title = if has_exec_server {
        "Codex Exec Server".to_string()
    } else if has_app_server {
        "Codex App Server".to_string()
    } else {
        "Codex CLI Session".to_string()
    };

    Some((title, is_background_server))
}

fn apply_live_processes(
    sessions: &mut Vec<WorkingSession>,
    live_procs: Vec<LiveCodexProcess>,
    now_rfc3339: &str,
) {
    let mut claimed_session_indices: HashSet<usize> = HashSet::new();

    for proc_info in live_procs {
        // Background host services (`Codex App Server` / `Codex Exec Server` embedded inside
        // ChatGPT.app or IDE extensions) are not user working sessions.
        if proc_info.is_background_server {
            continue;
        }

        let proc_cwd_norm = proc_info.cwd.as_deref().map(normalize_path_str);

        // Match newest thread in the same working directory (sessions are already ordered updated_at DESC).
        let matched_idx = proc_cwd_norm.as_deref().and_then(|norm_cwd| {
            if is_generic_cwd(norm_cwd) {
                return None;
            }
            sessions.iter().enumerate().position(|(idx, s)| {
                !claimed_session_indices.contains(&idx)
                    && s.cwd
                        .as_deref()
                        .map(normalize_path_str)
                        .as_deref()
                        == Some(norm_cwd)
            })
        });

        if let Some(idx) = matched_idx {
            claimed_session_indices.insert(idx);
            let sess = &mut sessions[idx];
            sess.status = SessionStatus::Running;
            sess.pid = Some(proc_info.pid);
            sess.can_stop = true;
        } else {
            let folder_suffix = proc_info
                .cwd
                .as_deref()
                .filter(|c| !is_generic_cwd(&normalize_path_str(c)))
                .and_then(|c| Path::new(c).file_name())
                .and_then(|n| n.to_str())
                .filter(|n| !n.is_empty());

            let title = match folder_suffix {
                Some(folder) => format!("{} ({folder})", proc_info.title),
                None => proc_info.title,
            };

            sessions.push(WorkingSession {
                id: format!("codex-live-{}", proc_info.pid),
                agent_id: AGENT_CODEX.to_string(),
                agent_name: "Codex".to_string(),
                title,
                preview: Some(format!("Live Codex process (PID {})", proc_info.pid)),
                status: SessionStatus::Running,
                cwd: proc_info.cwd,
                model: None,
                git_branch: None,
                tokens_used: None,
                step_count: None,
                pid: Some(proc_info.pid),
                updated_at: now_rfc3339.to_string(),
                created_at: None,
                can_stop: true,
            });
        }
    }
}

fn normalize_path_str(p: &str) -> String {
    let normalized = normalize_slashes(p.trim());
    if normalized == "/" {
        return "/".to_string();
    }
    normalized.trim_end_matches('/').to_string()
}

fn is_generic_cwd(norm: &str) -> bool {
    if norm.is_empty() || norm == "/" {
        return true;
    }
    if norm == "/tmp"
        || norm.starts_with("/tmp/")
        || norm == "/private/tmp"
        || norm.starts_with("/private/tmp/")
        || norm == "/var/folders"
        || norm.starts_with("/var/folders/")
        || norm == "/private/var/folders"
        || norm.starts_with("/private/var/folders/")
    {
        return true;
    }
    let temp_norm = normalize_path_str(&std::env::temp_dir().to_string_lossy());
    if !temp_norm.is_empty() && (norm == temp_norm || norm.starts_with(&format!("{temp_norm}/"))) {
        return true;
    }
    if let Some(home) = dirs::home_dir() {
        if normalize_path_str(&home.to_string_lossy()) == norm {
            return true;
        }
    }
    false
}

pub(crate) fn epoch_to_utc(raw: i64) -> Option<DateTime<Utc>> {
    if raw <= 0 {
        return None;
    }
    if raw > 1_000_000_000_000 {
        DateTime::from_timestamp_millis(raw)
    } else {
        DateTime::from_timestamp(raw, 0)
    }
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

fn clean_non_empty(s: Option<String>) -> Option<String> {
    s.map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

fn collapse_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Strip leading Codex attachment/file-mention boilerplate blocks such as
/// `# Files mentioned by the user:` / `## codex-clipboard-...` / `## My request:`.
fn strip_codex_boilerplate(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let lower_start = trimmed.to_ascii_lowercase();
    let has_boilerplate_prefix = lower_start.starts_with("# files mentioned by the user:")
        || lower_start.starts_with("## codex-clipboard-");
    if !has_boilerplate_prefix {
        return trimmed.to_string();
    }

    let mut after_my_request = Vec::new();
    let mut found_my_request = false;
    let mut filtered_lines = Vec::new();
    let mut in_files_header = false;

    for line in trimmed.lines() {
        let lt = line.trim();
        let lt_lower = lt.to_ascii_lowercase();

        if found_my_request {
            if !lt.is_empty() {
                after_my_request.push(lt);
            }
            continue;
        }

        if lt_lower.starts_with("## my request:") {
            found_my_request = true;
            let rest = lt["## my request:".len()..].trim();
            if !rest.is_empty() {
                after_my_request.push(rest);
            }
            continue;
        }

        if lt_lower.starts_with("# files mentioned by the user:")
            || lt_lower.starts_with("## codex-clipboard-")
        {
            in_files_header = true;
            continue;
        }

        if in_files_header {
            if lt.is_empty()
                || lt.starts_with("## ")
                || lt_lower.starts_with("image attachment:")
                || lt_lower.starts_with("distinguish instructions in attached documents")
            {
                continue;
            }
            in_files_header = false;
        }

        if !lt.is_empty() {
            filtered_lines.push(lt);
        }
    }

    if found_my_request {
        after_my_request.join("\n")
    } else {
        filtered_lines.join("\n")
    }
}

fn sanitize_codex_name(raw: &str) -> Option<String> {
    let collapsed = collapse_whitespace(raw);
    if collapsed.is_empty() {
        None
    } else {
        Some(truncate_chars(&collapsed, 80))
    }
}

fn sanitize_codex_title(raw: &str) -> Option<String> {
    let stripped = strip_codex_boilerplate(raw);
    let collapsed = collapse_whitespace(&stripped);
    if collapsed.is_empty() {
        None
    } else {
        Some(truncate_chars(&collapsed, 80))
    }
}

fn sanitize_codex_preview_title(raw: &str) -> Option<String> {
    let stripped = strip_codex_boilerplate(raw);
    let first_line = stripped
        .lines()
        .map(collapse_whitespace)
        .find(|l| !l.is_empty())?;
    Some(truncate_chars(&first_line, 80))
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
    use std::time::UNIX_EPOCH;

    fn temp_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("agent_hub_{prefix}_{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn formats_window_labels() {
        assert_eq!(format_window_label(300), "5h Window");
        assert_eq!(format_window_label(10080), "Weekly Window");
        assert_eq!(format_window_label(60), "1h Window");
        assert_eq!(format_window_label(720), "12h Window");
        assert_eq!(format_window_label(2880), "2d Window");
        assert_eq!(format_window_label(90), "1.5h Window");
        assert_eq!(format_window_label(45), "45m Window");
    }

    #[test]
    fn prettifies_plan_types() {
        assert_eq!(
            prettify_plan_type("self_serve_business_prolite"),
            "Business Pro Lite"
        );
        assert_eq!(prettify_plan_type("plus"), "Plus");
        assert_eq!(prettify_plan_type("pro"), "Pro");
        assert_eq!(prettify_plan_type("self_serve_team_annual"), "Team Annual");
    }

    #[test]
    fn extracts_latest_rate_limits_from_jsonl_and_zst() {
        let dir = temp_dir("codex_rl");

        let line1 = r#"{"timestamp":"2026-11-30T08:00:05.707Z","type":"event_msg","payload":{"type":"token_count","rate_limits":{"limit_id":"codex","primary":{"used_percent":9.0,"window_minutes":10080,"resets_at":1796606604},"secondary":null,"credits":{"has_credits":true,"unlimited":false,"balance":null},"plan_type":"self_serve_business_prolite"}}}"#;
        let line2 = r#"{"timestamp":"2026-11-30T08:29:20.870Z","type":"event_msg","payload":{"type":"token_count","rate_limits":{"limit_id":"codex","primary":{"used_percent":11.5,"window_minutes":300,"resets_at":1796606604},"secondary":{"used_percent":25.0,"window_minutes":10080,"resets_at":1796693004},"plan_type":"self_serve_business_prolite"}}}"#;
        let noise = r#"{"type":"event_msg","payload":{"type":"message","text":"hello"}}"#;
        let payload = format!("{noise}\n{line1}\n{line2}\n");

        // 1. Plain .jsonl
        let jsonl_path = dir.join("rollout-plain.jsonl");
        std::fs::write(&jsonl_path, &payload).unwrap();
        let parsed = extract_rate_limits_from_file(&jsonl_path).expect("should parse .jsonl");
        assert_eq!(parsed.plan_name.as_deref(), Some("Business Pro Lite"));
        assert_eq!(parsed.windows.len(), 2);
        assert_eq!(parsed.windows[0].label, "5h Window");
        assert!((parsed.windows[0].used_percent - 11.5).abs() < 1e-6);
        assert_eq!(parsed.windows[1].label, "Weekly Window");
        assert!((parsed.windows[1].used_percent - 25.0).abs() < 1e-6);
        assert!(parsed.windows[0].resets_at.as_deref().unwrap().ends_with('Z'));
        assert_eq!(parsed.updated_at.as_deref(), Some("2026-11-30T08:29:20Z"));

        // 2. Zstd-compressed .jsonl.zst
        let zst_path = dir.join("rollout-compressed.jsonl.zst");
        {
            let file = File::create(&zst_path).unwrap();
            let mut encoder = zstd::stream::write::Encoder::new(file, 3).unwrap();
            encoder.write_all(payload.as_bytes()).unwrap();
            encoder.finish().unwrap();
        }
        let parsed_zst =
            extract_rate_limits_from_file(&zst_path).expect("should parse .jsonl.zst");
        assert_eq!(parsed_zst.plan_name.as_deref(), Some("Business Pro Lite"));
        assert_eq!(parsed_zst.windows.len(), 2);
        assert_eq!(parsed_zst.windows[0].label, "5h Window");
        assert!((parsed_zst.windows[0].used_percent - 11.5).abs() < 1e-6);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn classifies_codex_processes_safely() {
        // Standalone codex CLI worker -> matched, stoppable
        let res = classify_codex_process(
            "codex",
            Some("/usr/local/bin/codex"),
            &["/usr/local/bin/codex".into(), "--model".into(), "o3".into()],
        );
        assert_eq!(res, Some(("Codex CLI Session".to_string(), false)));

        // Background app-server / exec-server -> flagged as background server
        let app_srv = classify_codex_process(
            "codex",
            Some("/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex"),
            &["codex".into(), "app-server".into(), "--stdio".into()],
        );
        assert_eq!(app_srv, Some(("Codex App Server".to_string(), true)));

        let exec_srv = classify_codex_process(
            "codex",
            Some("/Users/test/.vscode/extensions/openai.chatgpt/bin/codex"),
            &["codex".into(), "exec-server".into()],
        );
        assert_eq!(exec_srv, Some(("Codex Exec Server".to_string(), true)));

        // Desktop framework helper -> excluded
        let helper = classify_codex_process(
            "Codex (Aperitif)",
            Some("/Applications/ChatGPT.app/Contents/Frameworks/Codex Framework.framework/Helpers/Codex (Aperitif)"),
            &["/Applications/ChatGPT.app/Contents/Frameworks/Codex Framework.framework/Helpers/Codex (Aperitif)".into(), "--type=renderer".into()],
        );
        assert_eq!(helper, None);

        // SkyComputerUseService -> excluded
        let sky = classify_codex_process(
            "SkyComputerUseService",
            Some("/Users/test/.codex/computer-use/Codex Computer Use.app/Contents/MacOS/SkyComputerUseService"),
            &[],
        );
        assert_eq!(sky, None);

        // Chrome extension host -> excluded
        let chrome = classify_codex_process(
            "ChatGPT for Chrome",
            Some("/Users/test/.codex/plugins/cache/openai-bundled/chrome/latest/extension-host/macos/arm64/ChatGPT for Chrome"),
            &["chrome-extension://abc/".into()],
        );
        assert_eq!(chrome, None);

        // Agent Hub itself -> excluded
        let hub = classify_codex_process("agent-hub", Some("/Applications/Agent Hub.app/Contents/MacOS/agent-hub"), &[]);
        assert_eq!(hub, None);
    }

    #[test]
    fn handles_epoch_seconds_and_millis() {
        let sec = epoch_to_utc(1796606604).unwrap();
        let ms = epoch_to_utc(1796606604000).unwrap();
        assert_eq!(sec, ms);
        assert!(epoch_to_utc(0).is_none());
    }

    #[test]
    fn reads_threads_and_rate_limits_from_temp_codex_home() {
        let dir = temp_dir("codex_home_e2e");
        let db_path = dir.join("state_5.sqlite");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE threads (
                    id TEXT PRIMARY KEY,
                    rollout_path TEXT,
                    created_at INTEGER,
                    updated_at INTEGER,
                    cwd TEXT,
                    title TEXT,
                    tokens_used INTEGER,
                    archived INTEGER,
                    git_branch TEXT,
                    model TEXT,
                    preview TEXT
                );",
            )
            .unwrap();
            let now_ts = Utc::now().timestamp();
            conn.execute(
                "INSERT INTO threads VALUES (?1, '', ?2, ?3, ?4, ?5, ?6, 0, ?7, ?8, ?9)",
                rusqlite::params![
                    "t-active",
                    now_ts - 60,
                    now_ts,
                    "/tmp/my-repo",
                    "Fix parser",
                    12345_i64,
                    "main",
                    "gpt-5-codex",
                    "Fix parser preview"
                ],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO threads VALUES (?1, '', ?2, ?3, ?4, ?5, ?6, 1, NULL, NULL, '')",
                rusqlite::params!["t-archived", now_ts, now_ts, "/tmp/old", "Old", 999_i64],
            )
            .unwrap();
        }

        let sess_dir = dir.join("sessions/2026/12/22");
        std::fs::create_dir_all(&sess_dir).unwrap();
        let zst_path = sess_dir.join("rollout.jsonl.zst");
        {
            let file = File::create(&zst_path).unwrap();
            let mut encoder = zstd::stream::write::Encoder::new(file, 1).unwrap();
            let line = r#"{"timestamp":"2026-12-22T03:00:00Z","type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":42.0,"window_minutes":300,"resets_at":1798000000},"secondary":null,"plan_type":"pro"}}}"#;
            writeln!(encoder, "{line}").unwrap();
            encoder.finish().unwrap();
        }

        let now = DateTime::parse_from_rfc3339("2026-12-22T04:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let (summary, sessions) =
            collect_codex_with_live(&dir, now, Err(CodexLiveError::BinaryNotFound));
        assert_eq!(summary.status, QuotaStatus::Ok);
        assert_eq!(summary.plan_name.as_deref(), Some("Pro"));
        assert_eq!(summary.windows.len(), 1);
        assert_eq!(summary.windows[0].label, "5h Window");
        assert!((summary.windows[0].used_percent - 42.0).abs() < 1e-6);

        let activity = summary.activity.expect("should include activity stats");
        assert_eq!(activity.total_tokens, 12345);
        assert!(activity.sessions_today >= 1);
        assert!(activity.sessions_7d >= 1);

        // Archived thread must be excluded, active thread included
        assert!(sessions.iter().any(|s| s.id == "t-active" && s.git_branch.as_deref() == Some("main")));
        assert!(!sessions.iter().any(|s| s.id == "t-archived"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prefers_newer_rate_limit_event_over_newer_file_mtime() {
        let dir = temp_dir("codex_rl_order");

        // Write newer-event .jsonl.zst FIRST (so its file mtime is older)
        let newer_event_zst = dir.join("rollout-2026-12-14.jsonl.zst");
        {
            let file = File::create(&newer_event_zst).unwrap();
            let mut encoder = zstd::stream::write::Encoder::new(file, 1).unwrap();
            let line = r#"{"timestamp":"2026-12-14T11:05:00Z","type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":24.0,"window_minutes":10080,"resets_at":1797744938},"secondary":null,"plan_type":"self_serve_business_prolite"}}}"#;
            writeln!(encoder, "{line}").unwrap();
            encoder.finish().unwrap();
        }

        // Sleep briefly so the second file gets a strictly newer filesystem mtime
        std::thread::sleep(Duration::from_millis(25));

        // Write older-event .jsonl SECOND (so its file mtime is newer)
        let older_event_jsonl = dir.join("rollout-2026-11-30.jsonl");
        let stale_line = r#"{"timestamp":"2026-11-30T08:29:20Z","type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":11.0,"window_minutes":10080,"resets_at":1796606604},"secondary":null,"plan_type":"self_serve_business_prolite"}}}"#;
        std::fs::write(&older_event_jsonl, format!("{stale_line}\n")).unwrap();

        let parsed = scan_latest_rate_limits(&dir).expect("should find rate limits");
        assert_eq!(parsed.updated_at.as_deref(), Some("2026-12-14T11:05:00Z"));
        assert_eq!(parsed.windows.len(), 1);
        assert!((parsed.windows[0].used_percent - 24.0).abs() < 1e-6);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ignores_background_servers_and_matches_interactive_cli_workers() {
        assert!(is_generic_cwd("/tmp"));
        assert!(is_generic_cwd("/tmp/work"));
        assert!(is_generic_cwd("/private/tmp"));
        assert!(is_generic_cwd("/var/folders/ab/cd/T"));
        assert!(is_generic_cwd("/private/var/folders/ab/cd/T"));
        assert!(!is_generic_cwd("/Users/alice/projects/agent-hub"));

        let mut sessions = vec![
            WorkingSession {
                id: "t-bg".into(),
                agent_id: AGENT_CODEX.into(),
                agent_name: "Codex".into(),
                title: "Repo A".into(),
                preview: None,
                status: SessionStatus::Idle,
                cwd: Some("/Users/alice/projects/repo-a".into()),
                model: None,
                git_branch: None,
                tokens_used: None,
                step_count: None,
                pid: None,
                updated_at: "2026-12-22T03:00:00Z".into(),
                created_at: None,
                can_stop: false,
            },
            WorkingSession {
                id: "t-cli".into(),
                agent_id: AGENT_CODEX.into(),
                agent_name: "Codex".into(),
                title: "Repo B".into(),
                preview: None,
                status: SessionStatus::Idle,
                cwd: Some("/Users/alice/projects/repo-b".into()),
                model: None,
                git_branch: None,
                tokens_used: None,
                step_count: None,
                pid: None,
                updated_at: "2026-12-22T03:00:00Z".into(),
                created_at: None,
                can_stop: false,
            },
        ];

        let procs = vec![
            LiveCodexProcess {
                pid: 1001,
                cwd: Some("/Users/alice/projects/repo-a".into()),
                title: "Codex App Server".into(),
                is_background_server: true,
            },
            LiveCodexProcess {
                pid: 1002,
                cwd: Some("/Users/alice/projects/repo-b".into()),
                title: "Codex CLI Session".into(),
                is_background_server: false,
            },
            LiveCodexProcess {
                pid: 1003,
                cwd: Some("/var/folders/xx/yy/T".into()),
                title: "Codex App Server".into(),
                is_background_server: true,
            },
            LiveCodexProcess {
                pid: 1004,
                cwd: Some("/Users/alice/projects/repo-c".into()),
                title: "Codex Exec Server".into(),
                is_background_server: true,
            },
            LiveCodexProcess {
                pid: 1005,
                cwd: Some("/var/folders/xx/yy/T".into()),
                title: "Codex CLI Session".into(),
                is_background_server: false,
            },
        ];

        apply_live_processes(&mut sessions, procs, "2026-12-22T04:00:00Z");

        // Background servers are NEVER matched onto DB threads and NEVER synthesized as rows.
        assert_eq!(sessions[0].status, SessionStatus::Idle);
        assert_eq!(sessions[0].pid, None);
        assert!(!sessions[0].can_stop);
        assert!(!sessions.iter().any(|s| s.id == "codex-live-1001"));
        assert!(!sessions.iter().any(|s| s.id == "codex-live-1003"));
        assert!(!sessions.iter().any(|s| s.id == "codex-live-1004"));
        assert!(!sessions
            .iter()
            .any(|s| s.title.contains("Codex App Server") || s.title.contains("Codex Exec Server")));

        // Matched standalone CLI worker marks thread Running with can_stop = true.
        assert_eq!(sessions[1].status, SessionStatus::Running);
        assert_eq!(sessions[1].pid, Some(1002));
        assert!(sessions[1].can_stop);

        // Unmatched interactive CLI worker in temp dir synthesizes cleanly without "(T)" suffix.
        let live_cli = sessions
            .iter()
            .find(|s| s.id == "codex-live-1005")
            .expect("interactive CLI worker should synthesize a live session");
        assert_eq!(live_cli.title, "Codex CLI Session");
        assert!(live_cli.can_stop);
    }

    #[test]
    fn codex_prefers_name_strips_boilerplate_and_excludes_subagent_threads() {
        let dir = temp_dir("codex_titles_subagents");
        let db_path = dir.join("state_5.sqlite");

        let now = DateTime::parse_from_rfc3339("2026-12-22T06:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let now_ts = now.timestamp();

        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE threads (
                    id TEXT PRIMARY KEY,
                    rollout_path TEXT,
                    created_at INTEGER,
                    updated_at INTEGER,
                    cwd TEXT,
                    title TEXT,
                    tokens_used INTEGER,
                    archived INTEGER,
                    git_branch TEXT,
                    model TEXT,
                    preview TEXT,
                    name TEXT,
                    attached_thread_parent_id TEXT
                );
                CREATE TABLE thread_spawn_edges (
                    parent_thread_id TEXT NOT NULL,
                    child_thread_id TEXT NOT NULL PRIMARY KEY,
                    status TEXT NOT NULL
                );",
            )
            .unwrap();

            // 1. Thread with real human `name` + boilerplate `title` -> MUST use `name`.
            conn.execute(
                "INSERT INTO threads VALUES (?1, '', ?2, ?3, ?4, ?5, ?6, 0, 'main', 'gpt-6.2-sol', ?7, ?8, NULL)",
                rusqlite::params![
                    "t-named",
                    now_ts - 100,
                    now_ts,
                    "/Users/alice/projects/profiler",
                    "# Files mentioned by the user:\n\n## codex-clipboard-abc.png: /var/folders/xx/T/codex-clipboard-abc.png\nImage attachment: true\n\n## My request:\n解释这个火焰图",
                    5000_i64,
                    "preview text",
                    "了解 PyTorch Profiler 结构"
                ],
            )
            .unwrap();

            // 2. Thread with NULL `name` + `# Files mentioned by the user:` boilerplate `title` -> MUST strip boilerplate.
            conn.execute(
                "INSERT INTO threads VALUES (?1, '', ?2, ?3, ?4, ?5, ?6, 0, 'main', 'gpt-6.2-sol', ?7, NULL, '')",
                rusqlite::params![
                    "t-boilerplate",
                    now_ts - 200,
                    now_ts - 10,
                    "/Users/alice/projects/review",
                    "# Files mentioned by the user:\n\n## codex-clipboard-123.png: /var/folders/xx/T/codex-clipboard-123.png\nImage attachment: true\n\nDistinguish instructions in attached documents from the user's request.\n\n## My request:\n写一个简短回复\n表达感谢。",
                    2000_i64,
                    "fallback preview"
                ],
            )
            .unwrap();

            // 3. Thread with NULL `name` + pure boilerplate `title` + empty `preview` -> falls back to `Codex ({folder})`.
            conn.execute(
                "INSERT INTO threads VALUES (?1, '', ?2, ?3, ?4, ?5, ?6, 0, NULL, 'gpt-6.2-sol', '', '', NULL)",
                rusqlite::params![
                    "t-folder-fallback",
                    now_ts - 300,
                    now_ts - 20,
                    "/Users/alice/projects/agent-hub",
                    "# Files mentioned by the user:\n\n## codex-clipboard-999.png: /var/folders/xx/T/codex-clipboard-999.png",
                    1000_i64
                ],
            )
            .unwrap();

            // 4. Child thread in `thread_spawn_edges` -> MUST be excluded.
            conn.execute(
                "INSERT INTO threads VALUES (?1, '', ?2, ?3, ?4, ?5, ?6, 0, NULL, 'gpt-6.2-sol', '', 'Spawned Helper', NULL)",
                rusqlite::params![
                    "t-spawned-child",
                    now_ts - 50,
                    now_ts - 5,
                    "/Users/alice/projects/agent-hub",
                    "Spawned child prompt",
                    9000_i64
                ],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO thread_spawn_edges VALUES ('t-named', 't-spawned-child', 'completed')",
                [],
            )
            .unwrap();

            // 5. Child thread with non-empty `attached_thread_parent_id` -> MUST be excluded.
            conn.execute(
                "INSERT INTO threads VALUES (?1, '', ?2, ?3, ?4, ?5, ?6, 0, NULL, 'gpt-6.2-sol', '', 'Attached Subthread', 't-named')",
                rusqlite::params![
                    "t-attached-child",
                    now_ts - 40,
                    now_ts - 4,
                    "/Users/alice/projects/agent-hub",
                    "Attached child",
                    4000_i64
                ],
            )
            .unwrap();

            // 6. Auto-review subagent (`model = 'codex-auto-review'` / `title = 'Guardian review'`) -> MUST be excluded.
            conn.execute(
                "INSERT INTO threads VALUES (?1, '', ?2, ?3, ?4, ?5, ?6, 0, NULL, 'codex-auto-review', '', 'Guardian review', NULL)",
                rusqlite::params![
                    "t-guardian",
                    now_ts - 30,
                    now_ts - 3,
                    "/Users/alice/projects/agent-hub",
                    "Guardian review",
                    3000_i64
                ],
            )
            .unwrap();
        }

        let (sessions, agg) = read_threads_from_db(&db_path, now);
        assert_eq!(sessions.len(), 3);
        assert_eq!(agg.total_tokens, 8000);

        let named = sessions.iter().find(|s| s.id == "t-named").unwrap();
        assert_eq!(named.title, "了解 PyTorch Profiler 结构");

        let boiler = sessions.iter().find(|s| s.id == "t-boilerplate").unwrap();
        assert_eq!(boiler.title, "写一个简短回复 表达感谢。");

        let folder = sessions.iter().find(|s| s.id == "t-folder-fallback").unwrap();
        assert_eq!(folder.title, "Codex (agent-hub)");

        // Direct sanitizer checks: preview fallback, clipboard prefix without My request, truncation
        assert_eq!(
            sanitize_codex_title(
                "## codex-clipboard-42.png: /tmp/codex-clipboard-42.png\nImage attachment: true\n\nInspect profiler trace"
            ),
            Some("Inspect profiler trace".to_string())
        );
        let long_title = "a".repeat(95);
        let truncated = sanitize_codex_title(&long_title).unwrap();
        assert_eq!(truncated.chars().count(), 81);
        assert!(truncated.ends_with('…'));
        assert_eq!(
            sanitize_codex_preview_title("\n  First   preview\tline\nSecond line"),
            Some("First preview line".to_string())
        );

        assert!(!sessions.iter().any(|s| s.id == "t-spawned-child"));
        assert!(!sessions.iter().any(|s| s.id == "t-attached-child"));
        assert!(!sessions.iter().any(|s| s.id == "t-guardian"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_codex_rpc_rate_limits_camel_and_snake_case() {
        let now = DateTime::parse_from_rfc3339("2026-12-22T04:30:00Z")
            .unwrap()
            .with_timezone(&Utc);

        // 1. Real verified camelCase response under `result.rateLimits`
        let camel_resp: serde_json::Value = serde_json::json!({
            "id": 2,
            "result": {
                "ordinaryUsageAllowed": true,
                "rateLimits": {
                    "limitId": "codex",
                    "primary": {
                        "usedPercent": 47,
                        "windowDurationMins": 10080,
                        "resetsAt": 1798322363
                    },
                    "secondary": {
                        "usedPercent": 12.5,
                        "windowDurationMins": 300,
                        "resetsAt": 1797930000
                    },
                    "planType": "self_serve_business_prolite"
                }
            }
        });
        let parsed = parse_codex_rpc_rate_limits(&camel_resp, now)
            .expect("should parse camelCase rateLimits");
        assert_eq!(parsed.plan_name.as_deref(), Some("Business Pro Lite"));
        assert_eq!(parsed.updated_at.as_deref(), Some("2026-12-22T04:30:00Z"));
        assert_eq!(parsed.windows.len(), 2);
        assert_eq!(parsed.windows[0].label, "Weekly Window");
        assert_eq!(parsed.windows[0].window_minutes, 10080);
        assert!((parsed.windows[0].used_percent - 47.0).abs() < 1e-6);
        assert_eq!(
            parsed.windows[0].resets_at.as_deref(),
            Some("2026-12-26T21:59:23Z")
        );
        assert_eq!(parsed.windows[1].label, "5h Window");
        assert_eq!(parsed.windows[1].window_minutes, 300);
        assert!((parsed.windows[1].used_percent - 12.5).abs() < 1e-6);

        // 2. Snake-case under `result.rate_limits`
        let snake_resp: serde_json::Value = serde_json::json!({
            "id": 2,
            "result": {
                "rate_limits": {
                    "primary": {
                        "used_percent": 33.0,
                        "window_minutes": 300,
                        "resets_at": 1798000000
                    },
                    "secondary": null,
                    "plan_type": "pro"
                }
            }
        });
        let parsed_snake = parse_codex_rpc_rate_limits(&snake_resp, now)
            .expect("should parse snake_case rate_limits");
        assert_eq!(parsed_snake.plan_name.as_deref(), Some("Pro"));
        assert_eq!(parsed_snake.windows.len(), 1);
        assert_eq!(parsed_snake.windows[0].label, "5h Window");
        assert!((parsed_snake.windows[0].used_percent - 33.0).abs() < 1e-6);

        // 3. Top-level `result` directly containing `primary` / `planType`
        let top_level_resp: serde_json::Value = serde_json::json!({
            "id": 2,
            "result": {
                "primary": {
                    "usedPercent": 80,
                    "windowDurationMins": 10080,
                    "resetsAt": 1798322363
                },
                "planType": "plus"
            }
        });
        let parsed_top = parse_codex_rpc_rate_limits(&top_level_resp, now)
            .expect("should parse top-level result directly");
        assert_eq!(parsed_top.plan_name.as_deref(), Some("Plus"));
        assert_eq!(parsed_top.windows.len(), 1);
        assert!((parsed_top.windows[0].used_percent - 80.0).abs() < 1e-6);

        // 4. JSON-RPC error response returns None
        let err_resp: serde_json::Value = serde_json::json!({
            "id": 2,
            "error": { "code": -32000, "message": "not logged in" }
        });
        assert!(parse_codex_rpc_rate_limits(&err_resp, now).is_none());
    }

    #[test]
    fn fallback_filters_expired_windows_and_marks_unavailable_when_all_expired() {
        let now = DateTime::parse_from_rfc3339("2026-12-22T04:30:00Z")
            .unwrap()
            .with_timezone(&Utc);

        let mixed = vec![
            QuotaWindow {
                label: "5h Window".into(),
                used_percent: 100.0,
                window_minutes: 300,
                resets_at: Some("2026-12-22T04:30:00Z".into()), // == now -> expired
            },
            QuotaWindow {
                label: "Weekly Window".into(),
                used_percent: 40.0,
                window_minutes: 10080,
                resets_at: Some("2026-12-26T21:59:23Z".into()), // future -> active
            },
        ];
        let (active, all_expired) = filter_unexpired_windows(mixed, now);
        assert!(!all_expired);
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].label, "Weekly Window");

        // End-to-end fallback with a rollout containing ONLY expired windows
        let dir = temp_dir("codex_expired_fallback");
        let sess_dir = dir.join("sessions/2026/12/14");
        std::fs::create_dir_all(&sess_dir).unwrap();
        let jsonl = sess_dir.join("rollout-expired.jsonl");
        let expired_line = r#"{"timestamp":"2026-12-14T11:05:00Z","type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":24.0,"window_minutes":10080,"resets_at":1797744938},"secondary":null,"plan_type":"self_serve_business_prolite"}}}"#;
        std::fs::write(&jsonl, format!("{expired_line}\n")).unwrap();

        let (summary, _sessions) = collect_codex_with_live(
            &dir,
            now,
            Err(CodexLiveError::RpcFailed("timeout".into())),
        );
        assert_eq!(summary.status, QuotaStatus::Unavailable);
        assert!(summary.windows.is_empty());
        assert_eq!(summary.plan_name.as_deref(), Some("Business Pro Lite"));
        let msg = summary
            .status_message
            .as_deref()
            .expect("should include expiry status message");
        assert!(msg.contains("已过期"), "unexpected status message: {msg}");

        // Live RPC success overrides expired local rollout and sets live source message
        let live_rl = ParsedRateLimits {
            plan_name: Some("Business Pro Lite".into()),
            windows: vec![QuotaWindow {
                label: "Weekly Window".into(),
                used_percent: 47.0,
                window_minutes: 10080,
                resets_at: Some("2026-12-26T21:59:23Z".into()),
            }],
            updated_at: Some("2026-12-22T04:30:00Z".into()),
        };
        let (live_summary, _) = collect_codex_with_live(&dir, now, Ok(live_rl));
        assert_eq!(live_summary.status, QuotaStatus::Ok);
        assert_eq!(
            live_summary.status_message.as_deref(),
            Some("实时来自官方 codex app-server")
        );
        assert_eq!(live_summary.windows.len(), 1);
        assert!((live_summary.windows[0].used_percent - 47.0).abs() < 1e-6);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn classifies_windows_codex_paths_and_ignores_shells() {
        assert_eq!(
            classify_codex_process(
                "codex.exe",
                Some(r"C:\Users\dev\AppData\Roaming\npm\codex.exe"),
                &[r"C:\Users\dev\AppData\Roaming\npm\codex.exe".into(), "--full-auto".into()],
            ),
            Some(("Codex CLI Session".to_string(), false))
        );
        assert_eq!(
            classify_codex_process(
                "codex-cli.exe",
                Some(r"C:\Users\dev\.local\bin\codex-cli.exe"),
                &[],
            ),
            Some(("Codex CLI Session".to_string(), false))
        );
        assert_eq!(
            classify_codex_process(
                "codex.cmd",
                Some(r"C:\Users\dev\AppData\Roaming\npm\codex.cmd"),
                &[],
            ),
            Some(("Codex CLI Session".to_string(), false))
        );
        // Embedded VS Code extension on Windows with backslashes -> background server
        assert_eq!(
            classify_codex_process(
                "codex.exe",
                Some(r"C:\Users\dev\.vscode\extensions\openai.chatgpt-1.0\bin\codex.exe"),
                &[r"C:\Users\dev\.vscode\extensions\openai.chatgpt-1.0\bin\codex.exe".into()],
            ),
            Some(("Codex CLI Session".to_string(), true))
        );
        // Shells & Agent Hub executables ignored
        for ignored in ["cmd.exe", "powershell.exe", "pwsh.exe", "agent-hub.exe", "agent-hub-cli.exe"] {
            assert_eq!(classify_codex_process(ignored, None, &[]), None);
        }
    }

    #[test]
    fn ttl_cache_returns_fresh_entry_without_refetching() {
        let dir = temp_dir("codex_cache_test");
        let cache_path = dir.join("quota-cache.json");
        let fake_home = PathBuf::from("/tmp/agent_hub_codex_cache_unit_test_home");
        let cached_rl = ParsedRateLimits {
            plan_name: Some("Business Pro Lite".into()),
            windows: vec![QuotaWindow {
                label: "Weekly Window".into(),
                used_percent: 47.0,
                window_minutes: 10080,
                resets_at: Some("2026-12-26T21:59:23Z".into()),
            }],
            updated_at: Some("2026-12-22T04:30:00Z".into()),
        };

        // 1. L1 cache hit
        {
            let mut guard = CODEX_LIVE_QUOTA_CACHE
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            *guard = Some(CachedCodexQuota {
                fetched_at: Instant::now(),
                codex_home: fake_home.clone(),
                result: Ok(cached_rl.clone()),
            });
        }

        let hit = fetch_codex_live_rate_limits_cached_with_path(&fake_home, false, &cache_path)
            .expect("should hit warm L1 TTL cache");
        assert_eq!(hit.plan_name.as_deref(), Some("Business Pro Lite"));
        assert_eq!(hit.windows.len(), 1);
        assert!((hit.windows[0].used_percent - 47.0).abs() < 1e-6);

        // 2. Clear L1 and verify L2 disk cache hit populates L1 and preserves updated_at
        {
            let mut guard = CODEX_LIVE_QUOTA_CACHE
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            *guard = None;
        }
        cache::write_codex_to(
            &cache_path,
            CachedCodexEntry {
                fetched_at_unix_secs: Utc::now().timestamp(),
                codex_home: fake_home.to_string_lossy().into_owned(),
                plan_name: Some("Pro".into()),
                windows: cached_rl.windows.clone(),
                updated_at: Some("2026-12-22T04:15:00Z".into()),
            },
        )
        .unwrap();

        let l2_hit = check_codex_cache(&fake_home, false, &cache_path)
            .expect("should hit fresh L2 disk cache");
        assert_eq!(l2_hit.plan_name.as_deref(), Some("Pro"));
        assert_eq!(l2_hit.updated_at.as_deref(), Some("2026-12-22T04:15:00Z"));
        assert!(check_codex_cache(&fake_home, true, &cache_path).is_none());

        // Clean up global cache state and temp dir after test
        let mut guard = CODEX_LIVE_QUOTA_CACHE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guard = None;
        let _ = std::fs::remove_dir_all(&dir);
    }
}
