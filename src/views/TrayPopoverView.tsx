import {
  ArrowUpRight,
  ExternalLink,
  FolderOpen,
  Power,
  RefreshCw,
  Terminal,
  Zap,
} from "lucide-react";
import type { DashboardSnapshot, WorkingSession } from "../types";
import {
  formatRelativeTime,
  formatTimeClock,
  getPathBasename,
} from "../utils/format";
import {
  AgentPill,
  BrandMark,
  StatusDot,
  StopSessionButton,
} from "../components/AgentBadge";
import { TrayQuotaStrip } from "../components/QuotaCards";
import type { SessionActionHandlers } from "../components/SessionDetailDrawer";

const MAX_TRAY_SESSIONS = 12;

export function TrayPopoverView({
  snapshot,
  loading,
  refreshing,
  nowMs,
  isPreview,
  onRefresh,
  onOpenMainWindow,
  onOpenMainSettings,
  onQuit,
  sessionActions,
}: {
  snapshot: DashboardSnapshot | null;
  loading: boolean;
  refreshing: boolean;
  nowMs: number;
  isPreview: boolean;
  onRefresh: () => void;
  onOpenMainWindow: () => void;
  onOpenMainSettings: () => void;
  onQuit: () => void;
  sessionActions: SessionActionHandlers;
}) {
  const runningCount = snapshot?.runningCount ?? 0;
  const allSessions = snapshot?.sessions ?? [];

  // Ensure running sessions are pinned at the top, preserving recency order
  const sortedSessions = [...allSessions].sort((a, b) => {
    const aRun = a.status === "running" ? 0 : 1;
    const bRun = b.status === "running" ? 0 : 1;
    if (aRun !== bRun) return aRun - bRun;
    return b.updatedAt.localeCompare(a.updatedAt);
  });

  const visibleSessions = sortedSessions.slice(0, MAX_TRAY_SESSIONS);
  const hasMoreSessions = sortedSessions.length > MAX_TRAY_SESSIONS;

  return (
    <div className="flex h-full w-full flex-col overflow-hidden bg-[#0B0D12] text-slate-100">
      {/* Compact 44px Header */}
      <header className="flex h-11 shrink-0 items-center justify-between gap-2 border-b border-white/[0.08] bg-[#10141C] px-3">
        <div className="flex min-w-0 items-center gap-2">
          <BrandMark size="sm" />
          <span className="truncate text-[13px] font-semibold tracking-tight text-slate-100">
            Agent Hub
          </span>
          {isPreview && (
            <span className="rounded border border-amber-400/25 bg-amber-500/10 px-1 py-[1px] text-[9px] font-medium text-amber-300">
              Preview
            </span>
          )}
        </div>

        <div className="flex shrink-0 items-center gap-1.5">
          {runningCount > 0 ? (
            <span className="inline-flex items-center gap-1 rounded-full border border-emerald-500/30 bg-emerald-500/12 px-2 py-0.5 text-[11px] font-medium tabular-nums text-emerald-300">
              <Zap className="h-3 w-3 fill-emerald-400 text-emerald-400" />
              <span>{runningCount} 运行中</span>
            </span>
          ) : (
            <span className="inline-flex items-center gap-1 rounded-full border border-white/[0.08] bg-white/[0.04] px-2 py-0.5 text-[11px] text-slate-400">
              <span className="h-1.5 w-1.5 rounded-full bg-slate-500" />
              <span>空闲</span>
            </span>
          )}

          <button
            type="button"
            onClick={onRefresh}
            disabled={refreshing}
            title="强制刷新实时配额与会话 (⌘R)"
            aria-label="强制刷新实时配额与会话"
            className="flex h-6 w-6 items-center justify-center rounded-md border border-white/[0.08] bg-[#161B26] text-slate-300 transition-colors hover:border-white/[0.16] hover:bg-[#191F2C] hover:text-white disabled:opacity-60"
          >
            <RefreshCw
              className={`h-3 w-3 ${refreshing ? "animate-spin text-indigo-300" : ""}`}
            />
          </button>

          <button
            type="button"
            onClick={onOpenMainWindow}
            className="inline-flex h-6 items-center gap-0.5 rounded-md border border-indigo-400/25 bg-indigo-500/15 px-2 text-[11px] font-medium text-indigo-200 transition-colors hover:bg-indigo-500/25 hover:text-white"
          >
            <span>主窗口</span>
            <ArrowUpRight className="h-3 w-3" />
          </button>
        </div>
      </header>

      {/* Quota & Balance Compact Strip */}
      <div className="shrink-0 border-b border-white/[0.07] px-2.5 py-1.5">
        {loading && !snapshot ? (
          <div className="space-y-1.5">
            <div className="h-14 animate-pulse rounded-lg bg-[#12161F]" />
            <div className="h-20 animate-pulse rounded-lg bg-[#12161F]" />
            <div className="h-8 animate-pulse rounded-lg bg-[#12161F]" />
          </div>
        ) : snapshot ? (
          <TrayQuotaStrip
            quotas={snapshot.quotas}
            nowMs={nowMs}
            onConfigureDeepSeek={onOpenMainSettings}
          />
        ) : (
          <div className="rounded-lg border border-white/[0.08] bg-[#12161F] px-3 py-2 text-xs text-slate-400">
            等待加载 Agent 状态…
          </div>
        )}
      </div>

      {/* Scrollable Working Sessions List */}
      <div className="flex min-h-0 flex-1 flex-col">
        <div className="flex shrink-0 items-center justify-between px-3 pb-1 pt-1.5">
          <span className="text-[11px] font-medium tracking-wide text-slate-400">
            Working Sessions
          </span>
          <span className="tabular-nums text-[10px] text-slate-500">
            共 {sortedSessions.length} 个会话
          </span>
        </div>

        <div className="min-h-0 flex-1 overflow-y-auto px-2 pb-2">
          {visibleSessions.length === 0 ? (
            <div className="flex h-full min-h-[100px] flex-col items-center justify-center rounded-lg border border-dashed border-white/[0.08] bg-[#12161F]/40 px-4 text-center">
              <p className="text-xs text-slate-400">暂无活跃或近期工作会话</p>
              <p className="mt-1 text-[10px] text-slate-500">
                启动 Codex 或 Antigravity 后将自动出现在此处
              </p>
            </div>
          ) : (
            <div className="space-y-1">
              {visibleSessions.map((session) => (
                <TraySessionRow
                  key={session.id}
                  session={session}
                  nowMs={nowMs}
                  actions={sessionActions}
                />
              ))}

              {hasMoreSessions && (
                <button
                  type="button"
                  onClick={onOpenMainWindow}
                  className="mt-1 flex w-full items-center justify-center gap-1 rounded-lg border border-white/[0.07] bg-[#12161F]/80 py-1.5 text-[11px] font-medium text-indigo-300 transition-colors hover:border-indigo-400/25 hover:bg-[#191F2C]"
                >
                  <span>在主窗口查看全部 {sortedSessions.length} 个会话</span>
                  <ArrowUpRight className="h-3 w-3" />
                </button>
              )}
            </div>
          )}
        </div>
      </div>

      {/* Compact 32px Footer */}
      <footer className="flex h-8 shrink-0 items-center justify-between border-t border-white/[0.08] bg-[#10141C] px-3 text-[11px] text-slate-500">
        <span className="tabular-nums">
          {snapshot
            ? `更新于 ${formatTimeClock(snapshot.collectedAt)}`
            : "尚未同步"}
        </span>
        <button
          type="button"
          onClick={onQuit}
          className="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[11px] text-slate-400 transition-colors hover:bg-rose-500/15 hover:text-rose-300"
        >
          <Power className="h-3 w-3" />
          <span>退出</span>
        </button>
      </footer>
    </div>
  );
}

