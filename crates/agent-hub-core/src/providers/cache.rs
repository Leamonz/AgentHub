//! Disk-backed L2 TTL quota cache stored at `<cache_dir>/agent-hub/quota-cache.json`.
//!
//! Only successful live quota responses are persisted; transient errors and timeouts
//! are never written to disk, and raw API keys are never stored (only non-reversible
//! FNV-1a 64-bit hex fingerprints).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::config::atomic_write_bytes;
use crate::models::{AgentQuotaSummary, QuotaWindow};

pub const CODEX_CACHE_TTL_SECS: i64 = 120;
pub const ANTIGRAVITY_CACHE_TTL_SECS: i64 = 120;
pub const DEEPSEEK_CACHE_TTL_SECS: i64 = 60;

/// Serializes read-modify-write updates to the cache file within the current process
/// so concurrent provider refreshes do not clobber each other's entries.
static CACHE_IO_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DiskQuotaCache {
    #[serde(default)]
    pub codex: Option<CachedCodexEntry>,
    #[serde(default)]
    pub antigravity: Option<CachedAntigravityEntry>,
    #[serde(default)]
    pub deepseek: Option<CachedDeepSeekEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedCodexEntry {
    pub fetched_at_unix_secs: i64,
    pub codex_home: String,
    pub plan_name: Option<String>,
    pub windows: Vec<QuotaWindow>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedAntigravityEntry {
    pub fetched_at_unix_secs: i64,
    pub windows: Vec<QuotaWindow>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedDeepSeekEntry {
    pub fetched_at_unix_secs: i64,
    pub key_fingerprint: String,
    pub summary: AgentQuotaSummary,
}

/// Resolve the canonical quota cache file path:
/// `dirs::cache_dir().unwrap_or_else(|| home/.cache).join("agent-hub/quota-cache.json")`.
pub fn cache_file_path() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(|| {
            dirs::home_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join(".cache")
        })
        .join("agent-hub")
        .join("quota-cache.json")
}

/// Compute a non-reversible FNV-1a 64-bit hex fingerprint of a trimmed secret.
pub fn fingerprint_secret(secret: &str) -> String {
    const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0100_0000_01b3;

    let mut hash = FNV_OFFSET_BASIS;
    for byte in secret.trim().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    format!("{hash:016x}")
}

/// Load the quota cache from the default path, returning an empty cache on missing or corrupt files.
pub fn load_cache() -> DiskQuotaCache {
    load_cache_from(&cache_file_path())
}

/// Persist the quota cache to the default path using atomic writes and restrictive Unix permissions.
pub fn save_cache(cache: &DiskQuotaCache) -> Result<(), String> {
    save_cache_to(&cache_file_path(), cache)
}

/// Load a quota cache from an explicit file path, returning an empty cache on missing or corrupt files.
pub fn load_cache_from(path: &Path) -> DiskQuotaCache {
    let Ok(raw) = fs::read_to_string(path) else {
        return DiskQuotaCache::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

/// Persist a quota cache to an explicit file path using `atomic_write_bytes(..., true)`.
pub fn save_cache_to(path: &Path, cache: &DiskQuotaCache) -> Result<(), String> {
    let serialized = serde_json::to_vec_pretty(cache)
        .map_err(|e| format!("Failed to serialize quota cache: {e}"))?;
    atomic_write_bytes(path, &serialized, true)
}

pub(crate) fn is_fresh(fetched_at_unix_secs: i64, now_unix_secs: i64, ttl_secs: i64) -> bool {
    let age = now_unix_secs.saturating_sub(fetched_at_unix_secs);
    age >= 0 && age < ttl_secs
}

pub(crate) fn read_codex_if_fresh_from(
    path: &Path,
    codex_home: &str,
    now_unix_secs: i64,
) -> Option<CachedCodexEntry> {
    let cache = load_cache_from(path);
    let entry = cache.codex?;
    if entry.codex_home == codex_home
        && !entry.windows.is_empty()
        && is_fresh(entry.fetched_at_unix_secs, now_unix_secs, CODEX_CACHE_TTL_SECS)
    {
        Some(entry)
    } else {
        None
    }
}

pub(crate) fn write_codex_to(path: &Path, entry: CachedCodexEntry) -> Result<(), String> {
    if entry.windows.is_empty() {
        return Ok(());
    }
    let _guard = CACHE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut cache = load_cache_from(path);
    cache.codex = Some(entry);
    save_cache_to(path, &cache)
}

pub(crate) fn read_antigravity_if_fresh_from(
    path: &Path,
    now_unix_secs: i64,
) -> Option<CachedAntigravityEntry> {
    let cache = load_cache_from(path);
    let entry = cache.antigravity?;
    if !entry.windows.is_empty()
        && is_fresh(
            entry.fetched_at_unix_secs,
            now_unix_secs,
            ANTIGRAVITY_CACHE_TTL_SECS,
        )
    {
        Some(entry)
    } else {
        None
    }
}

pub(crate) fn write_antigravity_to(
    path: &Path,
    entry: CachedAntigravityEntry,
) -> Result<(), String> {
    if entry.windows.is_empty() {
        return Ok(());
    }
    let _guard = CACHE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut cache = load_cache_from(path);
    cache.antigravity = Some(entry);
    save_cache_to(path, &cache)
}

pub(crate) fn read_deepseek_if_fresh_from(
    path: &Path,
    key_fingerprint: &str,
    now_unix_secs: i64,
) -> Option<CachedDeepSeekEntry> {
    let cache = load_cache_from(path);
    let entry = cache.deepseek?;
    if entry.key_fingerprint == key_fingerprint
        && entry.summary.status == crate::models::QuotaStatus::Ok
        && is_fresh(
            entry.fetched_at_unix_secs,
            now_unix_secs,
            DEEPSEEK_CACHE_TTL_SECS,
        )
    {
        Some(entry)
    } else {
        None
    }
}

pub(crate) fn write_deepseek_to(path: &Path, entry: CachedDeepSeekEntry) -> Result<(), String> {
    if entry.summary.status != crate::models::QuotaStatus::Ok {
        return Ok(());
    }
    let _guard = CACHE_IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut cache = load_cache_from(path);
    cache.deepseek = Some(entry);
    save_cache_to(path, &cache)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{ApiBalance, QuotaKind, QuotaStatus, AGENT_DEEPSEEK};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_cache_path(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir()
            .join(format!("agent-hub-cache-{prefix}-{}-{nanos}", std::process::id()))
            .join("quota-cache.json")
    }

    fn sample_window(label: &str, used_percent: f64) -> QuotaWindow {
        QuotaWindow {
            label: label.to_string(),
            used_percent,
            window_minutes: 300,
            resets_at: Some("2026-12-23T15:00:00Z".to_string()),
        }
    }

    #[test]
    fn fingerprint_secret_is_deterministic_trimmed_and_hides_raw_key() {
        let raw_key = "sk-super-secret-deepseek-key-987654";
        let fp1 = fingerprint_secret(raw_key);
        let fp2 = fingerprint_secret(&format!("  {raw_key}  "));
        let fp3 = fingerprint_secret("sk-different-key");

        assert_eq!(fp1, fp2);
        assert_ne!(fp1, fp3);
        assert_eq!(fp1.len(), 16);
        assert!(fp1.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(!fp1.contains("super-secret"));
        assert!(!fp1.contains(raw_key));
        // Known FNV-1a 64-bit empty string test vector
        assert_eq!(fingerprint_secret(""), "cbf29ce484222325");
    }

    #[test]
    fn roundtrips_cache_and_enforces_ttl_and_no_raw_keys() {
        let path = temp_cache_path("roundtrip");
        let now = 1_800_000_000_i64;
        let raw_key = "sk-never-write-this-raw-secret-1234";
        let fp = fingerprint_secret(raw_key);

        let codex_entry = CachedCodexEntry {
            fetched_at_unix_secs: now,
            codex_home: "/tmp/codex".to_string(),
            plan_name: Some("Pro".to_string()),
            windows: vec![sample_window("5h Window", 23.5)],
            updated_at: Some("2026-12-23T12:00:00Z".to_string()),
        };
        let agy_entry = CachedAntigravityEntry {
            fetched_at_unix_secs: now,
            windows: vec![sample_window("Gemini · 5h 窗口", 12.0)],
            updated_at: "2026-12-23T12:00:05Z".to_string(),
        };
        let ds_entry = CachedDeepSeekEntry {
            fetched_at_unix_secs: now,
            key_fingerprint: fp.clone(),
            summary: AgentQuotaSummary {
                agent_id: AGENT_DEEPSEEK.to_string(),
                display_name: "DeepSeek API".to_string(),
                kind: QuotaKind::ApiBalance,
                plan_name: Some("Pay-as-you-go".to_string()),
                status: QuotaStatus::Ok,
                status_message: None,
                windows: Vec::new(),
                balance: Some(ApiBalance {
                    is_available: true,
                    currency: "CNY".to_string(),
                    total_balance: "50.00".to_string(),
                    topped_up_balance: "50.00".to_string(),
                    granted_balance: "0.00".to_string(),
                }),
                activity: None,
                updated_at: "2026-12-23T12:00:10Z".to_string(),
            },
        };

        write_codex_to(&path, codex_entry).expect("write codex cache");
        write_antigravity_to(&path, agy_entry).expect("write agy cache");
        write_deepseek_to(&path, ds_entry).expect("write deepseek cache");

        // Raw API key must never appear anywhere on disk.
        let disk_raw = fs::read_to_string(&path).expect("read raw cache file");
        assert!(!disk_raw.contains(raw_key));
        assert!(disk_raw.contains(&fp));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        // Fresh hits
        let c_hit = read_codex_if_fresh_from(&path, "/tmp/codex", now + 119)
            .expect("codex cache should be fresh at +119s");
        assert_eq!(c_hit.plan_name.as_deref(), Some("Pro"));
        assert_eq!(c_hit.updated_at.as_deref(), Some("2026-12-23T12:00:00Z"));
        assert!(read_codex_if_fresh_from(&path, "/other/codex", now + 10).is_none());
        assert!(read_codex_if_fresh_from(&path, "/tmp/codex", now + 120).is_none());

        let a_hit = read_antigravity_if_fresh_from(&path, now + 119)
            .expect("antigravity cache should be fresh at +119s");
        assert_eq!(a_hit.updated_at, "2026-12-23T12:00:05Z");
        assert!(read_antigravity_if_fresh_from(&path, now + 120).is_none());

        let d_hit = read_deepseek_if_fresh_from(&path, &fp, now + 59)
            .expect("deepseek cache should be fresh at +59s");
        assert_eq!(d_hit.summary.updated_at, "2026-12-23T12:00:10Z");
        assert!(read_deepseek_if_fresh_from(&path, &fp, now + 60).is_none());
        assert!(read_deepseek_if_fresh_from(&path, "0000000000000000", now + 10).is_none());

        // Clock skew (fetched_at in the future) is treated as stale.
        assert!(read_codex_if_fresh_from(&path, "/tmp/codex", now - 5).is_none());

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn refuses_to_persist_non_ok_or_empty_entries() {
        let path = temp_cache_path("skip_errors");
        let now = 1_800_000_000_i64;

        write_codex_to(
            &path,
            CachedCodexEntry {
                fetched_at_unix_secs: now,
                codex_home: "/tmp/codex".to_string(),
                plan_name: None,
                windows: Vec::new(),
                updated_at: None,
            },
        )
        .unwrap();
        write_antigravity_to(
            &path,
            CachedAntigravityEntry {
                fetched_at_unix_secs: now,
                windows: Vec::new(),
                updated_at: "2026-12-23T12:00:00Z".to_string(),
            },
        )
        .unwrap();
        write_deepseek_to(
            &path,
            CachedDeepSeekEntry {
                fetched_at_unix_secs: now,
                key_fingerprint: fingerprint_secret("sk-test"),
                summary: AgentQuotaSummary {
                    agent_id: AGENT_DEEPSEEK.to_string(),
                    display_name: "DeepSeek API".to_string(),
                    kind: QuotaKind::ApiBalance,
                    plan_name: Some("Pay-as-you-go".to_string()),
                    status: QuotaStatus::Error,
                    status_message: Some("timeout".to_string()),
                    windows: Vec::new(),
                    balance: None,
                    activity: None,
                    updated_at: "2026-12-23T12:00:00Z".to_string(),
                },
            },
        )
        .unwrap();

        assert!(!path.exists(), "non-ok or empty entries must not create cache file");
    }

    #[test]
    fn corrupt_cache_file_returns_default_gracefully() {
        let path = temp_cache_path("corrupt");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "{not valid json").unwrap();

        let loaded = load_cache_from(&path);
        assert!(loaded.codex.is_none());
        assert!(loaded.antigravity.is_none());
        assert!(loaded.deepseek.is_none());

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
