import React, { useEffect, useState } from "react";
import { Loader2, Square } from "lucide-react";
import type { AgentId, SessionStatus } from "../types";
import { clampPercent, getUsageTone } from "../utils/format";

export function BrandMark({ size = "md" }: { size?: "sm" | "md" }) {
  const box = size === "sm" ? "h-6 w-6 rounded-md" : "h-8 w-8 rounded-lg";
  const inner = size === "sm" ? "h-3.5 w-3.5" : "h-4 w-4";

  return (
    <div
      className={`relative flex shrink-0 items-center justify-center border border-indigo-400/25 bg-gradient-to-br from-indigo-500/25 via-violet-500/20 to-cyan-500/20 shadow-inner ${box}`}
    >
      <svg
        viewBox="0 0 24 24"
        fill="none"
        className={inner}
        aria-hidden="true"
      >
        <path
          d="M12 3L20 7.5V16.5L12 21L4 16.5V7.5L12 3Z"
          stroke="url(#ah-grad)"
          strokeWidth="2"
          strokeLinejoin="round"
        />
        <circle cx="12" cy="12" r="2.75" fill="#34D399" />
        <defs>
          <linearGradient
            id="ah-grad"
            x1="4"
            y1="3"
            x2="20"
            y2="21"
            gradientUnits="userSpaceOnUse"
          >
            <stop stopColor="#818CF8" />
            <stop offset="1" stopColor="#22D3EE" />
          </linearGradient>
        </defs>
      </svg>
    </div>
  );
}

export function StatusDot({
  status,
  size = "sm",
}: {
  status: SessionStatus;
  size?: "xs" | "sm" | "md";
}) {
  const dotSize =
    size === "xs" ? "h-1.5 w-1.5" : size === "md" ? "h-2.5 w-2.5" : "h-2 w-2";

  if (status === "running") {
    return (
      <span
        className="relative inline-flex shrink-0 items-center justify-center"
        title="运行中"
      >
        <span
          className={`animate-live-ring absolute inline-flex rounded-full bg-emerald-400 ${dotSize}`}
        />
        <span
          className={`relative inline-flex rounded-full bg-[#10B981] shadow-[0_0_8px_rgba(16,185,129,0.65)] ${dotSize}`}
        />
      </span>
    );
  }

  if (status === "error") {
    return (
      <span
        className={`inline-flex shrink-0 rounded-full bg-rose-500 ${dotSize}`}
        title="异常"
      />
    );
  }

  return (
    <span
      className={`inline-flex shrink-0 rounded-full bg-[#64748B]/80 ${dotSize}`}
      title="空闲"
    />
  );
}

export function getAgentAccent(agentId: AgentId) {
  const id = agentId.toLowerCase();
  if (id === "codex") {
    return {
      pill: "border-indigo-400/20 bg-indigo-500/12 text-indigo-300",
      dot: "bg-indigo-400",
      text: "text-indigo-300",
      iconBg: "bg-indigo-500/15 border-indigo-400/20 text-indigo-300",
      label: "Codex",
    };
  }
  if (id === "deepseek") {
    return {
      pill: "border-cyan-400/20 bg-cyan-500/12 text-cyan-300",
      dot: "bg-cyan-400",
      text: "text-cyan-300",
      iconBg: "bg-cyan-500/15 border-cyan-400/20 text-cyan-300",
      label: "DeepSeek API",
    };
  }
  if (id === "antigravity") {
    return {
      pill: "border-emerald-400/20 bg-emerald-500/12 text-emerald-300",
      dot: "bg-emerald-400",
      text: "text-emerald-300",
      iconBg: "bg-emerald-500/15 border-emerald-400/20 text-emerald-300",
      label: "Antigravity",
    };
  }
  return {
    pill: "border-slate-400/20 bg-slate-500/15 text-slate-300",
    dot: "bg-slate-400",
    text: "text-slate-300",
    iconBg: "bg-slate-500/15 border-slate-400/20 text-slate-300",
    label: agentId,
  };
}

export function AgentPill({
  agentId,
  label,
  compact = false,
}: {
  agentId: AgentId;
  label?: string;
  compact?: boolean;
}) {
  const accent = getAgentAccent(agentId);
  return (
    <span
      className={`inline-flex shrink-0 items-center rounded border font-medium tracking-tight ${accent.pill} ${
        compact ? "px-1.5 py-[1px] text-[10px] leading-tight" : "px-2 py-0.5 text-[11px]"
      }`}
    >
      {label || accent.label}
    </span>
  );
}

export interface QuotaUsageParts {
  used: number;
  remaining: number;
  usedText: string;
  remainingText: string;
  tone: ReturnType<typeof getUsageTone>;
}

function formatPercentDisplay(value: number): string {
  return Number.isInteger(value) ? `${value.toFixed(0)}%` : `${value.toFixed(1)}%`;
}

export function getQuotaUsageParts(usedPercent: number): QuotaUsageParts {
  const clamped = clampPercent(usedPercent);
  const used = Math.round(clamped * 10) / 10;
  const remaining = Math.max(0, Math.round((100 - used) * 10) / 10);
  return {
    used,
    remaining,
    usedText: formatPercentDisplay(used),
    remainingText: formatPercentDisplay(remaining),
    tone: getUsageTone(used),
  };
}

