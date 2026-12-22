import React, {
  createContext,
  useCallback,
  useContext,
  useMemo,
  useRef,
  useState,
} from "react";
import { AlertCircle, CheckCircle2, Info, X } from "lucide-react";

export type ToastVariant = "success" | "error" | "info";

interface ToastItem {
  id: number;
  variant: ToastVariant;
  message: string;
}

interface ToastContextValue {
  pushToast: (message: string, variant?: ToastVariant) => void;
}

const ToastContext = createContext<ToastContextValue | null>(null);

export function useToast(): ToastContextValue {
  const ctx = useContext(ToastContext);
  if (!ctx) {
    throw new Error("useToast must be used within ToastProvider");
  }
  return ctx;
}

export function ToastProvider({
  children,
  compact = false,
}: {
  children: React.ReactNode;
  compact?: boolean;
}) {
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const nextId = useRef(1);

  const dismiss = useCallback((id: number) => {
    setToasts((prev) => prev.filter((t) => t.id !== id));
  }, []);

  const pushToast = useCallback(
    (message: string, variant: ToastVariant = "info") => {
      const id = nextId.current++;
      setToasts((prev) => [...prev.slice(-2), { id, variant, message }]);
      window.setTimeout(() => {
        dismiss(id);
      }, variant === "error" ? 4200 : 2600);
    },
    [dismiss]
  );

  const value = useMemo(() => ({ pushToast }), [pushToast]);

  return (
    <ToastContext.Provider value={value}>
      {children}
      <div
        className={`pointer-events-none fixed z-50 flex flex-col gap-2 ${
          compact
            ? "bottom-9 left-2.5 right-2.5 items-stretch"
            : "bottom-5 right-5 max-w-sm items-end"
        }`}
        aria-live="polite"
      >
        {toasts.map((toast) => {
          const styles =
            toast.variant === "success"
              ? "border-emerald-500/25 bg-[#11191a]/95 text-emerald-100"
              : toast.variant === "error"
                ? "border-rose-500/30 bg-[#1e1216]/95 text-rose-100"
                : "border-white/[0.12] bg-[#171c28]/95 text-slate-100";

          const Icon =
            toast.variant === "success"
              ? CheckCircle2
              : toast.variant === "error"
                ? AlertCircle
                : Info;

          const iconColor =
            toast.variant === "success"
              ? "text-emerald-400"
              : toast.variant === "error"
                ? "text-rose-400"
                : "text-sky-400";

          return (
            <div
              key={toast.id}
              className={`animate-toast-in pointer-events-auto flex items-center gap-2 rounded-lg border px-3 py-2 text-xs shadow-xl backdrop-blur-md ${styles}`}
            >
              <Icon className={`h-3.5 w-3.5 shrink-0 ${iconColor}`} />
              <span className="min-w-0 flex-1 leading-snug">{toast.message}</span>
              <button
                type="button"
                onClick={() => dismiss(toast.id)}
                className="rounded p-0.5 text-slate-400 transition-colors hover:bg-white/10 hover:text-slate-100"
                aria-label="关闭提示"
              >
                <X className="h-3 w-3" />
              </button>
            </div>
          );
        })}
      </div>
    </ToastContext.Provider>
  );
}
