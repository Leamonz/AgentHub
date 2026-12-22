import React, { useEffect, useMemo, useState } from "react";
import {
  Activity,
  ArrowRight,
  Check,
  Code2,
  Cpu,
  ExternalLink,
  Eye,
  EyeOff,
  FolderOpen,
  Gauge,
  GitBranch,
  KeyRound,
  Layers,
  LayoutDashboard,
  Loader2,
  RefreshCw,
  Search,
  Settings,
  ShieldCheck,
  Sparkles,
  Terminal,
  Trash2,
  Wallet,
  X,
} from "lucide-react";
import type {
  AppSettings,
  DashboardSnapshot,
  UpdateSettingsPayload,
  WorkingSession,
} from "../types";
import {
  formatBalanceAmount,
  formatCompactNumber,
  formatCurrencySymbol,
  formatRelativeTime,
  formatTimeClock,
  shortenPath,
} from "../utils/format";
import {
  AgentPill,
  BrandMark,
  StatusDot,
  StopSessionButton,
  getQuotaUsageParts,
  getRemainingColorClass,
} from "../components/AgentBadge";
import { ProviderQuotaCard } from "../components/QuotaCards";
import {
  SessionDetailDrawer,
  type SessionActionHandlers,
} from "../components/SessionDetailDrawer";

export type DashboardTab = "overview" | "sessions" | "quotas" | "settings";

const REFRESH_OPTIONS = [10, 15, 30, 60, 120] as const;

export function DashboardView({
  snapshot,
  settings,
  loading,
  refreshing,
  nowMs,
  isPreview,
  activeTab,
  onTabChange,
  onRefresh,
  onUpdateSettings,
  sessionActions,
}: {
  snapshot: DashboardSnapshot | null;
  settings: AppSettings | null;
  loading: boolean;
  refreshing: boolean;
  nowMs: number;
  isPreview: boolean;
  activeTab: DashboardTab;
  onTabChange: (tab: DashboardTab) => void;
  onRefresh: () => void;
  onUpdateSettings: (payload: UpdateSettingsPayload) => Promise<void>;
  sessionActions: SessionActionHandlers;
}) {
  const [selectedSessionId, setSelectedSessionId] = useState<string | null>(
    null
  );

  // Keep selected session fresh when snapshot updates
  const selectedSession = useMemo(() => {
    if (!selectedSessionId || !snapshot) return null;
    return snapshot.sessions.find((s) => s.id === selectedSessionId) ?? null;
  }, [selectedSessionId, snapshot]);

  const runningCount = snapshot?.runningCount ?? 0;

  const navItems: Array<{
    id: DashboardTab;
    label: string;
    enLabel: string;
    icon: React.ComponentType<{ className?: string }>;
    badge?: number;
  }> = [
    {
      id: "overview",
      label: "总览",
      enLabel: "Overview",
      icon: LayoutDashboard,
    },
    {
      id: "sessions",
      label: "工作会话",
      enLabel: "Sessions",
      icon: Layers,
      badge: runningCount,
    },
    {
      id: "quotas",
      label: "额度与用量",
      enLabel: "Quotas",
      icon: Gauge,
    },
    {
      id: "settings",
      label: "设置",
      enLabel: "Settings",
      icon: Settings,
    },
  ];

  return (
    <div className="flex h-full w-full overflow-hidden bg-[#0B0D12] text-slate-100">
      {/* Left Sidebar (220px) */}
      <aside className="flex w-[220px] shrink-0 flex-col justify-between border-r border-white/[0.08] bg-[#0E1118] px-3 py-4">
        <div>
          {/* Brand Header */}
          <div className="flex items-center gap-2.5 px-2 pb-5">
            <BrandMark size="md" />
            <div className="min-w-0">
              <div className="flex items-center gap-1.5">
                <h1 className="truncate text-sm font-semibold tracking-tight text-slate-100">
                  Agent Hub
                </h1>
                {isPreview && (
                  <span className="rounded border border-amber-400/25 bg-amber-500/10 px-1 py-[1px] text-[9px] font-medium text-amber-300">
                    Preview
                  </span>
                )}
              </div>
              <p className="truncate text-[11px] text-slate-400">
                本地 Agent 统筹台
              </p>
            </div>
          </div>

          {/* Navigation Tabs */}
          <nav className="space-y-1" aria-label="主导航">
            {navItems.map((item) => {
              const Icon = item.icon;
              const isActive = activeTab === item.id;
              return (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => onTabChange(item.id)}
                  className={`flex w-full items-center justify-between rounded-lg px-2.5 py-2 text-left text-xs transition-colors ${
                    isActive
                      ? "border border-white/[0.09] bg-[#191F2C] font-medium text-white shadow-sm"
                      : "border border-transparent text-slate-400 hover:bg-white/[0.04] hover:text-slate-200"
                  }`}
                >
                  <span className="flex items-center gap-2.5">
                    <Icon
                      className={`h-4 w-4 ${
                        isActive ? "text-indigo-400" : "text-slate-500"
                      }`}
                    />
                    <span>
                      {item.label}{" "}
                      <span
                        className={`text-[10px] ${
                          isActive ? "text-slate-400" : "text-slate-500"
                        }`}
                      >
                        {item.enLabel}
                      </span>
                    </span>
                  </span>

                  {item.badge !== undefined && item.badge > 0 && (
                    <span className="inline-flex min-w-[20px] items-center justify-center rounded-full border border-emerald-500/30 bg-emerald-500/15 px-1.5 py-[1px] text-[10px] font-semibold tabular-nums text-emerald-300">
                      {item.badge}
                    </span>
                  )}
                </button>
              );
            })}
          </nav>
        </div>

        {/* Bottom Status Card */}
        <div className="rounded-xl border border-white/[0.08] bg-[#12161F] p-3">
          <div className="flex items-center justify-between text-[11px]">
            <span className="flex items-center gap-1.5 text-slate-300">
              <span
                className={`h-1.5 w-1.5 rounded-full ${
                  runningCount > 0 ? "bg-emerald-400" : "bg-slate-500"
                }`}
              />
              <span>自动同步</span>
            </span>
            <span className="tabular-nums font-mono text-[10px] text-slate-400">
              每 {settings?.refreshIntervalSecs ?? 15}s
            </span>
          </div>

          <div className="mt-1.5 flex items-center justify-between text-[10px] text-slate-500">
            <span>上次同步</span>
            <span className="tabular-nums text-slate-400">
              {snapshot ? formatTimeClock(snapshot.collectedAt) : "--:--:--"}
            </span>
          </div>

          <button
            type="button"
            onClick={onRefresh}
            disabled={refreshing}
            title="强制刷新实时配额与会话 (⌘R)"
            className="mt-2.5 flex w-full items-center justify-center gap-1.5 rounded-lg border border-white/[0.09] bg-[#191F2C] py-1.5 text-xs font-medium text-slate-200 transition-colors hover:border-white/[0.16] hover:bg-white/[0.08] hover:text-white disabled:opacity-60"
          >
            <RefreshCw
              className={`h-3.5 w-3.5 ${
                refreshing ? "animate-spin text-indigo-300" : "text-slate-400"
              }`}
            />
            <span>{refreshing ? "同步中…" : "立即刷新"}</span>
          </button>
        </div>
      </aside>

      {/* Main Content Area */}
      <main className="min-w-0 flex-1 overflow-y-auto px-6 py-5">
        {activeTab === "overview" && (
          <OverviewTab
            snapshot={snapshot}
            loading={loading}
            nowMs={nowMs}
            onSelectSession={(s) => setSelectedSessionId(s.id)}
            onJumpSessions={() => onTabChange("sessions")}
            onJumpSettings={() => onTabChange("settings")}
            sessionActions={sessionActions}
          />
        )}

        {activeTab === "sessions" && (
          <SessionsTab
            sessions={snapshot?.sessions ?? []}
            loading={loading}
            nowMs={nowMs}
            selectedSessionId={selectedSessionId}
            onSelectSession={(s) => setSelectedSessionId(s.id)}
            sessionActions={sessionActions}
          />
        )}

        {activeTab === "quotas" && (
          <QuotasTab
            snapshot={snapshot}
            loading={loading}
            nowMs={nowMs}
            onJumpSettings={() => onTabChange("settings")}
            onOpenAgentApp={sessionActions.onOpenAgentApp}
          />
        )}

        {activeTab === "settings" && (
          <SettingsTab
            settings={settings}
            onUpdateSettings={onUpdateSettings}
          />
        )}
      </main>

      {/* Slide-over Session Detail Drawer */}
      <SessionDetailDrawer
        session={selectedSession}
        nowMs={nowMs}
        onClose={() => setSelectedSessionId(null)}
        actions={sessionActions}
      />
    </div>
  );
}

