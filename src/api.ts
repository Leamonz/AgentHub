import { invoke } from "@tauri-apps/api/core";
import { emitTo, listen } from "@tauri-apps/api/event";
import {
  IPC_COMMANDS,
  type AppSettings,
  type DashboardSnapshot,
  type UpdateSettingsPayload,
} from "./types";

export const SNAPSHOT_UPDATED_EVENT = "snapshot-updated";
export const NAVIGATE_TAB_EVENT = "navigate-tab";

/**
 * Returns true when running inside a real Tauri v2 WebView runtime.
 * Only falls back to preview mock data when opened in a plain browser (e.g. `vite dev`).
 */
export function isTauriRuntime(): boolean {
  return (
    typeof window !== "undefined" &&
    "__TAURI_INTERNALS__" in (window as unknown as Record<string, unknown>)
  );
}

function extractErrorMessage(err: unknown): string {
  if (typeof err === "string") return err;
  if (err instanceof Error) return err.message;
  if (err && typeof err === "object" && "message" in err) {
    return String((err as { message: unknown }).message);
  }
  return "未知错误";
}

/* -------------------------------------------------------------------------- */
/*  Browser Preview Mock Store (ONLY used when window.__TAURI_INTERNALS__     */
/*  is undefined so Vite browser preview renders a realistic interactive UI)  */
/* -------------------------------------------------------------------------- */

let mockSettings: AppSettings = {
  deepseekApiKeyConfigured: true,
  deepseekApiKeyMasked: "sk-****9f2a",
  refreshIntervalSecs: 15,
  codexHome: "~/.codex",
  antigravityHome: "~/.gemini/antigravity",
};

const mockStoppedPids = new Set<number>();

