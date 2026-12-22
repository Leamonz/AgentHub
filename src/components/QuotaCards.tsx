import {
  Activity,
  AlertTriangle,
  ArrowRight,
  Cpu,
  ExternalLink,
  KeyRound,
  Sparkles,
  Wallet,
} from "lucide-react";
import type { AgentQuotaSummary } from "../types";
import {
  formatBalanceAmount,
  formatCompactNumber,
  formatCurrencySymbol,
  formatResetCountdown,
  formatTimeClock,
} from "../utils/format";
import {
  UsageBreakdownText,
  UsageProgressBar,
  getAgentAccent,
  getQuotaUsageParts,
  getRemainingColorClass,
} from "./AgentBadge";

function shortenWindowLabel(label: string): string {
  return label
    .replace(/\s*\/\s*/g, "/")
    .replace(/\s*·\s*/g, " ")
    .replace(/窗口$/g, "")
    .replace(/\s+Window$/i, "")
    .replace(/\s+/g, " ")
    .trim();
}

function formatShortReset(
  iso: string | null | undefined,
  nowMs: number
): string {
  const full = formatResetCountdown(iso, nowMs);
  if (full === "重置时间未知") return "";
  if (full === "即将重置") return "↺ 即将";
  return `↺ ${full.replace(/\s*后重置$/, "")}`;
}

export interface QuotaCardActions {
  onConfigureDeepSeek?: () => void;
  onOpenAgentApp?: (agentId: string) => void;
}

function StatusBadge({ status }: { status: AgentQuotaSummary["status"] }) {
  if (status === "ok") {
    return (
      <span className="inline-flex items-center gap-1 rounded-full border border-emerald-500/20 bg-emerald-500/10 px-2 py-0.5 text-[10px] font-medium text-emerald-300">
        <span className="h-1.5 w-1.5 rounded-full bg-emerald-400" />
        正常
      </span>
    );
  }
  if (status === "unconfigured") {
    return (
      <span className="inline-flex items-center gap-1 rounded-full border border-amber-500/25 bg-amber-500/10 px-2 py-0.5 text-[10px] font-medium text-amber-300">
        未配置
      </span>
    );
  }
  if (status === "error") {
    return (
      <span className="inline-flex items-center gap-1 rounded-full border border-rose-500/25 bg-rose-500/10 px-2 py-0.5 text-[10px] font-medium text-rose-300">
        异常
      </span>
    );
  }
  return (
    <span className="inline-flex items-center gap-1 rounded-full border border-white/[0.1] bg-white/[0.04] px-2 py-0.5 text-[10px] font-medium text-slate-400">
      暂不可用
    </span>
  );
}

/* -------------------------------------------------------------------------- */
/*  Compact Strip Cards for Tray Popover (380x520)                            */
/* -------------------------------------------------------------------------- */

