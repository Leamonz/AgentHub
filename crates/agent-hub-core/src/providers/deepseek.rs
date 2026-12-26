//! DeepSeek API balance provider (`GET https://api.deepseek.com/user/balance`).

use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::{SecondsFormat, Utc};
use serde::Deserialize;

use crate::models::{
    AgentQuotaSummary, ApiBalance, QuotaKind, QuotaStatus, AGENT_DEEPSEEK,
};
use crate::providers::cache::{self, CachedDeepSeekEntry, DEEPSEEK_CACHE_TTL_SECS};

const DEEPSEEK_BALANCE_URL: &str = "https://api.deepseek.com/user/balance";
const REQUEST_TIMEOUT_SECS: u64 = 10;
const DEEPSEEK_CACHE_TTL: Duration = Duration::from_secs(DEEPSEEK_CACHE_TTL_SECS as u64);

static DEEPSEEK_BALANCE_CACHE: Mutex<Option<CachedDeepSeekBalance>> = Mutex::new(None);

#[derive(Debug, Clone)]
struct CachedDeepSeekBalance {
    fetched_at: Instant,
    key_fingerprint: String,
    summary: AgentQuotaSummary,
}

#[derive(Debug, Deserialize)]
pub(crate) struct DeepSeekBalanceResponse {
    pub is_available: bool,
    #[serde(default)]
    pub balance_infos: Vec<DeepSeekBalanceInfo>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct DeepSeekBalanceInfo {
    pub currency: String,
    pub total_balance: String,
    pub granted_balance: String,
    pub topped_up_balance: String,
}

/// Resolve the DeepSeek API key from config (preferred) or `DEEPSEEK_API_KEY` env var.
fn resolve_api_key(configured_key: Option<&str>) -> Option<String> {
    if let Some(k) = configured_key.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(k.to_string());
    }
    std::env::var("DEEPSEEK_API_KEY")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Select the preferred balance entry (`CNY` first, otherwise the first available entry).
pub(crate) fn select_api_balance(resp: &DeepSeekBalanceResponse) -> Option<ApiBalance> {
    let chosen = resp
        .balance_infos
        .iter()
        .find(|info| info.currency.eq_ignore_ascii_case("CNY"))
        .or_else(|| resp.balance_infos.first())?;

    Some(ApiBalance {
        is_available: resp.is_available,
        currency: chosen.currency.clone(),
        total_balance: chosen.total_balance.clone(),
        topped_up_balance: chosen.topped_up_balance.clone(),
        granted_balance: chosen.granted_balance.clone(),
    })
}

/// Parse raw JSON body from DeepSeek `/user/balance` into `Option<ApiBalance>`.
pub(crate) fn parse_balance_json(body: &str) -> Result<(bool, Option<ApiBalance>), serde_json::Error> {
    let parsed: DeepSeekBalanceResponse = serde_json::from_str(body)?;
    let balance = select_api_balance(&parsed);
    Ok((parsed.is_available, balance))
}

fn check_deepseek_cache(
    key_fingerprint: &str,
    force_refresh: bool,
    cache_path: &Path,
) -> Option<AgentQuotaSummary> {
    if force_refresh {
        return None;
    }

    // L1 in-memory cache
    {
        let guard = DEEPSEEK_BALANCE_CACHE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(ref entry) = *guard {
            if entry.key_fingerprint == key_fingerprint
                && entry.fetched_at.elapsed() < DEEPSEEK_CACHE_TTL
            {
                return Some(entry.summary.clone());
            }
        }
    }

    // L2 disk cache
    let now_unix = Utc::now().timestamp();
    if let Some(disk_entry) =
        cache::read_deepseek_if_fresh_from(cache_path, key_fingerprint, now_unix)
    {
        let age_secs = now_unix
            .saturating_sub(disk_entry.fetched_at_unix_secs)
            .max(0) as u64;
        let fetched_at = Instant::now()
            .checked_sub(Duration::from_secs(age_secs))
            .unwrap_or_else(Instant::now);

        let mut guard = DEEPSEEK_BALANCE_CACHE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guard = Some(CachedDeepSeekBalance {
            fetched_at,
            key_fingerprint: key_fingerprint.to_string(),
            summary: disk_entry.summary.clone(),
        });

        return Some(disk_entry.summary);
    }

    None
}

fn store_deepseek_cache(key_fingerprint: &str, summary: &AgentQuotaSummary, cache_path: &Path) {
    if summary.status != QuotaStatus::Ok {
        return;
    }

    {
        let mut guard = DEEPSEEK_BALANCE_CACHE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guard = Some(CachedDeepSeekBalance {
            fetched_at: Instant::now(),
            key_fingerprint: key_fingerprint.to_string(),
            summary: summary.clone(),
        });
    }

    let _ = cache::write_deepseek_to(
        cache_path,
        CachedDeepSeekEntry {
            fetched_at_unix_secs: Utc::now().timestamp(),
            key_fingerprint: key_fingerprint.to_string(),
            summary: summary.clone(),
        },
    );
}

/// Fetch DeepSeek API balance asynchronously using L1/L2 TTL caching (60s).
/// Backwards-compatible wrapper with `force_refresh = false`.
pub async fn collect_deepseek(configured_key: Option<&str>) -> AgentQuotaSummary {
    collect_deepseek_with_refresh(configured_key, false).await
}

/// Fetch DeepSeek API balance asynchronously. Never leaks API keys in error messages or logs.
///
/// When `force_refresh` is `false`, returns cached `QuotaStatus::Ok` results from L1 memory
/// or disk L2 cache within the 60s TTL. Errors and timeouts are never cached.
pub async fn collect_deepseek_with_refresh(
    configured_key: Option<&str>,
    force_refresh: bool,
) -> AgentQuotaSummary {
    let cache_path = cache::cache_file_path();
    collect_deepseek_with_cache_path(configured_key, force_refresh, &cache_path).await
}

async fn collect_deepseek_with_cache_path(
    configured_key: Option<&str>,
    force_refresh: bool,
    cache_path: &Path,
) -> AgentQuotaSummary {
    let now = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);

