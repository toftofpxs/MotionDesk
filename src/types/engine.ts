// Types partagés avec le backend Rust (src-tauri/src/wallpaper/mod.rs).

export type FitMode = "fill" | "fit" | "stretch";
export type EngineStatus = "idle" | "playing" | "paused" | "suspended" | "error";
export type Quality = "performance" | "balanced" | "quality";
export type SuspendReason = "manual" | "locked" | "sleep" | "game" | "fullscreen" | "battery";
/** null = cadence d'origine. */
export type FpsLimit = 24 | 30 | 60 | null;

export interface ScreenState {
  monitorId: string;
  path: string;
  width: number | null;
  height: number | null;
  decoder: string | null;
  sourceFps: number | null;
  renderFps: number | null;
  droppedFrames: number | null;
  position: number | null;
  duration: number | null;
  paused: boolean;
  error: string | null;
}

export interface EngineSnapshot {
  status: EngineStatus;
  topology: "workerw" | "progman" | null;
  muted: boolean;
  volume: number;
  fit: FitMode;
  hwdec: boolean;
  fpsLimit: FpsLimit;
  quality: Quality;
  suspendReasons: SuspendReason[];
  lastError: string | null;
  screens: ScreenState[];
}

export interface EngineErrorEvent {
  kind: "error";
  monitorId: string | null;
  message: string;
}

export interface MonitorInfo {
  id: string;
  name: string;
  rect: { x: number; y: number; width: number; height: number };
  primary: boolean;
  refreshRate: number | null;
  orientation: "landscape" | "portrait";
}

export const VIDEO_EXTENSIONS = ["mp4", "m4v", "mkv", "webm", "mov", "avi"] as const;
