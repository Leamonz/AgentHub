mod cli;
mod format;

use std::io::{self, BufRead, IsTerminal, Write};
use std::path::Path;
use std::time::Duration;

use agent_hub_core::actions;
use agent_hub_core::config::{
    self, StoredConfig, MAX_REFRESH_INTERVAL_SECS, MIN_REFRESH_INTERVAL_SECS,
};
use agent_hub_core::models::{AppSettings, DashboardSnapshot, UpdateSettingsPayload, WorkingSession};
use agent_hub_core::providers;
use chrono::{SecondsFormat, Utc};
use clap::Parser;
use serde_json::json;

use crate::cli::{Cli, Command, ConfigCommand, ConfigSetArgs, SessionsArgs, StatusArgs};
use crate::format::{render_config, render_overview, render_sessions_table, render_status, render_stop_target, Style};

const OVERVIEW_SESSION_LIMIT: usize = 10;

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    if let Err(err) = run(cli).await {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

async fn run(cli: Cli) -> Result<(), String> {
    let stdout_is_tty = io::stdout().is_terminal();
    let style = Style::from_env(stdout_is_tty && !cli.json, cli.no_color || cli.json);

    match &cli.command {
        None => run_watchable(&cli, stdout_is_tty, style, ViewMode::Overview).await,
        Some(Command::Status(args)) => {
            run_watchable(&cli, stdout_is_tty, style, ViewMode::Status(args.clone())).await
        }
        Some(Command::Sessions(args)) => {
            run_watchable(&cli, stdout_is_tty, style, ViewMode::Sessions(args.clone())).await
        }
        Some(Command::Stop(args)) => {
            if cli.watch.is_some() {
                return Err("--watch is not supported with 'stop'".to_string());
            }
            run_stop(args.pid, args.yes, cli.json, style).await
        }
        Some(Command::Config(cfg_args)) => {
            if cli.watch.is_some() {
                return Err("--watch is not supported with 'config'".to_string());
            }
            match &cfg_args.action {
                ConfigCommand::Show => run_config_show(cli.json, style),
                ConfigCommand::Set(set_args) => run_config_set(set_args, cli.json, style),
            }
        }
    }
}

enum ViewMode {
    Overview,
    Status(StatusArgs),
    Sessions(SessionsArgs),
}

fn resolve_watch_interval(watch: Option<Option<u64>>, stored: &StoredConfig) -> Option<u64> {
    watch.map(|opt| {
        opt.unwrap_or(stored.refresh_interval_secs)
            .clamp(MIN_REFRESH_INTERVAL_SECS, MAX_REFRESH_INTERVAL_SECS)
    })
}

fn filter_sessions(sessions: &[WorkingSession], args: &SessionsArgs) -> Vec<WorkingSession> {
    let iter = sessions.iter().filter(|s| {
        if args.running && s.status != agent_hub_core::models::SessionStatus::Running {
            return false;
        }
        if let Some(agent) = args.agent {
            if !s.agent_id.eq_ignore_ascii_case(agent.as_agent_id()) {
                return false;
            }
        }
        true
    });

    match args.limit {
        Some(n) => iter.take(n).cloned().collect(),
        None => iter.cloned().collect(),
    }
}

fn serialize_sessions_json(
    sessions: &[WorkingSession],
    args: &SessionsArgs,
    collected_at: &str,
    pretty: bool,
) -> Result<String, String> {
    let filtered = filter_sessions(sessions, args);
    let value = json!({
        "sessions": filtered,
        "count": filtered.len(),
        "collectedAt": collected_at,
    });

    if pretty {
        serde_json::to_string_pretty(&value)
    } else {
        serde_json::to_string(&value)
    }
    .map_err(|e| format!("Failed to format JSON output: {e}"))
}

fn serialize_view_json(
    snapshot: &DashboardSnapshot,
    mode: &ViewMode,
    pretty: bool,
) -> Result<String, String> {
    if let ViewMode::Sessions(args) = mode {
        return serialize_sessions_json(&snapshot.sessions, args, &snapshot.collected_at, pretty);
    }

    let value = serde_json::to_value(snapshot)
        .map_err(|e| format!("Failed to serialize snapshot: {e}"))?;

    if pretty {
        serde_json::to_string_pretty(&value)
    } else {
        serde_json::to_string(&value)
    }
    .map_err(|e| format!("Failed to format JSON output: {e}"))
}

fn render_view_text(snapshot: &DashboardSnapshot, mode: &ViewMode, style: Style) -> String {
    let now = Utc::now();
    match mode {
        ViewMode::Overview => render_overview(snapshot, OVERVIEW_SESSION_LIMIT, style, now),
        ViewMode::Status(_) => render_status(snapshot, style, now),
        ViewMode::Sessions(args) => {
            let filtered = filter_sessions(&snapshot.sessions, args);
            render_sessions_table(&filtered, style, now)
        }
    }
}

async fn collect_and_emit(
    provider_cfg: &providers::ProviderConfig,
    mode: &ViewMode,
    force: bool,
    json_mode: bool,
    watch_mode: bool,
    stdout_is_tty: bool,
    style: Style,
) -> Result<(), String> {
    match mode {
        ViewMode::Overview => {
            let snapshot = providers::collect_snapshot(provider_cfg, force).await;
            emit_snapshot(&snapshot, mode, json_mode, watch_mode, stdout_is_tty, style)
        }
        ViewMode::Status(args) => {
            let snapshot = providers::collect_snapshot_filtered(
                provider_cfg,
                force,
                args.agent.map(|a| a.as_agent_id()),
            )
            .await;
            emit_snapshot(&snapshot, mode, json_mode, watch_mode, stdout_is_tty, style)
        }
        ViewMode::Sessions(args) => {
            let sessions =
                providers::collect_sessions(provider_cfg, args.agent.map(|a| a.as_agent_id()))
                    .await;
            let collected_at = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
            emit_sessions(
                &sessions,
                args,
                &collected_at,
                json_mode,
                watch_mode,
                stdout_is_tty,
                style,
            )
        }
    }
}

async fn run_watchable(
    cli: &Cli,
    stdout_is_tty: bool,
    style: Style,
    mode: ViewMode,
) -> Result<(), String> {
    let stored = config::load_config()?;
    let provider_cfg = stored.to_provider_config();
    let watch_secs = resolve_watch_interval(cli.watch, &stored);

    let Some(interval_secs) = watch_secs else {
        collect_and_emit(
            &provider_cfg,
            &mode,
            cli.force,
            cli.json,
            false,
            false,
            style,
        )
        .await?;
        return Ok(());
    };

    let mut ticker = tokio::time::interval(Duration::from_secs(interval_secs));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                break;
            }
            _ = ticker.tick() => {
                let fresh_cfg = config::load_config()
                    .map(|c| c.to_provider_config())
                    .unwrap_or_else(|_| provider_cfg.clone());
                collect_and_emit(
                    &fresh_cfg,
                    &mode,
                    cli.force,
                    cli.json,
                    true,
                    stdout_is_tty,
                    style,
                )
                .await?;
            }
        }
    }

    Ok(())
}

