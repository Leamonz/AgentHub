//! Agent data providers (Codex, Antigravity, DeepSeek).

pub mod antigravity;
pub mod cache;
pub mod codex;
pub mod deepseek;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use chrono::{SecondsFormat, Utc};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

use crate::models::{
    AgentQuotaSummary, DashboardSnapshot, QuotaKind, QuotaStatus, SessionStatus, WorkingSession,
    AGENT_ANTIGRAVITY, AGENT_CODEX, AGENT_DEEPSEEK,
};

/// Runtime configuration passed to providers when collecting a dashboard snapshot.
#[derive(Debug, Clone)]
pub struct ProviderConfig {
    pub codex_home: PathBuf,
    pub antigravity_home: PathBuf,
    pub deepseek_api_key: Option<String>,
}

/// Captured metadata for a single running OS process (excluding self and PID <= 1).
#[derive(Debug, Clone)]
pub(crate) struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    pub exe: Option<String>,
    pub cmd: Vec<String>,
    pub cwd: Option<String>,
}

/// Lightweight single-pass snapshot of OS processes shared across provider matchers.
#[derive(Debug, Clone, Default)]
pub(crate) struct ProcessSnapshot {
    pub processes: Vec<ProcessInfo>,
}

impl ProcessSnapshot {
    pub(crate) fn capture() -> Self {
        let mut sys = System::new();
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_cmd(UpdateKind::Always)
                .with_exe(UpdateKind::Always)
                .with_cwd(UpdateKind::Always),
        );

        let self_pid = std::process::id();
        let mut processes = Vec::new();
        for (pid, proc_info) in sys.processes() {
            let pid_u32 = pid.as_u32();
            if pid_u32 == self_pid || pid_u32 <= 1 {
                continue;
            }
            let name = proc_info.name().to_string_lossy().into_owned();
            let exe = proc_info.exe().map(|p| p.to_string_lossy().into_owned());
            let cmd = proc_info
                .cmd()
                .iter()
                .map(|s| s.to_string_lossy().into_owned())
                .collect();
            let cwd = proc_info
                .cwd()
                .map(|p| p.to_string_lossy().into_owned())
                .filter(|s| !s.trim().is_empty());

            processes.push(ProcessInfo {
                pid: pid_u32,
                name,
                exe,
                cmd,
                cwd,
            });
        }

        Self { processes }
    }
}

fn parse_agent_filter(agent_filter: Option<&str>) -> (bool, bool, bool) {
    match agent_filter.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        None | Some("") => (true, true, true),
        Some(AGENT_CODEX) => (true, false, false),
        Some(AGENT_ANTIGRAVITY) => (false, true, false),
        Some(AGENT_DEEPSEEK) => (false, false, true),
        Some(_) => (false, false, false),
    }
}

/// Fast, local-only session discovery with ZERO remote/CLI quota calls.
///
/// Captures a single shared `ProcessSnapshot` and reads local SQLite stores for the
/// selected agent(s) (`"codex"`, `"antigravity"`, or `None` for both; case-insensitive).
pub async fn collect_sessions(
    cfg: &ProviderConfig,
    agent_filter: Option<&str>,
) -> Vec<WorkingSession> {
    let (want_codex, want_antigravity, _) = parse_agent_filter(agent_filter);
    if !want_codex && !want_antigravity {
        return Vec::new();
    }

    let codex_home = cfg.codex_home.clone();
    let antigravity_home = cfg.antigravity_home.clone();

    tokio::task::spawn_blocking(move || {
        let snapshot = ProcessSnapshot::capture();
        let mut sessions = Vec::new();
        if want_codex {
            sessions.extend(codex::collect_codex_sessions_only(&codex_home, &snapshot));
        }
        if want_antigravity {
            sessions.extend(antigravity::collect_antigravity_sessions_only(
                &antigravity_home,
                &snapshot,
            ));
        }
        sort_sessions(&mut sessions);
        sessions
    })
    .await
    .unwrap_or_default()
}

/// Collect Codex, Antigravity, and DeepSeek data concurrently without blocking the async runtime.
///
/// When `force_refresh` is `true`, live quota lookups bypass their L1/L2 TTL caches.
pub async fn collect_snapshot(cfg: &ProviderConfig, force_refresh: bool) -> DashboardSnapshot {
    collect_snapshot_filtered(cfg, force_refresh, None).await
}

