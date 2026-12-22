/**
 * Formatting helpers for timestamps, countdowns, compact numbers,
 * currency symbols, file paths, and usage bar color semantics.
 */

export function formatRelativeTime(
  iso: string | null | undefined,
  nowMs: number = Date.now()
): string {
  if (!iso) return "未知";
  const ts = Date.parse(iso);
  if (Number.isNaN(ts)) return "未知";

  const diffSec = Math.floor((nowMs - ts) / 1000);
  if (diffSec < 45) return "刚刚";
  const diffMin = Math.floor(diffSec / 60);
  if (diffMin < 60) return `${diffMin} 分钟前`;
  const diffHour = Math.floor(diffMin / 60);
  if (diffHour < 24) return `${diffHour} 小时前`;
  const diffDay = Math.floor(diffHour / 24);
  if (diffDay < 30) return `${diffDay} 天前`;
  const diffMonth = Math.floor(diffDay / 30);
  return `${diffMonth} 个月前`;
}

export function formatResetCountdown(
  iso: string | null | undefined,
  nowMs: number = Date.now()
): string {
  if (!iso) return "重置时间未知";
  const ts = Date.parse(iso);
  if (Number.isNaN(ts)) return "重置时间未知";

  const diffSec = Math.floor((ts - nowMs) / 1000);
  if (diffSec <= 0) return "即将重置";

  const totalMin = Math.ceil(diffSec / 60);
  const days = Math.floor(totalMin / (60 * 24));
  const hours = Math.floor((totalMin % (60 * 24)) / 60);
  const mins = totalMin % 60;

  if (days > 0) {
    return hours > 0 ? `${days}d ${hours}h 后重置` : `${days}d 后重置`;
  }
  if (hours > 0) {
    return mins > 0 ? `${hours}h ${mins}m 后重置` : `${hours}h 后重置`;
  }
  return `${Math.max(1, mins)}m 后重置`;
}

export function formatCompactNumber(value: number | null | undefined): string {
  if (value === null || value === undefined || !Number.isFinite(value)) {
    return "—";
  }
  const abs = Math.abs(value);
  if (abs >= 1_000_000_000) {
    return `${(value / 1_000_000_000).toFixed(2)}B`;
  }
  if (abs >= 1_000_000) {
    return `${(value / 1_000_000).toFixed(2)}M`;
  }
  if (abs >= 10_000) {
    return `${(value / 1_000).toFixed(1)}K`;
  }
  if (abs >= 1_000) {
    return `${(value / 1_000).toFixed(2)}K`;
  }
  return Math.round(value).toLocaleString("en-US");
}

export function formatCurrencySymbol(currency: string | null | undefined): string {
  if (!currency) return "";
  const upper = currency.trim().toUpperCase();
  if (upper === "CNY" || upper === "RMB") return "¥";
  if (upper === "USD") return "$";
  if (upper === "EUR") return "€";
  if (upper === "GBP") return "£";
  return `${upper} `;
}

export function formatBalanceAmount(amount: string | null | undefined): string {
  if (amount === null || amount === undefined || amount.trim() === "") {
    return "0.00";
  }
  const parsed = Number(amount);
  if (!Number.isFinite(parsed)) return amount;
  return parsed.toLocaleString("en-US", {
    minimumFractionDigits: 2,
    maximumFractionDigits: 2,
  });
}

export function getPathBasename(fullPath: string | null | undefined): string {
  if (!fullPath) return "未绑定目录";
  const cleaned = fullPath.replace(/\/+$/, "");
  if (!cleaned) return "/";
  const parts = cleaned.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? cleaned;
}

export function shortenPath(fullPath: string | null | undefined): string {
  if (!fullPath) return "—";
  // Normalize macOS /Users/<name> or Linux /home/<name> to ~
  const homeNormalized = fullPath
    .replace(/^\/Users\/[^/]+/, "~")
    .replace(/^\/home\/[^/]+/, "~");

  const parts = homeNormalized.split("/").filter((p) => p.length > 0);
  const startsWithRoot = homeNormalized.startsWith("/");

  if (parts.length <= 3) {
    return homeNormalized;
  }

  const head = startsWithRoot ? `/${parts[0]}/${parts[1]}` : `${parts[0]}/${parts[1]}`;
  const tail = parts[parts.length - 1];
  return `${head}/…/${tail}`;
}

export function formatTimeClock(iso: string | null | undefined): string {
  if (!iso) return "--:--:--";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "--:--:--";
  return d.toLocaleTimeString("zh-CN", {
    hour12: false,
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  });
}

export function formatDateTime(iso: string | null | undefined): string {
  if (!iso) return "—";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return d.toLocaleString("zh-CN", {
    hour12: false,
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  });
}

export function clampPercent(value: number): number {
  if (!Number.isFinite(value)) return 0;
  return Math.max(0, Math.min(100, value));
}

export type UsageTone = "indigo" | "amber" | "rose";

export function getUsageTone(usedPercent: number): UsageTone {
  const pct = clampPercent(usedPercent);
  if (pct >= 90) return "rose";
  if (pct >= 70) return "amber";
  return "indigo";
}

export function formatWindowDuration(minutes: number): string {
  if (!Number.isFinite(minutes) || minutes <= 0) return "";
  if (minutes % (60 * 24) === 0) {
    return `${minutes / (60 * 24)}d`;
  }
  if (minutes % 60 === 0) {
    return `${minutes / 60}h`;
  }
  return `${minutes}m`;
}
