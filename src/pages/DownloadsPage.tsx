import { useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Download,
  FileVideo,
  Globe,
  Link2,
  Loader2,
  MonitorPlay,
  RefreshCw,
  ShieldCheck,
  X,
} from "lucide-react";
import { Card } from "../components/Card";
import { formatSize } from "../lib/format";
import { looksLikeUrl, downloadsService } from "../services/downloads";
import { engineService, errorMessage } from "../services/engine";
import { useDownloadsStore } from "../stores/downloadsStore";
import { toast } from "../stores/toastStore";
import type { DownloadJob, UrlInfo } from "../types/downloads";

type Inspection = { state: "idle" } | { state: "loading" } | { state: "done"; info: UrlInfo } | { state: "error"; message: string };

const fmtSpeed = (b: number | null) => (b === null ? "" : `${formatSize(Math.round(b))}/s`);

function eta(j: DownloadJob): string {
  if (!j.speed || !j.totalBytes || j.speed < 1) return "";
  const s = Math.round((j.totalBytes - j.receivedBytes) / j.speed);
  if (s < 60) return `${s} s restantes`;
  return `${Math.floor(s / 60)} min ${String(s % 60).padStart(2, "0")} restantes`;
}

export function DownloadsPage({ onOpenLibrary }: { onOpenLibrary: () => void }) {
  const jobs = useDownloadsStore((s) => s.jobs);
  const [url, setUrl] = useState("");
  const [insp, setInsp] = useState<Inspection>({ state: "idle" });
  const [starting, setStarting] = useState(false);

  const analyze = async (raw = url) => {
    const u = raw.trim();
    if (!looksLikeUrl(u)) {
      setInsp({ state: "error", message: "Saisissez une adresse commençant par http:// ou https://" });
      return;
    }
    setInsp({ state: "loading" });
    try {
      setInsp({ state: "done", info: await downloadsService.inspect(u) });
    } catch (e) {
      setInsp({ state: "error", message: errorMessage(e) });
    }
  };

  const start = async (target: string) => {
    setStarting(true);
    try {
      const job = await downloadsService.start(target);
      toast.info(`Téléchargement de « ${job.fileName} » démarré`);
      setUrl("");
      setInsp({ state: "idle" });
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setStarting(false);
    }
  };

  const apply = async (j: DownloadJob) => {
    if (j.libraryId === null) return;
    try {
      await engineService.applyVideo(j.libraryId);
      toast.success(`« ${j.fileName} » appliqué`);
    } catch (e) {
      toast.error(errorMessage(e));
    }
  };

  const finished = jobs.filter((j) => j.status !== "downloading" && j.status !== "importing").length;

  return (
    <div className="mx-auto flex max-w-4xl flex-col gap-5 p-8 animate-fade-in">
      <header>
        <h1 className="text-2xl font-semibold tracking-tight">Téléchargements</h1>
        <p className="mt-1 text-sm text-ink-400">Collez le lien direct d'un fichier vidéo (.mp4, .webm, .mkv, .mov, .avi).</p>
      </header>

      <Card>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void analyze();
          }}
          className="flex gap-2"
        >
          <label className="flex flex-1 items-center gap-2 rounded-lg border border-white/5 bg-ink-800 px-3 focus-within:border-accent-500/60">
            <Link2 size={16} className="text-ink-400" />
            <input
              value={url}
              onChange={(e) => {
                setUrl(e.target.value);
                if (insp.state !== "idle") setInsp({ state: "idle" });
              }}
              onPaste={(e) => {
                const t = e.clipboardData.getData("text").trim();
                if (looksLikeUrl(t)) {
                  e.preventDefault();
                  setUrl(t);
                  void analyze(t);
                }
              }}
              placeholder="https://exemple.com/video.mp4"
              spellCheck={false}
              aria-label="Adresse de la vidéo"
              className="flex-1 bg-transparent py-2.5 text-sm outline-none placeholder:text-ink-400"
            />
          </label>
          <button
            type="submit"
            disabled={!url.trim() || insp.state === "loading"}
            className="flex items-center gap-2 rounded-lg bg-ink-700 px-4 text-sm hover:bg-ink-600 disabled:opacity-40"
          >
            {insp.state === "loading" ? <Loader2 size={16} className="animate-spin" /> : <Globe size={16} />} Analyser
          </button>
        </form>

        {insp.state === "error" && (
          <div className="mt-4 flex items-start gap-3 rounded-lg bg-red-500/10 p-3 text-sm text-red-200">
            <AlertTriangle size={17} className="mt-0.5 shrink-0" /> {insp.message}
          </div>
        )}
        {insp.state === "done" && <InspectionResult info={insp.info} starting={starting} onStart={() => start(insp.info.url)} />}

        <p className="mt-4 flex items-start gap-2 text-xs text-ink-400">
          <ShieldCheck size={14} className="mt-0.5 shrink-0 text-emerald-400/80" />
          Adresses locales et privées bloquées, redirections vérifiées, certificats toujours validés. Chaque fichier est contrôlé
          avant d'entrer dans la bibliothèque. Ne téléchargez que des contenus que vous avez le droit d'utiliser.
        </p>
      </Card>

      <section className="flex flex-col gap-3">
        <div className="flex items-center justify-between">
          <h2 className="text-sm font-semibold text-ink-300">Cette session</h2>
          {finished > 0 && (
            <button onClick={() => downloadsService.clear()} className="text-xs text-ink-400 hover:text-ink-100">
              Effacer les téléchargements terminés
            </button>
          )}
        </div>
        {jobs.length === 0 ? (
          <p className="rounded-2xl border border-dashed border-white/10 py-10 text-center text-sm text-ink-400">Aucun téléchargement</p>
        ) : (
          [...jobs].reverse().map((j) => (
            <JobRow
              key={j.id}
              job={j}
              onCancel={() => downloadsService.cancel(j.id).catch((e) => toast.error(errorMessage(e)))}
              onRetry={() => start(j.url)}
              onApply={() => apply(j)}
              onOpenLibrary={onOpenLibrary}
            />
          ))
        )}
      </section>
    </div>
  );
}

