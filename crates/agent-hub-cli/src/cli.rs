use clap::{Args, Parser, Subcommand, ValueEnum};

/// Command-line interface for Agent Hub.
#[derive(Debug, Parser)]
#[command(
    name = "agent-hub-cli",
    version,
    about = "Monitor coding agent quotas, balances, and active sessions from the terminal"
)]
pub struct Cli {
    /// Output machine-readable JSON (NDJSON in --watch mode).
    #[arg(long, global = true)]
    pub json: bool,

    /// Disable ANSI color output.
    #[arg(long, global = true)]
    pub no_color: bool,

    /// Bypass short-lived provider quota caches.
    #[arg(short, long, global = true)]
    pub force: bool,

    /// Continuously refresh output every SECS seconds (defaults to configured refresh interval).
    #[arg(long, global = true, value_name = "SECS", num_args = 0..=1)]
    pub watch: Option<Option<u64>>,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Show quota, balance, and activity summary for all providers.
    Status(StatusArgs),

    /// List local working sessions across coding agents.
    Sessions(SessionsArgs),

    /// Safely stop a running coding agent CLI worker process by PID.
    Stop(StopArgs),

    /// Inspect or update persistent Agent Hub configuration.
    Config(ConfigArgs),
}

#[derive(Debug, Args, Clone, Default)]
pub struct StatusArgs {
    /// Filter status summary to a single agent provider.
    #[arg(long, value_enum)]
    pub agent: Option<StatusAgentFilter>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum StatusAgentFilter {
    Codex,
    Antigravity,
    Deepseek,
}

impl StatusAgentFilter {
    pub fn as_agent_id(self) -> &'static str {
        match self {
            StatusAgentFilter::Codex => agent_hub_core::models::AGENT_CODEX,
            StatusAgentFilter::Antigravity => agent_hub_core::models::AGENT_ANTIGRAVITY,
            StatusAgentFilter::Deepseek => agent_hub_core::models::AGENT_DEEPSEEK,
        }
    }
}

#[derive(Debug, Args, Clone)]
pub struct SessionsArgs {
    /// Show only currently running sessions.
    #[arg(long)]
    pub running: bool,

    /// Filter sessions by agent provider.
    #[arg(long, value_enum)]
    pub agent: Option<AgentFilter>,

    /// Maximum number of sessions to display.
    #[arg(long, value_name = "N")]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum AgentFilter {
    Codex,
    Antigravity,
}

impl AgentFilter {
    pub fn as_agent_id(self) -> &'static str {
        match self {
            AgentFilter::Codex => agent_hub_core::models::AGENT_CODEX,
            AgentFilter::Antigravity => agent_hub_core::models::AGENT_ANTIGRAVITY,
        }
    }
}

#[derive(Debug, Args, Clone)]
pub struct StopArgs {
    /// PID of the running coding agent CLI worker process to terminate.
    pub pid: u32,

    /// Skip interactive confirmation prompt (required when stdin is not a TTY).
    #[arg(short = 'y', long)]
    pub yes: bool,
}

#[derive(Debug, Args, Clone)]
pub struct ConfigArgs {
    #[command(subcommand)]
    pub action: ConfigCommand,
}

#[derive(Debug, Subcommand, Clone)]
pub enum ConfigCommand {
    /// Display the config file path and masked settings.
    Show,

    /// Update and persist Agent Hub settings.
    Set(ConfigSetArgs),
}

#[derive(Debug, Args, Clone)]
pub struct ConfigSetArgs {
    /// Set the DeepSeek API key (never echoed in output).
    #[arg(long, value_name = "KEY", conflicts_with = "clear_deepseek_api_key")]
    pub deepseek_api_key: Option<String>,

    /// Remove the stored DeepSeek API key.
    #[arg(long, conflicts_with = "deepseek_api_key")]
    pub clear_deepseek_api_key: bool,

    /// Refresh interval in seconds (clamped to 5..=3600).
    #[arg(long, value_name = "SECS")]
    pub refresh_interval: Option<u64>,