export function TrayQuotaStrip({
  quotas,
  nowMs,
  onConfigureDeepSeek,
}: {
  quotas: AgentQuotaSummary[];
  nowMs: number;
  onConfigureDeepSeek: () => void;
}) {
  const codex = quotas.find((q) => q.agentId === "codex");
  const deepseek = quotas.find((q) => q.agentId === "deepseek");
  const antigravity = quotas.find((q) => q.agentId === "antigravity");

  const antigravityHasWindows =
    !!antigravity &&
    antigravity.kind === "coding_plan" &&
    antigravity.status === "ok" &&
    antigravity.windows.length > 0;

  return (
    <div className="space-y-1.5">
      {/* Codex Compact Card */}
      {codex && (
        <div className="rounded-lg border border-white/[0.08] bg-[#12161F] px-2.5 py-1.5">
          <div className="mb-1 flex items-center justify-between gap-2">
            <div className="flex min-w-0 items-center gap-1.5">
              <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-indigo-400" />
              <span className="text-[11px] font-semibold text-slate-100">
                {codex.displayName}
              </span>
              {codex.planName && (
                <span className="truncate rounded border border-indigo-400/20 bg-indigo-500/10 px-1.5 py-[1px] text-[9px] font-medium text-indigo-300">
                  {codex.planName}
                </span>
              )}
            </div>
            {codex.activity && codex.activity.runningSessions > 0 && (
              <span className="shrink-0 tabular-nums text-[10px] font-medium text-emerald-400">
                {codex.activity.runningSessions} 运行中
              </span>
            )}
          </div>

          {codex.status === "ok" && codex.windows.length > 0 ? (
            <div className="space-y-1">
              {codex.windows.map((win) => {
                const shortReset = formatShortReset(win.resetsAt, nowMs);
                return (
                  <div
                    key={`${win.label}-${win.windowMinutes}`}
                    className="space-y-0.5"
                    title={`${win.label} · ${formatResetCountdown(win.resetsAt, nowMs)}`}
                  >
                    <div className="flex items-center justify-between gap-2 text-[10px] leading-tight">
                      <div className="flex min-w-0 items-baseline gap-1.5">
                        <span className="truncate font-medium text-slate-300">
                          {win.label}
                        </span>
                        {shortReset && (
                          <span className="shrink-0 tabular-nums text-[9px] text-slate-500">
                            {shortReset}
                          </span>
                        )}
                      </div>
                      <UsageBreakdownText
                        usedPercent={win.usedPercent}
                        compact
                        className="text-[10px]"
                      />
                    </div>
                    <UsageProgressBar
                      usedPercent={win.usedPercent}
                      heightClass="h-1"
                    />
                  </div>
                );
              })}
            </div>
          ) : (
            <p className="text-[10px] text-slate-400">
              {codex.statusMessage || "暂无 Coding Plan 速率窗口数据"}
            </p>
          )}
        </div>
      )}

      {antigravityHasWindows && antigravity ? (
        <>
          {/* Antigravity Multi-Window 2x2 Compact Card */}
          <div className="rounded-lg border border-white/[0.08] bg-[#12161F] px-2.5 py-1.5">
            <div className="mb-1 flex items-center justify-between gap-2">
              <div className="flex min-w-0 items-center gap-1.5">
                <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-emerald-400" />
                <span className="text-[11px] font-semibold text-slate-100">
                  {antigravity.displayName}
                </span>
                {antigravity.planName && (
                  <span className="truncate rounded border border-emerald-400/20 bg-emerald-500/10 px-1.5 py-[1px] text-[9px] font-medium text-emerald-300">
                    {antigravity.planName}
                  </span>
                )}
              </div>
              {antigravity.activity && (
                <div className="flex shrink-0 items-center gap-1.5 tabular-nums text-[9.5px] text-slate-400">
                  {antigravity.activity.runningSessions > 0 && (
                    <span className="font-medium text-emerald-400">
                      {antigravity.activity.runningSessions} 运行
                    </span>
                  )}
                  <span>今日 {antigravity.activity.sessionsToday}</span>
                  <span className="text-slate-600">·</span>
                  <span>
                    {formatCompactNumber(antigravity.activity.totalSteps)} 步
                  </span>
                </div>
              )}
            </div>

            <div className="grid grid-cols-2 gap-x-2.5 gap-y-1.5">
              {antigravity.windows.map((win) => {
                const parts = getQuotaUsageParts(win.usedPercent);
                const remainingColor = getRemainingColorClass(parts.tone);
                const shortLabel = shortenWindowLabel(win.label);
                const shortReset = formatShortReset(win.resetsAt, nowMs);
                const fullReset = formatResetCountdown(win.resetsAt, nowMs);

                return (
                  <div
                    key={`${win.label}-${win.windowMinutes}`}
                    className="min-w-0 space-y-0.5"
                    title={`${win.label} · 已用 ${parts.usedText} · 剩余 ${parts.remainingText} · ${fullReset}`}
                  >
                    <div className="flex items-center justify-between gap-1 text-[10px] leading-tight">
                      <span className="truncate font-medium text-slate-300">
                        {shortLabel}
                      </span>
                      <span
                        className={`shrink-0 whitespace-nowrap tabular-nums font-semibold ${remainingColor}`}
                      >
                        剩 {parts.remainingText}
                      </span>
                    </div>
                    <UsageProgressBar
                      usedPercent={win.usedPercent}
                      heightClass="h-1"
                    />
                    <div className="flex items-center justify-between gap-1 text-[9px] leading-tight tabular-nums text-slate-500">
                      <span className="shrink-0">已用 {parts.usedText}</span>
                      {shortReset && (
                        <span className="truncate">{shortReset}</span>
                      )}
                    </div>
                  </div>
                );
              })}
            </div>
          </div>

          {/* DeepSeek Compact Single-Row Bar */}
          {deepseek && (
            <div className="flex items-center justify-between gap-2 rounded-lg border border-white/[0.08] bg-[#12161F] px-2.5 py-1.5">
              <div className="flex min-w-0 items-center gap-1.5">
                <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-cyan-400" />
                <span className="shrink-0 text-[11px] font-semibold text-slate-100">
                  DeepSeek API
                </span>
                {deepseek.balance && (
                  <span className="text-[9.5px] font-medium text-cyan-300/80">
                    {deepseek.balance.currency}
                  </span>
                )}
              </div>

              {deepseek.status === "ok" && deepseek.balance ? (
                <div className="flex min-w-0 items-baseline gap-2 tabular-nums">
                  <span className="truncate text-[9.5px] text-slate-400">
                    充 {formatCurrencySymbol(deepseek.balance.currency)}
                    {formatBalanceAmount(deepseek.balance.toppedUpBalance)} · 赠{" "}
                    {formatCurrencySymbol(deepseek.balance.currency)}
                    {formatBalanceAmount(deepseek.balance.grantedBalance)}
                  </span>
                  <span className="shrink-0 text-sm font-semibold leading-none tracking-tight text-cyan-200">
                    {formatCurrencySymbol(deepseek.balance.currency)}
                    {formatBalanceAmount(deepseek.balance.totalBalance)}
                  </span>
                </div>
              ) : deepseek.status === "unconfigured" ? (
                <button
                  type="button"
                  onClick={onConfigureDeepSeek}
                  className="inline-flex shrink-0 items-center gap-1 rounded border border-cyan-400/25 bg-cyan-500/10 px-1.5 py-0.5 text-[10px] font-medium text-cyan-300 transition-colors hover:bg-cyan-500/20"
                >
                  <span>配置 Key</span>
                  <ArrowRight className="h-2.5 w-2.5" />
                </button>
              ) : (
                <span className="truncate text-[10px] text-rose-300/90">
                  {deepseek.statusMessage || "余额查询失败"}
                </span>
              )}
            </div>
          )}
        </>
      ) : (
        /* DeepSeek + Antigravity Compact 2-Column Fallback Row */
        <div className="grid grid-cols-2 gap-1.5">
          {/* DeepSeek API Compact Card */}
          {deepseek && (
            <div className="flex flex-col justify-between rounded-lg border border-white/[0.08] bg-[#12161F] px-2.5 py-1.5">
              <div className="flex items-center justify-between gap-1">
                <div className="flex items-center gap-1.5">
                  <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-cyan-400" />
                  <span className="text-[11px] font-semibold text-slate-100">
                    DeepSeek API
                  </span>
                </div>
                {deepseek.balance && (
                  <span className="text-[10px] font-medium text-cyan-300/80">
                    {deepseek.balance.currency}
                  </span>
                )}
              </div>

              {deepseek.status === "ok" && deepseek.balance ? (
                <div className="mt-1">
                  <div className="tabular-nums text-base font-semibold leading-tight tracking-tight text-cyan-200">
                    {formatCurrencySymbol(deepseek.balance.currency)}
                    {formatBalanceAmount(deepseek.balance.totalBalance)}
                  </div>
                  <div className="mt-0.5 flex items-center gap-1.5 truncate text-[10px] tabular-nums text-slate-400">
                    <span>
                      充值 {formatCurrencySymbol(deepseek.balance.currency)}
                      {formatBalanceAmount(deepseek.balance.toppedUpBalance)}
                    </span>
                    <span className="text-slate-600">·</span>
                    <span>
                      赠送 {formatCurrencySymbol(deepseek.balance.currency)}
                      {formatBalanceAmount(deepseek.balance.grantedBalance)}
                    </span>
                  </div>
                </div>
              ) : deepseek.status === "unconfigured" ? (
                <div className="mt-1 flex flex-col items-start gap-1">
                  <span className="text-[10px] text-slate-400">
                    未配置 API Key
                  </span>
                  <button
                    type="button"
                    onClick={onConfigureDeepSeek}
                    className="inline-flex items-center gap-1 rounded border border-cyan-400/25 bg-cyan-500/10 px-1.5 py-0.5 text-[10px] font-medium text-cyan-300 transition-colors hover:bg-cyan-500/20"
                  >
                    <span>配置 Key</span>
                    <ArrowRight className="h-2.5 w-2.5" />
                  </button>
                </div>
              ) : (
                <p className="mt-1 line-clamp-2 text-[10px] text-rose-300/90">
                  {deepseek.statusMessage || "余额查询失败"}
                </p>
              )}
            </div>
          )}

          {/* Antigravity Compact Activity Card */}
          {antigravity && (
            <div className="flex flex-col justify-between rounded-lg border border-white/[0.08] bg-[#12161F] px-2.5 py-1.5">
              <div className="flex items-center justify-between gap-1">
                <div className="flex items-center gap-1.5">
                  <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-emerald-400" />
                  <span className="text-[11px] font-semibold text-slate-100">
                    Antigravity
                  </span>
                </div>
                <span className="rounded border border-emerald-400/20 bg-emerald-500/10 px-1 py-[1px] text-[9px] font-medium text-emerald-300">
                  本地活跃
                </span>
              </div>

              {antigravity.activity ? (
                <div className="mt-1">
                  <div className="flex items-baseline gap-1.5 tabular-nums">
                    <span className="text-base font-semibold leading-tight text-emerald-300">
                      {antigravity.activity.runningSessions}
                    </span>
                    <span className="text-[10px] text-slate-400">运行中</span>
                    <span className="ml-auto text-[10px] text-slate-400">
                      {formatCompactNumber(antigravity.activity.totalSteps)} 步
                    </span>
                  </div>
                  <div className="mt-0.5 flex items-center gap-1.5 text-[10px] tabular-nums text-slate-400">
                    <span>今日 {antigravity.activity.sessionsToday}</span>
                    <span className="text-slate-600">·</span>
                    <span>7日 {antigravity.activity.sessions7d} 会话</span>
                  </div>
                </div>
              ) : (
                <p className="mt-1 text-[10px] text-slate-400">
                  {antigravity.statusMessage || "未检测到本地数据"}
                </p>
              )}
            </div>
          )}
        </div>
      )}
    </div>
  );
}