/// Collect dashboard data for all providers or a single provider selected by `agent_filter`
/// (`"codex"`, `"antigravity"`, `"deepseek"`, case-insensitive).
///
/// Shares a single `ProcessSnapshot` across Codex and Antigravity when both are requested.
pub async fn collect_snapshot_filtered(
    cfg: &ProviderConfig,
    force_refresh: bool,
    agent_filter: Option<&str>,
) -> DashboardSnapshot {
    let (want_codex, want_antigravity, want_deepseek) = parse_agent_filter(agent_filter);
    let now_rfc3339 = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);

    let mut quotas = Vec::new();
    let mut sessions = Vec::new();

    if want_codex || want_antigravity {
        let snapshot_future = tokio::task::spawn_blocking(ProcessSnapshot::capture);
        let deepseek_key = cfg.deepseek_api_key.clone();

        let (snapshot_res, deepseek_opt) = if want_deepseek {
            let ds_fut = deepseek::collect_deepseek_with_refresh(
                deepseek_key.as_deref(),
                force_refresh,
            );
            let (snap, ds) = tokio::join!(snapshot_future, ds_fut);
            (snap, Some(ds))
        } else {
            (snapshot_future.await, None)
        };

        let snapshot = Arc::new(snapshot_res.unwrap_or_default());

        let codex_home = cfg.codex_home.clone();
        let codex_snap = Arc::clone(&snapshot);
        let codex_fut = async {
            if !want_codex {
                return None;
            }
            Some(
                tokio::task::spawn_blocking(move || {
                    codex::collect_codex_with_snapshot(&codex_home, force_refresh, &codex_snap)
                })
                .await,
            )
        };

        let antigravity_home = cfg.antigravity_home.clone();
        let agy_snap = Arc::clone(&snapshot);
        let antigravity_fut = async {
            if !want_antigravity {
                return None;
            }
            Some(
                tokio::task::spawn_blocking(move || {
                    antigravity::collect_antigravity_with_snapshot(
                        &antigravity_home,
                        force_refresh,
                        &agy_snap,
                    )
                })
                .await,
            )
        };

        let (codex_res, antigravity_res) = tokio::join!(codex_fut, antigravity_fut);

        if let Some(res) = codex_res {
            let (summary, codex_sessions) = match res {
                Ok(data) => data,
                Err(_) => (
                    AgentQuotaSummary {
                        agent_id: AGENT_CODEX.to_string(),
                        display_name: "Codex".to_string(),
                        kind: QuotaKind::CodingPlan,
                        plan_name: None,
                        status: QuotaStatus::Error,
                        status_message: Some("采集 Codex 本地数据时发生内部错误".to_string()),
                        windows: Vec::new(),
                        balance: None,
                        activity: None,
                        updated_at: now_rfc3339.clone(),
                    },
                    Vec::new(),
                ),
            };
            quotas.push(summary);
            sessions.extend(codex_sessions);
        }

        if let Some(res) = antigravity_res {
            let (summary, antigravity_sessions) = match res {
                Ok(data) => data,
                Err(_) => (
                    AgentQuotaSummary {
                        agent_id: AGENT_ANTIGRAVITY.to_string(),
                        display_name: "Antigravity".to_string(),
                        kind: QuotaKind::ActivityOnly,
                        plan_name: Some("Antigravity".to_string()),
                        status: QuotaStatus::Error,
                        status_message: Some("采集 Antigravity 本地数据时发生内部错误".to_string()),
                        windows: Vec::new(),
                        balance: None,
                        activity: None,
                        updated_at: now_rfc3339.clone(),
                    },
                    Vec::new(),
                ),
            };
            quotas.push(summary);
            sessions.extend(antigravity_sessions);
        }

        if let Some(ds_summary) = deepseek_opt {
            quotas.push(ds_summary);
        }
    } else if want_deepseek {
        quotas.push(
            deepseek::collect_deepseek_with_refresh(
                cfg.deepseek_api_key.as_deref(),
                force_refresh,
            )
            .await,
        );
    }

    sort_sessions(&mut sessions);

    let running_count = sessions
        .iter()
        .filter(|s| s.status == SessionStatus::Running)
        .count() as u32;

    DashboardSnapshot {
        quotas,
        sessions,
        running_count,
        collected_at: now_rfc3339,
    }
}

