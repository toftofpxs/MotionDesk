import { useEffect } from "react";
import { X } from "lucide-react";

export function Modal(props: { title: string; onClose: () => void; wide?: boolean; children: React.ReactNode }) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && props.onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [props]);
  return (
    <div className="fixed inset-0 z-40 grid place-items-center bg-black/70 p-6 backdrop-blur-sm animate-fade-in" onMouseDown={props.onClose}>
      <div
        role="dialog"
        aria-modal="true"
        aria-label={props.title}
        onMouseDown={(e) => e.stopPropagation()}
        className={`w-full ${props.wide ? "max-w-4xl" : "max-w-md"} rounded-2xl border border-white/10 bg-ink-850 shadow-2xl`}
      >
        <header className="flex items-center justify-between border-b border-white/5 px-5 py-3.5">
          <h2 className="truncate font-medium">{props.title}</h2>
          <button onClick={props.onClose} aria-label="Fermer" className="text-ink-400 hover:text-ink-100">
            <X size={18} />
          </button>
        </header>
        <div className="p-5">{props.children}</div>
      </div>
    </div>
  );
}
