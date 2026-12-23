use std::fmt::Write as _;
use std::path::Path;

use agent_hub_core::models::{
    AgentQuotaSummary, AppSettings, DashboardSnapshot, QuotaStatus, SessionStatus, WorkingSession,
};
use chrono::{DateTime, Utc};

const RESET: &str = "\x1b[0m";
const BOLD: &str = "\x1b[1m";
const DIM: &str = "\x1b[2m";
const GREEN: &str = "\x1b[32m";
const YELLOW: &str = "\x1b[33m";
const RED: &str = "\x1b[31m";
const CYAN: &str = "\x1b[36m";

/// Lightweight ANSI styling helper honoring TTY, `--no-color`, and `NO_COLOR`.
#[derive(Debug, Clone, Copy)]
pub struct Style {
    pub color: bool,
}

impl Style {
    pub fn resolve(is_tty: bool, no_color_flag: bool, no_color_env: bool) -> Self {
        Self {
            color: is_tty && !no_color_flag && !no_color_env,
        }
    }

    pub fn from_env(is_tty: bool, no_color_flag: bool) -> Self {
        let env_set = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
        Self::resolve(is_tty, no_color_flag, env_set)
    }

    fn paint(&self, code: &str, text: &str) -> String {
        if self.color {
            format!("{code}{text}{RESET}")
        } else {
            text.to_string()
        }
    }

    pub fn bold(&self, text: &str) -> String {
        self.paint(BOLD, text)
    }

    pub fn dim(&self, text: &str) -> String {
        self.paint(DIM, text)
    }

    pub fn green(&self, text: &str) -> String {
        self.paint(GREEN, text)
    }

    pub fn yellow(&self, text: &str) -> String {
        self.paint(YELLOW, text)
    }

    pub fn red(&self, text: &str) -> String {
        self.paint(RED, text)
    }

    pub fn cyan(&self, text: &str) -> String {
        self.paint(CYAN, text)
    }
}

/// Approximate terminal cell width of a single Unicode scalar value.
pub fn char_display_width(c: char) -> usize {
    let u = c as u32;
    if c.is_control()
        || u == 0x200B
        || u == 0x200C
        || u == 0x200D
        || u == 0xFEFF
        || (0x0300..=0x036F).contains(&u)
        || (0x1AB0..=0x1AFF).contains(&u)
        || (0x1DC0..=0x1DFF).contains(&u)
        || (0x20D0..=0x20FF).contains(&u)
        || (0xFE00..=0xFE0F).contains(&u)
        || (0xFE20..=0xFE2F).contains(&u)
    {
        return 0;
    }

    if is_wide_char(u) {
        2
    } else {
        1
    }
}

fn is_wide_char(u: u32) -> bool {
    matches!(
        u,
        0x1100..=0x115F
            | 0x2329..=0x232A
            | 0x2E80..=0x303E
            | 0x3040..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1F64F
            | 0x1F900..=0x1F9FF
            | 0x20000..=0x2FFFD
            | 0x30000..=0x3FFFD
    )
}

/// Terminal display width of a string (accounting for CJK wide chars and zero-width marks).
pub fn display_width(s: &str) -> usize {
    s.chars().map(char_display_width).sum()
}

/// Strip control characters (newlines, tabs, ANSI escapes) so table cells never break layout.
pub fn sanitize_cell(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            // Skip CSI escape sequences if present in external session titles.
            if chars.peek() == Some(&'[') {
                let _ = chars.next();
                for esc in chars.by_ref() {
                    if ('@'..='~').contains(&esc) {
                        break;
                    }
                }
            }
            continue;
        }
        if matches!(c, '\n' | '\r' | '\t') {
            if !out.ends_with(' ') && !out.is_empty() {
                out.push(' ');
            }
            continue;
        }
        if c.is_control() {
            continue;
        }
        out.push(c);
    }
    out.trim().to_string()
}