/// Normalize Windows backslashes to forward slashes for cross-platform path matching.
pub(crate) fn normalize_slashes(s: &str) -> String {
    s.replace('\\', "/")
}

/// Configure a subprocess to avoid flashing a console window on Windows.
pub(crate) fn configure_hidden_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// Build ordered Windows executable candidate filenames using `PATHEXT` (preferring `.EXE` before `.CMD`/`.BAT`).
#[cfg(any(windows, test))]
pub(crate) fn windows_pathext_candidates(binary_name: &str, pathext_env: Option<&str>) -> Vec<String> {
    if Path::new(binary_name).extension().is_some() {
        return vec![binary_name.to_string()];
    }

    let raw = pathext_env
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(".EXE;.CMD;.BAT;.COM");

    let mut exts: Vec<String> = Vec::new();
    for preferred in [".EXE", ".CMD", ".BAT", ".COM"] {
        exts.push(preferred.to_string());
    }
    for part in raw.split(';') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        let normalized = if trimmed.starts_with('.') {
            trimmed.to_ascii_uppercase()
        } else {
            format!(".{}", trimmed.to_ascii_uppercase())
        };
        if !exts.iter().any(|e| e.eq_ignore_ascii_case(&normalized)) {
            exts.push(normalized);
        }
    }

    exts.into_iter()
        .map(|ext| format!("{binary_name}{ext}"))
        .collect()
}

/// Check whether `path` points to an existing executable file.
pub(crate) fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        (meta.permissions().mode() & 0o111) != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Look up an executable binary by name in the current `PATH` environment variable.
pub(crate) fn find_binary_in_path(binary_name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;

    #[cfg(windows)]
    let names = windows_pathext_candidates(
        binary_name,
        std::env::var("PATHEXT").ok().as_deref(),
    );

    #[cfg(windows)]
    {
        for dir in std::env::split_paths(&path_var) {
            for name in &names {
                let candidate = dir.join(name);
                if is_executable_file(&candidate) {
                    return Some(candidate);
                }
            }
        }
        None
    }

    #[cfg(not(windows))]
    {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(binary_name);
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
        None
    }
}

/// Resolve a CLI binary by first searching `PATH`, then checking fallback candidate paths in order.
pub(crate) fn resolve_cli_binary(binary_name: &str, candidates: &[PathBuf]) -> Option<PathBuf> {
    if let Some(found) = find_binary_in_path(binary_name) {
        return Some(found);
    }
    candidates.iter().find(|p| is_executable_file(p)).cloned()
}

fn status_sort_rank(status: SessionStatus) -> u8 {
    match status {
        SessionStatus::Running => 0,
        SessionStatus::Error => 1,
        SessionStatus::Idle => 2,
    }
}

