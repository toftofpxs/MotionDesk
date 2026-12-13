import { Activity, Download, Home, Library, Palette, Settings, type LucideIcon } from "lucide-react";
import { StatusDot } from "./StatusBadge";
import { activeDownloads, useDownloadsStore } from "../stores/downloadsStore";
import { useEngineStore } from "../stores/engineStore";
import { useUpdaterStore } from "../stores/updaterStore";

export type PageId = "home" | "library" | "personalize" | "downloads" | "performance" | "settings";

const NAV: { id: PageId; label: string; icon: LucideIcon }[] = [
  { id: "home", label: "Accueil", icon: Home },
  { id: "library", label: "Bibliothèque", icon: Library },
  { id: "personalize", label: "Personnalisation", icon: Palette },
  { id: "downloads", label: "Téléchargements", icon: Download },
  { id: "performance", label: "Performances", icon: Activity },
  { id: "settings", label: "Paramètres", icon: Settings },
];

export function Sidebar({ page, onNavigate }: { page: PageId; onNavigate: (p: PageId) => void }) {
  const status = useEngineStore((s) => s.snapshot?.status ?? "idle");
  const downloading = useDownloadsStore((s) => activeDownloads(s.jobs));
  const updateAvailable = useUpdaterStore((s) => s.status === "available");
  return (
    <nav className="flex w-56 shrink-0 flex-col gap-1 border-r border-white/5 bg-ink-900 p-3">
      {NAV.map(({ id, label, icon: Icon }) => {
        const active = id === page;
        return (
          <button
            key={id}
            onClick={() => onNavigate(id)}
            className={`flex items-center gap-3 rounded-lg px-3 py-2.5 text-sm transition-colors ${
              active ? "bg-accent-500/15 text-ink-100" : "text-ink-300 hover:bg-white/5 hover:text-ink-100"
            }`}
          >
            <Icon size={18} className={active ? "text-accent-400" : ""} />
            {label}
            {id === "downloads" && downloading > 0 && (
              <span className="ml-auto rounded-full bg-accent-500 px-1.5 text-[11px] font-medium text-white">{downloading}</span>
            )}
            {id === "settings" && updateAvailable && (
              <span className="ml-auto size-2 rounded-full bg-accent-400" title="Mise à jour disponible" />
            )}
          </button>
        );
      })}
      <div className="mt-auto flex items-center gap-2 rounded-lg px-3 py-2 text-xs text-ink-400">
        <StatusDot status={status} /> Moteur : {STATUS_LABEL[status]}
      </div>
    </nav>
  );
}

export const STATUS_LABEL = {
  idle: "inactif",
  playing: "en lecture",
  paused: "en pause",
  suspended: "suspendu",
  error: "erreur",
} as const;