/// Safely truncate a string to at most `max_width` terminal display columns without ever slicing
/// inside a UTF-8 sequence or overflowing wide CJK characters.
pub fn truncate_width(s: &str, max_width: usize) -> String {
    let clean = sanitize_cell(s);
    if max_width == 0 {
        return String::new();
    }
    if display_width(&clean) <= max_width {
        return clean;
    }

    const ELLIPSIS: char = '…';
    let ellipsis_w = 1;
    let target = max_width.saturating_sub(ellipsis_w);
    let mut out = String::new();
    let mut used = 0usize;

    for c in clean.chars() {
        let w = char_display_width(c);
        if used + w > target {
            break;
        }
        out.push(c);
        used += w;
    }
    out.push(ELLIPSIS);
    out
}

/// Truncate and pad a plain-text cell on the right to exact `width` display columns.
pub fn fit_left(s: &str, width: usize) -> String {
    let truncated = truncate_width(s, width);
    let pad = width.saturating_sub(display_width(&truncated));
    format!("{truncated}{}", " ".repeat(pad))
}

/// Truncate and pad a plain-text cell on the left to exact `width` display columns.
pub fn fit_right(s: &str, width: usize) -> String {
    let truncated = truncate_width(s, width);
    let pad = width.saturating_sub(display_width(&truncated));
    format!("{}{truncated}", " ".repeat(pad))
}

/// Shorten a path for display by replacing the home directory prefix with `~`.
pub fn shorten_path(path: &str) -> String {
    if let Some(home) = std::env::var_os("HOME") {
        let home_str = home.to_string_lossy();
        if !home_str.is_empty() && path.starts_with(home_str.as_ref()) {
            let rest = &path[home_str.len()..];
            if rest.is_empty() {
                return "~".to_string();
            }
            if rest.starts_with('/') || rest.starts_with('\\') {
                return format!("~{rest}");
            }
        }
    }
    path.to_string()
}

/// Compact human-readable integer formatter (`1234` -> `1.2k`, `2500000` -> `2.5M`).
pub fn format_compact_count(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.1}B", n as f64 / 1_000_000_000.0)
    } else if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

/// Render an ASCII/Unicode progress bar for a usage percentage (clamped to `0..=100`).
pub fn render_progress_bar(used_percent: f64, width: usize, style: Style) -> String {
    let pct = used_percent.clamp(0.0, 100.0);
    let filled = ((pct / 100.0) * width as f64).round() as usize;
    let filled = filled.min(width);
    let empty = width.saturating_sub(filled);

    let bar_filled = "█".repeat(filled);
    let bar_empty = "░".repeat(empty);
    if !style.color {
        return format!("[{bar_filled}{bar_empty}]");
    }
    let colored_filled = if pct >= 85.0 {
        style.red(&bar_filled)
    } else if pct >= 60.0 {
        style.yellow(&bar_filled)
    } else {
        style.green(&bar_filled)
    };
    format!("[{colored_filled}{}]", style.dim(&bar_empty))
}

/// Format a future RFC 3339 reset timestamp relative to `now` (e.g. `2h 14m`, `3d 4h`, `now`).
pub fn format_countdown(resets_at: &str, now: DateTime<Utc>) -> String {
    let Ok(target) = DateTime::parse_from_rfc3339(resets_at) else {
        return resets_at.to_string();
    };
    let secs = target.with_timezone(&Utc).signed_duration_since(now).num_seconds();
    if secs <= 0 {
        return "now".to_string();
    }
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3_600;
    let mins = (secs % 3_600) / 60;
    if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        format!("{hours}h {mins}m")
    } else if mins > 0 {
        format!("{mins}m")
    } else {
        format!("{secs}s")
    }
}

/// Format a past RFC 3339 timestamp relative to `now` (e.g. `12s ago`, `5m ago`, `2h ago`, `3d ago`).
pub fn format_relative_age(ts: &str, now: DateTime<Utc>) -> String {
    let Ok(dt) = DateTime::parse_from_rfc3339(ts) else {
        return sanitize_cell(ts);
    };
    let secs = now.signed_duration_since(dt.with_timezone(&Utc)).num_seconds();
    if secs < 0 {
        return "just now".to_string();
    }
    if secs < 60 {
        format!("{secs}s ago")
    } else if secs < 3_600 {
        format!("{}m ago", secs / 60)
    } else if secs < 86_400 {
        format!("{}h ago", secs / 3_600)
    } else {
        format!("{}d ago", secs / 86_400)
    }
}

