import { Download, Sparkles } from "lucide-react";
import { Modal } from "./Modal";
import { DownloadProgress } from "./settings/UpdateSettings";
import { useUpdaterStore } from "../stores/updaterStore";

/** Fenêtre « Nouvelle mise à jour disponible », ouverte quand une version plus récente est trouvée. */
export function UpdateDialog() {
  const { prompt, status, update, install, snooze } = useUpdaterStore();
  if (!prompt || !update) return null;
  const downloading = status === "downloading";

  return (
    <Modal title="Nouvelle mise à jour disponible" onClose={() => !downloading && snooze()}>
      <div className="flex items-start gap-3">
        <div className="grid size-10 shrink-0 place-items-center rounded-xl bg-accent-500/15 text-accent-400">
          <Sparkles size={20} />
        </div>
        <div className="min-w-0">
          <p className="text-sm">
            MotionDesk <span className="font-semibold">{update.version}</span> est disponible.
          </p>
          <p className="text-xs text-ink-400">Vous utilisez la version {update.currentVersion}.</p>
        </div>
      </div>

      {update.notes && (
        <div className="mt-4 max-h-48 overflow-y-auto whitespace-pre-wrap rounded-xl bg-ink-800 p-3 text-xs text-ink-300">
          {update.notes}
        </div>
      )}

      {downloading ? (
        <DownloadProgress />
      ) : (
        <>
          <p className="mt-4 text-xs text-ink-400">
            MotionDesk va se fermer pendant l'installation, puis redémarrer automatiquement.
          </p>
          <div className="mt-5 flex justify-end gap-2">
            <button onClick={snooze} className="rounded-lg bg-ink-700 px-4 py-2 text-sm hover:bg-ink-600">
              Plus tard
            </button>
            <button
              onClick={() => void install()}
              className="flex items-center gap-2 rounded-lg bg-accent-500 px-4 py-2 text-sm font-medium text-white hover:bg-accent-600"
            >
              <Download size={15} /> Mettre à jour maintenant
            </button>
          </div>
        </>
      )}
    </Modal>
  );
}
