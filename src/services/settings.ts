import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { AutoPolicy } from "../types/engine";
import type { AppInfo, GeneralPatch, Settings } from "../types/settings";

export const settingsService = {
  get: () => invoke<Settings>("get_settings"),
  update: (patch: GeneralPatch) => invoke<Settings>("update_settings", { patch }),
  reset: () => invoke<Settings>("reset_settings"),
  updateAutoPolicy: (policy: AutoPolicy) => invoke<Settings>("update_auto_policy", { policy }),
  appInfo: () => invoke<AppInfo>("app_info"),
  onChanged: (cb: (s: Settings) => void): Promise<UnlistenFn> =>
    listen<Settings>("settings://changed", (e) => cb(e.payload)),
};