function TraySessionRow({
  session,
  nowMs,
  actions,
}: {
  session: WorkingSession;
  nowMs: number;
  actions: SessionActionHandlers;
}) {
  const isRunning = session.status === "running";
  const displayTitle = session.title?.trim() || "未命名会话";

  return (
    <div
      className={`group rounded-lg border px-2.5 py-1.5 transition-colors ${
        isRunning
          ? "border-emerald-500/20 bg-[#12191E] hover:border-emerald-500/35 hover:bg-[#162026]"
          : "border-white/[0.06] bg-[#12161F] hover:border-white/[0.12] hover:bg-[#191F2C]"
      }`}
    >
      <div className="flex items-center gap-2">
        <StatusDot status={session.status} size="xs" />
        <AgentPill
          agentId={session.agentId}
          label={session.agentName}
          compact
        />
        <span
          className="min-w-0 flex-1 truncate text-xs font-medium text-slate-100"
          title={displayTitle}
        >
          {displayTitle}
        </span>
      </div>

      <div className="mt-1.5 flex items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-1.5 text-[10px] text-slate-400">
          <span
            className="max-w-[115px] truncate font-mono text-slate-400"
            title={session.cwd ?? undefined}
          >
            {getPathBasename(session.cwd)}
          </span>
          <span className="text-slate-600">·</span>
          <span className="shrink-0 tabular-nums text-slate-500">
            {formatRelativeTime(session.updatedAt, nowMs)}
          </span>
        </div>

        {/* Compact Quick Action Icons */}
        <div className="flex shrink-0 items-center gap-0.5">
          {session.cwd && (
            <>
              <button
                type="button"
                onClick={() => session.cwd && actions.onOpenDirectory(session.cwd)}
                title={`打开目录: ${session.cwd}`}
                aria-label="打开目录"
                className="flex h-6 w-6 items-center justify-center rounded text-slate-400 transition-colors hover:bg-white/[0.08] hover:text-slate-100"
              >
                <FolderOpen className="h-3 w-3" />
              </button>
              <button
                type="button"
                onClick={() => session.cwd && actions.onOpenTerminal(session.cwd)}
                title={`在此目录打开终端: ${session.cwd}`}
                aria-label="打开终端"
                className="flex h-6 w-6 items-center justify-center rounded text-slate-400 transition-colors hover:bg-white/[0.08] hover:text-slate-100"
              >
                <Terminal className="h-3 w-3" />
              </button>
            </>
          )}
          <button
            type="button"
            onClick={() => actions.onOpenAgentApp(session.agentId)}
            title={`打开 ${session.agentName}`}
            aria-label="打开应用"
            className="flex h-6 w-6 items-center justify-center rounded text-slate-400 transition-colors hover:bg-white/[0.08] hover:text-indigo-300"
          >
            <ExternalLink className="h-3 w-3" />
          </button>

          {session.canStop && session.pid !== null && (
            <StopSessionButton
              pid={session.pid}
              onConfirmStop={actions.onStopSession}
              compact
            />
          )}
        </div>
      </div>
    </div>
  );
}