fn format_quota_status(status: QuotaStatus, style: Style) -> String {
    match status {
        QuotaStatus::Ok => style.green("ok"),
        QuotaStatus::Unconfigured => style.yellow("unconfigured"),
        QuotaStatus::Error => style.red("error"),
        QuotaStatus::Unavailable => style.dim("unavailable"),
    }
}

fn format_session_status_cell(status: SessionStatus, width: usize, style: Style) -> String {
    let label = match status {
        SessionStatus::Running => "running",
        SessionStatus::Error => "error",
        SessionStatus::Idle => "idle",
    };
    let padded = fit_left(label, width);
    match status {
        SessionStatus::Running => style.green(&padded),
        SessionStatus::Error => style.red(&padded),
        SessionStatus::Idle => style.dim(&padded),
    }
}

fn format_currency_symbol(currency: &str) -> &str {
    match currency.to_ascii_uppercase().as_str() {
        "CNY" | "RMB" => "¥",
        "USD" => "$",
        _ => "",
    }
}

/// Render quota, balance, and activity summaries for all providers.
pub fn render_status(snapshot: &DashboardSnapshot, style: Style, now: DateTime<Utc>) -> String {
    let mut out = String::new();
    let header = format!(
        "{} {}",
        style.bold("Agent Hub"),
        style.dim(&format!(
            "• {} running • updated {}",
            snapshot.running_count,
            format_relative_age(&snapshot.collected_at, now)
        ))
    );
    let _ = writeln!(out, "{header}");
    let _ = writeln!(out);

    let label_w = snapshot
        .quotas
        .iter()
        .flat_map(|q| q.windows.iter())
        .map(|w| display_width(&sanitize_cell(&w.label)))
        .max()
        .unwrap_or(14)
        .clamp(14, 28);

    for (idx, quota) in snapshot.quotas.iter().enumerate() {
        if idx > 0 {
            let _ = writeln!(out);
        }
        render_quota_block(&mut out, quota, label_w, style, now);
    }

    out
}

fn render_quota_block(
    out: &mut String,
    quota: &AgentQuotaSummary,
    label_w: usize,
    style: Style,
    now: DateTime<Utc>,
) {
    let name = style.bold(&quota.display_name);
    let plan = quota
        .plan_name
        .as_deref()
        .filter(|p| !p.eq_ignore_ascii_case(&quota.display_name))
        .map(|p| format!(" {}", style.dim(&format!("({p})"))))
        .unwrap_or_default();
    let status = format_quota_status(quota.status, style);
    let _ = writeln!(out, "{name}{plan}  [{status}]");

    for w in &quota.windows {
        let bar = render_progress_bar(w.used_percent, 20, style);
        let label = fit_left(&w.label, label_w);
        let pct = format!("{:5.1}%", w.used_percent.clamp(0.0, 100.0));
        let reset = w
            .resets_at
            .as_deref()
            .map(|r| format!("  resets in {}", format_countdown(r, now)))
            .unwrap_or_default();
        let _ = writeln!(out, "  {label} {bar} {pct}{reset}");
    }

    if let Some(balance) = &quota.balance {
        let sym = format_currency_symbol(&balance.currency);
        let total = format!("{sym}{} {}", balance.total_balance, balance.currency);
        let avail = if balance.is_available {
            style.green(&total)
        } else {
            style.yellow(&format!("{total} (unavailable)"))
        };
        let _ = writeln!(
            out,
            "  {} {avail}  {}",
            fit_left("Balance", label_w),
            style.dim(&format!(
                "(topped up: {sym}{}, granted: {sym}{})",
                balance.topped_up_balance, balance.granted_balance
            ))
        );
    }

    if let Some(act) = &quota.activity {
        let mut parts = vec![
            format!("{} running", act.running_sessions),
            format!("{} today", act.sessions_today),
            format!("{} (7d)", act.sessions_7d),
        ];
        if act.total_tokens > 0 {
            parts.push(format!("{} tokens", format_compact_count(act.total_tokens)));
        }
        if act.total_steps > 0 {
            parts.push(format!("{} steps", format_compact_count(act.total_steps)));
        }
        let _ = writeln!(out, "  {} {}", fit_left("Activity", label_w), parts.join(" • "));
    }

    if let Some(msg) = &quota.status_message {
        let clean = sanitize_cell(msg);
        if !clean.is_empty() {
            let line = match quota.status {
                QuotaStatus::Error => style.red(&clean),
                _ => style.dim(&clean),
            };
            let _ = writeln!(out, "  {line}");
        }
    }
}

