import { useEffect, useRef, useState } from "react";
import { Activity, Cpu, Gauge, Layers, MemoryStick, MonitorPlay, Pause, ShieldCheck } from "lucide-react";
import { Card } from "../components/Card";
import { Sparkline } from "../components/Sparkline";
import { StatusDot } from "../components/StatusBadge";
import { STATUS_LABEL } from "../components/Sidebar";
import { formatSize } from "../lib/format";
import { COVER_LABEL, REASON_LABEL, monitorLabel } from "../lib/labels";
import { engineService } from "../services/engine";
import { useEngineStore } from "../stores/engineStore";
import type { PerfSample } from "../types/engine";

const HISTORY = 60;
const NA = "Non disponible";
const pct = (v: number | null | undefined) => (v === null || v === undefined ? NA : `${v.toLocaleString("fr-FR", { maximumFractionDigits: 1 })} %`);

/** Échantillonne une fois par seconde, uniquement quand la page est visible. */
function usePerfHistory() {
  const [history, setHistory] = useState<PerfSample[]>([]);
  const [error, setError] = useState(false);
  const busy = useRef(false);
  useEffect(() => {
    const tick = async () => {
      if (document.visibilityState !== "visible" || busy.current) return;
      busy.current = true;
      try {
        const s = await engineService.performanceSample();
        setHistory((h) => [...h.slice(-(HISTORY - 1)), s]);
        setError(false);
      } catch {
        setError(true);
      } finally {
        busy.current = false;
      }
    };
    void tick();
    const id = setInterval(tick, 1000);
    return () => clearInterval(id);
  }, []);
  return { history, last: history[history.length - 1] as PerfSample | undefined, error };
}

