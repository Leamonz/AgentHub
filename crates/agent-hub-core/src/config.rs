//! Persistent application settings stored under the user config directory.
//!
//! Settings are persisted as JSON at `<config_dir>/agent-hub/config.json` with
//! restrictive Unix permissions (`0o700` directory, `0o600` file) because the file
//! may store the user's DeepSeek API key.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::models::{AppSettings, UpdateSettingsPayload};
use crate::providers::ProviderConfig;

pub const DEFAULT_REFRESH_INTERVAL_SECS: u64 = 15;
pub const MIN_REFRESH_INTERVAL_SECS: u64 = 5;
pub const MAX_REFRESH_INTERVAL_SECS: u64 = 3600;

fn default_refresh_interval_secs() -> u64 {
    DEFAULT_REFRESH_INTERVAL_SECS
}

fn default_codex_home() -> String {
    expand_tilde("~/.codex").to_string_lossy().into_owned()
}

fn default_antigravity_home() -> String {
    expand_tilde("~/.gemini/antigravity")
        .to_string_lossy()
        .into_owned()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredConfig {
    #[serde(default)]
    pub deepseek_api_key: Option<String>,
    #[serde(default = "default_refresh_interval_secs")]
    pub refresh_interval_secs: u64,
    #[serde(default = "default_codex_home")]
    pub codex_home: String,
    #[serde(default = "default_antigravity_home")]
    pub antigravity_home: String,
}

impl Default for StoredConfig {
    fn default() -> Self {
        Self {
            deepseek_api_key: None,
            refresh_interval_secs: DEFAULT_REFRESH_INTERVAL_SECS,
            codex_home: default_codex_home(),
            antigravity_home: default_antigravity_home(),
        }
    }
}

impl StoredConfig {
    /// Normalize persisted values (clamp refresh interval, sanitize empty fields).
    pub fn normalize(&mut self) {
        self.deepseek_api_key = self
            .deepseek_api_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);

        self.refresh_interval_secs = self
            .refresh_interval_secs
            .clamp(MIN_REFRESH_INTERVAL_SECS, MAX_REFRESH_INTERVAL_SECS);

        let codex_trimmed = self.codex_home.trim();
        if codex_trimmed.is_empty() {
            self.codex_home = default_codex_home();
        } else {
            self.codex_home = codex_trimmed.to_string();
        }

        let agy_trimmed = self.antigravity_home.trim();
        if agy_trimmed.is_empty() {
            self.antigravity_home = default_antigravity_home();
        } else {
            self.antigravity_home = agy_trimmed.to_string();
        }
    }

    /// Apply a partial settings update payload in-place.
    ///
    /// - `deepseek_api_key: None` preserves the current key.
    /// - `deepseek_api_key: Some("")` (or whitespace) clears the stored key.
    /// - `refresh_interval_secs` is clamped to `5..=3600`.
    pub fn apply_update(&mut self, payload: UpdateSettingsPayload) {
        if let Some(key) = payload.deepseek_api_key {
            let trimmed = key.trim();
            self.deepseek_api_key = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            };
        }

        if let Some(secs) = payload.refresh_interval_secs {
            self.refresh_interval_secs =
                secs.clamp(MIN_REFRESH_INTERVAL_SECS, MAX_REFRESH_INTERVAL_SECS);
        }

        if let Some(codex_home) = payload.codex_home {
            let trimmed = codex_home.trim();
            if !trimmed.is_empty() {
                self.codex_home = trimmed.to_string();
            }
        }

        if let Some(antigravity_home) = payload.antigravity_home {
            let trimmed = antigravity_home.trim();
            if !trimmed.is_empty() {
                self.antigravity_home = trimmed.to_string();
            }
        }

        self.normalize();
    }

    /// Convert to frontend-safe `AppSettings`. NEVER exposes the raw API key.
    pub fn to_app_settings(&self) -> AppSettings {
        let key = self
            .deepseek_api_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        AppSettings {
            deepseek_api_key_configured: key.is_some(),
            deepseek_api_key_masked: key.map(mask_secret),
            refresh_interval_secs: self
                .refresh_interval_secs
                .clamp(MIN_REFRESH_INTERVAL_SECS, MAX_REFRESH_INTERVAL_SECS),
            codex_home: self.codex_home.clone(),
            antigravity_home: self.antigravity_home.clone(),
        }
    }

    /// Convert to `ProviderConfig`, expanding leading `~/` paths cleanly.
    pub fn to_provider_config(&self) -> ProviderConfig {
        let deepseek_api_key = self
            .deepseek_api_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);

        ProviderConfig {
            codex_home: expand_tilde(&self.codex_home),
            antigravity_home: expand_tilde(&self.antigravity_home),
            deepseek_api_key,
        }
    }
}