/* -------------------------------------------------------------------------- */
/*  Rich Provider Cards for Overview & Quotas Tab                             */
/* -------------------------------------------------------------------------- */

export function ProviderQuotaCard({
  quota,
  nowMs,
  detailed = false,
  actions,
}: {
  quota: AgentQuotaSummary;
  nowMs: number;
  detailed?: boolean;
  actions?: QuotaCardActions;
}) {
  const accent = getAgentAccent(quota.agentId);

  const Icon =
    quota.kind === "coding_plan"
      ? Cpu
      : quota.kind === "api_balance"
        ? Wallet
        : Sparkles;

  return (
    <section className="flex flex-col justify-between rounded-xl border border-white/[0.08] bg-[#12161F] p-4 transition-colors hover:border-white/[0.13]">
      <div>
        {/* Card Header */}
        <div className="flex items-start justify-between gap-3">
          <div className="flex min-w-0 items-center gap-2.5">
            <div
              className={`flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border ${accent.iconBg}`}
            >
              <Icon className="h-4 w-4" />
            </div>
            <div className="min-w-0">
              <div className="flex items-center gap-2">
                <h3 className="truncate text-sm font-semibold text-slate-100">
                  {quota.displayName}
                </h3>
                {quota.planName && (
                  <span
                    className={`shrink-0 rounded border px-1.5 py-[1px] text-[10px] font-medium ${accent.pill}`}
                  >
                    {quota.planName}
                  </span>
                )}
              </div>
              <p className="mt-0.5 text-[11px] text-slate-400">
                {quota.kind === "coding_plan"
                  ? "Coding Plan 速率窗口"
                  : quota.kind === "api_balance"
                    ? "API 账户实时余额"
                    : "本地实时会话与活跃度"}
              </p>
            </div>
          </div>

          <div className="flex shrink-0 items-center gap-1.5">
            <StatusBadge status={quota.status} />
            {actions?.onOpenAgentApp && (
              <button
                type="button"
                onClick={() => actions.onOpenAgentApp?.(quota.agentId)}
                title={`打开 ${quota.displayName}`}
                className="flex h-6 w-6 items-center justify-center rounded-md border border-transparent text-slate-400 transition-colors hover:border-white/[0.08] hover:bg-[#191F2C] hover:text-slate-100"
              >
                <ExternalLink className="h-3.5 w-3.5" />
              </button>
            )}
          </div>
        </div>

        {/* Body by QuotaKind */}
        <div className="mt-4">
          {quota.kind === "coding_plan" && (
            <>
              {quota.windows.length > 0 ? (
                <div
                  className={
                    quota.windows.length >= 3 && detailed
                      ? "grid grid-cols-1 gap-2.5 sm:grid-cols-2"
                      : quota.windows.length >= 3
                        ? "space-y-2"
                        : "space-y-3"
                  }
                >
                  {quota.windows.map((win) => {
                    const isMultiWindow = quota.windows.length >= 3;
                    return (
                      <div
                        key={`${win.label}-${win.windowMinutes}`}
                        className={
                          isMultiWindow
                            ? "space-y-1.5 rounded-lg border border-white/[0.06] bg-[#0B0D12]/50 px-2.5 py-2"
                            : "space-y-1.5"
                        }
                      >
                        <div className="flex items-baseline justify-between gap-2 text-xs">
                          <span
                            className={`truncate font-medium text-slate-200 ${
                              isMultiWindow ? "text-[11px]" : "text-xs"
                            }`}
                            title={win.label}
                          >
                            {win.label}
                          </span>
                          <span className="shrink-0 tabular-nums text-[10px] text-slate-500">
                            {formatResetCountdown(win.resetsAt, nowMs)}
                          </span>
                        </div>
                        <UsageProgressBar
                          usedPercent={win.usedPercent}
                          heightClass={isMultiWindow ? "h-1.5" : "h-2"}
                        />
                        <div className="flex items-center justify-between gap-2">
                          <UsageBreakdownText
                            usedPercent={win.usedPercent}
                            className={isMultiWindow ? "text-[11px]" : "text-xs"}
                          />
                        </div>
                      </div>
                    );
                  })}
                </div>
              ) : (
                <div className="rounded-lg border border-white/[0.06] bg-[#0B0D12]/60 px-3 py-2.5 text-xs text-slate-400">
                  {quota.statusMessage ||
                    `未发现 ${quota.displayName} 速率窗口记录，稍后刷新将自动显示。`}
                </div>
              )}

              {quota.activity && (
                <div className="mt-3 grid grid-cols-4 gap-2 rounded-lg border border-white/[0.06] bg-[#0B0D12]/55 px-2.5 py-2">
                  <div>
                    <div className="text-[10px] text-slate-400">运行中</div>
                    <div
                      className={`mt-0.5 tabular-nums text-sm font-semibold ${
                        quota.activity.runningSessions > 0
                          ? "text-emerald-400"
                          : "text-slate-300"
                      }`}
                    >
                      {quota.activity.runningSessions}
                    </div>
                  </div>
                  <div>
                    <div className="text-[10px] text-slate-400">今日会话</div>
                    <div className="mt-0.5 tabular-nums text-sm font-semibold text-slate-100">
                      {quota.activity.sessionsToday}
                    </div>
                  </div>
                  <div>
                    <div className="text-[10px] text-slate-400">近 7 天</div>
                    <div className="mt-0.5 tabular-nums text-sm font-semibold text-slate-100">
                      {quota.activity.sessions7d}
                    </div>
                  </div>
                  {quota.activity.totalSteps > 0 &&
                  quota.activity.totalTokens === 0 ? (
                    <div>
                      <div className="text-[10px] text-slate-400">累计步数</div>
                      <div className="mt-0.5 tabular-nums text-sm font-semibold text-teal-300">
                        {formatCompactNumber(quota.activity.totalSteps)}
                      </div>
                    </div>
                  ) : (
                    <div>
                      <div className="text-[10px] text-slate-400">
                        累计 Tokens
                      </div>
                      <div className="mt-0.5 tabular-nums text-sm font-semibold text-indigo-300">
                        {formatCompactNumber(quota.activity.totalTokens)}
                      </div>
                    </div>
                  )}
                </div>
              )}
            </>
          )}

          {quota.kind === "api_balance" && (
            <>
              {quota.status === "ok" && quota.balance ? (
                <div className="space-y-3">
                  <div className="flex items-baseline justify-between">
                    <div>
                      <div className="text-[11px] text-slate-400">可用总余额</div>
                      <div className="mt-0.5 tabular-nums text-2xl font-semibold tracking-tight text-cyan-200">
                        {formatCurrencySymbol(quota.balance.currency)}
                        {formatBalanceAmount(quota.balance.totalBalance)}
                      </div>
                    </div>
                    <span
                      className={`rounded-md border px-2 py-0.5 text-[11px] font-medium ${
                        quota.balance.isAvailable
                          ? "border-cyan-400/20 bg-cyan-500/10 text-cyan-300"
                          : "border-rose-400/25 bg-rose-500/10 text-rose-300"
                      }`}
                    >
                      {quota.balance.isAvailable ? "余额可用" : "余额不足"}
                    </span>
                  </div>

                  <div className="grid grid-cols-2 gap-2 rounded-lg border border-white/[0.06] bg-[#0B0D12]/55 p-2.5">
                    <div>
                      <div className="text-[10px] text-slate-400">充值余额</div>
                      <div className="mt-0.5 tabular-nums text-sm font-semibold text-slate-100">
                        {formatCurrencySymbol(quota.balance.currency)}
                        {formatBalanceAmount(quota.balance.toppedUpBalance)}
                      </div>
                    </div>
                    <div>
                      <div className="text-[10px] text-slate-400">赠送额度</div>
                      <div className="mt-0.5 tabular-nums text-sm font-semibold text-cyan-300">
                        {formatCurrencySymbol(quota.balance.currency)}
                        {formatBalanceAmount(quota.balance.grantedBalance)}
                      </div>
                    </div>
                  </div>
                </div>
              ) : quota.status === "unconfigured" ? (
                <div className="flex flex-col items-start gap-2.5 rounded-lg border border-cyan-500/15 bg-cyan-950/15 p-3">
                  <div className="flex items-center gap-2 text-xs text-slate-300">
                    <KeyRound className="h-3.5 w-3.5 text-cyan-400" />
                    <span>
                      {quota.statusMessage || "配置 DeepSeek API Key 后实时查询余额"}
                    </span>
                  </div>
                  {actions?.onConfigureDeepSeek && (
                    <button
                      type="button"
                      onClick={actions.onConfigureDeepSeek}
                      className="inline-flex items-center gap-1.5 rounded-md border border-cyan-400/25 bg-cyan-500/15 px-2.5 py-1 text-xs font-medium text-cyan-200 transition-colors hover:bg-cyan-500/25"
                    >
                      <span>前往设置配置 Key</span>
                      <ArrowRight className="h-3.5 w-3.5" />
                    </button>
                  )}
                </div>
              ) : (
                <div className="flex items-start gap-2 rounded-lg border border-rose-500/20 bg-rose-500/10 p-3 text-xs text-rose-200">
                  <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0 text-rose-400" />
                  <span>{quota.statusMessage || "查询 DeepSeek 余额时发生错误"}</span>
                </div>
              )}
            </>
          )}

          {quota.kind === "activity_only" && (
            <div className="space-y-3">
              {quota.activity ? (
                <div className="grid grid-cols-2 gap-2">
                  <div className="rounded-lg border border-white/[0.06] bg-[#0B0D12]/55 p-2.5">
                    <div className="text-[10px] text-slate-400">当前运行中</div>
                    <div className="mt-0.5 flex items-baseline gap-1.5 tabular-nums">
                      <span className="text-lg font-semibold text-emerald-400">
                        {quota.activity.runningSessions}
                      </span>
                      <span className="text-[11px] text-slate-500">个会话</span>
                    </div>
                  </div>
                  <div className="rounded-lg border border-white/[0.06] bg-[#0B0D12]/55 p-2.5">
                    <div className="text-[10px] text-slate-400">累计执行步数</div>
                    <div className="mt-0.5 tabular-nums text-lg font-semibold text-teal-300">
                      {formatCompactNumber(quota.activity.totalSteps)}
                    </div>
                  </div>
                  <div className="rounded-lg border border-white/[0.06] bg-[#0B0D12]/55 p-2.5">
                    <div className="text-[10px] text-slate-400">今日活跃会话</div>
                    <div className="mt-0.5 tabular-nums text-sm font-semibold text-slate-100">
                      {quota.activity.sessionsToday}
                    </div>
                  </div>
                  <div className="rounded-lg border border-white/[0.06] bg-[#0B0D12]/55 p-2.5">
                    <div className="text-[10px] text-slate-400">近 7 天会话</div>
                    <div className="mt-0.5 tabular-nums text-sm font-semibold text-slate-100">
                      {quota.activity.sessions7d}
                    </div>
                  </div>
                </div>
              ) : (
                <div className="rounded-lg border border-white/[0.06] bg-[#0B0D12]/55 px-3 py-2.5 text-xs text-slate-400">
                  暂无本地会话记录
                </div>
              )}

              <div className="flex items-start gap-2 rounded-lg border border-emerald-500/15 bg-emerald-500/[0.06] px-2.5 py-2 text-[11px] leading-relaxed text-emerald-200/85">
                <Activity className="mt-0.5 h-3.5 w-3.5 shrink-0 text-emerald-400" />
                <span>
                  {quota.statusMessage ||
                    "暂无公开外部配额 API，当前展示本地实时会话与活跃统计。"}
                </span>
              </div>
            </div>
          )}
        </div>
      </div>

      {/* Footer / Diagnostic info in detailed mode */}
      {detailed && (
        <div className="mt-4 flex items-center justify-between border-t border-white/[0.06] pt-2.5 text-[11px] text-slate-500">
          <span className="font-mono text-[10px] text-slate-500">
            provider: {quota.agentId}
          </span>
          <span className="tabular-nums">
            更新于 {formatTimeClock(quota.updatedAt)}
          </span>
        </div>
      )}
    </section>
  );
}