export function getRemainingColorClass(
  tone: ReturnType<typeof getUsageTone>
): string {
  if (tone === "rose") return "text-rose-400";
  if (tone === "amber") return "text-amber-300";
  return "text-emerald-300";
}

export function UsageProgressBar({
  usedPercent,
  heightClass = "h-1.5",
}: {
  usedPercent: number;
  heightClass?: string;
}) {
  const { used, usedText, remainingText, tone } =
    getQuotaUsageParts(usedPercent);

  const barClass =
    tone === "rose"
      ? "bg-gradient-to-r from-rose-500 to-rose-400 shadow-[0_0_8px_rgba(244,63,94,0.4)]"
      : tone === "amber"
        ? "bg-gradient-to-r from-amber-500 to-amber-400 shadow-[0_0_8px_rgba(245,158,11,0.35)]"
        : "bg-gradient-to-r from-indigo-500 to-violet-400 shadow-[0_0_8px_rgba(99,102,241,0.35)]";

  const summary = `已用 ${usedText} · 剩余 ${remainingText}`;

  return (
    <div
      className={`w-full overflow-hidden rounded-full bg-white/[0.07] ${heightClass}`}
      role="progressbar"
      aria-label={summary}
      aria-valuenow={Math.round(used)}
      aria-valuemin={0}
      aria-valuemax={100}
      title={summary}
    >
      <div
        className={`h-full rounded-full transition-all duration-300 ease-out ${barClass}`}
        style={{ width: `${used}%` }}
      />
    </div>
  );
}

export function UsageBreakdownText({
  usedPercent,
  compact = false,
  className = "",
}: {
  usedPercent: number;
  compact?: boolean;
  className?: string;
}) {
  const { usedText, remainingText, tone } = getQuotaUsageParts(usedPercent);
  const remainingColor = getRemainingColorClass(tone);

  if (compact) {
    return (
      <span
        className={`inline-flex shrink-0 items-baseline gap-1 whitespace-nowrap tabular-nums ${className}`}
      >
        <span className="font-normal text-slate-400">已用 {usedText}</span>
        <span className="text-slate-600">/</span>
        <span className={`font-semibold ${remainingColor}`}>
          剩 {remainingText}
        </span>
      </span>
    );
  }

  return (
    <span
      className={`inline-flex shrink-0 items-baseline gap-1.5 whitespace-nowrap tabular-nums ${className}`}
    >
      <span className="font-normal text-slate-400">已用 {usedText}</span>
      <span className="text-slate-600">·</span>
      <span className={`font-semibold ${remainingColor}`}>
        剩余 {remainingText}
      </span>
    </span>
  );
}

export function UsagePercentText({
  usedPercent,
  className = "",
}: {
  usedPercent: number;
  className?: string;
}) {
  return <UsageBreakdownText usedPercent={usedPercent} className={className} />;
}

export function StopSessionButton({
  pid,
  onConfirmStop,
  compact = false,
  labeled = false,
}: {
  pid: number;
  onConfirmStop: (pid: number) => Promise<void> | void;
  compact?: boolean;
  labeled?: boolean;
}) {
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!confirming) return;
    const timer = window.setTimeout(() => setConfirming(false), 3500);
    return () => window.clearTimeout(timer);
  }, [confirming]);

  const handleClick = async (e: React.MouseEvent) => {
    e.stopPropagation();
    if (busy) return;
    if (!confirming) {
      setConfirming(true);
      return;
    }
    setBusy(true);
    try {
      await onConfirmStop(pid);
    } finally {
      setBusy(false);
      setConfirming(false);
    }
  };

  if (confirming) {
    return (
      <button
        type="button"
        onClick={handleClick}
        disabled={busy}
        title={`再次点击向 PID ${pid} 发送 SIGTERM`}
        className={`inline-flex shrink-0 items-center gap-1 rounded border border-rose-500/45 bg-rose-500/20 font-medium text-rose-200 transition-colors hover:bg-rose-500/30 ${
          compact ? "px-1.5 py-0.5 text-[10px]" : "px-2 py-1 text-xs"
        }`}
      >
        {busy ? (
          <Loader2 className="h-3 w-3 animate-spin" />
        ) : (
          <Square className="h-2.5 w-2.5 fill-current" />
        )}
        <span>确认停止?</span>
      </button>
    );
  }

  if (labeled) {
    return (
      <button
        type="button"
        onClick={handleClick}
        title={`停止进程 (PID ${pid})`}
        className="inline-flex items-center gap-1.5 rounded-md border border-rose-500/25 bg-rose-500/10 px-2.5 py-1.5 text-xs font-medium text-rose-300 transition-colors hover:border-rose-500/40 hover:bg-rose-500/20 hover:text-rose-200"
      >
        <Square className="h-3 w-3 fill-current" />
        <span>停止进程</span>
      </button>
    );
  }

  return (
    <button
      type="button"
      onClick={handleClick}
      title={`停止进程 (PID ${pid})`}
      aria-label={`停止进程 PID ${pid}`}
      className={`inline-flex shrink-0 items-center justify-center rounded border border-transparent text-slate-400 transition-colors hover:border-rose-500/30 hover:bg-rose-500/15 hover:text-rose-300 ${
        compact ? "h-6 w-6" : "h-7 w-7"
      }`}
    >
      <Square className={compact ? "h-3 w-3" : "h-3.5 w-3.5"} />
    </button>
  );
}