function InspectionResult({ info, starting, onStart }: { info: UrlInfo; starting: boolean; onStart: () => void }) {
  if (info.kind === "webPage") {
    return (
      <div className="mt-4 flex items-start gap-3 rounded-lg bg-amber-500/10 p-3 text-sm text-amber-100">
        <Globe size={17} className="mt-0.5 shrink-0" />
        <div>
          <div className="font-medium">Cette adresse est une page web, pas un fichier vidéo.</div>
          <div className="mt-0.5 text-xs text-amber-100/70">
            Utilisez le lien direct du fichier (il se termine généralement par .mp4 ou .webm). Les pages de plateformes de partage ne
            sont pas prises en charge.
          </div>
        </div>
      </div>
    );
  }
  if (info.kind === "other") {
    return (
      <div className="mt-4 flex items-start gap-3 rounded-lg bg-amber-500/10 p-3 text-sm text-amber-100">
        <AlertTriangle size={17} className="mt-0.5 shrink-0" />
        Ce lien ne désigne pas une vidéo prise en charge ({info.contentType ?? "type inconnu"}).
      </div>
    );
  }
  return (
    <div className="mt-4 flex items-center gap-4 rounded-xl bg-ink-800 p-4">
      <div className="grid size-11 shrink-0 place-items-center rounded-lg bg-accent-500/15 text-accent-400">
        <FileVideo size={20} />
      </div>
      <div className="min-w-0 flex-1">
        <div className="truncate font-medium">{info.fileName}</div>
        <div className="mt-1 flex flex-wrap gap-x-3 text-xs text-ink-400">
          <span className="uppercase">{info.format}</span>
          <span>{info.size !== null ? formatSize(info.size) : "Taille inconnue"}</span>
          <span>{info.resumable ? "Reprise possible" : "Reprise impossible"}</span>
          {info.redirected && (
            <span className="truncate" title={info.finalUrl}>
              Redirigé vers {new URL(info.finalUrl).host}
            </span>
          )}
        </div>
      </div>
      <button
        onClick={onStart}
        disabled={starting}
        className="flex shrink-0 items-center gap-2 rounded-lg bg-accent-500 px-4 py-2 text-sm font-medium hover:bg-accent-600 disabled:opacity-50"
      >
        {starting ? <Loader2 size={16} className="animate-spin" /> : <Download size={16} />} Télécharger
      </button>
    </div>
  );
}

