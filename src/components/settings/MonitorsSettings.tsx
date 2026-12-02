import { Monitor, Power } from "lucide-react";
import { Card } from "../Card";
import { fileName } from "../../lib/format";
import { engineService } from "../../services/engine";
import { useEngineStore } from "../../stores/engineStore";
import { SPAN_ID } from "../../types/engine";

/** Écrans détectés et fond affiché sur chacun. Le choix d'un fond se fait depuis la Bibliothèque. */
export function MonitorsSettings() {
  const { snapshot, monitors, run } = useEngineStore();
  const screens = snapshot?.screens ?? [];
  const span = snapshot?.span ?? false;

  return (
    <Card>
      <h2 className="mb-1 text-sm font-semibold text-ink-300">Écrans</h2>
      <p className="mb-4 text-xs text-ink-400">
        Chaque écran a son propre lecteur, ou un seul lecteur s'étend sur tous (mode étendu, choisi depuis la Bibliothèque). Un
        écran débranché retrouve son fond lorsqu'il est rebranché.
      </p>
      <div className="grid gap-3 sm:grid-cols-2">
        {monitors.map((m, i) => {
          const playing = span ? screens.find((s) => s.monitorId === SPAN_ID) : screens.find((s) => s.monitorId === m.id);
          return (
            <div key={m.id} className="rounded-xl bg-ink-800 p-4">
              <div className="flex items-start gap-3">
                <Monitor size={18} className="mt-0.5 shrink-0 text-accent-400" />
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-2 text-sm font-medium">
                    Écran {i + 1}
                    {m.primary && <span className="rounded bg-accent-500/20 px-1.5 text-[10px] text-accent-400">principal</span>}
                  </div>
                  <div className="truncate text-xs text-ink-400" title={m.name}>
                    {m.name}
                  </div>
                </div>
              </div>
              <dl className="mt-3 grid grid-cols-2 gap-y-1 text-xs">
                <dt className="text-ink-400">Résolution</dt>
                <dd className="tabular-nums">
                  {m.rect.width}×{m.rect.height}
                </dd>
                <dt className="text-ink-400">Fréquence</dt>
                <dd>{m.refreshRate ? `${m.refreshRate} Hz` : "Non disponible"}</dd>
                <dt className="text-ink-400">Orientation</dt>
                <dd>{m.orientation === "landscape" ? "Paysage" : "Portrait"}</dd>
                <dt className="text-ink-400">Fond</dt>
                <dd className="truncate" title={playing?.path}>
                  {playing ? `${fileName(playing.path)}${span ? " (étendu)" : ""}` : "Fond Windows"}
                </dd>
              </dl>
              {playing && !span && (
                <button
                  onClick={() => run(() => engineService.clear(m.id))}
                  className="mt-3 flex items-center gap-1.5 rounded-lg bg-ink-700 px-3 py-1.5 text-xs hover:bg-ink-600"
                >
                  <Power size={13} /> Retirer le fond de cet écran
                </button>
              )}
            </div>
          );
        })}
      </div>
      {span && (
        <button
          onClick={() => run(() => engineService.clear(SPAN_ID))}
          className="mt-3 flex items-center gap-1.5 rounded-lg bg-ink-700 px-3 py-1.5 text-xs hover:bg-ink-600"
        >
          <Power size={13} /> Arrêter le mode étendu
        </button>
      )}
    </Card>
  );
}
