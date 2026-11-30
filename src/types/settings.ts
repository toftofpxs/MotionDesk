import type { FitMode, FpsLimit, Quality } from "./engine";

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
  effectiveStorageDir: string;
}

export interface GeneralPatch {
  restoreLastWallpaper?: boolean;
  muteOnStart?: boolean;
  copyImports?: boolean;
  /** "" = dossier par défaut. */
  storageDir?: string;
  maxDownloadMb?: number;
}

export interface AppInfo {
  version: string;
  dataDir: string;
  schemaVersion: number;
  libmpv: string | null;
  warning: string | null;
}