/* -------------------------------------------------------------------------- */
/*  Overview Tab                                                              */
/* -------------------------------------------------------------------------- */

function OverviewTab({
  snapshot,
  loading,
  nowMs,
  onSelectSession,
  onJumpSessions,
  onJumpSettings,
  sessionActions,
}: {
  snapshot: DashboardSnapshot | null;
  loading: boolean;
  nowMs: number;
  onSelectSession: (session: WorkingSession) => void;
  onJumpSessions: () => void;
  onJumpSettings: () => void;
  sessionActions: SessionActionHandlers;
}) {
  const runningCount = snapshot?.runningCount ?? 0;

  // Sum 7d sessions across quotas (or fallback to sessions list count)
  const sessions7d = useMemo(() => {
    if (!snapshot) return 0;
    const fromQuotas = snapshot.quotas.reduce(
      (sum, q) => sum + (q.activity?.sessions7d ?? 0),
      0
    );
    if (fromQuotas > 0) return fromQuotas;
    const weekAgo = nowMs - 7 * 24 * 60 * 60 * 1000;
    return snapshot.sessions.filter((s) => Date.parse(s.updatedAt) >= weekAgo)
      .length;
  }, [snapshot, nowMs]);

  const codexQuota = snapshot?.quotas.find((q) => q.agentId === "codex");
  const codexPeakWindow = useMemo(() => {
    if (!codexQuota || codexQuota.windows.length === 0) return null;
    return codexQuota.windows.reduce((max, cur) =>
      cur.usedPercent > max.usedPercent ? cur : max
    );
  }, [codexQuota]);

  const antigravityQuota = snapshot?.quotas.find(
    (q) => q.agentId === "antigravity"
  );
  const antigravityPeakWindow = useMemo(() => {
    if (!antigravityQuota || antigravityQuota.windows.length === 0) return null;
    return antigravityQuota.windows.reduce((max, cur) =>
      cur.usedPercent > max.usedPercent ? cur : max
    );
  }, [antigravityQuota]);

  const deepseekQuota = snapshot?.quotas.find((q) => q.agentId === "deepseek");

  const recentSessions = useMemo(() => {
    const list = snapshot?.sessions ?? [];
    return [...list]
      .sort((a, b) => {
        const aRun = a.status === "running" ? 0 : 1;
        const bRun = b.status === "running" ? 0 : 1;
        if (aRun !== bRun) return aRun - bRun;
        return b.updatedAt.localeCompare(a.updatedAt);
      })
      .slice(0, 8);
  }, [snapshot]);

  const codexPeakParts = codexPeakWindow
    ? getQuotaUsageParts(codexPeakWindow.usedPercent)
    : null;
  const antigravityPeakParts = antigravityPeakWindow
    ? getQuotaUsageParts(antigravityPeakWindow.usedPercent)
    : null;

  return (
    <div className="mx-auto max-w-6xl space-y-6">
      {/* Header */}
      <div className="flex items-end justify-between gap-4">
        <div>
          <h2 className="text-lg font-semibold tracking-tight text-slate-100">
            总览 Overview
          </h2>
          <p className="mt-0.5 text-xs text-slate-400">
            实时掌握本机 AI 编程 Agent 运行状态、Coding Plan 额度与 API 余额
          </p>
        </div>
      </div>

      {/* 4 Crisp KPI Summary Cards */}
      <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <KpiCard
          label="运行中会话"
          icon={<Activity className="h-4 w-4 text-emerald-400" />}
          value={
            <div className="flex items-baseline gap-2 tabular-nums">
              <span
                className={`text-2xl font-semibold tracking-tight ${
                  runningCount > 0 ? "text-emerald-400" : "text-slate-200"
                }`}
              >
                {runningCount}
              </span>
              <span className="text-xs font-medium text-slate-400">
                近 7 天 {sessions7d}
              </span>
            </div>
          }
          sub={
            runningCount > 0
              ? `有活跃 Agent 正在执行 · 共 ${snapshot?.sessions.length ?? 0} 条记录`
              : `当前空闲 · 共索引 ${snapshot?.sessions.length ?? 0} 条记录`
          }
        />

        <KpiCard
          label="Codex 额度余量"
          icon={<Cpu className="h-4 w-4 text-indigo-400" />}
          value={
            codexPeakParts ? (
              <div className="flex flex-wrap items-baseline gap-x-2 gap-y-0.5 tabular-nums">
                <span
                  className={`text-xl font-semibold tracking-tight ${getRemainingColorClass(
                    codexPeakParts.tone
                  )}`}
                >
                  剩余 {codexPeakParts.remainingText}
                </span>
                <span className="text-xs font-medium text-slate-400">
                  已用 {codexPeakParts.usedText}
                </span>
              </div>
            ) : (
              <span className="text-xl font-semibold text-slate-500">—</span>
            )
          }
          sub={
            codexPeakWindow
              ? `${codexPeakWindow.label}${codexQuota?.planName ? ` · ${codexQuota.planName}` : ""}`
              : codexQuota?.statusMessage || "暂无窗口数据"
          }
        />

        <KpiCard
          label="Antigravity 额度余量"
          icon={<Sparkles className="h-4 w-4 text-emerald-400" />}
          value={
            antigravityPeakParts ? (
              <div className="flex flex-wrap items-baseline gap-x-2 gap-y-0.5 tabular-nums">
                <span
                  className={`text-xl font-semibold tracking-tight ${getRemainingColorClass(
                    antigravityPeakParts.tone
                  )}`}
                >
                  剩余 {antigravityPeakParts.remainingText}
                </span>
                <span className="text-xs font-medium text-slate-400">
                  已用 {antigravityPeakParts.usedText}
                </span>
              </div>
            ) : antigravityQuota?.activity ? (
              <div className="flex items-baseline gap-2 tabular-nums">
                <span className="text-xl font-semibold tracking-tight text-emerald-300">
                  {antigravityQuota.activity.sessions7d} 会话
                </span>
                <span className="text-xs text-slate-400">
                  {formatCompactNumber(antigravityQuota.activity.totalSteps)} 步
                </span>
              </div>
            ) : (
              <span className="text-xl font-semibold text-slate-500">—</span>
            )
          }
          sub={
            antigravityPeakWindow
              ? `${antigravityPeakWindow.label}${antigravityQuota?.planName ? ` · ${antigravityQuota.planName}` : ""}`
              : antigravityQuota?.statusMessage || "本地实时活跃统计"
          }
        />

        <KpiCard
          label="DeepSeek 可用余额"
          icon={<Wallet className="h-4 w-4 text-cyan-400" />}
          value={
            deepseekQuota?.status === "ok" && deepseekQuota.balance ? (
              <span className="tabular-nums text-2xl font-semibold tracking-tight text-cyan-200">
                {formatCurrencySymbol(deepseekQuota.balance.currency)}
                {formatBalanceAmount(deepseekQuota.balance.totalBalance)}
              </span>
            ) : deepseekQuota?.status === "unconfigured" ? (
              <button
                type="button"
                onClick={onJumpSettings}
                className="inline-flex items-center gap-1 text-sm font-medium text-cyan-300 hover:text-cyan-200"
              >
                <span>去配置 API Key</span>
                <ArrowRight className="h-3.5 w-3.5" />
              </button>
            ) : (
              <span className="text-xl font-semibold text-slate-500">—</span>
            )
          }
          sub={
            deepseekQuota?.status === "ok" && deepseekQuota.balance
              ? `充值 ${formatCurrencySymbol(deepseekQuota.balance.currency)}${formatBalanceAmount(deepseekQuota.balance.toppedUpBalance)} · 赠送 ${formatCurrencySymbol(deepseekQuota.balance.currency)}${formatBalanceAmount(deepseekQuota.balance.grantedBalance)}`
              : deepseekQuota?.statusMessage || "按量计费账户"
          }
        />
      </div>

      {/* Provider Quota Cards Grid */}
      <div>
        <div className="mb-3 flex items-center justify-between">
          <h3 className="text-xs font-semibold uppercase tracking-wider text-slate-400">
            Provider 额度与活跃状态
          </h3>
        </div>
        {loading && !snapshot ? (
          <div className="grid grid-cols-1 gap-3.5 lg:grid-cols-3">
            {[0, 1, 2].map((i) => (
              <div
                key={i}
                className="h-48 animate-pulse rounded-xl border border-white/[0.06] bg-[#12161F]"
              />
            ))}
          </div>
        ) : (
          <div className="grid grid-cols-1 gap-3.5 lg:grid-cols-3">
            {(snapshot?.quotas ?? []).map((quota) => (
              <ProviderQuotaCard
                key={quota.agentId}
                quota={quota}
                nowMs={nowMs}
                actions={{
                  onConfigureDeepSeek: onJumpSettings,
                  onOpenAgentApp: sessionActions.onOpenAgentApp,
                }}
              />
            ))}
          </div>
        )}
      </div>

      {/* Active & Recent Working Sessions */}
      <div>
        <div className="mb-3 flex items-center justify-between">
          <h3 className="text-xs font-semibold uppercase tracking-wider text-slate-400">
            活跃与近期工作会话
          </h3>
          <button
            type="button"
            onClick={onJumpSessions}
            className="inline-flex items-center gap-1 text-xs font-medium text-indigo-300 transition-colors hover:text-indigo-200"
          >
            <span>查看全部 ({snapshot?.sessions.length ?? 0})</span>
            <ArrowRight className="h-3.5 w-3.5" />
          </button>
        </div>

        <div className="overflow-hidden rounded-xl border border-white/[0.08] bg-[#12161F]">
          {recentSessions.length === 0 ? (
            <div className="px-6 py-10 text-center text-xs text-slate-400">
              尚未发现本地工作会话
            </div>
          ) : (
            <div className="divide-y divide-white/[0.06]">
              {recentSessions.map((session) => (
                <SessionRow
                  key={session.id}
                  session={session}
                  nowMs={nowMs}
                  selected={false}
                  onSelect={() => onSelectSession(session)}
                  actions={sessionActions}
                />
              ))}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

function KpiCard({
  label,
  icon,
  value,
  sub,
}: {
  label: string;
  icon: React.ReactNode;
  value: React.ReactNode;
  sub: string;
}) {
  return (
    <div className="rounded-xl border border-white/[0.08] bg-[#12161F] p-4 transition-colors hover:border-white/[0.12]">
      <div className="flex items-center justify-between gap-2">
        <span className="text-xs font-medium text-slate-400">{label}</span>
        {icon}
      </div>
      <div className="mt-2.5 flex min-h-[32px] items-center">{value}</div>
      <p className="mt-1.5 truncate text-[11px] text-slate-500" title={sub}>
        {sub}
      </p>
    </div>
  );
}

/* -------------------------------------------------------------------------- */
/*  Working Sessions Tab                                                      */
/* -------------------------------------------------------------------------- */

function SessionsTab({
  sessions,
  loading,
  nowMs,
  selectedSessionId,
  onSelectSession,
  sessionActions,
}: {
  sessions: WorkingSession[];
  loading: boolean;
  nowMs: number;
  selectedSessionId: string | null;
  onSelectSession: (session: WorkingSession) => void;
  sessionActions: SessionActionHandlers;
}) {
  const [query, setQuery] = useState("");
  const [agentFilter, setAgentFilter] = useState<string>("all");
  const [statusFilter, setStatusFilter] = useState<"all" | "running" | "idle">(
    "all"
  );

  // Discover dynamic agent filters cleanly while guaranteeing Codex + Antigravity options
  const agentOptions = useMemo(() => {
    const map = new Map<string, string>([
      ["codex", "Codex"],
      ["antigravity", "Antigravity"],
    ]);
    for (const s of sessions) {
      if (!map.has(s.agentId)) {
        map.set(s.agentId, s.agentName || s.agentId);
      }
    }
    return [
      { id: "all", label: "全部 Agent" },
      ...Array.from(map.entries()).map(([id, label]) => ({ id, label })),
    ];
  }, [sessions]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return [...sessions]
      .filter((s) => {
        if (agentFilter !== "all" && s.agentId !== agentFilter) return false;
        if (statusFilter === "running" && s.status !== "running") return false;
        if (statusFilter === "idle" && s.status === "running") return false;
        if (!q) return true;
        return (
          (s.title ?? "").toLowerCase().includes(q) ||
          (s.cwd && s.cwd.toLowerCase().includes(q)) ||
          (s.model && s.model.toLowerCase().includes(q)) ||
          (s.gitBranch && s.gitBranch.toLowerCase().includes(q)) ||
          (s.preview && s.preview.toLowerCase().includes(q))
        );
      })
      .sort((a, b) => {
        const aRun = a.status === "running" ? 0 : 1;
        const bRun = b.status === "running" ? 0 : 1;
        if (aRun !== bRun) return aRun - bRun;
        return b.updatedAt.localeCompare(a.updatedAt);
      });
  }, [sessions, query, agentFilter, statusFilter]);

  return (
    <div className="mx-auto max-w-6xl space-y-4">
      <div>
        <h2 className="text-lg font-semibold tracking-tight text-slate-100">
          工作会话 Working Sessions
        </h2>
        <p className="mt-0.5 text-xs text-slate-400">
          点击任意会话查看完整上下文、工作目录与快捷操作
        </p>
      </div>

      {/* Filter Toolbar */}
      <div className="flex flex-wrap items-center gap-3 rounded-xl border border-white/[0.08] bg-[#12161F] p-3">
        {/* Search Input */}
        <div className="relative min-w-[220px] flex-1">
          <Search className="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-slate-500" />
          <input
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="搜索标题、目录路径、模型或 Git 分支…"
            className="w-full rounded-lg border border-white/[0.08] bg-[#0B0D12] py-1.5 pl-8 pr-7 text-xs text-slate-100 placeholder:text-slate-500 focus:border-indigo-400/50 focus:outline-none"
          />
          {query && (
            <button
              type="button"
              onClick={() => setQuery("")}
              aria-label="清空搜索"
              className="absolute right-2 top-1/2 -translate-y-1/2 text-slate-500 hover:text-slate-300"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          )}
        </div>

        {/* Agent Filter Pills */}
        <div className="flex items-center gap-1 rounded-lg border border-white/[0.07] bg-[#0B0D12] p-0.5">
          {agentOptions.map((opt) => (
            <button
              key={opt.id}
              type="button"
              onClick={() => setAgentFilter(opt.id)}
              className={`rounded-md px-2.5 py-1 text-xs font-medium transition-colors ${
                agentFilter === opt.id
                  ? "bg-[#191F2C] text-white"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              {opt.label}
            </button>
          ))}
        </div>

        {/* Status Filter Pills */}
        <div className="flex items-center gap-1 rounded-lg border border-white/[0.07] bg-[#0B0D12] p-0.5">
          {(
            [
              { id: "all", label: "全部" },
              { id: "running", label: "运行中" },
              { id: "idle", label: "空闲" },
            ] as const
          ).map((opt) => (
            <button
              key={opt.id}
              type="button"
              onClick={() => setStatusFilter(opt.id)}
              className={`rounded-md px-2.5 py-1 text-xs font-medium transition-colors ${
                statusFilter === opt.id
                  ? "bg-[#191F2C] text-white"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              {opt.label}
            </button>
          ))}
        </div>
      </div>

      {/* Results Count */}
      <div className="flex items-center justify-between px-1 text-[11px] text-slate-400">
        <span className="tabular-nums">
          显示 {filtered.length} / {sessions.length} 个会话
        </span>
        {(query || agentFilter !== "all" || statusFilter !== "all") && (
          <button
            type="button"
            onClick={() => {
              setQuery("");
              setAgentFilter("all");
              setStatusFilter("all");
            }}
            className="text-indigo-300 hover:text-indigo-200"
          >
            重置筛选
          </button>
        )}
      </div>

      {/* Sessions Table/List */}
      <div className="overflow-hidden rounded-xl border border-white/[0.08] bg-[#12161F]">
        {loading && sessions.length === 0 ? (
          <div className="space-y-2 p-4">
            {[0, 1, 2, 3].map((i) => (
              <div
                key={i}
                className="h-14 animate-pulse rounded-lg bg-white/[0.03]"
              />
            ))}
          </div>
        ) : filtered.length === 0 ? (
          <div className="px-6 py-12 text-center">
            <p className="text-sm text-slate-300">没有匹配的工作会话</p>
            <p className="mt-1 text-xs text-slate-500">
              尝试切换过滤条件或清空搜索关键词
            </p>
          </div>
        ) : (
          <div className="divide-y divide-white/[0.06]">
            {filtered.map((session) => (
              <SessionRow
                key={session.id}
                session={session}
                nowMs={nowMs}
                selected={selectedSessionId === session.id}
                onSelect={() => onSelectSession(session)}
                actions={sessionActions}
              />
            ))}
          </div>
        )}
      </div>
    </div>
  );
}

function SessionRow({
  session,
  nowMs,
  selected,
  onSelect,
  actions,
}: {
  session: WorkingSession;
  nowMs: number;
  selected: boolean;
  onSelect: () => void;
  actions: SessionActionHandlers;
}) {
  const displayTitle = session.title?.trim() || "未命名会话";

  return (
    <div
      role="button"
      tabIndex={0}
      onClick={onSelect}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          onSelect();
        }
      }}
      className={`group flex cursor-pointer items-center justify-between gap-4 px-4 py-3 transition-colors ${
        selected
          ? "bg-indigo-500/10"
          : "hover:bg-[#191F2C]/85"
      }`}
    >
      {/* Left: Status + Title + Meta */}
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-2">
          <StatusDot status={session.status} size="sm" />
          <AgentPill agentId={session.agentId} label={session.agentName} />
          <span
            className="min-w-0 truncate text-xs font-semibold text-slate-100"
            title={displayTitle}
          >
            {displayTitle}
          </span>
        </div>

        <div className="mt-1.5 flex flex-wrap items-center gap-x-2.5 gap-y-1 text-[11px] text-slate-400">
          <span
            className="max-w-[260px] truncate font-mono text-slate-400"
            title={session.cwd ?? undefined}
          >
            {shortenPath(session.cwd)}
          </span>

          {session.model && (
            <span className="rounded border border-white/[0.08] bg-[#0B0D12]/80 px-1.5 py-[1px] font-mono text-[10px] text-slate-300">
              {session.model}
            </span>
          )}

          {session.gitBranch && (
            <span className="inline-flex max-w-[160px] items-center gap-1 rounded border border-cyan-500/15 bg-cyan-500/[0.06] px-1.5 py-[1px] font-mono text-[10px] text-cyan-300/90">
              <GitBranch className="h-2.5 w-2.5 shrink-0" />
              <span className="truncate">{session.gitBranch}</span>
            </span>
          )}

          {session.tokensUsed !== null && (
            <span className="tabular-nums text-[10px] text-slate-400">
              {formatCompactNumber(session.tokensUsed)} tokens
            </span>
          )}

          {session.stepCount !== null && (
            <span className="tabular-nums text-[10px] text-slate-400">
              {formatCompactNumber(session.stepCount)} steps
            </span>
          )}

          {session.pid !== null && session.status === "running" && (
            <span className="font-mono tabular-nums text-[10px] text-emerald-400/90">
              PID {session.pid}
            </span>
          )}
        </div>
      </div>

      {/* Right: Relative Time + Quick Actions */}
      <div className="flex shrink-0 items-center gap-3">
        <span className="hidden tabular-nums text-[11px] text-slate-500 sm:inline">
          {formatRelativeTime(session.updatedAt, nowMs)}
        </span>

        <div
          className="flex items-center gap-1"
          onClick={(e) => e.stopPropagation()}
        >
          <button
            type="button"
            disabled={!session.cwd}
            onClick={() => session.cwd && actions.onOpenDirectory(session.cwd)}
            title={session.cwd ? `打开目录: ${session.cwd}` : "无本地目录"}
            aria-label="打开目录"
            className="flex h-7 w-7 items-center justify-center rounded-md border border-transparent text-slate-400 transition-colors hover:border-white/[0.08] hover:bg-white/[0.08] hover:text-slate-100 disabled:cursor-not-allowed disabled:opacity-30"
          >
            <FolderOpen className="h-3.5 w-3.5" />
          </button>

          <button
            type="button"
            disabled={!session.cwd}
            onClick={() => session.cwd && actions.onOpenTerminal(session.cwd)}
            title={session.cwd ? `打开终端: ${session.cwd}` : "无本地目录"}
            aria-label="打开终端"
            className="flex h-7 w-7 items-center justify-center rounded-md border border-transparent text-slate-400 transition-colors hover:border-white/[0.08] hover:bg-white/[0.08] hover:text-slate-100 disabled:cursor-not-allowed disabled:opacity-30"
          >
            <Terminal className="h-3.5 w-3.5" />
          </button>

          <button
            type="button"
            onClick={() => actions.onOpenAgentApp(session.agentId)}
            title={`打开 ${session.agentName}`}
            aria-label="打开应用"
            className="flex h-7 w-7 items-center justify-center rounded-md border border-transparent text-slate-400 transition-colors hover:border-white/[0.08] hover:bg-white/[0.08] hover:text-indigo-300"
          >
            <ExternalLink className="h-3.5 w-3.5" />
          </button>

          {session.canStop && session.pid !== null && (
            <StopSessionButton
              pid={session.pid}
              onConfirmStop={actions.onStopSession}
            />
          )}
        </div>
      </div>
    </div>
  );
}

/* -------------------------------------------------------------------------- */
/*  Quotas Tab                                                                */
/* -------------------------------------------------------------------------- */

function QuotasTab({
  snapshot,
  loading,
  nowMs,
  onJumpSettings,
  onOpenAgentApp,
}: {
  snapshot: DashboardSnapshot | null;
  loading: boolean;
  nowMs: number;
  onJumpSettings: () => void;
  onOpenAgentApp: (agentId: string) => void;
}) {
  return (
    <div className="mx-auto max-w-6xl space-y-6">
      <div>
        <h2 className="text-lg font-semibold tracking-tight text-slate-100">
          额度与用量 Quotas
        </h2>
        <p className="mt-0.5 text-xs text-slate-400">
          统一监控订阅制 Coding Plan 速率窗口、预付费 API 账户余额与本地 Agent 活跃度
        </p>
      </div>

      {loading && !snapshot ? (
        <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
          {[0, 1, 2].map((i) => (
            <div
              key={i}
              className="h-56 animate-pulse rounded-xl border border-white/[0.06] bg-[#12161F]"
            />
          ))}
        </div>
      ) : (
        <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
          {(snapshot?.quotas ?? []).map((quota) => (
            <ProviderQuotaCard
              key={quota.agentId}
              quota={quota}
              nowMs={nowMs}
              detailed
              actions={{
                onConfigureDeepSeek: onJumpSettings,
                onOpenAgentApp,
              }}
            />
          ))}
        </div>
      )}

      {/* Extensible Provider Architecture Hint */}
      <div className="rounded-xl border border-white/[0.08] bg-[#12161F]/70 p-4">
        <div className="flex items-start gap-3">
          <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-white/[0.08] bg-[#191F2C] text-slate-300">
            <Code2 className="h-4 w-4" />
          </div>
          <div className="min-w-0 flex-1">
            <h3 className="text-xs font-semibold text-slate-200">
              如何扩展接入新的 Agent / Provider？
            </h3>
            <p className="mt-1 text-xs leading-relaxed text-slate-400">
              Agent Hub 的数据契约原生支持三种配额模型：
              <code className="mx-1 rounded bg-white/[0.06] px-1.5 py-0.5 font-mono text-[11px] text-indigo-300">
                coding_plan
              </code>
              （如 Claude Code / Cursor 速率窗口）、
              <code className="mx-1 rounded bg-white/[0.06] px-1.5 py-0.5 font-mono text-[11px] text-cyan-300">
                api_balance
              </code>
              （如 OpenRouter / Anthropic / DeepSeek 余额接口）与
              <code className="mx-1 rounded bg-white/[0.06] px-1.5 py-0.5 font-mono text-[11px] text-emerald-300">
                activity_only
              </code>
              （本地日志/进程活跃统计）。在后端{" "}
              <code className="font-mono text-[11px] text-slate-300">
                src-tauri/src/providers/
              </code>{" "}
              新增模块并返回{" "}
              <code className="font-mono text-[11px] text-slate-300">
                AgentQuotaSummary
              </code>{" "}
              后，界面会自动渲染对应卡片与会话过滤项。
            </p>
          </div>
        </div>
      </div>
    </div>
  );
}

/* -------------------------------------------------------------------------- */
/*  Settings Tab                                                              */
/* -------------------------------------------------------------------------- */

function SettingsTab({
  settings,
  onUpdateSettings,
}: {
  settings: AppSettings | null;
  onUpdateSettings: (payload: UpdateSettingsPayload) => Promise<void>;
}) {
  const [apiKeyInput, setApiKeyInput] = useState("");
  const [showKey, setShowKey] = useState(false);
  const [savingKey, setSavingKey] = useState(false);
  const [clearingKey, setClearingKey] = useState(false);

  const [refreshSecs, setRefreshSecs] = useState<number>(
    settings?.refreshIntervalSecs ?? 15
  );
  const [savingInterval, setSavingInterval] = useState(false);

  const [codexHome, setCodexHome] = useState(settings?.codexHome ?? "~/.codex");
  const [antigravityHome, setAntigravityHome] = useState(
    settings?.antigravityHome ?? "~/.gemini/antigravity"
  );
  const [savingPaths, setSavingPaths] = useState(false);

  useEffect(() => {
    if (!settings) return;
    setRefreshSecs(settings.refreshIntervalSecs);
    setCodexHome(settings.codexHome);
    setAntigravityHome(settings.antigravityHome);
  }, [settings]);

  const pathsDirty =
    !!settings &&
    (codexHome.trim() !== settings.codexHome ||
      antigravityHome.trim() !== settings.antigravityHome);

  const handleSaveApiKey = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = apiKeyInput.trim();
    if (!trimmed) return;
    setSavingKey(true);
    try {
      await onUpdateSettings({ deepseekApiKey: trimmed });
      setApiKeyInput("");
      setShowKey(false);
    } finally {
      setSavingKey(false);
    }
  };

  const handleClearApiKey = async () => {
    setClearingKey(true);
    try {
      await onUpdateSettings({ deepseekApiKey: "" });
      setApiKeyInput("");
    } finally {
      setClearingKey(false);
    }
  };

  const handleSelectInterval = async (secs: number) => {
    setRefreshSecs(secs);
    setSavingInterval(true);
    try {
      await onUpdateSettings({ refreshIntervalSecs: secs });
    } finally {
      setSavingInterval(false);
    }
  };

  const handleSavePaths = async (e: React.FormEvent) => {
    e.preventDefault();
    setSavingPaths(true);
    try {
      await onUpdateSettings({
        codexHome: codexHome.trim(),
        antigravityHome: antigravityHome.trim(),
      });
    } finally {
      setSavingPaths(false);
    }
  };

  return (
    <div className="mx-auto max-w-3xl space-y-5">
      <div>
        <h2 className="text-lg font-semibold tracking-tight text-slate-100">
          设置 Settings
        </h2>
        <p className="mt-0.5 text-xs text-slate-400">
          管理 API 密钥、后台轮询频率及本地 Agent 数据目录
        </p>
      </div>

      {/* DeepSeek API Key Card */}
      <section className="rounded-xl border border-white/[0.08] bg-[#12161F] p-5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2.5">
            <div className="flex h-8 w-8 items-center justify-center rounded-lg border border-cyan-400/20 bg-cyan-500/12 text-cyan-300">
              <KeyRound className="h-4 w-4" />
            </div>
            <div>
              <h3 className="text-sm font-semibold text-slate-100">
                DeepSeek API Key
              </h3>
              <p className="text-[11px] text-slate-400">
                用于调用官方{" "}
                <code className="font-mono text-slate-300">
                  GET /user/balance
                </code>{" "}
                查询账户余额
              </p>
            </div>
          </div>

          {settings?.deepseekApiKeyConfigured ? (
            <span className="inline-flex items-center gap-1.5 rounded-full border border-emerald-500/25 bg-emerald-500/10 px-2.5 py-0.5 font-mono text-[11px] text-emerald-300">
              <Check className="h-3 w-3" />
              <span>已配置 {settings.deepseekApiKeyMasked ?? "sk-****"}</span>
            </span>
          ) : (
            <span className="inline-flex items-center rounded-full border border-amber-500/25 bg-amber-500/10 px-2.5 py-0.5 text-[11px] text-amber-300">
              未配置
            </span>
          )}
        </div>

        <form onSubmit={handleSaveApiKey} className="mt-4 space-y-3">
          <div className="flex gap-2">
            <div className="relative flex-1">
              <input
                type={showKey ? "text" : "password"}
                value={apiKeyInput}
                onChange={(e) => setApiKeyInput(e.target.value)}
                placeholder={
                  settings?.deepseekApiKeyConfigured
                    ? "输入新的 DeepSeek API Key 以覆盖保存…"
                    : "sk-..."
                }
                autoComplete="off"
                spellCheck={false}
                className="w-full rounded-lg border border-white/[0.1] bg-[#0B0D12] py-2 pl-3 pr-9 font-mono text-xs text-slate-100 placeholder:font-sans placeholder:text-slate-500 focus:border-cyan-400/50 focus:outline-none"
              />
              <button
                type="button"
                onClick={() => setShowKey((prev) => !prev)}
                aria-label={showKey ? "隐藏密钥" : "显示密钥"}
                className="absolute right-2.5 top-1/2 -translate-y-1/2 text-slate-400 hover:text-slate-200"
              >
                {showKey ? (
                  <EyeOff className="h-3.5 w-3.5" />
                ) : (
                  <Eye className="h-3.5 w-3.5" />
                )}
              </button>
            </div>

            <button
              type="submit"
              disabled={!apiKeyInput.trim() || savingKey}
              className="inline-flex shrink-0 items-center gap-1.5 rounded-lg border border-cyan-400/30 bg-cyan-500/15 px-3.5 py-2 text-xs font-medium text-cyan-200 transition-colors hover:bg-cyan-500/25 disabled:cursor-not-allowed disabled:opacity-45"
            >
              {savingKey && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
              <span>保存 Key</span>
            </button>

            {settings?.deepseekApiKeyConfigured && (
              <button
                type="button"
                onClick={handleClearApiKey}
                disabled={clearingKey}
                className="inline-flex shrink-0 items-center gap-1.5 rounded-lg border border-rose-500/25 bg-rose-500/10 px-3 py-2 text-xs font-medium text-rose-300 transition-colors hover:bg-rose-500/20 disabled:opacity-50"
              >
                {clearingKey ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <Trash2 className="h-3.5 w-3.5" />
                )}
                <span>清除</span>
              </button>
            )}
          </div>

          <div className="flex items-start gap-2 rounded-lg border border-white/[0.06] bg-[#0B0D12]/65 px-3 py-2 text-[11px] leading-relaxed text-slate-400">
            <ShieldCheck className="mt-0.5 h-3.5 w-3.5 shrink-0 text-emerald-400" />
            <span>
              密钥仅保存在本机用户配置目录（Unix 文件权限严格设为{" "}
              <code className="font-mono text-slate-300">0600</code>
              ），仅在请求 DeepSeek 官方接口时使用，前端界面永不回传明文。
            </span>
          </div>
        </form>
      </section>

      {/* Auto-Refresh Interval Card */}
      <section className="rounded-xl border border-white/[0.08] bg-[#12161F] p-5">
        <div className="flex items-center justify-between">
          <div>
            <h3 className="text-sm font-semibold text-slate-100">
              自动刷新频率
            </h3>
            <p className="mt-0.5 text-[11px] text-slate-400">
              后台轮询本地数据库、运行中进程及远程余额的时间间隔
            </p>
          </div>
          {savingInterval && (
            <span className="inline-flex items-center gap-1 text-[11px] text-indigo-300">
              <Loader2 className="h-3 w-3 animate-spin" />
              保存中
            </span>
          )}
        </div>

        <div className="mt-3.5 flex flex-wrap gap-2">
          {REFRESH_OPTIONS.map((secs) => {
            const active = refreshSecs === secs;
            return (
              <button
                key={secs}
                type="button"
                onClick={() => handleSelectInterval(secs)}
                className={`rounded-lg border px-3.5 py-1.5 text-xs font-medium tabular-nums transition-colors ${
                  active
                    ? "border-indigo-400/40 bg-indigo-500/20 text-indigo-200"
                    : "border-white/[0.08] bg-[#0B0D12] text-slate-400 hover:border-white/[0.16] hover:text-slate-200"
                }`}
              >
                {secs}s
              </button>
            );
          })}
        </div>
      </section>

      {/* Local Data Paths Card */}
      <section className="rounded-xl border border-white/[0.08] bg-[#12161F] p-5">
        <h3 className="text-sm font-semibold text-slate-100">
          本地 Agent 数据目录
        </h3>
        <p className="mt-0.5 text-[11px] text-slate-400">
          自定义本地 SQLite 与会话日志扫描路径（支持 <code className="font-mono">~/</code> 前缀）
        </p>

        <form onSubmit={handleSavePaths} className="mt-4 space-y-3.5">
          <div>
            <label
              htmlFor="codex-home-input"
              className="mb-1.5 block text-xs font-medium text-slate-300"
            >
              Codex Home 目录
            </label>
            <input
              id="codex-home-input"
              type="text"
              value={codexHome}
              onChange={(e) => setCodexHome(e.target.value)}
              placeholder="~/.codex"
              spellCheck={false}
              className="w-full rounded-lg border border-white/[0.1] bg-[#0B0D12] px-3 py-2 font-mono text-xs text-slate-100 placeholder:text-slate-500 focus:border-indigo-400/50 focus:outline-none"
            />
          </div>

          <div>
            <label
              htmlFor="antigravity-home-input"
              className="mb-1.5 block text-xs font-medium text-slate-300"
            >
              Antigravity Home 目录
            </label>
            <input
              id="antigravity-home-input"
              type="text"
              value={antigravityHome}
              onChange={(e) => setAntigravityHome(e.target.value)}
              placeholder="~/.gemini/antigravity"
              spellCheck={false}
              className="w-full rounded-lg border border-white/[0.1] bg-[#0B0D12] px-3 py-2 font-mono text-xs text-slate-100 placeholder:text-slate-500 focus:border-indigo-400/50 focus:outline-none"
            />
          </div>

          <div className="flex items-center justify-end gap-2 pt-1">
            <button
              type="submit"
              disabled={!pathsDirty || savingPaths}
              className="inline-flex items-center gap-1.5 rounded-lg border border-indigo-400/30 bg-indigo-500/20 px-4 py-1.5 text-xs font-medium text-indigo-100 transition-colors hover:bg-indigo-500/30 disabled:cursor-not-allowed disabled:opacity-45"
            >
              {savingPaths && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
              <span>保存目录配置</span>
            </button>
          </div>
        </form>
      </section>
    </div>
  );
}
