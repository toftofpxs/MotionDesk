// Texte de l'horloge pour l'aperçu : même logique que src-tauri/src/clock/mod.rs (`lines`).
import type { ClockSettings } from "../types/settings";

const DAYS_FR = ["dimanche", "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi"];
const DAYS_EN = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS_FR = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
const MONTHS_EN = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

const pad = (n: number) => String(n).padStart(2, "0");

export function clockLines(c: ClockSettings, d: Date): string[] {
  const out: string[] = [];
  if (c.showDay) out.push((c.language === "fr" ? DAYS_FR : DAYS_EN)[d.getDay()]);
  if (c.showTime) {
    const h = d.getHours();
    const sec = c.seconds ? `:${pad(d.getSeconds())}` : "";
    out.push(
      c.hour24
        ? `${pad(h)}:${pad(d.getMinutes())}${sec}`
        : `${h % 12 === 0 ? 12 : h % 12}:${pad(d.getMinutes())}${sec} ${h < 12 ? "AM" : "PM"}`,
    );
  }
  if (c.showDate) {
    const day = d.getDate();
    out.push(
      c.language === "fr"
        ? `${day === 1 ? "1er" : day} ${MONTHS_FR[d.getMonth()]} ${d.getFullYear()}`
        : `${MONTHS_EN[d.getMonth()]} ${day}, ${d.getFullYear()}`,
    );
  }
  return c.uppercase ? out.map((l) => l.toUpperCase()) : out;
}
