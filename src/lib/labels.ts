// Libellés français partagés par plusieurs pages.
import { SPAN_ID, type Cover, type MonitorInfo, type SuspendReason } from "../types/engine";

export const REASON_LABEL: Record<SuspendReason, string> = {
  manual: "suspension manuelle",
  locked: "session verrouillée",
  sleep: "mise en veille",
  game: "jeu détecté",
  battery: "fonctionnement sur batterie",
};

export const COVER_LABEL: Record<Cover, string> = {
  fullscreen: "application en plein écran",
  maximized: "fenêtre agrandie",
};

/** Nom lisible d'un écran à partir de son identifiant stable. */
export function monitorLabel(monitors: MonitorInfo[], id: string): string {
  if (id === SPAN_ID) return "Tous les écrans (étendu)";
  const i = monitors.findIndex((m) => m.id === id);
  if (i < 0) return "Écran déconnecté";
  const m = monitors[i];
  return `Écran ${i + 1} — ${m.name}${m.primary ? " (principal)" : ""}`;
}