fn format_usage_cell(s: &WorkingSession) -> String {
    if let Some(tokens) = s.tokens_used {
        if tokens > 0 {
            return format!("{} tok", format_compact_count(tokens));
        }
    }
    if let Some(steps) = s.step_count {
        if steps > 0 {
            return format!("{steps} stp");
        }
    }
    "-".to_string()
}

/// Render a CJK-safe formatted table of working sessions.
pub fn render_sessions_table(
    sessions: &[WorkingSession],
    style: Style,
    now: DateTime<Utc>,
) -> String {
    let mut out = String::new();
    if sessions.is_empty() {
        let _ = writeln!(out, "{}", style.dim("No matching sessions found."));
        return out;
    }

    const W_STATUS: usize = 7;
    const W_AGENT: usize = 11;
    const W_TITLE: usize = 26;
    const W_CWD: usize = 22;
    const W_MODEL: usize = 14;
    const W_BRANCH: usize = 14;
    const W_USAGE: usize = 11;
    const W_PID: usize = 7;
    const W_UPDATED: usize = 8;

    let header = format!(
        "{}  {}  {}  {}  {}  {}  {}  {}  {}",
        fit_left("STATUS", W_STATUS),
        fit_left("AGENT", W_AGENT),
        fit_left("TITLE", W_TITLE),
        fit_left("CWD", W_CWD),
        fit_left("MODEL", W_MODEL),
        fit_left("BRANCH", W_BRANCH),
        fit_right("USAGE", W_USAGE),
        fit_right("PID", W_PID),
        fit_right("UPDATED", W_UPDATED),
    );
    let _ = writeln!(out, "{}", style.bold(&header));

    let total_w = W_STATUS
        + W_AGENT
        + W_TITLE
        + W_CWD
        + W_MODEL
        + W_BRANCH
        + W_USAGE
        + W_PID
        + W_UPDATED
        + 16;
    let _ = writeln!(out, "{}", style.dim(&"─".repeat(total_w)));

    for s in sessions {
        let status_cell = format_session_status_cell(s.status, W_STATUS, style);
        let agent_cell = fit_left(&s.agent_name, W_AGENT);
        let title_cell = fit_left(&s.title, W_TITLE);
        let cwd_raw = s.cwd.as_deref().map(shorten_path).unwrap_or_else(|| "-".to_string());
        let cwd_cell = fit_left(&cwd_raw, W_CWD);
        let model_cell = fit_left(s.model.as_deref().unwrap_or("-"), W_MODEL);
        let branch_cell = fit_left(s.git_branch.as_deref().unwrap_or("-"), W_BRANCH);
        let usage_cell = fit_right(&format_usage_cell(s), W_USAGE);
        let pid_raw = s.pid.map(|p| p.to_string()).unwrap_or_else(|| "-".to_string());
        let pid_cell = fit_right(&pid_raw, W_PID);
        let updated_cell = fit_right(&format_relative_age(&s.updated_at, now), W_UPDATED);

        let _ = writeln!(
            out,
            "{status_cell}  {agent_cell}  {title_cell}  {cwd_cell}  {model_cell}  {branch_cell}  {usage_cell}  {pid_cell}  {updated_cell}"
        );
    }

    out
}

/// Default overview: concise quota summary + running/recent sessions.
pub fn render_overview(
    snapshot: &DashboardSnapshot,
    session_limit: usize,
    style: Style,
    now: DateTime<Utc>,
) -> String {
    let mut out = render_status(snapshot, style, now);
    let _ = writeln!(out);

    let total = snapshot.sessions.len();
    let shown: Vec<WorkingSession> = snapshot.sessions.iter().take(session_limit).cloned().collect();
    let title = if total > shown.len() {
        format!("Sessions (showing {} of {total})", shown.len())
    } else {
        format!("Sessions ({total})")
    };
    let _ = writeln!(out, "{}", style.bold(&title));
    let _ = write!(out, "{}", render_sessions_table(&shown, style, now));
    out
}

