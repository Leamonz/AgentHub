//! Cross-platform quick actions:
//! - Open project directory in file manager
//! - Open terminal at project directory
//! - Launch agent application or web dashboard
//! - Safely stop a running coding agent CLI worker process

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

use crate::config::expand_tilde;
use crate::providers::normalize_slashes;

const CODEX_WEB_URL: &str = "https://chatgpt.com/codex";
const DEEPSEEK_USAGE_URL: &str = "https://platform.deepseek.com/usage";

/// Resolve a user-supplied path (expanding leading `~`), verify it exists,
/// and return its directory (or parent directory if the path is a file).
fn resolve_existing_directory(path: &str) -> Result<PathBuf, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("Path cannot be empty".to_string());
    }

    let expanded = expand_tilde(trimmed);
    if !expanded.exists() {
        return Err(format!("Path does not exist: {}", expanded.display()));
    }

    let dir = if expanded.is_file() {
        expanded
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| format!("Cannot resolve parent directory for {}", expanded.display()))?
    } else {
        expanded
    };

    if !dir.is_dir() {
        return Err(format!("Target is not a directory: {}", dir.display()));
    }

    Ok(dir)
}

/// Open a directory (or parent directory of a file) in the system file manager.
pub fn open_directory(path: &str) -> Result<(), String> {
    let dir = resolve_existing_directory(path)?;

    #[cfg(target_os = "macos")]
    {
        let output = Command::new("open")
            .arg(&dir)
            .output()
            .map_err(|e| format!("Failed to invoke macOS open: {e}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(format!(
                "Failed to open directory {}: {}",
                dir.display(),
                if stderr.is_empty() {
                    output.status.to_string()
                } else {
                    stderr
                }
            ));
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    {
        spawn_detached("xdg-open", &[dir.to_string_lossy().as_ref()], None)
            .map_err(|e| format!("Failed to open directory {} via xdg-open: {e}", dir.display()))
    }

    #[cfg(target_os = "windows")]
    {
        spawn_detached("explorer.exe", &[dir.to_string_lossy().as_ref()], None)
            .map_err(|e| format!("Failed to open directory {} via explorer.exe: {e}", dir.display()))
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = dir;
        Err("open_directory is only supported on macOS, Linux, and Windows".to_string())
    }
}

/// Open a terminal window rooted at the given directory.
pub fn open_terminal(path: &str) -> Result<(), String> {
    let dir = resolve_existing_directory(path)?;

    #[cfg(target_os = "macos")]
    {
        let iterm_candidates = [
            PathBuf::from("/Applications/iTerm.app"),
            expand_tilde("~/Applications/iTerm.app"),
        ];

        let app_target = iterm_candidates
            .iter()
            .find(|p| p.exists())
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Terminal".to_string());

        let output = Command::new("open")
            .args(["-a", &app_target])
            .arg(&dir)
            .output()
            .map_err(|e| format!("Failed to launch terminal ({app_target}): {e}"))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(format!(
                "Failed to open terminal at {}: {}",
                dir.display(),
                if stderr.is_empty() {
                    output.status.to_string()
                } else {
                    stderr
                }
            ));
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    {
        open_terminal_linux(&dir)
    }

    #[cfg(target_os = "windows")]
    {
        open_terminal_windows(&dir)
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = dir;
        Err("open_terminal is only supported on macOS, Linux, and Windows".to_string())
    }
}

#[cfg(target_os = "linux")]
fn open_terminal_linux(dir: &Path) -> Result<(), String> {
    let dir_str = dir.to_string_lossy();

    if let Ok(env_term) = std::env::var("TERMINAL") {
        let trimmed = env_term.trim();
        if !trimmed.is_empty() && command_exists(trimmed) {
            if launch_linux_terminal_candidate(trimmed, &dir_str, dir).is_ok() {
                return Ok(());
            }
        }
    }

    let candidates = [
        "x-terminal-emulator",
        "gnome-terminal",
        "konsole",
        "alacritty",
        "kitty",
        "wezterm",
        "xfce4-terminal",
    ];

    for bin in candidates {
        if command_exists(bin) && launch_linux_terminal_candidate(bin, &dir_str, dir).is_ok() {
            return Ok(());
        }
    }

    Err(format!(
        "No supported terminal emulator found (tried $TERMINAL and {})",
        candidates.join(", ")
    ))
}

#[cfg(target_os = "linux")]
fn launch_linux_terminal_candidate(bin: &str, dir_str: &str, dir: &Path) -> Result<(), String> {
    let base = Path::new(bin)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(bin)
        .to_ascii_lowercase();

    match base.as_str() {
        "gnome-terminal" | "xfce4-terminal" | "alacritty" => {
            spawn_detached(bin, &["--working-directory", dir_str], Some(dir))
        }
        "konsole" => spawn_detached(bin, &["--workdir", dir_str], Some(dir)),
        "kitty" => spawn_detached(bin, &["--directory", dir_str], Some(dir)),
        "wezterm" => spawn_detached(bin, &["start", "--cwd", dir_str], Some(dir)),
        _ => spawn_detached(bin, &[], Some(dir)),
    }
}

#[cfg(target_os = "windows")]
fn open_terminal_windows(dir: &Path) -> Result<(), String> {
    let dir_str = dir.to_string_lossy();

    if let Some(wt) = crate::providers::find_binary_in_path("wt.exe") {
        if spawn_detached(wt.to_string_lossy().as_ref(), &["-d", &dir_str], Some(dir)).is_ok() {
            return Ok(());
        }
    }

    for candidate in ["pwsh.exe", "powershell.exe", "cmd.exe"] {
        if let Some(bin) = crate::providers::find_binary_in_path(candidate) {
            if spawn_detached(bin.to_string_lossy().as_ref(), &[], Some(dir)).is_ok() {
                return Ok(());
            }
        }
    }

    Err("No supported terminal emulator found (tried wt.exe, pwsh.exe, powershell.exe, cmd.exe)".to_string())
}

/// Open the desktop app or web dashboard associated with an agent.
pub fn open_agent_app(agent_id: &str) -> Result<(), String> {
    let normalized = agent_id.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "antigravity" => open_antigravity_app(),
        "codex" => open_codex_app(),
        "deepseek" => open_url(DEEPSEEK_USAGE_URL),
        other => Err(format!("Unsupported agent_id: {other}")),
    }
}

fn open_antigravity_app() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let candidates = [
            PathBuf::from("/Applications/Antigravity.app"),
            expand_tilde("~/Applications/Antigravity.app"),
            PathBuf::from("/Applications/Gemini.app"),
            expand_tilde("~/Applications/Gemini.app"),
        ];
        if let Some(app_path) = candidates.iter().find(|p| p.exists()) {
            return run_macos_open(&[app_path.to_string_lossy().as_ref()]);
        }
        run_macos_open(&["-a", "Antigravity"])
    }

    #[cfg(target_os = "linux")]
    {
        for bin in ["antigravity", "agy"] {
            if command_exists(bin) {
                return spawn_detached(bin, &[], None);
            }
        }
        Err("Antigravity application ('antigravity' or 'agy') not found in PATH".to_string())
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(local_appdata) = std::env::var_os("LOCALAPPDATA") {
            let programs = PathBuf::from(local_appdata).join("Programs");
            for rel in [
                programs.join("Antigravity").join("Antigravity.exe"),
                programs.join("Gemini").join("Gemini.exe"),
            ] {
                if rel.exists() {
                    return spawn_detached(rel.to_string_lossy().as_ref(), &[], None);
                }
            }
        }
        for bin in ["antigravity", "agy"] {
            if let Some(found) = crate::providers::find_binary_in_path(bin) {
                return spawn_detached(found.to_string_lossy().as_ref(), &[], None);
            }
        }
        Err("Antigravity application not found in %LOCALAPPDATA%\\Programs or PATH".to_string())
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        Err("open_agent_app is only supported on macOS, Linux, and Windows".to_string())
    }
}

