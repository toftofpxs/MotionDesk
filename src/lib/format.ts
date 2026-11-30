// Mise en forme française des métadonnées.

export function formatDuration(s: number | null): string {
  if (s === null || !Number.isFinite(s)) return "—";
  const total = Math.round(s);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const sec = total % 60;
  const mm = h ? String(m).padStart(2, "0") : String(m);
  return `${h ? `${h}:` : ""}${mm}:${String(sec).padStart(2, "0")}`;
}

export function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} o`;
  const units = ["Ko", "Mo", "Go", "To"];
  let v = bytes / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v.toLocaleString("fr-FR", { maximumFractionDigits: v < 10 ? 1 : 0 })} ${units[i]}`;
}

export function formatResolution(w: number | null, h: number | null): string {
  if (!w || !h) return "—";
  const label = h >= 2160 ? "4K" : h >= 1440 ? "1440p" : h >= 1080 ? "1080p" : h >= 720 ? "720p" : `${h}p`;
  return `${w}×${h} · ${label}`;
}

const dateFmt = new Intl.DateTimeFormat("fr-FR", { day: "numeric", month: "short", year: "numeric" });

export function formatDate(ms: number | null): string {
  return ms === null ? "Jamais" : dateFmt.format(new Date(ms));
}

export function formatRelative(ms: number | null): string {
  if (ms === null) return "Jamais utilisé";
  const diff = Date.now() - ms;
  const min = Math.round(diff / 60000);
  if (min < 1) return "À l'instant";
  if (min < 60) return `Il y a ${min} min`;
  const h = Math.round(min / 60);
  if (h < 24) return `Il y a ${h} h`;
  const d = Math.round(h / 24);
  if (d < 30) return `Il y a ${d} j`;
  return formatDate(ms);
}

export const fileName = (p: string) => p.split(/[\/]/).pop() ?? p;