/// Mask a secret key so it can be safely displayed in the UI (e.g. `sk-****1234`).
pub fn mask_secret(secret: &str) -> String {
    let trimmed = secret.trim();
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= 8 {
        return "****".to_string();
    }
    let prefix: String = chars[..3].iter().collect();
    let suffix: String = chars[chars.len() - 4..].iter().collect();
    format!("{prefix}****{suffix}")
}

/// Expand a leading `~` or `~/` (and `~\` on Windows) against the current user's home directory.
pub fn expand_tilde(path: &str) -> PathBuf {
    expand_tilde_with_home(path, dirs::home_dir().as_deref())
}

fn expand_tilde_with_home(path: &str, home: Option<&Path>) -> PathBuf {
    let trimmed = path.trim();
    if let Some(home_dir) = home {
        if trimmed == "~" {
            return home_dir.to_path_buf();
        }
        if let Some(rest) = trimmed.strip_prefix("~/") {
            return home_dir.join(rest);
        }
        #[cfg(windows)]
        if let Some(rest) = trimmed.strip_prefix("~\\") {
            return home_dir.join(rest);
        }
    }
    PathBuf::from(trimmed)
}

/// Resolve the canonical config file path:
/// `dirs::config_dir().unwrap_or_else(|| home/.config).join("agent-hub/config.json")`.
pub fn config_file_path() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".config")
    });
    base.join("agent-hub").join("config.json")
}

/// Load persisted config from the default path, returning defaults if the file does not exist.
pub fn load_config() -> Result<StoredConfig, String> {
    load_config_from(&config_file_path())
}

/// Persist config to the default path with restrictive permissions on Unix.
pub fn save_config(cfg: &StoredConfig) -> Result<(), String> {
    save_config_to(&config_file_path(), cfg)
}

pub fn load_config_from(path: &Path) -> Result<StoredConfig, String> {
    if !path.exists() {
        return Ok(StoredConfig::default());
    }
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("Failed to read config file {}: {e}", path.display()))?;
    let mut cfg: StoredConfig = serde_json::from_str(&raw)
        .map_err(|e| format!("Failed to parse config file {}: {e}", path.display()))?;
    cfg.normalize();
    Ok(cfg)
}

static TMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Atomically persist raw bytes to `path` with optional restrictive Unix permissions (`0o700` dir, `0o600` file).
///
/// On Windows, uses a backup-swap pattern because `fs::rename` fails when the destination exists.
pub(crate) fn atomic_write_bytes(
    path: &Path,
    bytes: &[u8],
    restrictive_unix_perms: bool,
) -> Result<(), String> {
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        Some(_) => Path::new("."),
        None => {
            return Err(format!(
                "Invalid path without parent directory: {}",
                path.display()
            ))
        }
    };

    fs::create_dir_all(parent)
        .map_err(|e| format!("Failed to create directory {}: {e}", parent.display()))?;

    #[cfg(unix)]
    if restrictive_unix_perms {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(parent, fs::Permissions::from_mode(0o700)).map_err(|e| {
            format!(
                "Failed to set permissions on directory {}: {e}",
                parent.display()
            )
        })?;
    }

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let seq = TMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let tmp_path = parent.join(format!(".{file_name}.tmp.{pid}.{seq}"));

    {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);

        #[cfg(unix)]
        if restrictive_unix_perms {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }

        let mut file = opts.open(&tmp_path).map_err(|e| {
            format!(
                "Failed to create temporary file {}: {e}",
                tmp_path.display()
            )
        })?;

        if let Err(e) = file.write_all(bytes) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!(
                "Failed to write temporary file {}: {e}",
                tmp_path.display()
            ));
        }
        if let Err(e) = file.sync_all() {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!(
                "Failed to sync temporary file {}: {e}",
                tmp_path.display()
            ));
        }
    }

    #[cfg(unix)]
    if restrictive_unix_perms {
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) = fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600)) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!(
                "Failed to set permissions on temporary file {}: {e}",
                tmp_path.display()
            ));
        }
    }

    #[cfg(windows)]
    {
        if path.exists() {
            let bak_path = parent.join(format!(".{file_name}.bak.{pid}.{seq}"));
            let _ = fs::remove_file(&bak_path);
            if let Err(e) = fs::rename(path, &bak_path) {
                let _ = fs::remove_file(&tmp_path);
                return Err(format!(
                    "Failed to back up existing file {}: {e}",
                    path.display()
                ));
            }
            if let Err(e) = fs::rename(&tmp_path, path) {
                let _ = fs::rename(&bak_path, path);
                let _ = fs::remove_file(&tmp_path);
                return Err(format!("Failed to persist file {}: {e}", path.display()));
            }
            let _ = fs::remove_file(&bak_path);
        } else if let Err(e) = fs::rename(&tmp_path, path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("Failed to persist file {}: {e}", path.display()));
        }
    }

    #[cfg(not(windows))]
    {
        fs::rename(&tmp_path, path).map_err(|e| {
            let _ = fs::remove_file(&tmp_path);
            format!("Failed to persist file {}: {e}", path.display())
        })?;
    }

    #[cfg(unix)]
    if restrictive_unix_perms {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(|e| {
            format!("Failed to set permissions on file {}: {e}", path.display())
        })?;
    }

    Ok(())
}