    /// Path to Codex home directory (supports leading ~/).
    #[arg(long, value_name = "PATH")]
    pub codex_home: Option<String>,

    /// Path to Antigravity home directory (supports leading ~/).
    #[arg(long, value_name = "PATH")]
    pub antigravity_home: Option<String>,
}

impl ConfigSetArgs {
    pub fn is_empty(&self) -> bool {
        self.deepseek_api_key.is_none()
            && !self.clear_deepseek_api_key
            && self.refresh_interval.is_none()
            && self.codex_home.is_none()
            && self.antigravity_home.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_overview_with_flags() {
        let cli = Cli::try_parse_from(["agent-hub-cli"]).unwrap();
        assert!(cli.command.is_none());
        assert!(!cli.json);
        assert!(!cli.no_color);
        assert!(!cli.force);
        assert_eq!(cli.watch, None);

        let cli = Cli::try_parse_from([
            "agent-hub-cli",
            "--force",
            "--json",
            "--no-color",
            "--watch",
        ])
        .unwrap();
        assert!(cli.command.is_none());
        assert!(cli.force);
        assert!(cli.json);
        assert!(cli.no_color);
        assert_eq!(cli.watch, Some(None));

        let cli = Cli::try_parse_from(["agent-hub-cli", "--watch", "12"]).unwrap();
        assert_eq!(cli.watch, Some(Some(12)));
    }

    #[test]
    fn parses_global_flags_before_and_after_subcommands() {
        let before =
            Cli::try_parse_from(["agent-hub-cli", "--json", "--no-color", "--force", "status"])
                .unwrap();
        assert!(matches!(
            before.command,
            Some(Command::Status(StatusArgs { agent: None }))
        ));
        assert!(before.json);
        assert!(before.no_color);
        assert!(before.force);

        let after =
            Cli::try_parse_from(["agent-hub-cli", "status", "--json", "--no-color", "--force"])
                .unwrap();
        assert!(matches!(
            after.command,
            Some(Command::Status(StatusArgs { agent: None }))
        ));
        assert!(after.json);
        assert!(after.no_color);
        assert!(after.force);

        let watch_before = Cli::try_parse_from(["agent-hub-cli", "--watch=10", "status"]).unwrap();
        assert_eq!(watch_before.watch, Some(Some(10)));
        assert!(matches!(
            watch_before.command,
            Some(Command::Status(StatusArgs { agent: None }))
        ));

        let watch_after_space =
            Cli::try_parse_from(["agent-hub-cli", "status", "--watch", "10"]).unwrap();
        assert_eq!(watch_after_space.watch, Some(Some(10)));

        let watch_after_bare = Cli::try_parse_from(["agent-hub-cli", "status", "--watch"]).unwrap();
        assert_eq!(watch_after_bare.watch, Some(None));
    }

    #[test]
    fn parses_status_agent_filter_and_rejects_invalid() {
        for (raw, expected, expected_id) in [
            (
                "codex",
                StatusAgentFilter::Codex,
                agent_hub_core::models::AGENT_CODEX,
            ),
            (
                "antigravity",
                StatusAgentFilter::Antigravity,
                agent_hub_core::models::AGENT_ANTIGRAVITY,
            ),
            (
                "deepseek",
                StatusAgentFilter::Deepseek,
                agent_hub_core::models::AGENT_DEEPSEEK,
            ),
        ] {
            let cli = Cli::try_parse_from(["agent-hub-cli", "status", "--agent", raw]).unwrap();
            match cli.command {
                Some(Command::Status(args)) => {
                    assert_eq!(args.agent, Some(expected));
                    assert_eq!(args.agent.unwrap().as_agent_id(), expected_id);
                }
                other => panic!("unexpected command: {other:?}"),
            }
        }

        let invalid = Cli::try_parse_from(["agent-hub-cli", "status", "--agent", "unknown"]);
        assert!(invalid.is_err());
    }

    #[test]
    fn parses_sessions_filters_and_watch() {
        let cli = Cli::try_parse_from([
            "agent-hub-cli",
            "sessions",
            "--running",
            "--agent",
            "codex",
            "--limit",
            "5",
            "--watch",
            "7",
            "--json",
        ])
        .unwrap();
        assert!(cli.json);
        assert_eq!(cli.watch, Some(Some(7)));
        match cli.command {
            Some(Command::Sessions(args)) => {
                assert!(args.running);
                assert_eq!(args.agent, Some(AgentFilter::Codex));
                assert_eq!(args.limit, Some(5));
            }
            other => panic!("unexpected command: {other:?}"),
        }

        let agy =
            Cli::try_parse_from(["agent-hub-cli", "sessions", "--agent", "antigravity"]).unwrap();
        assert!(matches!(
            agy.command,
            Some(Command::Sessions(SessionsArgs {
                agent: Some(AgentFilter::Antigravity),
                ..
            }))
        ));

        let invalid = Cli::try_parse_from(["agent-hub-cli", "sessions", "--agent", "deepseek"]);
        assert!(invalid.is_err());
    }

    #[test]
    fn parses_stop_command() {
        let cli = Cli::try_parse_from(["agent-hub-cli", "stop", "4242"]).unwrap();
        match cli.command {
            Some(Command::Stop(args)) => {
                assert_eq!(args.pid, 4242);
                assert!(!args.yes);
            }
            other => panic!("unexpected command: {other:?}"),
        }

        let cli = Cli::try_parse_from(["agent-hub-cli", "--json", "stop", "4242", "--yes"]).unwrap();
        assert!(cli.json);
        match cli.command {
            Some(Command::Stop(args)) => {
                assert_eq!(args.pid, 4242);
                assert!(args.yes);
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn parses_config_show_and_set_with_conflict() {
        let show = Cli::try_parse_from(["agent-hub-cli", "config", "show", "--json"]).unwrap();
        assert!(show.json);
        assert!(matches!(
            show.command,
            Some(Command::Config(ConfigArgs {
                action: ConfigCommand::Show
            }))
        ));

        let set = Cli::try_parse_from([
            "agent-hub-cli",
            "config",
            "set",
            "--deepseek-api-key",
            "sk-example-1234",
            "--refresh-interval",
            "30",
            "--codex-home",
            "~/my-codex",
            "--antigravity-home",
            "~/my-agy",
            "--json",
        ])
        .unwrap();
        assert!(set.json);
        match set.command {
            Some(Command::Config(ConfigArgs {
                action: ConfigCommand::Set(args),
            })) => {
                assert_eq!(args.deepseek_api_key.as_deref(), Some("sk-example-1234"));
                assert!(!args.clear_deepseek_api_key);
                assert_eq!(args.refresh_interval, Some(30));
                assert_eq!(args.codex_home.as_deref(), Some("~/my-codex"));
                assert_eq!(args.antigravity_home.as_deref(), Some("~/my-agy"));
                assert!(!args.is_empty());
            }
            other => panic!("unexpected command: {other:?}"),
        }

        let clear =
            Cli::try_parse_from(["agent-hub-cli", "config", "set", "--clear-deepseek-api-key"])
                .unwrap();
        match clear.command {
            Some(Command::Config(ConfigArgs {
                action: ConfigCommand::Set(args),
            })) => {
                assert!(args.clear_deepseek_api_key);
                assert!(args.deepseek_api_key.is_none());
                assert!(!args.is_empty());
            }
            other => panic!("unexpected command: {other:?}"),
        }

        let conflict = Cli::try_parse_from([
            "agent-hub-cli",
            "config",
            "set",
            "--deepseek-api-key",
            "sk-example-1234",
            "--clear-deepseek-api-key",
        ]);
        assert!(conflict.is_err());

        let empty = Cli::try_parse_from(["agent-hub-cli", "config", "set"]).unwrap();
        match empty.command {
            Some(Command::Config(ConfigArgs {
                action: ConfigCommand::Set(args),
            })) => assert!(args.is_empty()),
            other => panic!("unexpected command: {other:?}"),
        }
    }
}