fn emit_sessions(
    sessions: &[WorkingSession],
    args: &SessionsArgs,
    collected_at: &str,
    json_mode: bool,
    watch_mode: bool,
    stdout_is_tty: bool,
    style: Style,
) -> Result<(), String> {
    let mut stdout = io::stdout().lock();
    if json_mode {
        // Watch + JSON emits compact single-line NDJSON (never clears screen or adds ANSI).
        let payload = serialize_sessions_json(sessions, args, collected_at, !watch_mode)?;
        writeln!(stdout, "{payload}").map_err(|e| format!("Failed to write stdout: {e}"))?;
        stdout
            .flush()
            .map_err(|e| format!("Failed to flush stdout: {e}"))?;
        return Ok(());
    }

    if watch_mode && stdout_is_tty {
        write!(stdout, "\x1b[2J\x1b[H").map_err(|e| format!("Failed to clear terminal: {e}"))?;
    }

    let filtered = filter_sessions(sessions, args);
    let rendered = render_sessions_table(&filtered, style, Utc::now());
    write!(stdout, "{rendered}").map_err(|e| format!("Failed to write stdout: {e}"))?;
    stdout
        .flush()
        .map_err(|e| format!("Failed to flush stdout: {e}"))?;
    Ok(())
}

fn emit_snapshot(
    snapshot: &DashboardSnapshot,
    mode: &ViewMode,
    json_mode: bool,
    watch_mode: bool,
    stdout_is_tty: bool,
    style: Style,
) -> Result<(), String> {
    let mut stdout = io::stdout().lock();
    if json_mode {
        // Watch + JSON emits compact single-line NDJSON (never clears screen or adds ANSI).
        let payload = serialize_view_json(snapshot, mode, !watch_mode)?;
        writeln!(stdout, "{payload}").map_err(|e| format!("Failed to write stdout: {e}"))?;
        stdout
            .flush()
            .map_err(|e| format!("Failed to flush stdout: {e}"))?;
        return Ok(());
    }

    if watch_mode && stdout_is_tty {
        write!(stdout, "\x1b[2J\x1b[H").map_err(|e| format!("Failed to clear terminal: {e}"))?;
    }

    let rendered = render_view_text(snapshot, mode, style);
    write!(stdout, "{rendered}").map_err(|e| format!("Failed to write stdout: {e}"))?;
    stdout
        .flush()
        .map_err(|e| format!("Failed to flush stdout: {e}"))?;
    Ok(())
}

