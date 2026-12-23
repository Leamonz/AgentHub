//! DeepSeek API balance provider (`GET https://api.deepseek.com/user/balance`).

use std::time::Duration;

use chrono::{SecondsFormat, Utc};
use serde::Deserialize;

use crate::models::{
    AgentQuotaSummary, ApiBalance, QuotaKind, QuotaStatus, AGENT_DEEPSEEK,
};

const DEEPSEEK_BALANCE_URL: &str = "https://api.deepseek.com/user/balance";
const REQUEST_TIMEOUT_SECS: u64 = 10;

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

/// Fetch DeepSeek API balance asynchronously. Never leaks API keys in error messages or logs.
pub async fn collect_deepseek(configured_key: Option<&str>) -> AgentQuotaSummary {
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
        Ok((is_available, Some(balance))) => AgentQuotaSummary {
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
        },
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
}