fn open_codex_app() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let candidates = [
            PathBuf::from("/Applications/Codex.app"),
            expand_tilde("~/Applications/Codex.app"),
            PathBuf::from("/Applications/ChatGPT.app"),
            expand_tilde("~/Applications/ChatGPT.app"),
        ];
        if let Some(app_path) = candidates.iter().find(|p| p.exists()) {
            return run_macos_open(&[app_path.to_string_lossy().as_ref()]);
        }
        open_url(CODEX_WEB_URL)
    }

    #[cfg(target_os = "linux")]
    {
        open_url(CODEX_WEB_URL)
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(local_appdata) = std::env::var_os("LOCALAPPDATA") {
            let codex_exe = PathBuf::from(local_appdata)
                .join("Programs")
                .join("Codex")
                .join("Codex.exe");
            if codex_exe.exists() {
                return spawn_detached(codex_exe.to_string_lossy().as_ref(), &[], None);
            }
        }
        open_url(CODEX_WEB_URL)
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        Err("open_agent_app is only supported on macOS, Linux, and Windows".to_string())
    }
}

fn open_url(url: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        run_macos_open(&[url])
    }

    #[cfg(target_os = "linux")]
    {
        spawn_detached("xdg-open", &[url], None)
            .map_err(|e| format!("Failed to open URL {url} via xdg-open: {e}"))
    }

    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("cmd");
        cmd.args(["/C", "start", "", url])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        crate::providers::configure_hidden_window(&mut cmd);
        cmd.spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open URL {url} via cmd start: {e}"))
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = url;
        Err("Opening URLs is only supported on macOS, Linux, and Windows".to_string())
    }
}

