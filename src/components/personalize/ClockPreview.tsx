import { useEffect, useRef, useState } from "react";
import { clockLines } from "../../lib/clock";
import { fileUrl } from "../../services/library";
import { useEngineStore } from "../../stores/engineStore";
import { useLibraryStore } from "../../stores/libraryStore";
import type { ClockPosition, ClockSettings } from "../../types/settings";

/** Colonne (0 gauche, 1 centre, 2 droite) et ligne (0 haut, 1 milieu, 2 bas) de l'ancrage. */
function grid(p: ClockPosition): [number, number] {
  const col = p.endsWith("left") ? 0 : p.endsWith("right") ? 2 : 1;
  const row = p.startsWith("top") ? 0 : p.startsWith("bottom") ? 2 : 1;
  return [col, row];
}

/** Aperçu 16:9 : mêmes proportions que le rendu mpv (tailles et marges relatives à l'écran). */
export function ClockPreview({ clock: c }: { clock: ClockSettings }) {
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    const t = window.setInterval(() => setNow(new Date()), 1000);
    return () => window.clearInterval(t);
  }, []);

  // Fond actif de l'écran principal (ou du premier écran) comme arrière-plan de l'aperçu.
  const snapshot = useEngineStore((s) => s.snapshot);
  const items = useLibraryStore((s) => s.items);
  const primary = snapshot?.monitors.find((m) => m.primary)?.id;
  const screen = snapshot?.screens.find((s) => s.monitorId === primary || s.monitorId === "span") ?? snapshot?.screens[0];
  const thumb = items.find((i) => i.path === screen?.path)?.thumbnail ?? null;

  // Hauteur de l'aperçu : les tailles sont exprimées en % de la hauteur de l'écran.
  const ref = useRef<HTMLDivElement>(null);
  const [height, setHeight] = useState(0);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setHeight(el.clientHeight));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const lines = clockLines(c, now);
  const [col, row] = grid(c.position);
  const main = (c.size / 100) * height;
  const second = (main * c.secondarySize) / 100;
  const depth = Math.min(Math.max(main / 40, 1), 6);
  const style: React.CSSProperties = {
    position: "absolute",
    fontFamily: `"${c.font}", sans-serif`,
    fontWeight: c.bold ? 700 : 400,
    color: c.color,
    opacity: c.opacity / 100,
    textAlign: (["left", "center", "right"] as const)[col],
    whiteSpace: "pre",
    lineHeight: 1.15,
    textShadow: c.shadow ? `${depth}px ${depth}px ${depth}px rgba(0,0,0,0.45)` : undefined,
    left: col === 0 ? `${c.offsetX}%` : col === 1 ? "50%" : undefined,
    right: col === 2 ? `${c.offsetX}%` : undefined,
    top: row === 0 ? `${c.offsetY}%` : row === 1 ? "50%" : undefined,
    bottom: row === 2 ? `${c.offsetY}%` : undefined,
    transform: `translate(${col === 1 ? "-50%" : "0"}, ${row === 1 ? "-50%" : "0"})`,
  };

  return (
    <div ref={ref} className="relative aspect-video w-full overflow-hidden rounded-xl bg-gradient-to-br from-ink-700 via-ink-800 to-accent-600/40">
      {thumb && <img src={fileUrl(thumb)} alt="" draggable={false} className="absolute inset-0 size-full object-cover" />}
      {c.enabled && height > 0 && (
        <div style={style} aria-label="Aperçu de l'horloge">
          {lines.map((l, i) => {
            const fs = i === 0 ? main : second;
            return (
              <div key={i} style={{ fontSize: fs, letterSpacing: fs * c.spacing }}>
                {l}
              </div>
            );
          })}
        </div>
      )}
      {!c.enabled && (
        <div className="absolute inset-0 grid place-items-center text-sm text-white/60">Horloge désactivée</div>
      )}
    </div>
  );
}
