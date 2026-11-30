import { create } from "zustand";
import { errorMessage } from "../services/engine";
import { settingsService } from "../services/settings";
import type { AppInfo, GeneralPatch, Settings } from "../types/settings";
import { toast } from "./toastStore";

interface SettingsStore {
  settings: Settings | null;
  info: AppInfo | null;
  init: () => Promise<() => void>;
  update: (patch: GeneralPatch) => Promise<void>;
  reset: () => Promise<void>;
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
  reset: async () => {
    try {
      set({ settings: await settingsService.reset() });
      toast.success("Paramètres réinitialisés");
    } catch (e) {
      toast.error(errorMessage(e));
    }
  },
}));
