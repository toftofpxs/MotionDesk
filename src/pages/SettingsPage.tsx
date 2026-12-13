import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { FolderOpen, ImageOff, Info, RotateCcw } from "lucide-react";
import { Card } from "../components/Card";
import { EngineOptions } from "../components/EngineOptions";
import { AutoSuspendSettings } from "../components/settings/AutoSuspendSettings";
import { MonitorsSettings } from "../components/settings/MonitorsSettings";
import { UpdateSettings } from "../components/settings/UpdateSettings";
import { Modal } from "../components/Modal";
import { Toggle } from "../components/Toggle";
import { engineService, errorMessage } from "../services/engine";
import { useSettingsStore } from "../stores/settingsStore";
import { toast } from "../stores/toastStore";
import { useUpdaterStore } from "../stores/updaterStore";

type TabId = "general" | "updates";
const TABS: { id: TabId; label: string }[] = [
  { id: "general", label: "Général" },
  { id: "updates", label: "Mises à jour" },
];

export function SettingsPage() {
  const { settings, info, update, reset } = useSettingsStore();
  const [confirmReset, setConfirmReset] = useState(false);
  const [tab, setTab] = useState<TabId>(() => (useUpdaterStore.getState().status === "available" ? "updates" : "general"));
  const updateAvailable = useUpdaterStore((s) => s.status === "available");
  if (!settings) return null;

  const chooseFolder = async () => {
    const dir = await open({ directory: true, multiple: false, defaultPath: settings.effectiveStorageDir });
    if (typeof dir === "string") await update({ storageDir: dir });
  };

  const restoreStatic = async () => {
    try {
      await engineService.clear();
      toast.success("Fond Windows d'origine restauré");
    } catch (e) {
      toast.error(errorMessage(e));
    }
  };

  return (
    <div className="mx-auto flex max-w-3xl flex-col gap-5 p-8 animate-fade-in">
      <h1 className="text-2xl font-semibold tracking-tight">Paramètres</h1>

      <div role="tablist" className="flex gap-1 border-b border-white/5">
        {TABS.map((t) => (
          <button
            key={t.id}
            role="tab"
            aria-selected={tab === t.id}
            onClick={() => setTab(t.id)}
            className={`-mb-px flex items-center gap-2 border-b-2 px-3 py-2 text-sm transition-colors ${
              tab === t.id ? "border-accent-500 text-ink-100" : "border-transparent text-ink-400 hover:text-ink-100"
            }`}
          >
            {t.label}
            {t.id === "updates" && updateAvailable && <span className="size-2 rounded-full bg-accent-400" />}
          </button>
        ))}
      </div>

      {tab === "updates" ? (
        <UpdateSettings />
      ) : (
        <>
          <Section title="Général">
            <Row label="Démarrer avec le dernier fond utilisé" hint="Le fond de chaque écran est réappliqué au lancement">
              <Toggle
                label="Démarrer avec le dernier fond"
                checked={settings.restoreLastWallpaper}
                onChange={(v) => update({ restoreLastWallpaper: v })}
              />
            </Row>
            <Row label="Son désactivé au démarrage" hint="Recommandé : la vidéo démarre toujours en silence">
              <Toggle label="Son désactivé au démarrage" checked={settings.muteOnStart} onChange={(v) => update({ muteOnStart: v })} />
            </Row>
            <Row label="Fond d'écran Windows d'origine" hint="Arrête la vidéo sur tous les écrans et réaffiche l'image statique">
              <button onClick={restoreStatic} className="flex items-center gap-2 rounded-lg bg-ink-700 px-3 py-2 text-sm hover:bg-ink-600">
                <ImageOff size={15} /> Restaurer
              </button>
            </Row>
          </Section>

          <Section title="Bibliothèque et téléchargements">
            <Row label="Copier les vidéos importées" hint="Sinon, la bibliothèque référence les fichiers à leur emplacement actuel">
              <Toggle label="Copier les vidéos importées" checked={settings.copyImports} onChange={(v) => update({ copyImports: v })} />
            </Row>
            <div className="flex flex-col gap-2">
              <div className="text-sm">Dossier de stockage MotionDesk</div>
              <div className="flex items-center gap-2">
                <code className="flex-1 truncate rounded-lg bg-ink-800 px-3 py-2 text-xs text-ink-300" title={settings.effectiveStorageDir}>
                  {settings.effectiveStorageDir}
                </code>
                <button onClick={chooseFolder} className="flex items-center gap-2 rounded-lg bg-ink-700 px-3 py-2 text-sm hover:bg-ink-600">
                  <FolderOpen size={15} /> Choisir…
                </button>
                {settings.storageDir && (
                  <button onClick={() => update({ storageDir: "" })} className="rounded-lg px-3 py-2 text-sm text-ink-300 hover:text-ink-100">
                    Par défaut
                  </button>
                )}
              </div>
              <p className="text-xs text-ink-400">Utilisé pour les copies et les téléchargements. Les fichiers existants ne sont pas déplacés.</p>
            </div>
            <Row label="Taille maximale d'un téléchargement" hint="Au-delà, le téléchargement est refusé ou interrompu (50 à 51 200 Mo)">
              <MaxDownloadInput value={settings.maxDownloadMb} onCommit={(v) => update({ maxDownloadMb: v })} />
            </Row>
          </Section>

          <EngineOptions />

          <AutoSuspendSettings />

          <MonitorsSettings />

          <Section title="Réinitialisation">
            <Row label="Réinitialiser les paramètres" hint="La bibliothèque et vos fichiers sont conservés">
              <button
                onClick={() => setConfirmReset(true)}
                className="flex items-center gap-2 rounded-lg bg-ink-700 px-3 py-2 text-sm hover:bg-red-600"
              >
                <RotateCcw size={15} /> Réinitialiser
              </button>
            </Row>
          </Section>

          {info && (
            <Section title="À propos">
              <dl className="grid grid-cols-[10rem_1fr] gap-y-2 text-xs">
                <dt className="text-ink-400">Version</dt>
                <dd>MotionDesk {info.version}</dd>
                <dt className="text-ink-400">Moteur vidéo</dt>
                <dd className="break-all">{info.libmpv ?? "libmpv non chargée"}</dd>
                <dt className="text-ink-400">Données</dt>
                <dd className="break-all">{info.dataDir}</dd>
                <dt className="text-ink-400">Schéma de base</dt>
                <dd>version {info.schemaVersion}</dd>
              </dl>
              <p className="mt-3 flex items-start gap-2 text-xs text-ink-400">
                <Info size={14} className="mt-0.5 shrink-0" />
                Lancement avec Windows et zone de notification arrivent en phase 6.
              </p>
            </Section>
          )}
        </>
      )}

      {confirmReset && (
        <Modal title="Réinitialiser les paramètres ?" onClose={() => setConfirmReset(false)}>
          <p className="text-sm text-ink-300">
            Toutes les préférences reprennent leur valeur par défaut. La bibliothèque, les fichiers et le fond actuel sont conservés.
          </p>
          <div className="mt-5 flex justify-end gap-2">
            <button onClick={() => setConfirmReset(false)} className="rounded-lg bg-ink-700 px-4 py-2 text-sm hover:bg-ink-600">
              Annuler
            </button>
            <button
              onClick={() => {
                setConfirmReset(false);
                void reset();
              }}
              className="rounded-lg bg-red-600 px-4 py-2 text-sm font-medium hover:bg-red-500"
            >
              Réinitialiser
            </button>
          </div>
        </Modal>
      )}
    </div>
  );
}