/// Sort sessions with `Running` first, then `updated_at` descending (ISO-8601 UTC).
pub(crate) fn sort_sessions(sessions: &mut [WorkingSession]) {
    sessions.sort_by(|a, b| {
        status_sort_rank(a.status)
            .cmp(&status_sort_rank(b.status))
            .then_with(|| b.updated_at.cmp(&a.updated_at))
            .then_with(|| a.id.cmp(&b.id))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_session(id: &str, status: SessionStatus, updated_at: &str) -> WorkingSession {
        WorkingSession {
            id: id.to_string(),
            agent_id: AGENT_CODEX.to_string(),
            agent_name: "Codex".to_string(),
            title: id.to_string(),
            preview: None,
            status,
            cwd: None,
            model: None,
            git_branch: None,
            tokens_used: None,
            step_count: None,
            pid: None,
            updated_at: updated_at.to_string(),
            created_at: None,
            can_stop: false,
        }
    }

    #[test]
    fn sorts_running_first_then_updated_at_desc() {
        let mut sessions = vec![
            dummy_session("idle-new", SessionStatus::Idle, "2026-12-22T05:00:00Z"),
            dummy_session("run-old", SessionStatus::Running, "2026-12-22T01:00:00Z"),
            dummy_session("idle-old", SessionStatus::Idle, "2026-12-21T23:00:00Z"),
            dummy_session("run-new", SessionStatus::Running, "2026-12-22T04:00:00Z"),
        ];

        sort_sessions(&mut sessions);

        let ids: Vec<&str> = sessions.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["run-new", "run-old", "idle-new", "idle-old"]);
    }

    #[test]
    fn windows_pathext_prefers_exe_before_cmd_and_bat() {
        let cands = windows_pathext_candidates("codex", Some(".CMD;.BAT;.EXE;.VBS"));
        assert_eq!(cands[0], "codex.EXE");
        assert_eq!(cands[1], "codex.CMD");
        assert_eq!(cands[2], "codex.BAT");
        assert_eq!(cands[3], "codex.COM");
        assert!(cands.contains(&"codex.VBS".to_string()));

        // Existing extension is preserved as-is.
        assert_eq!(
            windows_pathext_candidates("codex.exe", Some(".CMD;.EXE")),
            vec!["codex.exe".to_string()]
        );
    }

    #[test]
    fn normalize_slashes_converts_backslashes() {
        assert_eq!(
            normalize_slashes(r"C:\Users\dev\.vscode\extensions\codex.exe"),
            "C:/Users/dev/.vscode/extensions/codex.exe"
        );
    }

    #[tokio::test]
    async fn collect_sessions_and_filtered_snapshot_respect_agent_filter() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!("agent-hub-prov-filter-{nanos}"));
        let codex_home = base.join("codex");
        let agy_home = base.join("agy");
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&agy_home).unwrap();

        // Populate minimal Codex SQLite DB
        {
            let conn = rusqlite::Connection::open(codex_home.join("state_5.sqlite")).unwrap();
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
                "INSERT INTO threads VALUES ('c1', '', ?1, ?1, '/tmp/c1', 'Codex Task', 100, 0, 'main', 'gpt-5', 'p')",
                rusqlite::params![now_ts],
            )
            .unwrap();
        }

        // Populate minimal Antigravity SQLite DB
        {
            let conn =
                rusqlite::Connection::open(agy_home.join("conversation_summaries.db")).unwrap();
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
            let now_str = Utc::now().format("%Y-%m-%d %H:%M:%S.000000+00:00").to_string();
            conn.execute(
                "INSERT INTO conversation_summaries VALUES ('a1', 'Agy Task', 'p', 12, ?1, 'file:///tmp/a1', 'CASCADE_RUN_STATUS_IDLE', 0, 0, ?1)",
                rusqlite::params![now_str],
            )
            .unwrap();
        }

        let cfg = ProviderConfig {
            codex_home,
            antigravity_home: agy_home,
            deepseek_api_key: None,
        };

        // Fast sessions-only (never calls quota CLIs/HTTP)
        let codex_only = collect_sessions(&cfg, Some("CODEX")).await;
        assert!(codex_only.iter().any(|s| s.id == "c1"));
        assert!(!codex_only.iter().any(|s| s.id == "a1"));

        let agy_only = collect_sessions(&cfg, Some("antigravity")).await;
        assert!(agy_only.iter().any(|s| s.id == "a1"));
        assert!(!agy_only.iter().any(|s| s.id == "c1"));

        let both = collect_sessions(&cfg, None).await;
        assert!(both.iter().any(|s| s.id == "c1"));
        assert!(both.iter().any(|s| s.id == "a1"));

        let ds_sessions = collect_sessions(&cfg, Some("deepseek")).await;
        assert!(ds_sessions.is_empty());

        // Filtered snapshot with deepseek returns ONLY deepseek quota and zero sessions
        // (and unconfigured deepseek returns immediately without network or disk cache writes).
        let ds_snap = collect_snapshot_filtered(&cfg, false, Some("DeepSeek")).await;
        assert_eq!(ds_snap.quotas.len(), 1);
        assert_eq!(ds_snap.quotas[0].agent_id, AGENT_DEEPSEEK);
        assert!(ds_snap.sessions.is_empty());

        // Unknown filter returns empty snapshot
        let unknown_snap = collect_snapshot_filtered(&cfg, false, Some("unknown")).await;
        assert!(unknown_snap.quotas.is_empty());
        assert!(unknown_snap.sessions.is_empty());

        let _ = std::fs::remove_dir_all(&base);
    }
}
