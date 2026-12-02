import { useEffect, useState } from "react";
import { Battery, Gamepad2, Lock, Maximize, PanelTop } from "lucide-react";
import { Card } from "../Card";
import { Toggle } from "../Toggle";
import { useSettingsStore } from "../../stores/settingsStore";
import type { AutoPolicy } from "../../types/engine";

export function AutoSuspendSettings() {
  const { settings, updateAuto } = useSettingsStore();
  const [games, setGames] = useState("");
  useEffect(() => setGames(settings?.auto.gameProcesses.join("\n") ?? ""), [settings?.auto.gameProcesses]);
  if (!settings) return null;
  const a = settings.auto;
  const set = (patch: Partial<AutoPolicy>) => updateAuto({ ...a, ...patch });
  const commitGames = () => {
    const list = games
      .split(/[\n,;]/)
      .map((g) => g.trim())
      .filter(Boolean);
    if (list.join("\n") !== a.gameProcesses.join("\n")) void set({ gameProcesses: list });
  };

  return (
    <Card>
      <h2 className="mb-1 text-sm font-semibold text-ink-300">Suspension automatique</h2>
      <p className="mb-4 text-xs text-ink-400">
        Détection par événements Windows, sans surveillance permanente. Une pause arrête le décodage ; une suspension libère
        aussi la mémoire.
      </p>
      <div className="flex flex-col gap-4">
        <Row icon={<Gamepad2 size={16} />} label="Suspendre pendant les jeux" hint="Jeu au premier plan : lecteurs détruits pour laisser le GPU au jeu">
          <Toggle label="Suspendre pendant les jeux" checked={a.suspendOnGame} onChange={(v) => set({ suspendOnGame: v })} />
        </Row>
        <Row icon={<Maximize size={16} />} label="Pause en plein écran" hint="Vidéo, présentation ou application couvrant tout l'écran">
          <Toggle label="Pause en plein écran" checked={a.pauseOnFullscreen} onChange={(v) => set({ pauseOnFullscreen: v })} />
        </Row>
        <Row icon={<PanelTop size={16} />} label="Pause quand le bureau est masqué" hint="Une fenêtre agrandie recouvre l'écran : le fond n'est plus visible">
          <Toggle label="Pause quand le bureau est masqué" checked={a.pauseWhenMaximized} onChange={(v) => set({ pauseWhenMaximized: v })} />
        </Row>
        <Row icon={<Lock size={16} />} label="Suspendre au verrouillage" hint="Session verrouillée (Win+L) ; la mise en veille suspend toujours">
          <Toggle label="Suspendre au verrouillage" checked={a.suspendOnLock} onChange={(v) => set({ suspendOnLock: v })} />
        </Row>
        <Row icon={<Battery size={16} />} label="Suspendre sur batterie" hint="Ordinateur portable débranché du secteur">
          <Toggle label="Suspendre sur batterie" checked={a.suspendOnBattery} onChange={(v) => set({ suspendOnBattery: v })} />
        </Row>
        <div>
          <div className="text-sm">Programmes à traiter comme des jeux</div>
          <div className="mb-2 text-xs text-ink-400">
            Les jeux Steam, Epic, GOG, Xbox, Ubisoft, EA, Riot et Rockstar ainsi que les jeux en plein écran exclusif sont reconnus
            automatiquement. Ajoutez ici d'autres exécutables, un par ligne (ex. javaw.exe).
          </div>
          <textarea
            value={games}
            onChange={(e) => setGames(e.target.value)}
            onBlur={commitGames}
            rows={3}
            spellCheck={false}
            placeholder="javaw.exe"
            aria-label="Programmes à traiter comme des jeux"
            className="w-full resize-y rounded-lg bg-ink-800 px-3 py-2 font-mono text-xs outline-none focus:ring-1 focus:ring-accent-500"
          />
        </div>
      </div>
    </Card>
  );
}

function Row(props: { icon: React.ReactNode; label: string; hint: string; children: React.ReactNode }) {
  return (
    <div className="flex items-center justify-between gap-6">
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