pub fn save_config_to(path: &Path, cfg: &StoredConfig) -> Result<(), String> {
    let mut normalized = cfg.clone();
    normalized.normalize();

    let serialized = serde_json::to_string_pretty(&normalized)
        .map_err(|e| format!("Failed to serialize config: {e}"))?;

    atomic_write_bytes(path, serialized.as_bytes(), true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_secret_hides_middle_and_short_keys() {
        assert_eq!(mask_secret("sk-1234567890abcd"), "sk-****abcd");
        assert_eq!(mask_secret("  sk-abcdefgh1234  "), "sk-****1234");
        assert_eq!(mask_secret("12345678"), "****");
        assert_eq!(mask_secret("short"), "****");
        assert_eq!(mask_secret(""), "****");
    }

    #[test]
    fn expand_tilde_handles_home_and_non_tilde_paths() {
        let fake_home = Path::new("/Users/tester");
        assert_eq!(
            expand_tilde_with_home("~", Some(fake_home)),
            PathBuf::from("/Users/tester")
        );
        assert_eq!(
            expand_tilde_with_home("~/.codex", Some(fake_home)),
            PathBuf::from("/Users/tester/.codex")
        );
        assert_eq!(
            expand_tilde_with_home("  ~/.gemini/antigravity  ", Some(fake_home)),
            PathBuf::from("/Users/tester/.gemini/antigravity")
        );
        assert_eq!(
            expand_tilde_with_home("/opt/custom/codex", Some(fake_home)),
            PathBuf::from("/opt/custom/codex")
        );
        // Do not expand `~otheruser/...`
        assert_eq!(
            expand_tilde_with_home("~other/.codex", Some(fake_home)),
            PathBuf::from("~other/.codex")
        );
    }

    #[test]
    fn apply_update_preserves_key_on_none_and_clears_on_empty_string() {
        let mut cfg = StoredConfig {
            deepseek_api_key: Some("sk-secret-key-9876".to_string()),
            refresh_interval_secs: 15,
            codex_home: "~/.codex".to_string(),
            antigravity_home: "~/.gemini/antigravity".to_string(),
        };

        // None preserves existing key
        cfg.apply_update(UpdateSettingsPayload {
            deepseek_api_key: None,
            refresh_interval_secs: Some(30),
            codex_home: None,
            antigravity_home: None,
        });
        assert_eq!(cfg.deepseek_api_key.as_deref(), Some("sk-secret-key-9876"));
        assert_eq!(cfg.refresh_interval_secs, 30);

        let settings = cfg.to_app_settings();
        assert!(settings.deepseek_api_key_configured);
        assert_eq!(
            settings.deepseek_api_key_masked.as_deref(),
            Some("sk-****9876")
        );
        assert_ne!(
            settings.deepseek_api_key_masked.as_deref(),
            Some("sk-secret-key-9876")
        );

        // Some("") clears the key
        cfg.apply_update(UpdateSettingsPayload {
            deepseek_api_key: Some(String::new()),
            refresh_interval_secs: None,
            codex_home: None,
            antigravity_home: None,
        });
        assert_eq!(cfg.deepseek_api_key, None);
        let cleared = cfg.to_app_settings();
        assert!(!cleared.deepseek_api_key_configured);
        assert_eq!(cleared.deepseek_api_key_masked, None);

        // Some("   ") also clears the key
        cfg.deepseek_api_key = Some("sk-another-key-4321".to_string());
        cfg.apply_update(UpdateSettingsPayload {
            deepseek_api_key: Some("   ".to_string()),
            refresh_interval_secs: Some(1), // clamped to 5
            codex_home: None,
            antigravity_home: None,
        });
        assert_eq!(cfg.deepseek_api_key, None);
        assert_eq!(cfg.refresh_interval_secs, MIN_REFRESH_INTERVAL_SECS);

        // Clamp upper bound
        cfg.apply_update(UpdateSettingsPayload {
            refresh_interval_secs: Some(99_999),
            ..Default::default()
        });
        assert_eq!(cfg.refresh_interval_secs, MAX_REFRESH_INTERVAL_SECS);
    }

    #[test]
    fn to_provider_config_expands_tilde_paths() {
        let cfg = StoredConfig {
            deepseek_api_key: Some("  sk-test-12345678  ".to_string()),
            refresh_interval_secs: 20,
            codex_home: "~/.codex".to_string(),
            antigravity_home: "~/.gemini/antigravity".to_string(),
        };
        let provider_cfg = cfg.to_provider_config();
        if let Some(home) = dirs::home_dir() {
            assert_eq!(provider_cfg.codex_home, home.join(".codex"));
            assert_eq!(
                provider_cfg.antigravity_home,
                home.join(".gemini/antigravity")
            );
        }
        assert_eq!(
            provider_cfg.deepseek_api_key.as_deref(),
            Some("sk-test-12345678")
        );
    }

    #[test]
    fn save_and_load_roundtrip_with_unix_permissions() {
        let unique = format!(
            "agent-hub-config-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let dir = std::env::temp_dir().join(unique).join("agent-hub");
        let file = dir.join("config.json");

        let cfg = StoredConfig {
            deepseek_api_key: Some("sk-roundtrip-5678".to_string()),
            refresh_interval_secs: 45,
            codex_home: "/tmp/codex".to_string(),
            antigravity_home: "/tmp/agy".to_string(),
        };

        save_config_to(&file, &cfg).expect("save_config_to should succeed");
        let loaded = load_config_from(&file).expect("load_config_from should succeed");
        assert_eq!(loaded, cfg);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir_mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
            let file_mode = fs::metadata(&file).unwrap().permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700);
            assert_eq!(file_mode, 0o600);
        }

        let _ = fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn atomic_write_bytes_overwrites_existing_file_and_sets_unix_perms() {
        let unique = format!(
            "agent-hub-atomic-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let dir = std::env::temp_dir().join(unique).join("nested");
        let file = dir.join("data.json");

        atomic_write_bytes(&file, br#"{"v":1}"#, true).expect("initial write should succeed");
        assert_eq!(fs::read(&file).unwrap(), br#"{"v":1}"#);

        atomic_write_bytes(&file, br#"{"v":2,"extra":true}"#, true)
            .expect("overwrite should succeed");
        assert_eq!(fs::read(&file).unwrap(), br#"{"v":2,"extra":true}"#);

        // No leftover temp or backup files.
        let entries: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["data.json".to_string()]);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir_mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
            let file_mode = fs::metadata(&file).unwrap().permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700);
            assert_eq!(file_mode, 0o600);
        }

        let _ = fs::remove_dir_all(dir.parent().unwrap());
    }
}
