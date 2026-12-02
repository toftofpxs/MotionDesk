import { useMemo, useState } from "react";
import { AlertTriangle, Cpu, Download, Gauge, Loader2, Volume2, VolumeX } from "lucide-react";
import { Toggle } from "../Toggle";
import { formatDuration, formatSize } from "../../lib/format";
import type { MediaInfo, VideoCodec, VideoVariant } from "../../types/downloads";

const CODEC_LABEL: Record<VideoCodec, string> = { h264: "H.264", hevc: "HEVC", vp9: "VP9", av1: "AV1", other: "Autre" };

/** Définition lisible : « 4K », « 2K », « Full HD »… */
export function definitionLabel(h: number): string {
  if (h >= 4320) return "8K";
  if (h >= 2160) return "4K";
  if (h >= 1440) return "2K";
  if (h >= 1080) return "Full HD";
  if (h >= 720) return "HD";
  return `${h}p`;
}

const groupKey = (v: VideoVariant) => `${v.height}-${v.fps}`;
const MIN_HEIGHT = 360;

export function MediaResult(props: {
  info: MediaInfo;
  starting: boolean;
  onStart: (formatId: string, withAudio: boolean) => void;
}) {
  const { info } = props;
  const groups = useMemo(() => {
    const m = new Map<string, VideoVariant[]>();
    for (const v of info.variants) {
      const k = groupKey(v);
      m.set(k, [...(m.get(k) ?? []), v]);
    }
    return [...m.values()];
  }, [info]);

  const [showLow, setShowLow] = useState(false);
  const visible = groups.filter((g) => showLow || g[0].height >= MIN_HEIGHT || groups.every((x) => x[0].height < MIN_HEIGHT));
  const hidden = groups.length - visible.length;

  // Par défaut : la meilleure définition, variante conseillée.
  const [selectedId, setSelectedId] = useState(() => info.variants.find((v) => v.recommended)?.formatId ?? info.variants[0].formatId);
  const selected = info.variants.find((v) => v.formatId === selectedId) ?? info.variants[0];
  const alternatives = groups.find((g) => g.some((v) => v.formatId === selected.formatId)) ?? [selected];

  const audio = selected.hasAudio
    ? null
    : info.audio.find((a) => a.ext === (selected.ext === "webm" ? "webm" : "m4a")) ?? info.audio[0] ?? null;
  const canAddAudio = !selected.hasAudio && info.canMergeAudio && audio !== null;
  const [withAudio, setWithAudio] = useState(false);
  const audioOn = selected.hasAudio || (withAudio && canAddAudio);
  const total = selected.size === null ? null : selected.size + (audioOn && audio?.size ? audio.size : 0);

  return (
    <div className="mt-4 flex flex-col gap-4 rounded-xl bg-ink-800 p-4">
      <div className="min-w-0">
        <div className="truncate font-medium" title={info.title}>
          {info.title}
        </div>
        <div className="mt-0.5 flex flex-wrap gap-x-3 text-xs text-ink-400">
          <span>{info.site}</span>
          {info.uploader && <span className="truncate">{info.uploader}</span>}
          {info.duration !== null && <span>{formatDuration(info.duration)}</span>}
        </div>
      </div>

      <div>
        <div className="mb-2 text-xs font-medium text-ink-300">Qualité</div>
        <div className="grid grid-cols-[repeat(auto-fill,minmax(8.5rem,1fr))] gap-2">
          {visible.map((g) => {
            const rec = g.find((v) => v.recommended) ?? g[0];
            const active = g.some((v) => v.formatId === selected.formatId);
            return (
              <button
                key={groupKey(rec)}
                onClick={() => setSelectedId(rec.formatId)}
                aria-pressed={active}
                className={`rounded-lg border px-3 py-2 text-left transition-colors ${
                  active ? "border-accent-500 bg-accent-500/15" : "border-white/5 bg-ink-700 hover:border-white/15"
                }`}
              >
                <div className="flex items-baseline gap-1.5">
                  <span className="text-sm font-semibold">{definitionLabel(rec.height)}</span>
                  <span className="text-xs text-ink-400">{rec.height}p</span>
                </div>
                <div className="mt-0.5 flex items-center justify-between gap-2 text-[11px] text-ink-400">
                  <span className={rec.fps >= 50 ? "text-accent-400" : ""}>{rec.fps} i/s</span>
                  <span className="tabular-nums">{rec.size !== null ? `${rec.sizeExact ? "" : "~"}${formatSize(rec.size)}` : "?"}</span>
                </div>
              </button>
            );
          })}
        </div>
        {hidden > 0 && (
          <button onClick={() => setShowLow(true)} className="mt-2 text-xs text-ink-400 hover:text-ink-100">
            Afficher les définitions inférieures ({hidden})
          </button>
        )}
      </div>

      {alternatives.length > 1 && (
        <div>
          <div className="mb-2 text-xs font-medium text-ink-300">Codec</div>
          <div className="flex flex-wrap gap-2">
            {alternatives.map((v) => (
              <button
                key={v.formatId}
                onClick={() => setSelectedId(v.formatId)}
                aria-pressed={v.formatId === selected.formatId}
                className={`flex items-center gap-1.5 rounded-md px-2.5 py-1.5 text-xs transition-colors ${
                  v.formatId === selected.formatId ? "bg-accent-500 text-white" : "bg-ink-700 text-ink-300 hover:text-ink-100"
                }`}
              >
                {CODEC_LABEL[v.codec]}
                {v.hdr && <span className="rounded bg-amber-400/20 px-1 text-[10px] font-semibold text-amber-200">HDR</span>}
                <span className="opacity-70">{v.hwDecode ? "GPU" : "CPU"}</span>
                {v.size !== null && <span className="tabular-nums opacity-70">· {formatSize(v.size)}</span>}
                {v.recommended && <span className="opacity-70">· conseillé</span>}
              </button>
            ))}
          </div>
        </div>
      )}

      {!selected.hwDecode && (
        <Notice icon={<Cpu size={14} />}>
          {info.hwdecEnabled
            ? `Votre carte graphique ne décode pas le ${CODEC_LABEL[selected.codec]} : le processeur le fera en continu, ce qui consomme plus en fond d'écran.`
            : "Accélération matérielle désactivée dans les réglages : la vidéo sera décodée par le processeur."}
        </Notice>
      )}
      {selected.hdr && (
        <Notice icon={<Gauge size={14} />}>
          Version HDR : les couleurs peuvent paraître ternes si le HDR de Windows est désactivé. Préférez la version SDR si elle existe.
        </Notice>
      )}

      <div className="flex flex-wrap items-center gap-4 border-t border-white/5 pt-4">
        <label className="flex items-center gap-3 text-sm">
          {selected.hasAudio ? (
            <>
              <Volume2 size={16} className="text-ink-400" /> Son inclus
            </>
          ) : (
            <>
              <Toggle checked={audioOn} onChange={setWithAudio} label="Inclure le son" disabled={!canAddAudio} />
              <span className={canAddAudio ? "" : "text-ink-400"}>
                {audioOn ? <Volume2 size={15} className="mr-1.5 inline" /> : <VolumeX size={15} className="mr-1.5 inline" />}
                Inclure le son
                {audio?.size ? <span className="ml-1 text-xs text-ink-400">(+{formatSize(audio.size)})</span> : null}
                {!canAddAudio && <span className="ml-1 text-xs">— indisponible</span>}
              </span>
            </>
          )}
        </label>
        <div className="ml-auto flex items-center gap-3">
          <span className="text-xs tabular-nums text-ink-400">
            {total !== null ? `${selected.sizeExact ? "" : "~"}${formatSize(total)}` : "Taille inconnue"}
          </span>
          <button
            onClick={() => props.onStart(selected.formatId, audioOn && !selected.hasAudio)}
            disabled={props.starting}
            className="flex shrink-0 items-center gap-2 rounded-lg bg-accent-500 px-4 py-2 text-sm font-medium hover:bg-accent-600 disabled:opacity-50"
          >
            {props.starting ? <Loader2 size={16} className="animate-spin" /> : <Download size={16} />} Télécharger
          </button>
        </div>
      </div>
    </div>
  );
}

function Notice({ icon, children }: { icon: React.ReactNode; children: React.ReactNode }) {
  return (
    <div className="flex items-start gap-2 rounded-lg bg-amber-500/10 px-3 py-2 text-xs text-amber-100/90">
      <span className="mt-0.5 shrink-0">{icon ?? <AlertTriangle size={14} />}</span>
      <span>{children}</span>
    </div>
  );
}