/// Render config file path and masked `AppSettings` (NEVER contains raw API keys).
pub fn render_config(config_path: &Path, settings: &AppSettings, style: Style) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{}", style.bold("Agent Hub Configuration"));
    let _ = writeln!(
        out,
        "  {} {}",
        fit_left("Config file", 19),
        style.cyan(&config_path.display().to_string())
    );
    let key_display = if settings.deepseek_api_key_configured {
        let masked = settings.deepseek_api_key_masked.as_deref().unwrap_or("****");
        style.green(&format!("configured ({masked})"))
    } else {
        style.dim("not configured")
    };
    let _ = writeln!(out, "  {} {key_display}", fit_left("DeepSeek API key", 19));
    let _ = writeln!(
        out,
        "  {} {}s",
        fit_left("Refresh interval", 19),
        settings.refresh_interval_secs
    );
    let _ = writeln!(
        out,
        "  {} {}",
        fit_left("Codex home", 19),
        settings.codex_home
    );
    let _ = writeln!(
        out,
        "  {} {}",
        fit_left("Antigravity home", 19),
        settings.antigravity_home
    );
    out
}

/// Describe a target session/PID before stopping it.
pub fn render_stop_target(pid: u32, session: Option<&WorkingSession>, style: Style) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{}", style.bold(&format!("Stop target: PID {pid}")));
    if let Some(s) = session {
        let _ = writeln!(out, "  {} {}", fit_left("Agent", 10), s.agent_name);
        let _ = writeln!(
            out,
            "  {} {}",
            fit_left("Title", 10),
            truncate_width(&s.title, 60)
        );
        if let Some(cwd) = &s.cwd {
            let _ = writeln!(
                out,
                "  {} {}",
                fit_left("CWD", 10),
                truncate_width(&shorten_path(cwd), 60)
            );
        }
        if let Some(branch) = &s.git_branch {
            let _ = writeln!(out, "  {} {}", fit_left("Branch", 10), sanitize_cell(branch));
        }
    } else {
        let _ = writeln!(
            out,
            "  {}",
            style.dim("No matching session found in current snapshot.")
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_hub_core::models::{
        ActivityStats, ApiBalance, QuotaKind, QuotaWindow, AGENT_ANTIGRAVITY, AGENT_CODEX,
        AGENT_DEEPSEEK,
    };

    #[test]
    fn style_disables_ansi_when_non_tty_flag_or_env() {
        assert!(Style::resolve(true, false, false).color);
        assert!(!Style::resolve(false, false, false).color);
        assert!(!Style::resolve(true, true, false).color);
        assert!(!Style::resolve(true, false, true).color);

        let plain = Style::resolve(false, false, false);
        assert_eq!(plain.green("ok"), "ok");
        assert!(!plain.bold("hello").contains("\x1b["));

        let colored = Style::resolve(true, false, false);
        assert!(colored.green("ok").contains("\x1b[32m"));
    }

    #[test]
    fn truncates_cjk_and_multibyte_utf8_safely_by_display_width() {
        // Pure ASCII fits without ellipsis
        assert_eq!(truncate_width("hello", 5), "hello");
        assert_eq!(truncate_width("hello world", 5), "hell…");

        // CJK chars are width 2 each: "你好世界" = 8 columns
        assert_eq!(display_width("你好世界"), 8);
        assert_eq!(truncate_width("你好世界", 8), "你好世界");
        // Max 7 => target 6 => 3 CJK chars (6 cols) + '…' (1 col) = 7 cols
        assert_eq!(truncate_width("你好世界", 7), "你好世…");
        // Max 6 => target 5 => only 2 CJK chars fit (4 cols) + '…' (1 col) = 5 cols (<= 6)
        assert_eq!(truncate_width("你好世界", 6), "你好…");
        assert!(display_width(&truncate_width("你好世界", 6)) <= 6);

        // Max 1 => only ellipsis
        assert_eq!(truncate_width("你好", 1), "…");
        assert_eq!(truncate_width("你好", 0), "");

        // Mixed ASCII + CJK + emoji never panics
        let mixed = "Fix 修复 🚀 bug in 核心模块";
        for w in 0..=30 {
            let t = truncate_width(mixed, w);
            assert!(display_width(&t) <= w, "width {w}: '{t}' overflowed");
        }
    }

    #[test]
    fn sanitize_cell_strips_newlines_tabs_and_ansi_sequences() {
        let dirty = "Hello\x1b[31m\nWorld\t!\r\x07";
        assert_eq!(sanitize_cell(dirty), "Hello World !");
    }

    #[test]
    fn fit_left_aligns_cjk_and_ascii_to_same_column_width() {
        let a = fit_left("abc", 10);
        let b = fit_left("你好", 10);
        let c = fit_left("修复一个很长的标题问题", 10);
        assert_eq!(display_width(&a), 10);
        assert_eq!(display_width(&b), 10);
        assert_eq!(display_width(&c), 10);
    }

    #[test]
    fn formats_counts_countdowns_and_relative_age() {
        assert_eq!(format_compact_count(42), "42");
        assert_eq!(format_compact_count(1_250), "1.2k");
        assert_eq!(format_compact_count(2_500_000), "2.5M");
        assert_eq!(format_compact_count(1_000_000_000), "1.0B");

        let now = DateTime::parse_from_rfc3339("2026-12-23T10:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        assert_eq!(format_countdown("2026-12-23T09:59:00Z", now), "now");
        assert_eq!(format_countdown("2026-12-23T10:00:45Z", now), "45s");
        assert_eq!(format_countdown("2026-12-23T10:15:00Z", now), "15m");
        assert_eq!(format_countdown("2026-12-23T12:14:00Z", now), "2h 14m");
        assert_eq!(format_countdown("2026-12-26T14:00:00Z", now), "3d 4h");

        assert_eq!(format_relative_age("2026-12-23T09:59:48Z", now), "12s ago");
        assert_eq!(format_relative_age("2026-12-23T09:55:00Z", now), "5m ago");
        assert_eq!(format_relative_age("2026-12-23T08:00:00Z", now), "2h ago");
        assert_eq!(format_relative_age("2026-12-20T10:00:00Z", now), "3d ago");
    }

    #[test]
    fn renders_overview_and_status_without_ansi_when_disabled() {
        let now = DateTime::parse_from_rfc3339("2026-12-23T10:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let snapshot = DashboardSnapshot {
            quotas: vec![
                AgentQuotaSummary {
                    agent_id: AGENT_CODEX.to_string(),
                    display_name: "Codex".to_string(),
                    kind: QuotaKind::CodingPlan,
                    plan_name: Some("Plus".to_string()),
                    status: QuotaStatus::Ok,
                    status_message: None,
                    windows: vec![QuotaWindow {
                        label: "Gemini · 5h 窗口".to_string(),
                        used_percent: 40.0,
                        window_minutes: 300,
                        resets_at: Some("2026-12-23T12:15:00Z".to_string()),
                    }],
                    balance: None,
                    activity: None,
                    updated_at: "2026-12-23T09:59:30Z".to_string(),
                },
                AgentQuotaSummary {
                    agent_id: AGENT_ANTIGRAVITY.to_string(),
                    display_name: "Antigravity".to_string(),
                    kind: QuotaKind::ActivityOnly,
                    plan_name: Some("Antigravity".to_string()),
                    status: QuotaStatus::Ok,
                    status_message: None,
                    windows: vec![],
                    balance: None,
                    activity: Some(ActivityStats {
                        running_sessions: 1,
                        sessions_today: 3,
                        sessions_7d: 12,
                        total_steps: 450,
                        total_tokens: 125_000,
                    }),
                    updated_at: "2026-12-23T09:59:30Z".to_string(),
                },
                AgentQuotaSummary {
                    agent_id: AGENT_DEEPSEEK.to_string(),
                    display_name: "DeepSeek".to_string(),
                    kind: QuotaKind::ApiBalance,
                    plan_name: None,
                    status: QuotaStatus::Ok,
                    status_message: None,
                    windows: vec![],
                    balance: Some(ApiBalance {
                        is_available: true,
                        currency: "CNY".to_string(),
                        total_balance: "88.50".to_string(),
                        topped_up_balance: "80.00".to_string(),
                        granted_balance: "8.50".to_string(),
                    }),
                    activity: None,
                    updated_at: "2026-12-23T09:59:30Z".to_string(),
                },
            ],
            sessions: vec![WorkingSession {
                id: "s1".to_string(),
                agent_id: AGENT_CODEX.to_string(),
                agent_name: "Codex".to_string(),
                title: "修复 CLI 中文截断问题".to_string(),
                preview: None,
                status: SessionStatus::Running,
                cwd: Some("/Users/dev/AgentHub".to_string()),
                model: Some("gpt-5".to_string()),
                git_branch: Some("feat/cli".to_string()),
                tokens_used: Some(12_345),
                step_count: Some(9),
                pid: Some(54321),
                updated_at: "2026-12-23T09:59:00Z".to_string(),
                created_at: None,
                can_stop: true,
            }],
            running_count: 1,
            collected_at: "2026-12-23T09:59:30Z".to_string(),
        };

        let plain = Style::resolve(false, false, false);
        let rendered = render_overview(&snapshot, 10, plain, now);
        assert!(!rendered.contains("\x1b["));
        assert!(rendered.contains("Codex (Plus)  [ok]"));
        assert!(rendered.contains("Gemini · 5h 窗口"));
        assert!(rendered.contains("40.0%"));
        assert!(rendered.contains("resets in 2h 15m"));
        assert!(rendered.contains("¥88.50 CNY"));
        assert!(rendered.contains("125.0k tokens"));
        assert!(rendered.contains("修复 CLI 中文截断问题"));
        assert!(rendered.contains("54321"));
    }

    #[test]
    fn render_config_masks_secret_and_never_leaks_raw_key() {
        let cfg = agent_hub_core::config::StoredConfig {
            deepseek_api_key: Some("sk-super-secret-value-9876".to_string()),
            refresh_interval_secs: 20,
            codex_home: "~/.codex".to_string(),
            antigravity_home: "~/.gemini/antigravity".to_string(),
        };
        let settings = cfg.to_app_settings();
        let plain = Style::resolve(false, false, false);
        let rendered = render_config(Path::new("/tmp/agent-hub/config.json"), &settings, plain);
        assert!(rendered.contains("sk-****9876"));
        assert!(!rendered.contains("sk-super-secret-value-9876"));
        assert!(rendered.contains("20s"));
    }

    #[test]
    fn render_sessions_table_usage_column_fits_large_token_counts_without_truncation() {
        let now = DateTime::parse_from_rfc3339("2026-12-23T10:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let sessions = vec![
            WorkingSession {
                id: "s1".to_string(),
                agent_id: AGENT_CODEX.to_string(),
                agent_name: "Codex".to_string(),
                title: "Large k tokens".to_string(),
                preview: None,
                status: SessionStatus::Running,
                cwd: Some("/repo".to_string()),
                model: Some("gpt-5".to_string()),
                git_branch: Some("main".to_string()),
                tokens_used: Some(485_000),
                step_count: Some(12),
                pid: Some(1234),
                updated_at: "2026-12-23T09:59:00Z".to_string(),
                created_at: None,
                can_stop: true,
            },
            WorkingSession {
                id: "s2".to_string(),
                agent_id: AGENT_ANTIGRAVITY.to_string(),
                agent_name: "Antigravity".to_string(),
                title: "Large M tokens".to_string(),
                preview: None,
                status: SessionStatus::Idle,
                cwd: Some("/repo".to_string()),
                model: None,
                git_branch: None,
                tokens_used: Some(123_400_000),
                step_count: Some(40),
                pid: None,
                updated_at: "2026-12-23T09:50:00Z".to_string(),
                created_at: None,
                can_stop: false,
            },
        ];

        let plain = Style::resolve(false, false, false);
        let rendered = render_sessions_table(&sessions, plain, now);
        assert!(rendered.contains("485.0k tok"));
        assert!(rendered.contains("123.4M tok"));
        assert!(!rendered.contains('…'));
    }
}
