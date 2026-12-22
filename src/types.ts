/**
 * Shared IPC data contracts between the Rust backend (`src-tauri/src/models.rs`)
 * and the React/TypeScript frontend.
 *
 * All Rust structs serialize with `#[serde(rename_all = "camelCase")]` and
 * enum variants serialize with `#[serde(rename_all = "snake_case")]`.
 */

/** Canonical identifier for an AI coding agent or API provider. */
export type AgentId = "codex" | "antigravity" | "deepseek" | string;

/** Live execution state of a local agent working session. */
export type SessionStatus = "running" | "idle" | "error";

/** Quota presentation model for an agent/provider card. */
export type QuotaKind = "coding_plan" | "api_balance" | "activity_only";

/** Health/configuration state of a provider's quota fetch. */
export type QuotaStatus = "ok" | "unconfigured" | "error" | "unavailable";

/** A single rolling usage window for subscription / coding plan rate limits. */
export interface QuotaWindow {
  /** Human-readable window label (e.g. "5h Window", "Weekly"). */
  label: string;
  /** Usage percentage in range [0, 100]. */
  usedPercent: number;
  /** Length of the rolling window in minutes (e.g. 300, 10080). */
  windowMinutes: number;
  /** ISO-8601 UTC timestamp when the window resets, or null if unknown. */
  resetsAt: string | null;
}

/** Prepaid / pay-as-you-go API balance (e.g. DeepSeek `/user/balance`). */
export interface ApiBalance {
  /** Whether the account currently has usable balance. */
  isAvailable: boolean;
  /** Currency code (e.g. "CNY", "USD"). */
  currency: string;
  /** Total available balance as a decimal string. */
  totalBalance: string;
  /** User topped-up balance as a decimal string. */
  toppedUpBalance: string;
  /** Promotional / granted balance as a decimal string. */
  grantedBalance: string;
}

/** Local activity metrics for agents without a public external quota API. */
export interface ActivityStats {
  /** Number of currently running / active sessions. */
  runningSessions: number;
  /** Sessions modified in the last 24 hours / today. */
  sessionsToday: number;
  /** Sessions modified in the last 7 days. */
  sessions7d: number;
  /** Aggregated step count across tracked sessions. */
  totalSteps: number;
  /** Aggregated token usage across tracked sessions. */
  totalTokens: number;
}

/** Aggregated quota, balance, or activity summary for one agent/provider. */
export interface AgentQuotaSummary {
  agentId: AgentId;
  displayName: string;
  kind: QuotaKind;
  /** Subscription tier or plan label (e.g. "Plus", "Pro", "Pay-as-you-go"), if known. */
  planName: string | null;
  status: QuotaStatus;
  /** Optional diagnostic, hint, or error message to surface in UI. */
  statusMessage: string | null;
  /** Rolling usage windows (populated when `kind === "coding_plan"`). */
  windows: QuotaWindow[];
  /** API account balance (populated when `kind === "api_balance"`). */
  balance: ApiBalance | null;
  /** Local activity stats (populated for `activity_only`, optional for others). */
  activity: ActivityStats | null;
  /** ISO-8601 UTC timestamp when this summary was last computed/fetched. */
  updatedAt: string;
}

/** A local working session discovered from an agent's local DB/logs or live processes. */
export interface WorkingSession {
  id: string;
  agentId: AgentId;
  agentName: string;
  title: string;
  preview: string | null;
  status: SessionStatus;
  /** Working directory / workspace root path, if available. */
  cwd: string | null;
  /** Active or last-used model identifier, if recorded. */
  model: string | null;
  /** Git branch name associated with the session, if known. */
  gitBranch: string | null;
  /** Total tokens consumed in this session, if known. */
  tokensUsed: number | null;
  /** Number of steps/turns in this session, if known. */
  stepCount: number | null;
  /** Live OS process ID if matched to an active process. */
  pid: number | null;
  /** ISO-8601 UTC timestamp of the latest activity. */
  updatedAt: string;
  /** ISO-8601 UTC timestamp when the session was created, if known. */
  createdAt: string | null;
  /** Whether the user can stop this session via `stop_session(pid)`. */
  canStop: boolean;
}

/** Full point-in-time snapshot returned by `get_dashboard_snapshot`. */
export interface DashboardSnapshot {
  quotas: AgentQuotaSummary[];
  sessions: WorkingSession[];
  runningCount: number;
  /** ISO-8601 UTC timestamp when the snapshot was collected. */
  collectedAt: string;
}

/** Safe, read-only representation of persisted app settings returned to the frontend. */
export interface AppSettings {
  deepseekApiKeyConfigured: boolean;
  /** Masked preview such as "sk-****1234", or null when unconfigured. */
  deepseekApiKeyMasked: string | null;
  /** Auto-refresh interval in seconds. */
  refreshIntervalSecs: number;
  /** Path to Codex home directory (default `~/.codex`). */
  codexHome: string;
  /** Path to Antigravity home directory (default `~/.gemini/antigravity`). */
  antigravityHome: string;
}

/**
 * Partial update payload sent to `update_settings`.
 *
 * - `deepseekApiKey`: omit or `undefined` to leave unchanged; pass `""` to clear.
 * - Other fields: omit or `undefined` to leave unchanged.
 */
export interface UpdateSettingsPayload {
  deepseekApiKey?: string;
  refreshIntervalSecs?: number;
  codexHome?: string;
  antigravityHome?: string;
}

/**
 * Canonical Tauri IPC command names shared between Rust and frontend:
 * - `get_dashboard_snapshot` -> `DashboardSnapshot`
 * - `get_settings` -> `AppSettings`
 * - `update_settings({ payload: UpdateSettingsPayload })` -> `AppSettings`
 * - `open_directory({ path: string })` -> `void`
 * - `open_terminal({ path: string })` -> `void`
 * - `open_agent_app({ agentId: string })` -> `void`
 * - `stop_session({ pid: number })` -> `void`
 * - `show_main_window` -> `void`
 * - `quit_app` -> `void`
 */
export const IPC_COMMANDS = {
  GET_DASHBOARD_SNAPSHOT: "get_dashboard_snapshot",
  GET_SETTINGS: "get_settings",
  UPDATE_SETTINGS: "update_settings",
  OPEN_DIRECTORY: "open_directory",
  OPEN_TERMINAL: "open_terminal",
  OPEN_AGENT_APP: "open_agent_app",
  STOP_SESSION: "stop_session",
  SHOW_MAIN_WINDOW: "show_main_window",
  QUIT_APP: "quit_app",
} as const;