export function PerformancePage() {
  const snapshot = useEngineStore((s) => s.snapshot);
  const { history, last, error } = usePerfHistory();
  const series = (f: (s: PerfSample) => number | null | undefined) => history.map((s) => f(s) ?? null);
  const gpuMissing = last !== undefined && last.gpu === null && history.length > 2;

  return (
    <div className="mx-auto flex max-w-6xl flex-col gap-5 p-8 animate-fade-in">
      <header>
        <h1 className="text-2xl font-semibold tracking-tight">Performances</h1>
        <p className="mt-1 text-sm text-ink-400">
          Mesures réelles, actualisées chaque seconde tant que cette page est ouverte.
          {last && ` ${last.cores} cœurs logiques.`}
        </p>
      </header>
      {error && <p className="text-sm text-red-300">Mesures momentanément indisponibles.</p>}

      <section>
        <h2 className="mb-3 text-sm font-semibold text-ink-300">MotionDesk</h2>
        <div className="grid grid-cols-2 gap-4 lg:grid-cols-4">
          <Tile icon={<Cpu size={16} />} title="Processeur" value={pct(last?.processCpu)} hint="Part de la machine entière">
            <Sparkline values={series((s) => s.processCpu)} max={Math.max(5, ...series((s) => s.processCpu).map((v) => (v ?? 0) * 1.3))} format={(v) => pct(v)} label="Processeur MotionDesk" />
          </Tile>
          <Tile
            icon={<MemoryStick size={16} />}
            title="Mémoire vive"
            value={last?.processMemory ? formatSize(last.processMemory.workingSet) : NA}
            hint={last?.processMemory ? `Mémoire privée : ${formatSize(last.processMemory.privateBytes)}` : ""}
          >
            <Sparkline values={series((s) => (s.processMemory ? s.processMemory.workingSet / 1048576 : null))} format={(v) => `${Math.round(v)} Mo`} label="Mémoire de MotionDesk" />
          </Tile>
          <Tile
            icon={<Layers size={16} />}
            title="GPU"
            value={gpuMissing ? NA : pct(last?.gpu?.processPercent)}
            hint={last?.gpu ? `Décodage vidéo : ${pct(last.gpu.processVideoDecodePercent)}` : gpuMissing ? "Compteurs GPU indisponibles" : ""}
          >
            <Sparkline values={series((s) => s.gpu?.processPercent)} max={Math.max(5, ...series((s) => s.gpu?.processPercent).map((v) => (v ?? 0) * 1.3))} format={(v) => pct(v)} label="GPU utilisé par MotionDesk" />
          </Tile>
          <Tile
            icon={<Gauge size={16} />}
            title="Mémoire GPU dédiée"
            value={last?.gpu?.processDedicatedBytes != null ? formatSize(last.gpu.processDedicatedBytes) : NA}
            hint="Textures et surfaces vidéo"
          />
        </div>
      </section>

      <section>
        <h2 className="mb-3 text-sm font-semibold text-ink-300">Système</h2>
        <div className="grid grid-cols-2 gap-4 lg:grid-cols-3">
          <Tile icon={<Cpu size={16} />} title="Processeur" value={pct(last?.systemCpu)} hint="Tous les programmes">
            <Sparkline values={series((s) => s.systemCpu)} max={100} format={(v) => pct(v)} label="Processeur du système" />
          </Tile>
          <Tile
            icon={<MemoryStick size={16} />}
            title="Mémoire vive"
            value={last?.systemMemory ? formatSize(last.systemMemory.used) : NA}
            hint={last?.systemMemory ? `sur ${formatSize(last.systemMemory.total)} (${Math.round((last.systemMemory.used / last.systemMemory.total) * 100)} %)` : ""}
          >
            <Sparkline values={series((s) => (s.systemMemory ? (s.systemMemory.used / s.systemMemory.total) * 100 : null))} max={100} format={(v) => pct(v)} label="Mémoire du système" />
          </Tile>
          <Tile icon={<Layers size={16} />} title="GPU" value={gpuMissing ? NA : pct(last?.gpu?.systemPercent)} hint="Moteur le plus sollicité">
            <Sparkline values={series((s) => s.gpu?.systemPercent)} max={100} format={(v) => pct(v)} label="GPU du système" />
          </Tile>
        </div>
      </section>

      <section className="grid gap-4 lg:grid-cols-2">
        <Card>
          <h2 className="mb-4 flex items-center gap-2 text-sm font-semibold text-ink-300">
            <MonitorPlay size={16} className="text-accent-400" /> Moteur vidéo
          </h2>
          <div className="mb-3 flex items-center gap-2 text-sm">
            <StatusDot status={snapshot?.status ?? "idle"} /> {STATUS_LABEL[snapshot?.status ?? "idle"]}
          </div>
          {snapshot && snapshot.screens.length > 0 ? (
            <table className="w-full text-xs">
              <thead className="text-ink-400">
                <tr className="text-left">
                  <th className="pb-2 font-normal">Écran</th>
                  <th className="pb-2 font-normal">Rendu</th>
                  <th className="pb-2 text-right font-normal">i/s</th>
                  <th className="pb-2 font-normal">Décodeur</th>
                  <th className="pb-2 text-right font-normal">Perdues</th>
                </tr>
              </thead>
              <tbody className="tabular-nums">
                {snapshot.screens.map((s) => (
                  <tr key={s.monitorId} className="border-t border-white/5">
                    <td className="max-w-40 truncate py-2 pr-2" title={monitorLabel(snapshot.monitors, s.monitorId)}>
                      {monitorLabel(snapshot.monitors, s.monitorId)}
                    </td>
                    <td className="py-2">{s.width && s.height ? `${s.width}×${s.height}` : NA}</td>
                    <td className="py-2 text-right">
                      {s.paused ? (
                        <span className="inline-flex items-center gap-1 text-ink-400">
                          <Pause size={11} /> 0
                        </span>
                      ) : s.renderFps !== null ? (
                        Math.round(s.renderFps)
                      ) : (
                        NA
                      )}
                      {s.sourceFps !== null && <span className="text-ink-400"> / {Math.round(s.sourceFps)}</span>}
                    </td>
                    <td className="py-2">{s.decoder ? `matériel (${s.decoder})` : "logiciel"}</td>
                    <td className="py-2 text-right">{s.droppedFrames ?? NA}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          ) : (
            <p className="text-sm text-ink-400">Aucun lecteur actif{snapshot?.status === "suspended" ? " (suspendu : ressources libérées)" : ""}.</p>
          )}
        </Card>

        <Card>
          <h2 className="mb-4 flex items-center gap-2 text-sm font-semibold text-ink-300">
            <ShieldCheck size={16} className="text-accent-400" /> Suspension automatique
          </h2>
          <dl className="grid grid-cols-[11rem_1fr] gap-y-2 text-xs">
            <dt className="text-ink-400">Surveillance du bureau</dt>
            <dd>{snapshot?.watching ? "active (événements Windows)" : "inactive"}</dd>
            <dt className="text-ink-400">Suspension complète</dt>
            <dd>{snapshot?.suspendReasons.length ? snapshot.suspendReasons.map((r) => REASON_LABEL[r]).join(", ") : "aucune"}</dd>
            <dt className="text-ink-400">Jeu au premier plan</dt>
            <dd>{snapshot?.game ?? "aucun"}</dd>
            <dt className="text-ink-400">Écrans en pause</dt>
            <dd>
              {snapshot?.covered.length
                ? snapshot.covered.map((c) => `${monitorLabel(snapshot.monitors, c.monitorId)} : ${COVER_LABEL[c.cover]}`).join(" ; ")
                : "aucun"}
            </dd>
            <dt className="text-ink-400">Alimentation</dt>
            <dd>{snapshot ? (snapshot.onBattery ? "batterie" : "secteur") : NA}</dd>
          </dl>
          <p className="mt-4 flex items-start gap-2 text-[11px] text-ink-400">
            <Activity size={13} className="mt-0.5 shrink-0" />
            Écran masqué : pause (aucun décodage, reprise immédiate). Jeu, verrouillage, veille : lecteurs détruits et mémoire libérée.
          </p>
        </Card>
      </section>
    </div>
  );
}

function Tile(props: { icon: React.ReactNode; title: string; value: string; hint?: string; children?: React.ReactNode }) {
  return (
    <Card className="flex flex-col gap-2 p-4">
      <div className="flex items-center gap-2 text-xs text-ink-400">
        <span className="text-accent-400">{props.icon}</span>
        {props.title}
      </div>
      <div className="text-2xl font-semibold tabular-nums tracking-tight">{props.value}</div>
      <div className="min-h-4 text-[11px] text-ink-400">{props.hint}</div>
      {props.children}
    </Card>
  );
}
