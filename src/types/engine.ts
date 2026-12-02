// Types partagés avec le backend Rust (src-tauri/src/wallpaper/mod.rs).

export type FitMode = "fill" | "fit" | "stretch";
export type EngineStatus = "idle" | "playing" | "paused" | "suspended" | "error";
export type Quality = "performance" | "balanced" | "quality";
export type SuspendReason = "manual" | "locked" | "sleep" | "game" | "battery";
export type Cover = "maximized" | "fullscreen";

/** Identifiant de l'écran virtuel du mode étendu (un seul lecteur sur tous les écrans). */
export const SPAN_ID = "span";

export interface AutoPolicy {
  pauseOnFullscreen: boolean;
  pauseWhenMaximized: boolean;
  suspendOnGame: boolean;
  suspendOnLock: boolean;
  suspendOnBattery: boolean;
  gameProcesses: string[];
}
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
  /** Pause automatique : écran masqué par une fenêtre. */
  autoPaused: boolean;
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
  monitors: MonitorInfo[];
  span: boolean;
  covered: { monitorId: string; cover: Cover }[];
  game: string | null;
  onBattery: boolean;
  auto: AutoPolicy;
  watching: boolean;
}

export interface EngineErrorEvent {
  kind: "error";
  monitorId: string | null;
  message: string;
}

export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface MonitorInfo {
  /** Identifiant stable de l'écran physique. */
  id: string;
  /** Nom système courant (\.DISPLAY1). */
  device: string;
  name: string;
  rect: Rect;
  work: Rect;
  primary: boolean;
  refreshRate: number | null;
  orientation: "landscape" | "portrait";
}

export const VIDEO_EXTENSIONS = ["mp4", "m4v", "mkv", "webm", "mov", "avi"] as const;

export interface PerfSample {
  processCpu: number | null;
  processMemory: { workingSet: number; privateBytes: number } | null;
  systemCpu: number | null;
  systemMemory: { total: number; used: number } | null;
  gpu: {
    systemPercent: number;
    processPercent: number;
    processVideoDecodePercent: number;
    processDedicatedBytes: number | null;
  } | null;
  cores: number;
}
