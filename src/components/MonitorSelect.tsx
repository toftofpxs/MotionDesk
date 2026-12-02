import { Monitor } from "lucide-react";
import { useEngineStore } from "../stores/engineStore";
import { SPAN_ID } from "../types/engine";

/** Choix de l'écran cible ; masqué lorsqu'un seul écran est connecté. */
export function MonitorSelect({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  const monitors = useEngineStore((s) => s.monitors);
  if (monitors.length < 2) return null;
  return (
    <label className="flex items-center gap-2 text-xs text-ink-300">
      <Monitor size={14} />
      <select
        value={value}
        onChange={(e) => onChange(e.target.value)}
        className="rounded-md bg-ink-800 px-2 py-1.5 text-ink-100 outline-none"
        aria-label="Écran cible"
      >
        <option value="all">Tous les écrans (un lecteur par écran)</option>
        <option value={SPAN_ID}>Étendre sur tous les écrans (un seul lecteur)</option>
        {monitors.map((m, i) => (
          <option key={m.id} value={m.id}>
            Écran {i + 1} — {m.name} — {m.rect.width}×{m.rect.height}
            {m.primary ? " (principal)" : ""}
          </option>
        ))}
      </select>
    </label>
  );
}
