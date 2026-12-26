//! Shared IPC data contracts matching `src/types.ts` 1-to-1.
//!
//! Structs serialize with `#[serde(rename_all = "camelCase")]` and enums
//! serialize with `#[serde(rename_all = "snake_case")]`.

use serde::{Deserialize, Serialize};

/// Canonical agent identifier string alias (`"codex"`, `"antigravity"`, `"deepseek"`, ...).
pub type AgentId = String;

pub const AGENT_CODEX: &str = "codex";
pub const AGENT_ANTIGRAVITY: &str = "antigravity";
pub const AGENT_DEEPSEEK: &str = "deepseek";

/// Live execution state of a local agent working session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    Running,
    Idle,
    Error,
}

/// Quota presentation model for an agent/provider card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuotaKind {
    CodingPlan,
    ApiBalance,
    ActivityOnly,
}

/// Health/configuration state of a provider's quota fetch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuotaStatus {
    Ok,
    Unconfigured,
    Error,
    Unavailable,
}

/// A single rolling usage window for subscription / coding plan rate limits.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaWindow {
    pub label: String,
    pub used_percent: f64,
    pub window_minutes: u64,
    pub resets_at: Option<String>,
}

/// Prepaid / pay-as-you-go API balance (e.g. DeepSeek `/user/balance`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiBalance {
    pub is_available: bool,
    pub currency: String,
    pub total_balance: String,
    pub topped_up_balance: String,
    pub granted_balance: String,
}

/// Local activity metrics for agents without a public external quota API.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityStats {
    pub running_sessions: u32,
    pub sessions_today: u32,
    pub sessions_7d: u32,
    pub total_steps: u64,
    pub total_tokens: u64,
}

/// Aggregated quota, balance, or activity summary for one agent/provider.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentQuotaSummary {
    pub agent_id: AgentId,
    pub display_name: String,
    pub kind: QuotaKind,
    pub plan_name: Option<String>,
    pub status: QuotaStatus,
    pub status_message: Option<String>,
    pub windows: Vec<QuotaWindow>,
    pub balance: Option<ApiBalance>,
    pub activity: Option<ActivityStats>,
    pub updated_at: String,
}

/// A local working session discovered from an agent's local DB/logs or live processes.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkingSession {
    pub id: String,
    pub agent_id: AgentId,
    pub agent_name: String,
    pub title: String,
    pub preview: Option<String>,
    pub status: SessionStatus,
    pub cwd: Option<String>,
    pub model: Option<String>,
    pub git_branch: Option<String>,
    pub tokens_used: Option<u64>,
    pub step_count: Option<u64>,
    pub pid: Option<u32>,
    pub updated_at: String,
    pub created_at: Option<String>,
    pub can_stop: bool,
}

/// Full point-in-time snapshot returned by `get_dashboard_snapshot`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardSnapshot {
    pub quotas: Vec<AgentQuotaSummary>,
    pub sessions: Vec<WorkingSession>,
    pub running_count: u32,
    pub collected_at: String,
}

/// Safe, read-only representation of persisted app settings returned to the frontend.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub deepseek_api_key_configured: bool,
    pub deepseek_api_key_masked: Option<String>,
    pub refresh_interval_secs: u64,
    pub codex_home: String,
    pub antigravity_home: String,
}

/// Partial update payload sent to `update_settings`.
///
/// - `deepseek_api_key`: `None` leaves unchanged; `Some("")` clears the stored key.
/// - Other fields: `None` leaves unchanged.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSettingsPayload {
    pub deepseek_api_key: Option<String>,
    pub refresh_interval_secs: Option<u64>,
    pub codex_home: Option<String>,
    pub antigravity_home: Option<String>,
}