    let Some(api_key) = resolve_api_key(configured_key) else {
        return AgentQuotaSummary {
            agent_id: AGENT_DEEPSEEK.to_string(),
            display_name: "DeepSeek API".to_string(),
            kind: QuotaKind::ApiBalance,
            plan_name: Some("Pay-as-you-go".to_string()),
            status: QuotaStatus::Unconfigured,
            status_message: Some("请在设置中配置 DeepSeek API Key".to_string()),
            windows: Vec::new(),
            balance: None,
            activity: None,
            updated_at: now,
        };
    };

    let key_fp = cache::fingerprint_secret(&api_key);
    if let Some(cached) = check_deepseek_cache(&key_fp, force_refresh, cache_path) {
        return cached;
    }

    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
        .build()
    {
        Ok(c) => c,
        Err(_) => {
            return error_summary(now, "初始化 HTTP 客户端失败");
        }
    };

    let response = match client
        .get(DEEPSEEK_BALANCE_URL)
        .bearer_auth(&api_key)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
    {
        Ok(resp) => resp,
        Err(err) => {
            let msg = if err.is_timeout() {
                "DeepSeek API 请求超时（10s）"
            } else if err.is_connect() {
                "无法连接到 DeepSeek API，请检查网络"
            } else {
                "DeepSeek API 请求失败"
            };
            return error_summary(now, msg);
        }
    };

    let status_code = response.status();
    if !status_code.is_success() {
        let msg = match status_code.as_u16() {
            401 | 403 => "DeepSeek API Key 无效或无访问权限".to_string(),
            429 => "DeepSeek API 请求过于频繁 (HTTP 429)".to_string(),
            code => format!("DeepSeek API 返回异常状态 (HTTP {code})"),
        };
        return error_summary(now, &msg);
    }

    let body = match response.text().await {
        Ok(text) => text,
        Err(_) => return error_summary(now, "读取 DeepSeek API 响应内容失败"),
    };

    match parse_balance_json(&body) {
        Ok((is_available, Some(balance))) => {
            let summary = AgentQuotaSummary {
                agent_id: AGENT_DEEPSEEK.to_string(),
                display_name: "DeepSeek API".to_string(),
                kind: QuotaKind::ApiBalance,
                plan_name: Some("Pay-as-you-go".to_string()),
                status: QuotaStatus::Ok,
                status_message: if is_available {
                    None
                } else {
                    Some("账户当前不可用或余额不足".to_string())
                },
                windows: Vec::new(),
                balance: Some(balance),
                activity: None,
                updated_at: now,
            };
            store_deepseek_cache(&key_fp, &summary, cache_path);
            summary
        }
        Ok((_is_available, None)) => AgentQuotaSummary {
            agent_id: AGENT_DEEPSEEK.to_string(),
            display_name: "DeepSeek API".to_string(),
            kind: QuotaKind::ApiBalance,
            plan_name: Some("Pay-as-you-go".to_string()),
            status: QuotaStatus::Unavailable,
            status_message: Some("DeepSeek 账户暂无余额明细".to_string()),
            windows: Vec::new(),
            balance: None,
            activity: None,
            updated_at: now,
        },
        Err(_) => error_summary(now, "解析 DeepSeek API 余额数据失败"),
    }
}

