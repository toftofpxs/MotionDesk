import { CheckCircle2, Download, Loader2, RefreshCw, TriangleAlert } from "lucide-react";
import { Card } from "../Card";
import { Toggle } from "../Toggle";
import { formatSize } from "../../lib/format";
import { useSettingsStore } from "../../stores/settingsStore";
import { useUpdaterStore } from "../../stores/updaterStore";

/** Onglet « Mises à jour » des paramètres. */
export function UpdateSettings() {
  const { settings, info, update: updateSettings } = useSettingsStore();
  const { status, update, error, lastChecked, check, install } = useUpdaterStore();
  if (!settings) return null;
  const busy = status === "checking" || status === "downloading";

  return (
    <div className="flex flex-col gap-5">
      <Card>
        <div className="flex items-start justify-between gap-6">
          <div className="flex items-start gap-3">
            <StatusIcon />
            <div>
              <div className="text-sm font-medium">{statusTitle(status, update?.version)}</div>
              <div className="mt-0.5 text-xs text-ink-400">
                Version installée : {info?.version ?? "—"}
                {lastChecked && ` · Dernière vérification : ${lastChecked.toLocaleString("fr-FR", { dateStyle: "short", timeStyle: "short" })}`}
              </div>
              {status === "error" && error && <div className="mt-1 text-xs text-red-400">{error}</div>}
            </div>
          </div>
          {status === "available" ? (
            <button
              onClick={() => void install()}
              className="flex shrink-0 items-center gap-2 rounded-lg bg-accent-500 px-3 py-2 text-sm font-medium text-white hover:bg-accent-600"
            >
              <Download size={15} /> Installer
            </button>
          ) : (
            <button
              onClick={() => void check()}
              disabled={busy}
              className="flex shrink-0 items-center gap-2 rounded-lg bg-ink-700 px-3 py-2 text-sm hover:bg-ink-600 disabled:opacity-50"
            >
              <RefreshCw size={15} className={status === "checking" ? "animate-spin" : ""} /> Rechercher
            </button>
          )}
        </div>

        {status === "downloading" && <DownloadProgress />}

        {update && status !== "upToDate" && (
          <div className="mt-4 rounded-xl bg-ink-800 p-4">
            <div className="mb-2 text-xs font-medium text-ink-300">
              Nouveautés de la version {update.version}
              {update.date && <span className="text-ink-400"> · {new Date(update.date).toLocaleDateString("fr-FR")}</span>}
            </div>
            <p className="max-h-48 overflow-y-auto whitespace-pre-wrap text-xs text-ink-300">
              {update.notes ?? "Aucune note de version."}
            </p>
          </div>
        )}
      </Card>

      <Card>
        <div className="flex items-center justify-between gap-6">
          <div>
            <div className="text-sm">Rechercher automatiquement les mises à jour</div>
            <div className="text-xs text-ink-400">Au démarrage puis toutes les 6 heures. Rien n'est installé sans votre accord.</div>
          </div>
          <Toggle
            label="Rechercher automatiquement les mises à jour"
            checked={settings.autoCheckUpdates}
            onChange={(v) => updateSettings({ autoCheckUpdates: v })}
          />
        </div>
        <p className="mt-4 text-xs text-ink-400">
          Les mises à jour proviennent des versions publiées sur GitHub. Chaque installateur est signé : sa signature est vérifiée
          avant l'installation. Pendant l'installation, MotionDesk se ferme, le bureau est restauré, puis l'application redémarre.
        </p>
      </Card>
    </div>
  );
}

function StatusIcon() {
  const status = useUpdaterStore((s) => s.status);
  if (status === "checking" || status === "downloading") return <Loader2 size={20} className="mt-0.5 animate-spin text-accent-400" />;
  if (status === "available") return <Download size={20} className="mt-0.5 text-accent-400" />;
  if (status === "error") return <TriangleAlert size={20} className="mt-0.5 text-red-400" />;
  return <CheckCircle2 size={20} className={`mt-0.5 ${status === "upToDate" ? "text-emerald-400" : "text-ink-400"}`} />;
}

function statusTitle(status: string, version?: string) {
  switch (status) {
    case "checking":
      return "Recherche de mises à jour…";
    case "upToDate":
      return "MotionDesk est à jour";
    case "available":
      return `Nouvelle version disponible : ${version}`;
    case "downloading":
      return `Téléchargement de la version ${version}…`;
    case "error":
      return "La vérification a échoué";
    default:
      return "Mises à jour de MotionDesk";
  }
}

export function DownloadProgress() {
  const progress = useUpdaterStore((s) => s.progress);
  const pct = progress?.total ? Math.min(100, (progress.downloaded / progress.total) * 100) : null;
  return (
    <div className="mt-4">
      <div className="h-2 overflow-hidden rounded-full bg-ink-700">
        <div
          className={`h-full rounded-full bg-accent-500 transition-[width] ${pct === null ? "w-1/3 animate-pulse" : ""}`}
          style={pct === null ? undefined : { width: `${pct}%` }}
        />
      </div>
      <div className="mt-1.5 flex justify-between text-xs text-ink-400">
        <span>
          {progress ? formatSize(progress.downloaded) : "Connexion…"}
          {progress?.total ? ` / ${formatSize(progress.total)}` : ""}
        </span>
        {pct !== null && <span className="tabular-nums">{pct.toFixed(0)} %</span>}
      </div>
      {pct === 100 && <div className="mt-1 text-xs text-ink-300">Vérification et lancement de l'installateur…</div>}
    </div>
  );
}