function buildMockSnapshot(): DashboardSnapshot {
  const now = Date.now();
  const isoAgo = (minutesAgo: number) =>
    new Date(now - minutesAgo * 60_000).toISOString();
  const isoAhead = (minutesAhead: number) =>
    new Date(now + minutesAhead * 60_000).toISOString();

  const codexLiveRunning = !mockStoppedPids.has(48219);

  const sessions = [
    {
      id: "codex-thread-001",
      agentId: "codex",
      agentName: "Codex",
      title: "重构 SQLite 只读连接池与并发扫描测试",
      preview:
        "Added PRAGMA busy_timeout=1000 and verified concurrent snapshot collection across Codex and Antigravity databases.",
      status: codexLiveRunning ? ("running" as const) : ("idle" as const),
      cwd: "/Users/dev/Documents/workspace/agent-hub",
      model: "gpt-5.3-codex",
      gitBranch: "feat/provider-scanner",
      tokensUsed: 1_248_500,
      stepCount: null,
      pid: codexLiveRunning ? 48219 : null,
      updatedAt: isoAgo(1),
      createdAt: isoAgo(42),
      canStop: codexLiveRunning,
    },
    {
      id: "ag-conv-001",
      agentId: "antigravity",
      agentName: "Antigravity",
      title: "设计桌面端 Agent Hub 深色 HUD 界面与托盘浮窗",
      preview:
        "Implementing Raycast-inspired dark obsidian theme, quota cards, session detail drawer, and compact 380x520 tray popover.",
      status: "running" as const,
      cwd: "/Users/dev/Documents/workspace/agent-hub",
      model: "gemini-2.5-pro",
      gitBranch: "main",
      tokensUsed: null,
      stepCount: 38,
      pid: 31042,
      updatedAt: isoAgo(0.4),
      createdAt: isoAgo(28),
      canStop: false,
    },
    {
      id: "codex-thread-002",
      agentId: "codex",
      agentName: "Codex",
      title: "修复 Rust zstd 流式解压在截断日志下的边界处理",
      preview:
        "Handled partial UTF-8 lines cleanly when tailing live .jsonl.zst session archives.",
      status: "idle" as const,
      cwd: "/Users/dev/Projects/telemetry-engine",
      model: "gpt-5.3-codex",
      gitBranch: "fix/zstd-eof",
      tokensUsed: 642_300,
      stepCount: null,
      pid: null,
      updatedAt: isoAgo(24),
      createdAt: isoAgo(95),
      canStop: false,
    },
    {
      id: "ag-conv-002",
      agentId: "antigravity",
      agentName: "Antigravity",
      title: "分析 DeepSeek API 余额接口与密钥安全存储方案",
      preview:
        "Verified GET /user/balance response schema and 0600 Unix file permissions for config.json.",
      status: "idle" as const,
      cwd: "/Users/dev/Documents/workspace/api-gateway",
      model: null,
      gitBranch: "security/key-store",
      tokensUsed: null,
      stepCount: 19,
      pid: null,
      updatedAt: isoAgo(118),
      createdAt: isoAgo(190),
      canStop: false,
    },
    {
      id: "codex-thread-003",
      agentId: "codex",
      agentName: "Codex",
      title: "迁移 CI 工作流至 macOS arm64 + Ubuntu 24.04 双平台打包",
      preview:
        "Configured Tauri v2 bundle targets for DMG, AppImage, and Debian packages.",
      status: "idle" as const,
      cwd: "/Users/dev/Projects/desktop-release-kit",
      model: "o3-mini",
      gitBranch: "ci/cross-build",
      tokensUsed: 318_900,
      stepCount: null,
      pid: null,
      updatedAt: isoAgo(640),
      createdAt: isoAgo(710),
      canStop: false,
    },
  ];

  const runningCount = sessions.filter((s) => s.status === "running").length;

  return {
    quotas: [
      {
        agentId: "codex",
        displayName: "Codex",
        kind: "coding_plan",
        planName: "Business Pro Lite",
        status: "ok",
        statusMessage: null,
        windows: [
          {
            label: "5h Window",
            usedPercent: 34.5,
            windowMinutes: 300,
            resetsAt: isoAhead(135),
          },
          {
            label: "Weekly Window",
            usedPercent: 76.2,
            windowMinutes: 10080,
            resetsAt: isoAhead(4 * 24 * 60 + 360),
          },
        ],
        balance: null,
        activity: {
          runningSessions: codexLiveRunning ? 1 : 0,
          sessionsToday: 3,
          sessions7d: 14,
          totalSteps: 0,
          totalTokens: 2_209_700,
        },
        updatedAt: new Date(now).toISOString(),
      },
      {
        agentId: "deepseek",
        displayName: "DeepSeek API",
        kind: "api_balance",
        planName: "Pay-as-you-go",
        status: mockSettings.deepseekApiKeyConfigured ? "ok" : "unconfigured",
        statusMessage: mockSettings.deepseekApiKeyConfigured
          ? null
          : "请在设置中配置 DeepSeek API Key",
        windows: [],
        balance: mockSettings.deepseekApiKeyConfigured
          ? {
              isAvailable: true,
              currency: "CNY",
              totalBalance: "148.60",
              toppedUpBalance: "120.00",
              grantedBalance: "28.60",
            }
          : null,
        activity: null,
        updatedAt: new Date(now).toISOString(),
      },
      {
        agentId: "antigravity",
        displayName: "Antigravity",
        kind: "coding_plan",
        planName: "Antigravity Pro",
        status: "ok",
        statusMessage: null,
        windows: [
          {
            label: "Gemini · 5h 窗口",
            usedPercent: 7,
            windowMinutes: 300,
            resetsAt: isoAhead(210),
          },
          {
            label: "Gemini · 周窗口",
            usedPercent: 18.5,
            windowMinutes: 10080,
            resetsAt: isoAhead(5 * 24 * 60 + 180),
          },
          {
            label: "Claude / GPT · 5h 窗口",
            usedPercent: 47,
            windowMinutes: 300,
            resetsAt: isoAhead(165),
          },
          {
            label: "Claude / GPT · 周窗口",
            usedPercent: 62.5,
            windowMinutes: 10080,
            resetsAt: isoAhead(4 * 24 * 60 + 420),
          },
        ],
        balance: null,
        activity: {
          runningSessions: 1,
          sessionsToday: 4,
          sessions7d: 19,
          totalSteps: 412,
          totalTokens: 0,
        },
        updatedAt: new Date(now).toISOString(),
      },
    ],
    sessions,
    runningCount,
    collectedAt: new Date(now).toISOString(),
  };
}

function maskKey(key: string): string {
  const trimmed = key.trim();
  if (trimmed.length <= 6) return "****";
  return `${trimmed.slice(0, 3)}****${trimmed.slice(-4)}`;
}

/* -------------------------------------------------------------------------- */
/*  Canonical IPC Wrappers                                                    */
/* -------------------------------------------------------------------------- */

export async function getDashboardSnapshot(
  forceRefresh = false
): Promise<DashboardSnapshot> {
  if (!isTauriRuntime()) {
    return buildMockSnapshot();
  }
  try {
    return await invoke<DashboardSnapshot>(IPC_COMMANDS.GET_DASHBOARD_SNAPSHOT, {
      forceRefresh,
    });
  } catch (err) {
    throw new Error(`获取状态快照失败: ${extractErrorMessage(err)}`);
  }
}

