import type { AutoPolicy, FitMode, FpsLimit, Quality } from "./engine";

export interface Settings {
  restoreLastWallpaper: boolean;
  muteOnStart: boolean;
  muted: boolean;
  volume: number;
  fit: FitMode;
  hwdec: boolean;
  fpsLimit: FpsLimit;
  quality: Quality;
  copyImports: boolean;
  storageDir: string | null;
  maxDownloadMb: number;
  auto: AutoPolicy;
  clock: ClockSettings;
  hideDesktopIcons: boolean;
  lockScreen: boolean;
  taskbar: TaskbarMode;
  autoCheckUpdates: boolean;
  effectiveStorageDir: string;
}

export interface GeneralPatch {
  restoreLastWallpaper?: boolean;
  muteOnStart?: boolean;
  copyImports?: boolean;
  /** "" = dossier par défaut. */
  storageDir?: string;
  maxDownloadMb?: number;
  autoCheckUpdates?: boolean;
}

export interface AppInfo {
  version: string;
  dataDir: string;
  schemaVersion: number;
  libmpv: string | null;
  warning: string | null;
}

// Personnalisation (src-tauri/src/clock, commands/personalize.rs).
export type ClockLang = "fr" | "en";
export type ClockPosition =
  | "top-left" | "top" | "top-right"
  | "left" | "center" | "right"
  | "bottom-left" | "bottom" | "bottom-right";
export type ClockScreens = "all" | "primary";
export type TaskbarMode = "normal" | "auto-hide" | "transparent";

export interface ClockSettings {
  enabled: boolean;
  showDay: boolean;
  showTime: boolean;
  showDate: boolean;
  seconds: boolean;
  hour24: boolean;
  language: ClockLang;
  uppercase: boolean;
  font: string;
  bold: boolean;
  /** % de la hauteur de l'écran (première ligne). */
  size: number;
  /** % de la première ligne. */
  secondarySize: number;
  /** Fraction de la taille (0.45 = 45 %). */
  spacing: number;
  color: string;
  /** 0–100. */
  opacity: number;
  shadow: boolean;
  position: ClockPosition;
  offsetX: number;
  offsetY: number;
  screens: ClockScreens;
}

export interface ImportedFont {
  family: string;
  file: string;
  path: string;
}

export interface FontList {
  system: string[];
  imported: ImportedFont[];
}