async fn run_stop(pid: u32, yes: bool, json_mode: bool, style: Style) -> Result<(), String> {
    if !yes {
        if !io::stdin().is_terminal() {
            return Err(format!(
                "Refusing to stop PID {pid} without confirmation on non-interactive stdin; re-run with --yes"
            ));
        }

        let stored = config::load_config().unwrap_or_default();
        let sessions = providers::collect_sessions(&stored.to_provider_config(), None).await;
        let matching = sessions.iter().find(|s| s.pid == Some(pid));

        let info = render_stop_target(pid, matching, style);
        eprint!("{info}");
        #[cfg(unix)]
        eprint!("Send SIGTERM to PID {pid}? [y/N]: ");
        #[cfg(not(unix))]
        eprint!("Terminate PID {pid}? [y/N]: ");
        io::stderr()
            .flush()
            .map_err(|e| format!("Failed to flush stderr: {e}"))?;

        let mut answer = String::new();
        io::stdin()
            .lock()
            .read_line(&mut answer)
            .map_err(|e| format!("Failed to read confirmation input: {e}"))?;

        let trimmed = answer.trim().to_ascii_lowercase();
        if !matches!(trimmed.as_str(), "y" | "yes") {
            if json_mode {
                let payload = json!({
                    "stopped": false,
                    "cancelled": true,
                    "pid": pid,
                });
                println!("{}", serde_json::to_string_pretty(&payload).unwrap_or_default());
            } else {
                eprintln!("Aborted.");
            }
            return Ok(());
        }
    }

    actions::stop_session(pid)?;

    if json_mode {
        let payload = json!({
            "stopped": true,
            "pid": pid,
        });
        let out = serde_json::to_string_pretty(&payload)
            .map_err(|e| format!("Failed to serialize stop result: {e}"))?;
        println!("{out}");
    } else {
        #[cfg(unix)]
        println!("{} Sent SIGTERM to PID {pid}.", style.green("Stopped:"));
        #[cfg(not(unix))]
        println!("{} Terminated PID {pid}.", style.green("Stopped:"));
    }
    Ok(())
}

fn serialize_config_json(path: &Path, settings: &AppSettings) -> Result<String, String> {
    let payload = json!({
        "configPath": path.display().to_string(),
        "settings": settings,
    });
    serde_json::to_string_pretty(&payload)
        .map_err(|e| format!("Failed to serialize config output: {e}"))
}

fn run_config_show(json_mode: bool, style: Style) -> Result<(), String> {
    let path = config::config_file_path();
    let cfg = config::load_config()?;
    let settings = cfg.to_app_settings();

    if json_mode {
        println!("{}", serialize_config_json(&path, &settings)?);
    } else {
        print!("{}", render_config(&path, &settings, style));
    }
    Ok(())
}

