import { create } from "zustand";
import { errorMessage } from "../services/engine";
import { personalizeService } from "../services/personalize";
import { settingsService } from "../services/settings";
import type { AutoPolicy } from "../types/engine";
import type { AppInfo, ClockSettings, GeneralPatch, Settings, TaskbarMode } from "../types/settings";
import { toast } from "./toastStore";

interface SettingsStore {
  settings: Settings | null;
  info: AppInfo | null;
  init: () => Promise<() => void>;
  update: (patch: GeneralPatch) => Promise<void>;
  reset: () => Promise<void>;
  updateAuto: (policy: AutoPolicy) => Promise<void>;
  updateClock: (clock: ClockSettings) => Promise<void>;
  setHideDesktopIcons: (hidden: boolean) => Promise<void>;
  setTaskbarMode: (mode: TaskbarMode) => Promise<void>;
  /** Renvoie `false` si Windows a refusé. */
  setLockScreen: (enabled: boolean) => Promise<boolean>;
}

export const useSettingsStore = create<SettingsStore>((set) => ({
  settings: null,
  info: null,
  init: async () => {
    const off = await settingsService.onChanged((settings) => set({ settings }));
    const [settings, info] = await Promise.all([settingsService.get(), settingsService.appInfo()]);
    set({ settings, info });
    if (info.warning) toast.error(info.warning);
    return off;
  },
  update: async (patch) => {
    try {
      set({ settings: await settingsService.update(patch) });
    } catch (e) {
      toast.error(errorMessage(e));
    }
  },
  updateAuto: async (policy) => {
    try {
      set({ settings: await settingsService.updateAutoPolicy(policy) });
    } catch (e) {
      toast.error(errorMessage(e));
    }
  },
  updateClock: async (clock) => {
    try {
      set({ settings: await personalizeService.updateClock(clock) });
    } catch (e) {
      toast.error(errorMessage(e));
    }
  },
  setHideDesktopIcons: async (hidden) => {
    try {
      set({ settings: await personalizeService.setHideDesktopIcons(hidden) });
    } catch (e) {
      toast.error(`Icônes du bureau : ${errorMessage(e)}`);
    }
  },
  setTaskbarMode: async (mode) => {
    try {
      set({ settings: await personalizeService.setTaskbarMode(mode) });
    } catch (e) {
      toast.error(`Barre des tâches : ${errorMessage(e)}`);
    }
  },
  setLockScreen: async (enabled) => {
    try {
      set({ settings: await personalizeService.setLockScreen(enabled) });
      return true;
    } catch (e) {
      toast.error(`Écran de verrouillage : ${errorMessage(e)}`);
      return false;
    }
  },
  reset: async () => {
    try {
      set({ settings: await settingsService.reset() });
      toast.success("Paramètres réinitialisés");
    } catch (e) {
      toast.error(errorMessage(e));
    }
  },
}));