#[cfg(target_os = "macos")]
fn run_macos_open(args: &[&str]) -> Result<(), String> {
    let output = Command::new("open")
        .args(args)
        .output()
        .map_err(|e| format!("Failed to invoke macOS open: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("macOS open exited with {}", output.status)
        } else {
            stderr
        });
    }
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn spawn_detached(bin: &str, args: &[&str], cwd: Option<&Path>) -> Result<(), String> {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("Failed to launch {bin}: {e}"))
}

#[cfg(target_os = "linux")]
fn command_exists(bin: &str) -> bool {
    let candidate = Path::new(bin);
    if candidate.is_absolute() || bin.contains('/') {
        return is_executable_file(candidate);
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            if is_executable_file(&dir.join(bin)) {
                return true;
            }
        }
    }
    false
}

#[cfg(target_os = "linux")]
fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    match std::fs::metadata(path) {
        Ok(meta) => meta.is_file() && (meta.permissions().mode() & 0o111 != 0),
        Err(_) => false,
    }
}

/// Safely stop a live coding agent CLI worker process by PID using `SIGTERM`.
///
/// Safety guarantees:
/// - Rejects `pid <= 1` and the current Agent Hub process PID.
/// - Inspects process name, executable path, and command line via `sysinfo`.
/// - Strictly allows only coding agent CLI workers (e.g. `codex` CLI), explicitly
///   rejecting desktop hosts, GUI helpers, system daemons, and Agent Hub itself.
pub fn stop_session(pid: u32) -> Result<(), String> {
    if pid <= 1 {
        return Err(format!("Refusing to stop protected system PID {pid}"));
    }
    if pid == std::process::id() {
        return Err("Refusing to stop Agent Hub itself".to_string());
    }

    let mut sys = System::new();
    let target_pid = Pid::from_u32(pid);
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[target_pid]),
        true,
        ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::Always)
            .with_exe(UpdateKind::Always),
    );

    let process = sys
        .process(target_pid)
        .ok_or_else(|| format!("Process PID {pid} was not found or has already exited"))?;

    let name = process.name().to_string_lossy().into_owned();
    let exe = process.exe().map(|p| p.to_string_lossy().into_owned());
    let cmd: Vec<String> = process
        .cmd()
        .iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();

    validate_stoppable_agent_process(pid, &name, exe.as_deref(), &cmd)?;

    #[cfg(unix)]
    {
        let output = Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("Failed to invoke kill -TERM {pid}: {e}"))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(format!(
                "Failed to send SIGTERM to PID {pid}: {}",
                if stderr.is_empty() {
                    output.status.to_string()
                } else {
                    stderr
                }
            ));
        }
        Ok(())
    }

    #[cfg(windows)]
    {
        if process.kill() {
            Ok(())
        } else {
            Err(format!("Failed to terminate process PID {pid} ({name})"))
        }
    }

    #[cfg(not(any(unix, windows)))]
    {
        let _ = process;
        Err("stop_session is only supported on macOS, Linux, and Windows".to_string())
    }
}

