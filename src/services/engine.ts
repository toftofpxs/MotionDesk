// Accès IPC au moteur de fond d'écran. Seul point de contact avec `invoke`.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { EngineErrorEvent, EngineSnapshot, FitMode, FpsLimit, MonitorInfo, PerfSample, Quality } from "../types/engine";

export const engineService = {
  state: () => invoke<EngineSnapshot>("engine_state"),
  monitors: () => invoke<MonitorInfo[]>("list_monitors"),
  applyVideo: (id: number, monitorId?: string) => invoke<void>("apply_video", { id, monitorId }),
  clear: (monitorId?: string) => invoke<void>("clear_wallpaper", { monitorId }),
  setPaused: (paused: boolean) => invoke<void>("set_paused", { paused }),
  setMuted: (muted: boolean) => invoke<void>("set_muted", { muted }),
  setVolume: (volume: number) => invoke<void>("set_volume", { volume: Math.round(volume) }),
  setFit: (fit: FitMode) => invoke<void>("set_fit", { fit }),
  setHwdec: (enabled: boolean) => invoke<void>("set_hwdec", { enabled }),
  setFpsLimit: (limit: FpsLimit) => invoke<void>("set_fps_limit", { limit }),
  setQuality: (quality: Quality) => invoke<void>("set_quality", { quality }),
  setSuspended: (suspended: boolean) => invoke<void>("set_suspended", { suspended }),
  performanceSample: () => invoke<PerfSample>("performance_sample"),

  onState: (cb: (s: EngineSnapshot) => void): Promise<UnlistenFn> =>
    listen<EngineSnapshot>("engine://state", (e) => cb(e.payload)),
  onError: (cb: (e: EngineErrorEvent) => void): Promise<UnlistenFn> =>
    listen<EngineErrorEvent>("engine://error", (e) => cb(e.payload)),
};

export function errorMessage(e: unknown): string {
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  return String(e);
}
