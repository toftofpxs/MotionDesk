import { getCurrentWindow } from "@tauri-apps/api/window";
import { Minus, Square, X } from "lucide-react";

const win = getCurrentWindow();

/** Barre de titre personnalisée (fenêtre sans décorations natives). */
export function TitleBar() {
  return (
    <header data-tauri-drag-region className="flex h-10 shrink-0 items-center justify-between border-b border-white/5 bg-ink-900 pl-4">
      <div data-tauri-drag-region className="flex items-center gap-2 text-[13px] font-medium tracking-wide text-ink-300">
        <span className="grid size-5 place-items-center rounded-md bg-gradient-to-br from-accent-500 to-blue-600">
          <span className="ml-0.5 size-0 border-y-[4px] border-l-[6px] border-y-transparent border-l-white" />
        </span>
        MotionDesk
      </div>
      <div className="flex h-full">
        <WinButton label="Réduire" onClick={() => win.minimize()}><Minus size={15} /></WinButton>
        <WinButton label="Agrandir" onClick={() => win.toggleMaximize()}><Square size={12} /></WinButton>
        <WinButton label="Fermer" danger onClick={() => win.close()}><X size={16} /></WinButton>
      </div>
    </header>
  );
}

function WinButton(props: { label: string; danger?: boolean; onClick: () => void; children: React.ReactNode }) {
  return (
    <button
      aria-label={props.label}
      title={props.label}
      onClick={props.onClick}
      className={`grid h-full w-12 place-items-center text-ink-300 transition-colors ${
        props.danger ? "hover:bg-red-600 hover:text-white" : "hover:bg-white/5 hover:text-ink-100"
      }`}
    >
      {props.children}
    </button>
  );
}
