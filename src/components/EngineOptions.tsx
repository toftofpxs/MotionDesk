import { Cpu, Gauge, Sparkles } from "lucide-react";
import { Card, Segmented } from "./Card";
import { engineService } from "../services/engine";
import { useEngineStore } from "../stores/engineStore";
import type { FpsLimit, Quality } from "../types/engine";

const FPS_OPTIONS: { value: string; label: string }[] = [
  { value: "auto", label: "Auto" },
  { value: "24", label: "24" },
  { value: "30", label: "30" },
  { value: "60", label: "60" },
];

const QUALITY_OPTIONS: { value: Quality; label: string }[] = [
  { value: "performance", label: "Performance" },
  { value: "balanced", label: "Équilibrée" },
  { value: "quality", label: "Qualité" },
];

/** Réglages du moteur vidéo, appliqués immédiatement aux lecteurs actifs. */
export function EngineOptions() {
  const { snapshot, run } = useEngineStore();
  if (!snapshot) return null;
  const fps = snapshot.fpsLimit === null ? "auto" : String(snapshot.fpsLimit);

  return (
    <Card>
      <h2 className="mb-4 text-sm font-semibold text-ink-300">Moteur vidéo</h2>
      <div className="grid gap-4">
        <Row icon={<Cpu size={16} />} label="Accélération matérielle" hint="Décodage par le GPU lorsque disponible">
          <Segmented
            value={snapshot.hwdec ? "on" : "off"}
            options={[
              { value: "on", label: "Automatique" },
              { value: "off", label: "Désactivée" },
            ]}
            onChange={(v) => run(() => engineService.setHwdec(v === "on"))}
          />
        </Row>
        <Row icon={<Gauge size={16} />} label="Limite d'images par seconde" hint="Ne s'applique que si la vidéo est plus rapide">
          <Segmented
            value={fps}
            options={FPS_OPTIONS}
            onChange={(v) => run(() => engineService.setFpsLimit(v === "auto" ? null : (Number(v) as FpsLimit)))}
          />
        </Row>
        <Row icon={<Sparkles size={16} />} label="Qualité de rendu" hint="Un changement recrée brièvement le lecteur">
          <Segmented value={snapshot.quality} options={QUALITY_OPTIONS} onChange={(q) => run(() => engineService.setQuality(q))} />
        </Row>
      </div>
    </Card>
  );
}

function Row(props: { icon: React.ReactNode; label: string; hint: string; children: React.ReactNode }) {
  return (
    <div className="flex items-center justify-between gap-4">
      <div className="flex items-start gap-3">
        <span className="mt-0.5 text-accent-400">{props.icon}</span>
        <div>
          <div className="text-sm">{props.label}</div>
          <div className="text-xs text-ink-400">{props.hint}</div>
        </div>
      </div>
      {props.children}
    </div>
  );
}