function MaxDownloadInput({ value, onCommit }: { value: number; onCommit: (v: number) => void }) {
  const [draft, setDraft] = useState(String(value));
  useEffect(() => setDraft(String(value)), [value]);
  const commit = () => {
    const n = Math.round(Number(draft));
    if (!Number.isFinite(n) || n < 50 || n > 51200) {
      toast.error("Entre 50 et 51 200 Mo");
      setDraft(String(value));
    } else if (n !== value) {
      onCommit(n);
    }
  };
  return (
    <label className="flex items-center gap-2 text-sm">
      <input
        type="number"
        min={50}
        max={51200}
        step={50}
        value={draft}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => e.key === "Enter" && commit()}
        aria-label="Taille maximale en Mo"
        className="w-24 rounded-lg bg-ink-800 px-2 py-1.5 text-right tabular-nums outline-none focus:ring-1 focus:ring-accent-500"
      />
      Mo
    </label>
  );
}

function Section({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <Card>
      <h2 className="mb-4 text-sm font-semibold text-ink-300">{title}</h2>
      <div className="flex flex-col gap-4">{children}</div>
    </Card>
  );
}

function Row({ label, hint, children }: { label: string; hint: string; children: React.ReactNode }) {
  return (
    <div className="flex items-center justify-between gap-6">
      <div>
        <div className="text-sm">{label}</div>
        <div className="text-xs text-ink-400">{hint}</div>
      </div>
      {children}
    </div>
  );
}