const STATUS: Record<DownloadJob["status"], { label: string; cls: string }> = {
  downloading: { label: "En cours", cls: "text-accent-400" },
  importing: { label: "Vérification et import…", cls: "text-sky-300" },
  completed: { label: "Ajouté à la bibliothèque", cls: "text-emerald-400" },
  failed: { label: "Échec", cls: "text-red-400" },
  cancelled: { label: "Annulé", cls: "text-ink-400" },
};

function JobRow(props: { job: DownloadJob; onCancel: () => void; onRetry: () => void; onApply: () => void; onOpenLibrary: () => void }) {
  const j = props.job;
  const pct = j.totalBytes ? Math.min(100, (j.receivedBytes / j.totalBytes) * 100) : null;
  const st = STATUS[j.status];
  return (
    <Card className="p-4">
      <div className="flex items-center gap-3">
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-2">
            <span className="truncate text-sm font-medium">{j.fileName}</span>
            <span className={`shrink-0 text-xs ${st.cls}`}>
              {j.status === "completed" && <CheckCircle2 size={12} className="mr-1 inline" />}
              {st.label}
            </span>
          </div>
          <div className="mt-0.5 truncate text-xs text-ink-400" title={j.url}>
            {j.url}
          </div>
        </div>
        {j.status === "downloading" && (
          <button onClick={props.onCancel} title="Annuler" aria-label="Annuler" className="rounded-lg bg-ink-700 p-2 hover:bg-red-600">
            <X size={15} />
          </button>
        )}
        {(j.status === "failed" || j.status === "cancelled") && (
          <button onClick={props.onRetry} className="flex items-center gap-1.5 rounded-lg bg-ink-700 px-3 py-1.5 text-xs hover:bg-ink-600">
            <RefreshCw size={13} /> Réessayer
          </button>
        )}
        {j.status === "completed" && (
          <>
            <button onClick={props.onOpenLibrary} className="rounded-lg px-3 py-1.5 text-xs text-ink-300 hover:text-ink-100">
              Bibliothèque
            </button>
            <button
              onClick={props.onApply}
              className="flex items-center gap-1.5 rounded-lg bg-accent-500 px-3 py-1.5 text-xs font-medium hover:bg-accent-600"
            >
              <MonitorPlay size={13} /> Appliquer
            </button>
          </>
        )}
      </div>

      {(j.status === "downloading" || j.status === "importing") && (
        <div className="mt-3">
          <div className="h-1.5 overflow-hidden rounded-full bg-ink-700">
            <div
              className={`h-full rounded-full bg-accent-500 transition-[width] duration-300 ${
                pct === null || j.status === "importing" ? "w-1/3 animate-pulse" : ""
              }`}
              style={pct !== null && j.status === "downloading" ? { width: `${pct}%` } : undefined}
            />
          </div>
          <div className="mt-1.5 flex justify-between text-[11px] tabular-nums text-ink-400">
            <span>
              {formatSize(j.receivedBytes)}
              {j.totalBytes !== null ? ` / ${formatSize(j.totalBytes)}` : ""}
              {pct !== null ? ` · ${Math.floor(pct)} %` : ""}
              {j.resumes > 0 ? ` · repris ${j.resumes}×` : ""}
            </span>
            <span>
              {fmtSpeed(j.speed)}
              {eta(j) ? ` · ${eta(j)}` : ""}
            </span>
          </div>
        </div>
      )}
      {j.status === "failed" && j.error && (
        <div className="mt-2 flex items-start gap-2 text-xs text-red-300">
          <AlertTriangle size={13} className="mt-0.5 shrink-0" /> {j.error}
        </div>
      )}
    </Card>
  );
}
