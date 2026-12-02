import { useEffect, useRef, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { Clock, EyeOff, FileUp, Lock, PanelBottom, RefreshCw, Trash2 } from "lucide-react";
import { Card, Segmented } from "../components/Card";
import { ClockPreview } from "../components/personalize/ClockPreview";
import { Toggle } from "../components/Toggle";
import { errorMessage } from "../services/engine";
import { fileUrl } from "../services/library";
import { personalizeService } from "../services/personalize";
import { useSettingsStore } from "../stores/settingsStore";
import { toast } from "../stores/toastStore";
import type { ClockPosition, ClockSettings, FontList, TaskbarMode } from "../types/settings";

type Preset = { id: string; label: string; apply: Partial<ClockSettings> };

/** Styles de départ : seuls la disposition et les proportions changent (police et couleur conservées). */
const PRESETS: Preset[] = [
  {
    id: "day",
    label: "Jour seul",
    apply: { showDay: true, showTime: false, showDate: false, uppercase: true, size: 10, spacing: 0.5, position: "top", offsetY: 14 },
  },
  {
    id: "day-time",
    label: "Jour + heure",
    apply: { showDay: true, showTime: true, showDate: false, uppercase: true, size: 9, secondarySize: 30, spacing: 0.45, position: "top", offsetY: 12 },
  },
  {
    id: "big-time",
    label: "Grande heure",
    apply: { showDay: false, showTime: true, showDate: true, uppercase: false, size: 16, secondarySize: 22, spacing: 0.04, position: "center", offsetY: 0 },
  },
  {
    id: "corner",
    label: "Coin discret",
    apply: { showDay: true, showTime: true, showDate: true, uppercase: true, size: 4, secondarySize: 60, spacing: 0.25, position: "bottom-right", offsetX: 3, offsetY: 6 },
  },
];

const POSITIONS: ClockPosition[] = [
  "top-left", "top", "top-right",
  "left", "center", "right",
  "bottom-left", "bottom", "bottom-right",
];

const POSITION_LABEL: Record<ClockPosition, string> = {
  "top-left": "En haut à gauche",
  top: "En haut",
  "top-right": "En haut à droite",
  left: "À gauche",
  center: "Au centre",
  right: "À droite",
  "bottom-left": "En bas à gauche",
  bottom: "En bas",
  "bottom-right": "En bas à droite",
};

export function PersonalizePage() {
  const settings = useSettingsStore((s) => s.settings);
  if (!settings) return null;
  return (
    <div className="mx-auto flex max-w-4xl flex-col gap-5 p-8 animate-fade-in">
      <div>
        <h1 className="text-2xl font-semibold tracking-tight">Personnalisation</h1>
        <p className="mt-1 text-sm text-ink-400">Horloge sur le fond animé, bureau épuré, barre des tâches et écran de verrouillage.</p>
      </div>
      <ClockCard />
      <DesktopCard />
      <TaskbarCard />
      <LockScreenCard />
    </div>
  );
}

/** Réglages de l'horloge : brouillon local, envoyé au moteur après un court délai. */
function ClockCard() {
  const saved = useSettingsStore((s) => s.settings!.clock);
  const updateClock = useSettingsStore((s) => s.updateClock);
  const [draft, setDraft] = useState<ClockSettings>(saved);
  const [fonts, setFonts] = useState<FontList | null>(null);
  const timer = useRef<number | undefined>(undefined);
  const pending = useRef(false);

  useEffect(() => {
    if (!pending.current) setDraft(saved);
  }, [saved]);
  useEffect(() => () => window.clearTimeout(timer.current), []);

  const loadFonts = async () => {
    try {
      setFonts(await personalizeService.listFonts());
    } catch (e) {
      toast.error(`Polices : ${errorMessage(e)}`);
    }
  };
  useEffect(() => void loadFonts(), []);

  // Polices importées : chargées dans la WebView pour l'aperçu.
  useEffect(() => {
    for (const f of fonts?.imported ?? []) {
      const face = new FontFace(f.family, `url("${fileUrl(f.path)}")`);
      face.load().then((ff) => document.fonts.add(ff)).catch(() => undefined);
    }
  }, [fonts]);

  const set = (patch: Partial<ClockSettings>) => {
    const next = { ...draft, ...patch };
    setDraft(next);
    pending.current = true;
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(async () => {
      await updateClock(next);
      pending.current = false;
    }, 150);
  };

  const importFont = async () => {
    const file = await open({ multiple: false, filters: [{ name: "Polices", extensions: ["ttf", "otf"] }] });
    if (typeof file !== "string") return;
    try {
      const f = await personalizeService.importFont(file);
      await loadFonts();
      set({ font: f.family });
      toast.success(`Police « ${f.family} » importée`);
    } catch (e) {
      toast.error(errorMessage(e));
    }
  };

  const removeFont = async (file: string, family: string) => {
    try {
      await personalizeService.removeFont(file);
      await loadFonts();
      if (draft.font === family) set({ font: "Bahnschrift" });
    } catch (e) {
      toast.error(errorMessage(e));
    }
  };

  const c = draft;
  const imported = fonts?.imported ?? [];
  const current = imported.find((f) => f.family === c.font);
  const knownFont = !fonts || current || fonts.system.includes(c.font);

  return (
    <Card>
      <div className="mb-4 flex items-center justify-between gap-4">
        <div className="flex items-start gap-3">
          <Clock size={18} className="mt-0.5 text-accent-400" />
          <div>
            <h2 className="text-sm font-semibold">Horloge sur le fond d'écran</h2>
            <p className="text-xs text-ink-400">Dessinée par le moteur vidéo, sous les icônes. Visible quand un fond animé est actif.</p>
          </div>
        </div>
        <Toggle label="Afficher l'horloge" checked={c.enabled} onChange={(v) => set({ enabled: v })} />
      </div>

      <ClockPreview clock={c} />

      <div className={`mt-5 flex flex-col gap-5 transition-opacity ${c.enabled ? "" : "pointer-events-none opacity-40"}`}>
        <div className="flex flex-wrap gap-2">
          {PRESETS.map((p) => (
            <button
              key={p.id}
              onClick={() => set(p.apply)}
              className="rounded-lg bg-ink-700 px-3 py-1.5 text-xs font-medium hover:bg-ink-600"
            >
              {p.label}
            </button>
          ))}
        </div>

        <Group title="Contenu">
          <div className="flex flex-wrap gap-x-6 gap-y-3">
            <Check label="Jour" checked={c.showDay} onChange={(v) => set({ showDay: v })} />
            <Check label="Heure" checked={c.showTime} onChange={(v) => set({ showTime: v })} />
            <Check label="Date" checked={c.showDate} onChange={(v) => set({ showDate: v })} />
            <Check label="Secondes" checked={c.seconds} onChange={(v) => set({ seconds: v })} />
            <Check label="Majuscules" checked={c.uppercase} onChange={(v) => set({ uppercase: v })} />
          </div>
          <div className="flex flex-wrap gap-3">
            <Segmented
              value={c.hour24 ? "24" : "12"}
              options={[
                { value: "24", label: "24 h" },
                { value: "12", label: "12 h (AM/PM)" },
              ]}
              onChange={(v) => set({ hour24: v === "24" })}
            />
            <Segmented
              value={c.language}
              options={[
                { value: "fr", label: "Français" },
                { value: "en", label: "English" },
              ]}
              onChange={(v) => set({ language: v })}
            />
          </div>
        </Group>

        <Group title="Police">
          <div className="flex flex-wrap items-center gap-2">
            <select
              value={c.font}
              onChange={(e) => set({ font: e.target.value })}
              aria-label="Police"
              className="min-w-56 flex-1 rounded-lg bg-ink-800 px-3 py-2 text-sm outline-none focus:ring-1 focus:ring-accent-500"
            >
              {!knownFont && <option value={c.font}>{c.font}</option>}
              {imported.length > 0 && (
                <optgroup label="Importées dans MotionDesk">
                  {imported.map((f) => (
                    <option key={f.file} value={f.family}>
                      {f.family}
                    </option>
                  ))}
                </optgroup>
              )}
              <optgroup label="Installées sur Windows">
                {(fonts?.system ?? [c.font]).map((f) => (
                  <option key={f} value={f}>
                    {f}
                  </option>
                ))}
              </optgroup>
            </select>
            <button onClick={importFont} className="flex items-center gap-2 rounded-lg bg-ink-700 px-3 py-2 text-sm hover:bg-ink-600">
              <FileUp size={15} /> Importer une police…
            </button>
            {current && (
              <button
                onClick={() => removeFont(current.file, current.family)}
                title="Retirer cette police de MotionDesk"
                className="rounded-lg p-2 text-ink-300 hover:bg-ink-700 hover:text-red-400"
              >
                <Trash2 size={15} />
              </button>
            )}
            <Check label="Gras" checked={c.bold} onChange={(v) => set({ bold: v })} />
          </div>
          <p className="text-xs text-ink-400">
            Pour un style futuriste comme « MONDAY », importez une police .ttf/.otf (ex. Anurati, Michroma, Orbitron). Avec une
            police variable, choisissez la famille principale (« Bahnschrift » plutôt que « Bahnschrift Light »).
          </p>
        </Group>

        <Group title="Apparence">
          <div className="grid grid-cols-1 gap-x-8 gap-y-4 sm:grid-cols-2">
            <Slider label="Taille" value={c.size} min={2} max={25} step={0.5} format={(v) => `${v} %`} onChange={(v) => set({ size: v })} />
            <Slider
              label="Lignes secondaires"
              value={c.secondarySize}
              min={15}
              max={100}
              step={1}
              format={(v) => `${v} %`}
              onChange={(v) => set({ secondarySize: v })}
            />
            <Slider
              label="Espacement des lettres"
              value={c.spacing}
              min={0}
              max={1.2}
              step={0.01}
              format={(v) => `${Math.round(v * 100)} %`}
              onChange={(v) => set({ spacing: v })}
            />
            <Slider label="Opacité" value={c.opacity} min={10} max={100} step={1} format={(v) => `${v} %`} onChange={(v) => set({ opacity: v })} />
          </div>
          <div className="flex flex-wrap items-center gap-6">
            <label className="flex items-center gap-3 text-sm">
              Couleur
              <input
                type="color"
                value={c.color.toLowerCase()}
                onChange={(e) => set({ color: e.target.value.toUpperCase() })}
                className="h-8 w-12 cursor-pointer rounded border-0 bg-transparent"
              />
            </label>
            <Check label="Ombre portée" checked={c.shadow} onChange={(v) => set({ shadow: v })} />
          </div>
        </Group>

        <Group title="Position">
          <div className="flex flex-wrap items-start gap-8">
            <div className="grid grid-cols-3 gap-1.5 rounded-lg bg-ink-800 p-1.5" role="radiogroup" aria-label="Position">
              {POSITIONS.map((p) => (
                <button
                  key={p}
                  role="radio"
                  aria-checked={c.position === p}
                  title={POSITION_LABEL[p]}
                  onClick={() => set({ position: p })}
                  className={`grid size-8 place-items-center rounded-md ${c.position === p ? "bg-accent-500" : "hover:bg-ink-600"}`}
                >
                  <span className={`size-1.5 rounded-full ${c.position === p ? "bg-white" : "bg-ink-400"}`} />
                </button>
              ))}
            </div>
            <div className="flex min-w-60 flex-1 flex-col gap-4">
              <Slider label="Marge horizontale" value={c.offsetX} min={0} max={40} step={0.5} format={(v) => `${v} %`} onChange={(v) => set({ offsetX: v })} />
              <Slider label="Marge verticale" value={c.offsetY} min={0} max={40} step={0.5} format={(v) => `${v} %`} onChange={(v) => set({ offsetY: v })} />
            </div>
          </div>
          <Segmented
            value={c.screens}
            options={[
              { value: "all", label: "Tous les écrans" },
              { value: "primary", label: "Écran principal" },
            ]}
            onChange={(v) => set({ screens: v })}
          />
        </Group>
      </div>
    </Card>
  );
}

function DesktopCard() {
  const hidden = useSettingsStore((s) => s.settings!.hideDesktopIcons);
  const setHidden = useSettingsStore((s) => s.setHideDesktopIcons);
  return (
    <Card>
      <div className="flex items-center justify-between gap-6">
        <div className="flex items-start gap-3">
          <EyeOff size={18} className="mt-0.5 text-accent-400" />
          <div>
            <h2 className="text-sm font-semibold">Masquer les icônes du bureau</h2>
            <p className="text-xs text-ink-400">
              Bureau épuré : seul le fond animé reste visible. Les icônes réapparaissent à la fermeture de MotionDesk ; le clic droit
              sur le bureau › Affichage › Afficher les icônes du bureau fonctionne toujours.
            </p>
          </div>
        </div>
        <Toggle label="Masquer les icônes du bureau" checked={hidden} onChange={(v) => void setHidden(v)} />
      </div>
    </Card>
  );
}

const TASKBAR_HINT: Record<TaskbarMode, string> = {
  normal: "Barre des tâches non modifiée.",
  "auto-hide": "Masquée : elle réapparaît en approchant la souris du bas de l'écran (réglage officiel de Windows).",
  transparent:
    "Expérimental : Windows n'offre pas d'option officielle. Selon la version de Windows 11, la barre peut rester opaque ; utilisez alors « Masquée ».",
};

function TaskbarCard() {
  const mode = useSettingsStore((s) => s.settings!.taskbar);
  const setMode = useSettingsStore((s) => s.setTaskbarMode);
  return (
    <Card>
      <div className="flex items-center justify-between gap-6">
        <div className="flex items-start gap-3">
          <PanelBottom size={18} className="mt-0.5 text-accent-400" />
          <div>
            <h2 className="text-sm font-semibold">Barre des tâches</h2>
            <p className="text-xs text-ink-400">
              {TASKBAR_HINT[mode]} Rétablie telle quelle à la fermeture de MotionDesk.
            </p>
          </div>
        </div>
        <Segmented
          value={mode}
          options={[
            { value: "normal", label: "Normale" },
            { value: "auto-hide", label: "Masquée" },
            { value: "transparent", label: "Transparente" },
          ]}
          onChange={(v) => void setMode(v)}
        />
      </div>
    </Card>
  );
}

function LockScreenCard() {
  const enabled = useSettingsStore((s) => s.settings!.lockScreen);
  const setLockScreen = useSettingsStore((s) => s.setLockScreen);
  const [busy, setBusy] = useState(false);

  const toggle = async (v: boolean) => {
    setBusy(true);
    const ok = await setLockScreen(v);
    setBusy(false);
    if (ok) toast.success(v ? "Fond appliqué à l'écran de verrouillage" : "Image d'origine de l'écran de verrouillage rétablie");
  };

  const refresh = async () => {
    setBusy(true);
    try {
      await personalizeService.refreshLockScreen();
      toast.success("Écran de verrouillage mis à jour");
    } catch (e) {
      toast.error(`Écran de verrouillage : ${errorMessage(e)}`);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Card>
      <div className="flex items-center justify-between gap-6">
        <div className="flex items-start gap-3">
          <Lock size={18} className="mt-0.5 text-accent-400" />
          <div>
            <h2 className="text-sm font-semibold">Utiliser le fond sur l'écran de verrouillage</h2>
            <p className="text-xs text-ink-400">
              Windows n'autorise qu'une image fixe sur l'écran de verrouillage : MotionDesk y place l'image en cours de votre fond
              animé (écran principal), en pleine définition, et la met à jour à chaque nouveau fond. Désactiver rétablit l'image
              précédente.
            </p>
          </div>
        </div>
        <div className="flex shrink-0 items-center gap-3">
          {enabled && (
            <button
              onClick={refresh}
              disabled={busy}
              title="Reprendre l'image actuelle du fond"
              className="flex items-center gap-2 rounded-lg bg-ink-700 px-3 py-2 text-sm hover:bg-ink-600 disabled:opacity-40"
            >
              <RefreshCw size={15} className={busy ? "animate-spin" : ""} /> Mettre à jour
            </button>
          )}
          <Toggle label="Fond sur l'écran de verrouillage" checked={enabled} disabled={busy} onChange={(v) => void toggle(v)} />
        </div>
      </div>
    </Card>
  );
}

function Group({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <div className="flex flex-col gap-3">
      <h3 className="text-xs font-semibold uppercase tracking-wider text-ink-400">{title}</h3>
      {children}
    </div>
  );
}

function Check({ label, checked, onChange }: { label: string; checked: boolean; onChange: (v: boolean) => void }) {
  return (
    <label className="flex cursor-pointer items-center gap-2 text-sm">
      <input type="checkbox" checked={checked} onChange={(e) => onChange(e.target.checked)} className="size-4 accent-accent-500" />
      {label}
    </label>
  );
}

function Slider(props: {
  label: string;
  value: number;
  min: number;
  max: number;
  step: number;
  format: (v: number) => string;
  onChange: (v: number) => void;
}) {
  return (
    <label className="flex flex-col gap-1.5 text-sm">
      <span className="flex justify-between">
        {props.label}
        <span className="tabular-nums text-ink-400">{props.format(props.value)}</span>
      </span>
      <input
        type="range"
        min={props.min}
        max={props.max}
        step={props.step}
        value={props.value}
        onChange={(e) => props.onChange(Number(e.target.value))}
      />
    </label>
  );
}