fn run_config_set(args: &ConfigSetArgs, json_mode: bool, style: Style) -> Result<(), String> {
    if args.is_empty() {
        return Err(
            "No settings specified to update. Pass at least one flag (see `agent-hub-cli config set --help`)."
                .to_string(),
        );
    }

    let path = config::config_file_path();
    let mut cfg = config::load_config()?;

    let deepseek_api_key = if args.clear_deepseek_api_key {
        Some(String::new())
    } else {
        args.deepseek_api_key.clone()
    };

    cfg.apply_update(UpdateSettingsPayload {
        deepseek_api_key,
        refresh_interval_secs: args.refresh_interval,
        codex_home: args.codex_home.clone(),
        antigravity_home: args.antigravity_home.clone(),
    });

    config::save_config(&cfg)?;
    let settings = cfg.to_app_settings();

    if json_mode {
        println!("{}", serialize_config_json(&path, &settings)?);
    } else {
        print!("{}", render_config(&path, &settings, style));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_hub_core::models::{
        AgentQuotaSummary, QuotaKind, QuotaStatus, SessionStatus, AGENT_ANTIGRAVITY, AGENT_CODEX,
    };

    fn sample_snapshot() -> DashboardSnapshot {
        DashboardSnapshot {
            quotas: vec![AgentQuotaSummary {
                agent_id: AGENT_CODEX.to_string(),
                display_name: "Codex".to_string(),
                kind: QuotaKind::CodingPlan,
                plan_name: Some("Plus".to_string()),
                status: QuotaStatus::Ok,
                status_message: None,
                windows: vec![],
                balance: None,
                activity: None,
                updated_at: "2026-12-23T10:00:00Z".to_string(),
            }],
            sessions: vec![
                WorkingSession {
                    id: "1".to_string(),
                    agent_id: AGENT_CODEX.to_string(),
                    agent_name: "Codex".to_string(),
                    title: "codex running".to_string(),
                    preview: None,
                    status: SessionStatus::Running,
                    cwd: Some("/repo".to_string()),
                    model: Some("gpt-5".to_string()),
                    git_branch: Some("main".to_string()),
                    tokens_used: Some(1000),
                    step_count: Some(5),
                    pid: Some(1111),
                    updated_at: "2026-12-23T10:00:00Z".to_string(),
                    created_at: None,
                    can_stop: true,
                },
                WorkingSession {
                    id: "2".to_string(),
                    agent_id: AGENT_ANTIGRAVITY.to_string(),
                    agent_name: "Antigravity".to_string(),
                    title: "agy idle".to_string(),
                    preview: None,
                    status: SessionStatus::Idle,
                    cwd: Some("/repo".to_string()),
                    model: None,
                    git_branch: None,
                    tokens_used: None,
                    step_count: Some(10),
                    pid: None,
                    updated_at: "2026-12-23T09:00:00Z".to_string(),
                    created_at: None,
                    can_stop: false,
                },
            ],
            running_count: 1,
            collected_at: "2026-12-23T10:00:00Z".to_string(),
        }
    }

    #[test]
    fn resolves_and_clamps_watch_interval() {
        let cfg = StoredConfig {
            refresh_interval_secs: 20,
            ..Default::default()
        };
        assert_eq!(resolve_watch_interval(None, &cfg), None);
        assert_eq!(resolve_watch_interval(Some(None), &cfg), Some(20));
        assert_eq!(resolve_watch_interval(Some(Some(1)), &cfg), Some(MIN_REFRESH_INTERVAL_SECS));
        assert_eq!(
            resolve_watch_interval(Some(Some(99_999)), &cfg),
            Some(MAX_REFRESH_INTERVAL_SECS)
        );
        assert_eq!(resolve_watch_interval(Some(Some(12)), &cfg), Some(12));
    }

    #[test]
    fn filters_sessions_by_running_agent_and_limit() {
        let snap = sample_snapshot();
        let all = filter_sessions(
            &snap.sessions,
            &SessionsArgs {
                running: false,
                agent: None,
                limit: None,
            },
        );
        assert_eq!(all.len(), 2);

        let running = filter_sessions(
            &snap.sessions,
            &SessionsArgs {
                running: true,
                agent: None,
                limit: None,
            },
        );
        assert_eq!(running.len(), 1);
        assert_eq!(running[0].id, "1");

        let agy = filter_sessions(
            &snap.sessions,
            &SessionsArgs {
                running: false,
                agent: Some(crate::cli::AgentFilter::Antigravity),
                limit: None,
            },
        );
        assert_eq!(agy.len(), 1);
        assert_eq!(agy[0].id, "2");

        let limited = filter_sessions(
            &snap.sessions,
            &SessionsArgs {
                running: false,
                agent: None,
                limit: Some(1),
            },
        );
        assert_eq!(limited.len(), 1);
    }

    #[test]
    fn ndjson_watch_output_is_single_line_and_ansi_free() {
        let snap = sample_snapshot();
        let line = serialize_view_json(&snap, &ViewMode::Status(StatusArgs::default()), false)
            .unwrap();
        assert!(!line.contains('\n'));
        assert!(!line.contains("\x1b["));
        let parsed: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(parsed["runningCount"], 1);
        assert_eq!(parsed["quotas"][0]["agentId"], "codex");

        let sessions_line = serialize_sessions_json(
            &snap.sessions,
            &SessionsArgs {
                running: true,
                agent: None,
                limit: None,
            },
            &snap.collected_at,
            false,
        )
        .unwrap();
        assert!(!sessions_line.contains('\n'));
        let parsed_sessions: serde_json::Value = serde_json::from_str(&sessions_line).unwrap();
        assert_eq!(parsed_sessions["count"], 1);
        assert_eq!(parsed_sessions["sessions"][0]["id"], "1");
        assert_eq!(parsed_sessions["collectedAt"], "2026-12-23T10:00:00Z");
    }

    #[test]
    fn config_json_never_contains_raw_deepseek_api_key() {
        let raw_key = "sk-top-secret-do-not-leak-4321";
        let cfg = StoredConfig {
            deepseek_api_key: Some(raw_key.to_string()),
            refresh_interval_secs: 15,
            codex_home: "~/.codex".to_string(),
            antigravity_home: "~/.gemini/antigravity".to_string(),
        };
        let settings = cfg.to_app_settings();
        let json_out =
            serialize_config_json(Path::new("/tmp/agent-hub/config.json"), &settings).unwrap();
        assert!(!json_out.contains(raw_key));
        assert!(json_out.contains("sk-****4321"));
        let parsed: serde_json::Value = serde_json::from_str(&json_out).unwrap();
        assert_eq!(parsed["settings"]["deepseekApiKeyConfigured"], true);
        assert_eq!(parsed["settings"]["deepseekApiKeyMasked"], "sk-****4321");
    }
}
