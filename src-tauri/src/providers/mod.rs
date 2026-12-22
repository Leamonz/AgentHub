//! Agent data providers (Codex, Antigravity, DeepSeek).

pub mod antigravity;
pub mod codex;
pub mod deepseek;

use std::path::{Path, PathBuf};

use chrono::{SecondsFormat, Utc};

use crate::models::{
    AgentQuotaSummary, DashboardSnapshot, QuotaKind, QuotaStatus, SessionStatus, WorkingSession,
    AGENT_ANTIGRAVITY, AGENT_CODEX,
};

/// Runtime configuration passed to providers when collecting a dashboard snapshot.
#[derive(Debug, Clone)]
pub struct ProviderConfig {
    pub codex_home: PathBuf,
    pub antigravity_home: PathBuf,
    pub deepseek_api_key: Option<String>,
}

/// Collect Codex, Antigravity, and DeepSeek data concurrently without blocking the async runtime.
///
/// When `force_refresh` is `true`, CLI-based live quota lookups bypass their 120s TTL cache.
pub async fn collect_snapshot(cfg: &ProviderConfig, force_refresh: bool) -> DashboardSnapshot {
    let codex_home = cfg.codex_home.clone();
    let antigravity_home = cfg.antigravity_home.clone();

    let codex_task =
        tokio::task::spawn_blocking(move || codex::collect_codex(&codex_home, force_refresh));
    let antigravity_task = tokio::task::spawn_blocking(move || {
        antigravity::collect_antigravity(&antigravity_home, force_refresh)
    });
    let deepseek_task = deepseek::collect_deepseek(cfg.deepseek_api_key.as_deref());

    let (codex_res, antigravity_res, deepseek_summary) =
        tokio::join!(codex_task, antigravity_task, deepseek_task);

    let now_rfc3339 = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);

    let (codex_summary, codex_sessions) = match codex_res {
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

    let (antigravity_summary, antigravity_sessions) = match antigravity_res {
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

    let mut sessions = Vec::with_capacity(codex_sessions.len() + antigravity_sessions.len());
    sessions.extend(codex_sessions);
    sessions.extend(antigravity_sessions);
    sort_sessions(&mut sessions);

    let running_count = sessions
        .iter()
        .filter(|s| s.status == SessionStatus::Running)
        .count() as u32;

    DashboardSnapshot {
        quotas: vec![codex_summary, antigravity_summary, deepseek_summary],
        sessions,
        running_count,
        collected_at: now_rfc3339,
    }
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
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(binary_name);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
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
}
