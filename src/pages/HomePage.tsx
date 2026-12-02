import { useCallback, useEffect, useMemo, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { ArrowRight, Moon, Pause, Play, Power, Upload, Volume2, VolumeX } from "lucide-react";
import { Card, Segmented } from "../components/Card";
import { MonitorSelect } from "../components/MonitorSelect";
import { StatusDot } from "../components/StatusBadge";
import { STATUS_LABEL, type PageId } from "../components/Sidebar";
import { Thumbnail } from "../components/Thumbnail";
import { useVideoDrop } from "../hooks/useVideoDrop";
import { fileName, formatDuration, formatResolution } from "../lib/format";
import { engineService, errorMessage } from "../services/engine";
import { fileUrl } from "../services/library";
import { useEngineStore } from "../stores/engineStore";
import { useLibraryStore } from "../stores/libraryStore";
import { toast } from "../stores/toastStore";
import { COVER_LABEL, REASON_LABEL, monitorLabel } from "../lib/labels";
import { VIDEO_EXTENSIONS, type Cover, type FitMode, type ScreenState } from "../types/engine";
import type { LibraryItem } from "../types/library";

const FIT_OPTIONS: { value: FitMode; label: string }[] = [
  { value: "fill", label: "Remplir" },
  { value: "fit", label: "Ajuster" },
  { value: "stretch", label: "Étirer" },
];


const fmtFps = (f: number | null) => (f === null ? "Non disponible" : `${Math.round(f)} i/s`);

export function HomePage({ onNavigate }: { onNavigate: (p: PageId) => void }) {
  const { snapshot, run } = useEngineStore();
  const { items, importPaths } = useLibraryStore();
  const [target, setTarget] = useState("all");
  const [volume, setVolume] = useState(snapshot?.volume ?? 50);
  useEffect(() => setVolume(snapshot?.volume ?? 50), [snapshot?.volume]);

  const status = snapshot?.status ?? "idle";
  const active = status === "playing" || status === "paused";
  const suspended = status === "suspended";
  const manuallySuspended = snapshot?.suspendReasons.includes("manual") ?? false;
  const screens = snapshot?.screens ?? [];

  const byPath = useMemo(() => new Map(items.map((i) => [i.path.toLowerCase(), i])), [items]);
  const recent = useMemo(
    () =>
      [...items]
        .filter((i) => !i.missing)
        .sort((a, b) => Number(b.favorite) - Number(a.favorite) || (b.lastUsedAt ?? b.importedAt) - (a.lastUsedAt ?? a.importedAt))
        .slice(0, 4),
    [items],
  );

  const applyItem = useCallback(
    async (item: LibraryItem) => {
      try {
        await engineService.applyVideo(item.id, target === "all" ? undefined : target);
      } catch (e) {
        toast.error(errorMessage(e));
      }
    },
    [target],
  );

  /** Importe (si besoin) puis applique la première vidéo valide. */
  const importAndApply = useCallback(
    async (paths: string[]) => {
      const out = await importPaths(paths.slice(0, 1));
      const item = out.find((o) => o.item)?.item;
      if (item) await applyItem(item);
    },
    [importPaths, applyItem],
  );

  const hovering = useVideoDrop(useCallback((paths: string[]) => void importAndApply(paths), [importAndApply]));

  const pick = async () => {
    const path = await open({ multiple: false, directory: false, filters: [{ name: "Vidéos", extensions: [...VIDEO_EXTENSIONS] }] });
    if (typeof path === "string") await importAndApply([path]);
  };

  const commitVolume = () => run(() => engineService.setVolume(volume));

  return (
    <div className="mx-auto flex max-w-5xl flex-col gap-5 p-8 animate-fade-in">
      <header className="flex items-end justify-between gap-4">
        <div>
          <h1 className="text-2xl font-semibold tracking-tight">Accueil</h1>
          <p className="mt-1 flex items-center gap-2 text-sm text-ink-400">
            <StatusDot status={status} /> Moteur {STATUS_LABEL[status]}
            {snapshot?.topology && <span>· intégration {snapshot.topology === "progman" ? "Windows 11 24H2+" : "WorkerW"}</span>}
          </p>
        </div>
        <MonitorSelect value={target} onChange={setTarget} />
      </header>

      {active ? (
        screens.map((s) => (
          <ActiveScreen
            key={s.monitorId}
            screen={s}
            item={byPath.get(s.path.toLowerCase())}
            label={monitorLabel(snapshot?.monitors ?? [], s.monitorId)}
            cover={snapshot?.covered.find((c) => c.monitorId === s.monitorId)?.cover}
          />
        ))
      ) : suspended ? (
        <Card className="flex items-center gap-4 bg-sky-500/5">
          <Moon className="shrink-0 text-sky-300" />
          <div className="flex-1 text-sm">
            <div className="font-medium">Lecture suspendue — aucun décodage en cours</div>
            <div className="mt-0.5 text-xs text-ink-300">
              Motif : {snapshot?.suspendReasons.map((r) => REASON_LABEL[r]).join(", ")}
              {snapshot?.game ? ` (${snapshot.game})` : ""}. Le fond Windows statique est affiché ;
              la vidéo reprendra à la même position.
            </div>
          </div>
        </Card>
      ) : (
        <button
          onClick={pick}
          className={`flex w-full flex-col items-center gap-3 rounded-2xl border-2 border-dashed py-14 transition-colors ${
            hovering ? "border-accent-500 bg-accent-500/10" : "border-white/10 hover:border-white/20 hover:bg-white/[0.02]"
          }`}
        >
          <Upload className="text-accent-400" />
          <span className="font-medium">Choisir une vidéo ou la glisser ici</span>
          <span className="text-xs text-ink-400">Elle est ajoutée à la bibliothèque puis appliquée en fond d'écran</span>
        </button>
      )}

      <Card className="flex flex-wrap items-center gap-5">
        <button
          disabled={!active}
          onClick={() => run(() => engineService.setPaused(status === "playing"))}
          className="flex items-center gap-2 rounded-lg bg-accent-500 px-4 py-2 text-sm font-medium text-white transition-colors hover:bg-accent-600 disabled:opacity-40"
        >
          {status === "playing" ? <Pause size={16} /> : <Play size={16} />}
          {status === "playing" ? "Pause" : "Lecture"}
        </button>

        <div className="flex items-center gap-3">
          <button
            aria-label={snapshot?.muted ? "Activer le son" : "Couper le son"}
            title={snapshot?.muted ? "Activer le son" : "Couper le son"}
            onClick={() => run(() => engineService.setMuted(!snapshot?.muted))}
            className="text-ink-300 hover:text-ink-100"
          >
            {snapshot?.muted ? <VolumeX size={18} /> : <Volume2 size={18} />}
          </button>
          <input
            type="range"
            min={0}
            max={100}
            value={volume}
            onChange={(e) => setVolume(Number(e.target.value))}
            onPointerUp={commitVolume}
            onKeyUp={commitVolume}
            className="w-28"
            aria-label="Volume"
          />
          <span className="w-7 text-xs tabular-nums text-ink-400">{volume}</span>
        </div>

        <Segmented value={snapshot?.fit ?? "fill"} options={FIT_OPTIONS} onChange={(f) => run(() => engineService.setFit(f))} />

        <div className="ml-auto flex gap-2">
          {(active || manuallySuspended) && (
            <button
              onClick={() => run(() => engineService.setSuspended(!manuallySuspended))}
              title={manuallySuspended ? "Reprendre la lecture" : "Arrêter le décodage et libérer les ressources"}
              className="flex items-center gap-2 rounded-lg bg-ink-700 px-3 py-2 text-sm hover:bg-ink-600"
            >
              <Moon size={15} /> {manuallySuspended ? "Reprendre" : "Suspendre"}
            </button>
          )}
          <button
            disabled={!active && !suspended}
            onClick={() => run(() => engineService.clear())}
            title="Arrêter et restaurer le fond Windows statique"
            className="flex items-center gap-2 rounded-lg bg-ink-700 px-3 py-2 text-sm hover:bg-ink-600 disabled:opacity-40"
          >
            <Power size={15} /> Arrêter
          </button>
        </div>
      </Card>

      {recent.length > 0 && (
        <section>
          <div className="mb-3 flex items-center justify-between">
            <h2 className="text-sm font-semibold text-ink-300">Accès rapide</h2>
            <button onClick={() => onNavigate("library")} className="flex items-center gap-1 text-xs text-ink-400 hover:text-ink-100">
              Toute la bibliothèque <ArrowRight size={13} />
            </button>
          </div>
          <div className="grid grid-cols-4 gap-3">
            {recent.map((i) => (
              <button
                key={i.id}
                onClick={() => applyItem(i)}
                title={`Appliquer « ${i.name} »`}
                className="group overflow-hidden rounded-xl border border-white/5 bg-ink-850 text-left transition-colors hover:border-accent-500/50"
              >
                <Thumbnail path={i.thumbnail} className="aspect-video w-full" />
                <div className="truncate px-3 py-2 text-xs">{i.name}</div>
              </button>
            ))}
          </div>
        </section>
      )}
    </div>
  );
}

function ActiveScreen({
  screen: s,
  item,
  label,
  cover,
}: {
  screen: ScreenState;
  item: LibraryItem | undefined;
  label: string;
  cover: Cover | undefined;
}) {
  // Aperçu animé uniquement au survol : pas de second décodage permanent pendant que mpv joue.
  const [hover, setHover] = useState(false);
  const [unsupported, setUnsupported] = useState(false);
  return (
    <Card className="flex gap-5 p-4">
      <div
        className="relative aspect-video w-80 shrink-0 overflow-hidden rounded-xl bg-black"
        onMouseEnter={() => setHover(true)}
        onMouseLeave={() => setHover(false)}
      >
        <Thumbnail path={item?.thumbnail ?? null} className="absolute inset-0 size-full" />
        {hover && !unsupported && (
          <video
            src={fileUrl(s.path)}
            autoPlay
            muted
            loop
            playsInline
            onError={() => setUnsupported(true)}
            className="absolute inset-0 size-full object-cover"
          />
        )}
        <span className="absolute top-2 left-2 rounded-md bg-black/60 px-2 py-0.5 text-[11px]">
          {hover && !unsupported ? "Aperçu" : "Survolez pour l'aperçu"}
        </span>
      </div>
      <div className="flex min-w-0 flex-1 flex-col justify-between py-1">
        <div className="min-w-0">
          <div className="truncate text-lg font-medium">{item?.name ?? fileName(s.path)}</div>
          <div className="mt-0.5 truncate text-xs text-ink-400" title={s.path}>
            {s.path}
          </div>
        </div>
        <dl className="grid grid-cols-4 gap-x-4 gap-y-1 text-xs">
          <dt className="text-ink-400">Résolution</dt>
          <dt className="text-ink-400">Cadence</dt>
          <dt className="text-ink-400">Décodeur</dt>
          <dt className="text-ink-400">Durée</dt>
          <dd>{formatResolution(s.width, s.height)}</dd>
          <dd title="Cadence rendue / cadence source">
            {fmtFps(s.renderFps)}
            {s.sourceFps !== null && s.renderFps !== null && Math.abs(s.sourceFps - s.renderFps) > 2 && (
              <span className="text-ink-400"> / {Math.round(s.sourceFps)}</span>
            )}
          </dd>
          <dd>{s.decoder ? `matériel (${s.decoder})` : "logiciel"}</dd>
          <dd>{formatDuration(s.duration)}</dd>
        </dl>
        <div className="flex items-center justify-between gap-3 text-xs text-ink-400">
          <span className="truncate">{label}</span>
          {s.autoPaused && (
            <span
              className="shrink-0 rounded-md bg-sky-500/10 px-2 py-0.5 text-sky-300"
              title="Le décodage reprend dès que le bureau redevient visible"
            >
              En pause : {cover ? COVER_LABEL[cover] : "bureau masqué"}
            </span>
          )}
        </div>
      </div>
    </Card>
  );
}