export async function getSettings(): Promise<AppSettings> {
  if (!isTauriRuntime()) {
    return { ...mockSettings };
  }
  try {
    return await invoke<AppSettings>(IPC_COMMANDS.GET_SETTINGS);
  } catch (err) {
    throw new Error(`读取设置失败: ${extractErrorMessage(err)}`);
  }
}

export async function updateSettings(
  payload: UpdateSettingsPayload
): Promise<AppSettings> {
  if (!isTauriRuntime()) {
    const next = { ...mockSettings };
    if (payload.deepseekApiKey !== undefined) {
      if (payload.deepseekApiKey === "") {
        next.deepseekApiKeyConfigured = false;
        next.deepseekApiKeyMasked = null;
      } else {
        next.deepseekApiKeyConfigured = true;
        next.deepseekApiKeyMasked = maskKey(payload.deepseekApiKey);
      }
    }
    if (payload.refreshIntervalSecs !== undefined) {
      next.refreshIntervalSecs = Math.max(
        5,
        Math.min(3600, payload.refreshIntervalSecs)
      );
    }
    if (payload.codexHome !== undefined) {
      next.codexHome = payload.codexHome;
    }
    if (payload.antigravityHome !== undefined) {
      next.antigravityHome = payload.antigravityHome;
    }
    mockSettings = next;
    return { ...mockSettings };
  }
  try {
    return await invoke<AppSettings>(IPC_COMMANDS.UPDATE_SETTINGS, { payload });
  } catch (err) {
    throw new Error(`保存设置失败: ${extractErrorMessage(err)}`);
  }
}

export async function openDirectory(path: string): Promise<void> {
  if (!isTauriRuntime()) {
    console.info("[Preview] open_directory:", path);
    return;
  }
  try {
    await invoke<void>(IPC_COMMANDS.OPEN_DIRECTORY, { path });
  } catch (err) {
    throw new Error(`打开目录失败: ${extractErrorMessage(err)}`);
  }
}

export async function openTerminal(path: string): Promise<void> {
  if (!isTauriRuntime()) {
    console.info("[Preview] open_terminal:", path);
    return;
  }
  try {
    await invoke<void>(IPC_COMMANDS.OPEN_TERMINAL, { path });
  } catch (err) {
    throw new Error(`打开终端失败: ${extractErrorMessage(err)}`);
  }
}

export async function openAgentApp(agentId: string): Promise<void> {
  if (!isTauriRuntime()) {
    console.info("[Preview] open_agent_app:", agentId);
    return;
  }
  try {
    await invoke<void>(IPC_COMMANDS.OPEN_AGENT_APP, { agentId });
  } catch (err) {
    throw new Error(`打开应用失败: ${extractErrorMessage(err)}`);
  }
}

export async function stopSession(pid: number): Promise<void> {
  if (!isTauriRuntime()) {
    mockStoppedPids.add(pid);
    console.info("[Preview] stop_session:", pid);
    return;
  }
  try {
    await invoke<void>(IPC_COMMANDS.STOP_SESSION, { pid });
  } catch (err) {
    throw new Error(`停止进程失败: ${extractErrorMessage(err)}`);
  }
}

export async function showMainWindow(): Promise<void> {
  if (!isTauriRuntime()) {
    window.location.hash = "";
    return;
  }
  try {
    await invoke<void>(IPC_COMMANDS.SHOW_MAIN_WINDOW);
  } catch (err) {
    throw new Error(`打开主窗口失败: ${extractErrorMessage(err)}`);
  }
}

export async function quitApp(): Promise<void> {
  if (!isTauriRuntime()) {
    console.info("[Preview] quit_app");
    return;
  }
  try {
    await invoke<void>(IPC_COMMANDS.QUIT_APP);
  } catch (err) {
    throw new Error(`退出应用失败: ${extractErrorMessage(err)}`);
  }
}

export async function subscribeSnapshotUpdates(
  handler: (snapshot: DashboardSnapshot) => void
): Promise<() => void> {
  if (!isTauriRuntime()) {
    return () => {};
  }
  const unlisten = await listen<DashboardSnapshot>(
    SNAPSHOT_UPDATED_EVENT,
    (event) => {
      if (event.payload) {
        handler(event.payload);
      }
    }
  );
  return unlisten;
}

export async function emitNavigateMainTab(tab: string): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  await emitTo("main", NAVIGATE_TAB_EVENT, tab);
}

export async function subscribeNavigateTab(
  handler: (tab: string) => void
): Promise<() => void> {
  if (!isTauriRuntime()) {
    return () => {};
  }
  const unlisten = await listen<string>(NAVIGATE_TAB_EVENT, (event) => {
    if (typeof event.payload === "string") {
      handler(event.payload);
    }
  });
  return unlisten;
}
