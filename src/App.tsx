import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  emitNavigateMainTab,
  getDashboardSnapshot,
  getSettings,
  isTauriRuntime,
  openAgentApp,
  openDirectory,
  openTerminal,
  quitApp,
  showMainWindow,
  stopSession,
  subscribeNavigateTab,
  subscribeSnapshotUpdates,
  updateSettings,
} from "./api";
import type {
  AppSettings,
  DashboardSnapshot,
  UpdateSettingsPayload,
} from "./types";
import { ToastProvider, useToast } from "./components/Toast";
import type { SessionActionHandlers } from "./components/SessionDetailDrawer";
import { TrayPopoverView } from "./views/TrayPopoverView";
import { DashboardView, type DashboardTab } from "./views/DashboardView";

const PENDING_TAB_STORAGE_KEY = "agent-hub:pending-tab";

function AgentHubShell({ isTray }: { isTray: boolean }) {
  const { pushToast } = useToast();
  const isPreview = !isTauriRuntime();

  const [snapshot, setSnapshot] = useState<DashboardSnapshot | null>(null);
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [nowMs, setNowMs] = useState(() => Date.now());
  const [activeTab, setActiveTab] = useState<DashboardTab>("overview");

  const refreshingRef = useRef(false);

  const loadSnapshot = useCallback(
    async (opts?: { silent?: boolean; forceRefresh?: boolean }) => {
      if (refreshingRef.current) return;
      refreshingRef.current = true;
      setRefreshing(true);
      try {
        const next = await getDashboardSnapshot(opts?.forceRefresh ?? false);
        setSnapshot(next);
        setNowMs(Date.now());
      } catch (err) {
        if (!opts?.silent) {
          pushToast(
            err instanceof Error ? err.message : "刷新状态失败",
            "error"
          );
        }
      } finally {
        refreshingRef.current = false;
        setRefreshing(false);
        setLoading(false);
      }
    },
    [pushToast]
  );

  const loadSettings = useCallback(async () => {
    try {
      const next = await getSettings();
      setSettings(next);
    } catch (err) {
      pushToast(err instanceof Error ? err.message : "读取设置失败", "error");
    }
  }, [pushToast]);

  // Initial load + subscribe to backend `snapshot-updated` events
  useEffect(() => {
    void loadSnapshot();
    if (!isTray) {
      void loadSettings();
    }

    let unlisten: (() => void) | undefined;
    let active = true;

    subscribeSnapshotUpdates((incoming) => {
      if (!active) return;
      setSnapshot(incoming);
      setNowMs(Date.now());
      setLoading(false);
    })
      .then((fn) => {
        if (active) {
          unlisten = fn;
        } else {
          fn();
        }
      })
      .catch(() => {
        // Ignore event subscription errors in non-Tauri preview
      });

    return () => {
      active = false;
      unlisten?.();
    };
  }, [isTray, loadSnapshot, loadSettings]);

  // Keep relative times and reset countdowns fresh every 15s
  useEffect(() => {
    const id = window.setInterval(() => setNowMs(Date.now()), 15_000);
    return () => window.clearInterval(id);
  }, []);

  // Honor cross-WebView tab navigation triggered from `#tray` (e.g. "配置 Key →")
  // via Tauri `emitTo("main", "navigate-tab", ...)` + localStorage fallback for preview.
  useEffect(() => {
    if (isTray) return;

    const applyTab = (tab: string | null) => {
      if (
        tab === "overview" ||
        tab === "sessions" ||
        tab === "quotas" ||
        tab === "settings"
      ) {
        setActiveTab(tab);
        try {
          window.localStorage.removeItem(PENDING_TAB_STORAGE_KEY);
        } catch {
          // Ignore storage restrictions
        }
      }
    };

    const consumePendingTab = () => {
      try {
        applyTab(window.localStorage.getItem(PENDING_TAB_STORAGE_KEY));
      } catch {
        // Ignore storage restrictions
      }
    };

    consumePendingTab();

    let unlisten: (() => void) | undefined;
    let active = true;

    subscribeNavigateTab((tab) => {
      if (!active) return;
      applyTab(tab);
    })
      .then((fn) => {
        if (active) {
          unlisten = fn;
        } else {
          fn();
        }
      })
      .catch(() => {
        // Ignore event subscription errors in non-Tauri preview
      });

    window.addEventListener("focus", consumePendingTab);
    window.addEventListener("storage", consumePendingTab);
    return () => {
      active = false;
      unlisten?.();
      window.removeEventListener("focus", consumePendingTab);
      window.removeEventListener("storage", consumePendingTab);
    };
  }, [isTray]);

  // Global Cmd/Ctrl + R shortcut to force-refresh live quotas & snapshot
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "r") {
        e.preventDefault();
        void loadSnapshot({ forceRefresh: true });
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [loadSnapshot]);

  const handleOpenDirectory = useCallback(
    async (path: string) => {
      try {
        await openDirectory(path);
        pushToast("已打开项目目录", "success");
      } catch (err) {
        pushToast(err instanceof Error ? err.message : "打开目录失败", "error");
      }
    },
    [pushToast]
  );

  const handleOpenTerminal = useCallback(
    async (path: string) => {
      try {
        await openTerminal(path);
        pushToast("已在目标目录打开终端", "success");
      } catch (err) {
        pushToast(err instanceof Error ? err.message : "打开终端失败", "error");
      }
    },
    [pushToast]
  );

  const handleOpenAgentApp = useCallback(
    async (agentId: string) => {
      try {
        await openAgentApp(agentId);
        pushToast(`正在唤起 ${agentId}`, "success");
      } catch (err) {
        pushToast(err instanceof Error ? err.message : "打开应用失败", "error");
      }
    },
    [pushToast]
  );

  const handleStopSession = useCallback(
    async (pid: number) => {
      try {
        await stopSession(pid);
        pushToast(`已向进程 PID ${pid} 发送停止信号`, "success");
        await loadSnapshot({ silent: true });
      } catch (err) {
        pushToast(err instanceof Error ? err.message : "停止进程失败", "error");
      }
    },
    [loadSnapshot, pushToast]
  );

  const handleUpdateSettings = useCallback(
    async (payload: UpdateSettingsPayload) => {
      try {
        const updated = await updateSettings(payload);
        setSettings(updated);
        if (payload.deepseekApiKey === "") {
          pushToast("已清除 DeepSeek API Key", "success");
        } else if (payload.deepseekApiKey !== undefined) {
          pushToast("DeepSeek API Key 已安全保存", "success");
        } else {
          pushToast("设置已保存", "success");
        }
        await loadSnapshot({ silent: true, forceRefresh: true });
      } catch (err) {
        pushToast(err instanceof Error ? err.message : "保存设置失败", "error");
        throw err;
      }
    },
    [loadSnapshot, pushToast]
  );

  const handleOpenMainWindow = useCallback(async () => {
    try {
      await showMainWindow();
    } catch (err) {
      pushToast(err instanceof Error ? err.message : "打开主窗口失败", "error");
    }
  }, [pushToast]);

  const handleOpenMainSettings = useCallback(async () => {
    try {
      window.localStorage.setItem(PENDING_TAB_STORAGE_KEY, "settings");
    } catch {
      // Ignore storage errors
    }
    if (!isTauriRuntime()) {
      setActiveTab("settings");
    }
    await handleOpenMainWindow();
    try {
      await emitNavigateMainTab("settings");
    } catch {
      // Fallback already persisted in localStorage
    }
  }, [handleOpenMainWindow]);

  const handleQuit = useCallback(async () => {
    try {
      await quitApp();
    } catch (err) {
      pushToast(err instanceof Error ? err.message : "退出应用失败", "error");
    }
  }, [pushToast]);

  const sessionActions: SessionActionHandlers = useMemo(
    () => ({
      onOpenDirectory: (path) => {
        void handleOpenDirectory(path);
      },
      onOpenTerminal: (path) => {
        void handleOpenTerminal(path);
      },
      onOpenAgentApp: (agentId) => {
        void handleOpenAgentApp(agentId);
      },
      onStopSession: handleStopSession,
    }),
    [
      handleOpenDirectory,
      handleOpenTerminal,
      handleOpenAgentApp,
      handleStopSession,
    ]
  );

  if (isTray) {
    return (
      <TrayPopoverView
        snapshot={snapshot}
        loading={loading}
        refreshing={refreshing}
        nowMs={nowMs}
        isPreview={isPreview}
        onRefresh={() => {
          void loadSnapshot({ forceRefresh: true });
        }}
        onOpenMainWindow={() => {
          void handleOpenMainWindow();
        }}
        onOpenMainSettings={() => {
          void handleOpenMainSettings();
        }}
        onQuit={() => {
          void handleQuit();
        }}
        sessionActions={sessionActions}
      />
    );
  }

  return (
    <DashboardView
      snapshot={snapshot}
      settings={settings}
      loading={loading}
      refreshing={refreshing}
      nowMs={nowMs}
      isPreview={isPreview}
      activeTab={activeTab}
      onTabChange={setActiveTab}
      onRefresh={() => {
        void loadSnapshot({ forceRefresh: true });
      }}
      onUpdateSettings={handleUpdateSettings}
      sessionActions={sessionActions}
    />
  );
}

export default function App() {
  const [isTray, setIsTray] = useState(() => window.location.hash === "#tray");

  useEffect(() => {
    const onHashChange = () => setIsTray(window.location.hash === "#tray");
    window.addEventListener("hashchange", onHashChange);
    return () => window.removeEventListener("hashchange", onHashChange);
  }, []);

  return (
    <ToastProvider compact={isTray}>
      <AgentHubShell isTray={isTray} />
    </ToastProvider>
  );
}
