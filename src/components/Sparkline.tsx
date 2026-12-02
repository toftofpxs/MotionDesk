import { useState } from "react";

/**
 * Mini-courbe d'une seule série (le titre de la tuile la nomme : pas de légende).
 * Trait de 2 px, grille discrète, réticule + info-bulle au survol.
 */
export function Sparkline(props: {
  values: (number | null)[];
  /** Maximum de l'axe ; par défaut le maximum des données. */
  max?: number;
  format: (v: number) => string;
  label: string;
  intervalSec?: number;
}) {
  const { values, format, label, intervalSec = 1 } = props;
  const [hover, setHover] = useState<number | null>(null);
  const W = 240;
  const H = 56;
  const n = Math.max(values.length, 2);
  const nums = values.filter((v): v is number => v !== null);
  const max = props.max ?? Math.max(1, ...nums) * 1.15;
  const x = (i: number) => (i / (n - 1)) * W;
  const y = (v: number) => H - 2 - (Math.min(v, max) / max) * (H - 6);

  // Segments continus (une valeur indisponible interrompt le tracé, sans l'inventer).
  const segments: string[] = [];
  let cur = "";
  values.forEach((v, i) => {
    if (v === null) {
      if (cur) segments.push(cur);
      cur = "";
    } else {
      cur += `${cur ? "L" : "M"}${x(i).toFixed(1)},${y(v).toFixed(1)}`;
    }
  });
  if (cur) segments.push(cur);
  const area = segments.map((d) => {
    const pts = d.slice(1).split("L").map((p) => p.split(",").map(Number));
    return `${d}L${pts[pts.length - 1][0]},${H}L${pts[0][0]},${H}Z`;
  });

  const hv = hover !== null ? values[hover] : null;
  const ago = hover !== null ? (values.length - 1 - hover) * intervalSec : 0;

  return (
    <div className="relative">
      <svg
        viewBox={`0 0 ${W} ${H}`}
        preserveAspectRatio="none"
        className="h-14 w-full cursor-crosshair overflow-visible"
        role="img"
        aria-label={`${label} sur les ${values.length * intervalSec} dernières secondes`}
        onMouseMove={(e) => {
          const r = e.currentTarget.getBoundingClientRect();
          const i = Math.round(((e.clientX - r.left) / r.width) * (n - 1));
          setHover(Math.max(0, Math.min(values.length - 1, i)));
        }}
        onMouseLeave={() => setHover(null)}
      >
        <line x1={0} x2={W} y1={H - 0.5} y2={H - 0.5} stroke="currentColor" className="text-white/10" strokeWidth={1} />
        {area.map((d, i) => (
          <path key={`a${i}`} d={d} fill="var(--color-accent-400)" opacity={0.12} />
        ))}
        {segments.map((d, i) => (
          <path
            key={`l${i}`}
            d={d}
            fill="none"
            stroke="var(--color-accent-400)"
            strokeWidth={2}
            strokeLinejoin="round"
            strokeLinecap="round"
            vectorEffect="non-scaling-stroke"
          />
        ))}
        {hover !== null && (
          <>
            <line x1={x(hover)} x2={x(hover)} y1={0} y2={H} stroke="currentColor" className="text-white/25" strokeWidth={1} vectorEffect="non-scaling-stroke" />
            {hv !== null && <circle cx={x(hover)} cy={y(hv)} r={4} fill="var(--color-accent-400)" stroke="var(--color-ink-850)" strokeWidth={2} vectorEffect="non-scaling-stroke" />}
          </>
        )}
      </svg>
      {hover !== null && (
        <div
          className="pointer-events-none absolute -top-8 z-10 -translate-x-1/2 whitespace-nowrap rounded-md border border-white/10 bg-ink-800 px-2 py-1 text-[11px] text-ink-100 shadow-lg"
          style={{ left: `${(hover / (n - 1)) * 100}%` }}
        >
          {hv === null ? "Non disponible" : format(hv)} · {ago === 0 ? "maintenant" : `il y a ${ago} s`}
        </div>
      )}
    </div>
  );
}