fn error_summary(updated_at: String, message: &str) -> AgentQuotaSummary {
    AgentQuotaSummary {
        agent_id: AGENT_DEEPSEEK.to_string(),
        display_name: "DeepSeek API".to_string(),
        kind: QuotaKind::ApiBalance,
        plan_name: Some("Pay-as-you-go".to_string()),
        status: QuotaStatus::Error,
        status_message: Some(message.to_string()),
        windows: Vec::new(),
        balance: None,
        activity: None,
        updated_at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_cny_over_other_currencies() {
        let json = r#"{
            "is_available": true,
            "balance_infos": [
                {
                    "currency": "USD",
                    "total_balance": "12.34",
                    "granted_balance": "0.00",
                    "topped_up_balance": "12.34"
                },
                {
                    "currency": "CNY",
                    "total_balance": "88.50",
                    "granted_balance": "10.00",
                    "topped_up_balance": "78.50"
                }
            ]
        }"#;

        let (avail, bal) = parse_balance_json(json).expect("should parse balance json");
        assert!(avail);
        let bal = bal.expect("should select CNY balance");
        assert!(bal.is_available);
        assert_eq!(bal.currency, "CNY");
        assert_eq!(bal.total_balance, "88.50");
        assert_eq!(bal.granted_balance, "10.00");
        assert_eq!(bal.topped_up_balance, "78.50");
    }

    #[test]
    fn falls_back_to_first_currency_when_no_cny() {
        let json = r#"{
            "is_available": true,
            "balance_infos": [
                {
                    "currency": "USD",
                    "total_balance": "5.00",
                    "granted_balance": "1.00",
                    "topped_up_balance": "4.00"
                }
            ]
        }"#;

        let (_, bal) = parse_balance_json(json).expect("should parse balance json");
        let bal = bal.expect("should fall back to USD");
        assert_eq!(bal.currency, "USD");
        assert_eq!(bal.total_balance, "5.00");
    }

    #[test]
    fn handles_empty_balance_infos() {
        let json = r#"{
            "is_available": false,
            "balance_infos": []
        }"#;

        let (avail, bal) = parse_balance_json(json).expect("should parse empty balance_infos");
        assert!(!avail);
        assert!(bal.is_none());
    }

    #[test]
    fn deepseek_l2_cache_hit_populates_l1_and_never_caches_errors() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let cache_path = std::env::temp_dir()
            .join(format!("agent-hub-ds-cache-{nanos}"))
            .join("quota-cache.json");

        let api_key = "sk-deepseek-unit-test-l2-key";
        let fp = cache::fingerprint_secret(api_key);
        let ok_summary = AgentQuotaSummary {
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
                total_balance: "99.00".to_string(),
                topped_up_balance: "99.00".to_string(),
                granted_balance: "0.00".to_string(),
            }),
            activity: None,
            updated_at: "2026-12-23T11:59:00Z".to_string(),
        };

        // Ensure error summary is never persisted.
        let err = error_summary("2026-12-23T12:00:00Z".to_string(), "timeout");
        store_deepseek_cache(&fp, &err, &cache_path);
        assert!(!cache_path.exists());

        // Clear L1 and seed L2 directly.
        {
            let mut guard = DEEPSEEK_BALANCE_CACHE.lock().unwrap_or_else(|e| e.into_inner());
            *guard = None;
        }
        cache::write_deepseek_to(
            &cache_path,
            CachedDeepSeekEntry {
                fetched_at_unix_secs: Utc::now().timestamp(),
                key_fingerprint: fp.clone(),
                summary: ok_summary.clone(),
            },
        )
        .unwrap();

        let hit = check_deepseek_cache(&fp, false, &cache_path).expect("L2 cache should hit");
        assert_eq!(hit.updated_at, "2026-12-23T11:59:00Z");
        assert_eq!(hit.balance.unwrap().total_balance, "99.00");

        // Bypass on force_refresh
        assert!(check_deepseek_cache(&fp, true, &cache_path).is_none());

        // Clean up L1 and temp file
        {
            let mut guard = DEEPSEEK_BALANCE_CACHE.lock().unwrap_or_else(|e| e.into_inner());
            *guard = None;
        }
        let _ = std::fs::remove_dir_all(cache_path.parent().unwrap());
    }
}
