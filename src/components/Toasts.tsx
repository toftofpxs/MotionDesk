import { CheckCircle2, Info, X, XCircle } from "lucide-react";
import { useToastStore } from "../stores/toastStore";

const ICON = { info: Info, success: CheckCircle2, error: XCircle };
const COLOR = { info: "text-sky-300", success: "text-emerald-300", error: "text-red-300" };

export function Toasts() {
  const { toasts, dismiss } = useToastStore();
  return (
    <div className="pointer-events-none fixed right-4 bottom-4 z-50 flex w-96 flex-col gap-2">
      {toasts.map((t) => {
        const Icon = ICON[t.kind];
        return (
          <div
            key={t.id}
            role={t.kind === "error" ? "alert" : "status"}
            className="pointer-events-auto flex items-start gap-3 rounded-xl border border-white/10 bg-ink-800/95 p-3 text-sm shadow-2xl backdrop-blur animate-fade-in"
          >
            <Icon size={18} className={`mt-0.5 shrink-0 ${COLOR[t.kind]}`} />
            <span className="flex-1 break-words">{t.message}</span>
            <button onClick={() => dismiss(t.id)} aria-label="Fermer" className="text-ink-400 hover:text-ink-100">
              <X size={15} />
            </button>
          </div>
        );
      })}
    </div>
  );
}
