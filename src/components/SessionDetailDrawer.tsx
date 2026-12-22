import { useEffect, useState } from "react";
import {
  Check,
  Clock,
  Copy,
  Cpu,
  ExternalLink,
  FolderOpen,
  GitBranch,
  Hash,
  Layers,
  Terminal,
  X,
} from "lucide-react";
import type { WorkingSession } from "../types";
import {
  formatCompactNumber,
  formatDateTime,
  formatRelativeTime,
} from "../utils/format";
import { AgentPill, StatusDot, StopSessionButton } from "./AgentBadge";

export interface SessionActionHandlers {
  onOpenDirectory: (path: string) => void;
  onOpenTerminal: (path: string) => void;
  onOpenAgentApp: (agentId: string) => void;
  onStopSession: (pid: number) => Promise<void> | void;
}

export function SessionDetailDrawer({
  session,
  nowMs,
  onClose,
  actions,
}: {
  session: WorkingSession | null;
  nowMs: number;
  onClose: () => void;
  actions: SessionActionHandlers;
}) {
  const [copiedPath, setCopiedPath] = useState(false);

  useEffect(() => {
    setCopiedPath(false);
  }, [session?.id]);

  useEffect(() => {
    if (!session) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [session, onClose]);

  if (!session) return null;

  const displayTitle = session.title?.trim() || "未命名会话";

  const handleCopyCwd = async () => {
    if (!session.cwd) return;
    try {
      await navigator.clipboard.writeText(session.cwd);
      setCopiedPath(true);
      window.setTimeout(() => setCopiedPath(false), 1800);
    } catch {
      // Clipboard may be restricted in some environments
    }
  };

  return (
    <div
      className="fixed inset-0 z-40 flex justify-end bg-black/45 backdrop-blur-[1px]"
      onClick={onClose}
    >
      <aside
        className="animate-drawer-in flex h-full w-[420px] max-w-[92vw] flex-col border-l border-white/[0.1] bg-[#0F131B] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
        aria-label="会话详情"
      >
        {/* Header */}
        <div className="flex items-start justify-between gap-3 border-b border-white/[0.08] px-5 py-4">
          <div className="min-w-0 flex-1">
            <div className="flex items-center gap-2">
              <StatusDot status={session.status} size="sm" />
              <AgentPill agentId={session.agentId} label={session.agentName} />
              <span className="text-[11px] font-medium text-slate-400">
                {session.status === "running"
                  ? "运行中"
                  : session.status === "error"
                    ? "异常"
                    : "空闲"}
              </span>
            </div>
            <h2
              className="mt-2 line-clamp-3 break-words text-sm font-semibold leading-snug text-slate-100"
              title={displayTitle}
            >
              {displayTitle}
            </h2>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label="关闭详情"
            className="flex h-7 w-7 shrink-0 items-center justify-center rounded-md border border-transparent text-slate-400 transition-colors hover:border-white/[0.08] hover:bg-[#191F2C] hover:text-slate-100"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Scrollable Content */}
        <div className="flex-1 space-y-4 overflow-y-auto px-5 py-4">
          {/* Working Directory */}
          <div className="rounded-lg border border-white/[0.08] bg-[#12161F] p-3">
            <div className="flex items-center justify-between gap-2">
              <span className="text-[11px] font-medium text-slate-400">
                工作目录 (cwd)
              </span>
              {session.cwd && (
                <button
                  type="button"
                  onClick={handleCopyCwd}
                  className="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[11px] text-slate-300 transition-colors hover:bg-white/[0.08] hover:text-white"
                >
                  {copiedPath ? (
                    <>
                      <Check className="h-3 w-3 text-emerald-400" />
                      <span className="text-emerald-300">已复制</span>
                    </>
                  ) : (
                    <>
                      <Copy className="h-3 w-3" />
                      <span>复制路径</span>
                    </>
                  )}
                </button>
              )}
            </div>
            <p className="selectable mt-1.5 break-all font-mono text-xs leading-relaxed text-slate-200">
              {session.cwd || "未关联本地目录"}
            </p>
          </div>

          {/* Preview */}
          {session.preview && (
            <div className="rounded-lg border border-white/[0.08] bg-[#12161F] p-3">
              <div className="text-[11px] font-medium text-slate-400">
                最近摘要 / Preview
              </div>
              <p className="selectable mt-1.5 whitespace-pre-wrap break-words text-xs leading-relaxed text-slate-300">
                {session.preview}
              </p>
            </div>
          )}

          {/* Metadata Grid */}
          <div className="grid grid-cols-2 gap-2.5">
            <MetaTile
              icon={<Cpu className="h-3.5 w-3.5 text-indigo-400" />}
              label="模型 Model"
              value={session.model || "—"}
              mono
            />
            <MetaTile
              icon={<GitBranch className="h-3.5 w-3.5 text-cyan-400" />}
              label="Git 分支"
              value={session.gitBranch || "—"}
              mono
            />
            <MetaTile
              icon={<Layers className="h-3.5 w-3.5 text-violet-400" />}
              label="Tokens 消耗"
              value={
                session.tokensUsed !== null
                  ? formatCompactNumber(session.tokensUsed)
                  : "—"
              }
            />
            <MetaTile
              icon={<Hash className="h-3.5 w-3.5 text-emerald-400" />}
              label="执行步数 Steps"
              value={
                session.stepCount !== null
                  ? formatCompactNumber(session.stepCount)
                  : "—"
              }
            />
            <MetaTile
              icon={<Clock className="h-3.5 w-3.5 text-slate-400" />}
              label="最后活跃"
              value={formatRelativeTime(session.updatedAt, nowMs)}
              sub={formatDateTime(session.updatedAt)}
            />
            <MetaTile
              icon={<Clock className="h-3.5 w-3.5 text-slate-500" />}
              label="创建时间"
              value={session.createdAt ? formatDateTime(session.createdAt) : "—"}
            />
          </div>

          {/* Process & ID Details */}
          <div className="space-y-1.5 rounded-lg border border-white/[0.06] bg-[#0B0D12]/60 px-3 py-2.5 text-[11px]">
            <div className="flex items-center justify-between gap-2">
              <span className="text-slate-500">进程 PID</span>
              <span className="selectable font-mono tabular-nums text-slate-300">
                {session.pid !== null ? session.pid : "未绑定活跃进程"}
              </span>
            </div>
            <div className="flex items-center justify-between gap-2">
              <span className="text-slate-500">会话 ID</span>
              <span className="selectable max-w-[240px] truncate font-mono text-slate-400">
                {session.id}
              </span>
            </div>
          </div>
        </div>

        {/* Bottom Action Bar */}
        <div className="border-t border-white/[0.08] bg-[#12161F]/80 px-5 py-3.5">
          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              disabled={!session.cwd}
              onClick={() => session.cwd && actions.onOpenDirectory(session.cwd)}
              className="inline-flex items-center gap-1.5 rounded-md border border-white/[0.1] bg-[#191F2C] px-2.5 py-1.5 text-xs font-medium text-slate-200 transition-colors hover:border-white/[0.18] hover:bg-white/[0.1] disabled:cursor-not-allowed disabled:opacity-40"
            >
              <FolderOpen className="h-3.5 w-3.5 text-slate-300" />
              <span>打开目录</span>
            </button>
            <button
              type="button"
              disabled={!session.cwd}
              onClick={() => session.cwd && actions.onOpenTerminal(session.cwd)}
              className="inline-flex items-center gap-1.5 rounded-md border border-white/[0.1] bg-[#191F2C] px-2.5 py-1.5 text-xs font-medium text-slate-200 transition-colors hover:border-white/[0.18] hover:bg-white/[0.1] disabled:cursor-not-allowed disabled:opacity-40"
            >
              <Terminal className="h-3.5 w-3.5 text-slate-300" />
              <span>打开终端</span>
            </button>
            <button
              type="button"
              onClick={() => actions.onOpenAgentApp(session.agentId)}
              className="inline-flex items-center gap-1.5 rounded-md border border-indigo-400/25 bg-indigo-500/12 px-2.5 py-1.5 text-xs font-medium text-indigo-200 transition-colors hover:bg-indigo-500/20"
            >
              <ExternalLink className="h-3.5 w-3.5" />
              <span>打开应用</span>
            </button>

            {session.canStop && session.pid !== null && (
              <div className="ml-auto">
                <StopSessionButton
                  pid={session.pid}
                  onConfirmStop={actions.onStopSession}
                  labeled
                />
              </div>
            )}
          </div>
        </div>
      </aside>
    </div>
  );
}

function MetaTile({
  icon,
  label,
  value,
  sub,
  mono = false,
}: {
  icon: React.ReactNode;
  label: string;
  value: string;
  sub?: string;
  mono?: boolean;
}) {
  return (
    <div className="rounded-lg border border-white/[0.06] bg-[#12161F] p-2.5">
      <div className="flex items-center gap-1.5 text-[11px] text-slate-400">
        {icon}
        <span>{label}</span>
      </div>
      <div
        className={`mt-1 truncate text-xs font-medium tabular-nums text-slate-100 ${
          mono ? "font-mono" : ""
        }`}
        title={value}
      >
        {value}
      </div>
      {sub && (
        <div className="mt-0.5 truncate text-[10px] tabular-nums text-slate-500">
          {sub}
        </div>
      )}
    </div>
  );
}