/// Validate whether a process metadata tuple represents a stoppable coding agent worker.
pub(crate) fn validate_stoppable_agent_process(
    pid: u32,
    name: &str,
    exe: Option<&str>,
    cmd: &[String],
) -> Result<(), String> {
    let name_lower = name.trim().to_ascii_lowercase();
    let exe_lower = normalize_slashes(&exe.unwrap_or("").trim().to_ascii_lowercase());
    let cmd_joined = normalize_slashes(
        &cmd.iter()
            .map(|s| s.to_ascii_lowercase())
            .collect::<Vec<_>>()
            .join(" "),
    );

    let combined = format!("{name_lower} {exe_lower} {cmd_joined}");

    // Hard denylist: never terminate desktop apps, system daemons, browsers, helpers, or ourselves.
    const DENIED_PATTERNS: &[&str] = &[
        "agent-hub",
        "agent_hub",
        "antigravity",
        "gemini.app",
        "chatgpt.app",
        "codex.app/contents/macos/",
        "windowserver",
        "loginwindow",
        "launchd",
        "systemd",
        "skycomputeruseservice",
        "/extensions/",
        "extensionhost",
        "extension-host",
        "helper (renderer)",
        "helper (gpu)",
        "helper (plugin)",
        "crashpad",
        ".framework/",
        "chrome",
        "chromium",
        "electron",
        "finder",
        "dock",
    ];

    for denied in DENIED_PATTERNS {
        if combined.contains(denied) {
            return Err(format!(
                "Refusing to stop protected or non-worker process PID {pid} ({name})"
            ));
        }
    }

    if matches!(
        name_lower.as_str(),
        "antigravity"
            | "antigravity.exe"
            | "gemini"
            | "gemini.exe"
            | "chatgpt"
            | "chatgpt.exe"
            | "agy"
            | "agy.exe"
            | "init"
            | "systemd"
            | "launchd"
            | "explorer.exe"
            | "svchost.exe"
            | "csrss.exe"
            | "wininit.exe"
            | "lsass.exe"
            | "services.exe"
            | "agent-hub.exe"
            | "agent-hub-cli.exe"
    ) {
        return Err(format!(
            "Refusing to stop protected process PID {pid} ({name})"
        ));
    }

    // Refuse to stop embedded/background Codex server daemons (`app-server`, `exec-server`).
    if cmd
        .iter()
        .any(|arg| matches!(arg.trim().to_ascii_lowercase().as_str(), "app-server" | "exec-server"))
    {
        return Err(format!(
            "Refusing to stop background agent server daemon PID {pid} ({name})"
        ));
    }

    fn strip_win_ext(s: &str) -> &str {
        s.strip_suffix(".exe")
            .or_else(|| s.strip_suffix(".cmd"))
            .or_else(|| s.strip_suffix(".bat"))
            .unwrap_or(s)
    }

    // Extract candidate binary basename from normalized exe, cmd[0], and process name.
    let exe_base = if exe_lower.is_empty() {
        None
    } else {
        exe_lower.rsplit('/').next()
    };
    let cmd0_base_owned = cmd
        .first()
        .map(|p| normalize_slashes(&p.to_ascii_lowercase()));
    let cmd0_base = cmd0_base_owned
        .as_deref()
        .and_then(|p| p.rsplit('/').next());

    let is_codex_binary = |raw_bin: &str| -> bool {
        let bin = strip_win_ext(raw_bin);
        if bin == "codex" || bin == "codex-cli" {
            return true;
        }
        // Platform-suffixed codex CLI binaries (e.g. codex-aarch64-apple-darwin,
        // codex-x86_64-pc-windows-msvc.exe) excluding desktop/helper/gui/app wrappers.
        if bin.starts_with("codex-")
            && !bin.contains("desktop")
            && !bin.contains("helper")
            && !bin.contains("gui")
            && !bin.ends_with("-app")
            && !bin.ends_with(".app")
        {
            return true;
        }
        false
    };

    if is_codex_binary(&name_lower)
        || exe_base.is_some_and(is_codex_binary)
        || cmd0_base.is_some_and(is_codex_binary)
    {
        return Ok(());
    }

    // Also allow Node/Bun/Deno wrapper executing the official Codex CLI entrypoint.
    let is_js_runtime = |raw_bin: &str| matches!(strip_win_ext(raw_bin), "node" | "bun" | "deno");
    let runtime_match = is_js_runtime(&name_lower)
        || exe_base.is_some_and(is_js_runtime)
        || cmd0_base.is_some_and(is_js_runtime);

    if runtime_match {
        if let Some(script) = cmd.get(1) {
            let script_lower = normalize_slashes(&script.to_ascii_lowercase());
            let script_base = script_lower.rsplit('/').next().unwrap_or("");
            if matches!(script_base, "codex" | "codex.js" | "codex.mjs" | "codex.cjs")
                || script_lower.contains("@openai/codex")
            {
                return Ok(());
            }
        }
    }

    Err(format!(
        "Process PID {pid} ({name}) is not a recognized stoppable coding agent CLI worker"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_codex_cli_binary_and_node_wrapper() {
        assert!(validate_stoppable_agent_process(
            12345,
            "codex",
            Some("/Users/dev/.local/bin/codex"),
            &["codex".to_string(), "--full-auto".to_string()]
        )
        .is_ok());

        assert!(validate_stoppable_agent_process(
            12346,
            "codex-aarch64-apple-darwin",
            Some("/opt/homebrew/lib/node_modules/@openai/codex/bin/codex-aarch64-apple-darwin"),
            &["codex-aarch64-apple-darwin".to_string()]
        )
        .is_ok());

        assert!(validate_stoppable_agent_process(
            12347,
            "node",
            Some("/Users/dev/.local/node/bin/node"),
            &[
                "node".to_string(),
                "/Users/dev/.local/lib/node_modules/@openai/codex/bin/codex.js".to_string()
            ]
        )
        .is_ok());
    }

    #[test]
    fn rejects_desktop_hosts_system_daemons_and_self() {
        assert!(validate_stoppable_agent_process(
            200,
            "Antigravity",
            Some("/Applications/Antigravity.app/Contents/MacOS/Antigravity"),
            &["/Applications/Antigravity.app/Contents/MacOS/Antigravity".to_string()]
        )
        .is_err());

        assert!(validate_stoppable_agent_process(
            201,
            "Codex",
            Some("/Applications/Codex.app/Contents/MacOS/Codex"),
            &["/Applications/Codex.app/Contents/MacOS/Codex".to_string()]
        )
        .is_err());

        assert!(validate_stoppable_agent_process(
            202,
            "WindowServer",
            Some("/System/Library/PrivateFrameworks/SkyLight.framework/Resources/WindowServer"),
            &["WindowServer".to_string()]
        )
        .is_err());

        assert!(validate_stoppable_agent_process(
            203,
            "systemd",
            Some("/lib/systemd/systemd"),
            &["/lib/systemd/systemd".to_string()]
        )
        .is_err());

        assert!(validate_stoppable_agent_process(
            204,
            "agent-hub",
            Some("/Applications/Agent Hub.app/Contents/MacOS/agent-hub"),
            &["agent-hub".to_string()]
        )
        .is_err());

        assert!(validate_stoppable_agent_process(
            205,
            "node",
            Some("/usr/bin/node"),
            &["node".to_string(), "server.js".to_string()]
        )
        .is_err());
    }

    #[test]
    fn rejects_ide_extension_and_background_codex_servers() {
        // IDE extension embedded codex app-server (observed live in VSCode/CodeBuddy extensions)
        assert!(validate_stoppable_agent_process(
            301,
            "codex",
            Some("/Users/dev/.codebuddycn/extensions/openai.chatgpt-0.5.0/bin/macos-aarch64/codex"),
            &[
                "/Users/dev/.codebuddycn/extensions/openai.chatgpt-0.5.0/bin/macos-aarch64/codex"
                    .to_string(),
                "app-server".to_string(),
            ]
        )
        .is_err());

        // Extension binary even without app-server flag
        assert!(validate_stoppable_agent_process(
            302,
            "codex",
            Some("/Users/dev/.vscode/extensions/openai.chatgpt-1.0.0/bin/codex"),
            &["codex".to_string()]
        )
        .is_err());

        // Background app-server / exec-server daemons
        assert!(validate_stoppable_agent_process(
            303,
            "codex",
            Some("/Users/dev/.local/bin/codex"),
            &["codex".to_string(), "app-server".to_string()]
        )
        .is_err());

        assert!(validate_stoppable_agent_process(
            304,
            "codex",
            Some("/Users/dev/.local/bin/codex"),
            &["codex".to_string(), "exec-server".to_string()]
        )
        .is_err());
    }

    #[test]
    fn allows_windows_codex_workers_and_rejects_windows_protected_processes() {
        assert!(validate_stoppable_agent_process(
            500,
            "codex.exe",
            Some(r"C:\Users\dev\AppData\Roaming\npm\codex.exe"),
            &[r"C:\Users\dev\AppData\Roaming\npm\codex.exe".to_string()],
        )
        .is_ok());

        assert!(validate_stoppable_agent_process(
            501,
            "codex-x86_64-pc-windows-msvc.exe",
            Some(r"C:\Users\dev\AppData\Roaming\npm\node_modules\@openai\codex\bin\codex-x86_64-pc-windows-msvc.exe"),
            &["codex-x86_64-pc-windows-msvc.exe".to_string()],
        )
        .is_ok());

        assert!(validate_stoppable_agent_process(
            502,
            "node.exe",
            Some(r"C:\Program Files\nodejs\node.exe"),
            &[
                r"C:\Program Files\nodejs\node.exe".to_string(),
                r"C:\Users\dev\AppData\Roaming\npm\node_modules\@openai\codex\bin\codex.js".to_string(),
            ],
        )
        .is_ok());

        // Windows IDE extension with backslashes must be rejected
        assert!(validate_stoppable_agent_process(
            510,
            "codex.exe",
            Some(r"C:\Users\dev\.vscode\extensions\openai.chatgpt-1.0\bin\codex.exe"),
            &[r"C:\Users\dev\.vscode\extensions\openai.chatgpt-1.0\bin\codex.exe".to_string()],
        )
        .is_err());

        // Windows protected system and desktop processes must be rejected
        for protected in [
            "explorer.exe",
            "svchost.exe",
            "csrss.exe",
            "wininit.exe",
            "lsass.exe",
            "services.exe",
            "agent-hub.exe",
            "agent-hub-cli.exe",
            "Antigravity.exe",
            "ChatGPT.exe",
            "Gemini.exe",
        ] {
            assert!(
                validate_stoppable_agent_process(520, protected, None, &[protected.to_string()])
                    .is_err(),
                "{protected} should be rejected"
            );
        }
    }

    #[test]
    fn stop_session_rejects_low_and_self_pids() {
        assert!(stop_session(0).is_err());
        assert!(stop_session(1).is_err());
        assert!(stop_session(std::process::id()).is_err());
    }
}
