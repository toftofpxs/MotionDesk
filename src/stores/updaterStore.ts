import { create } from "zustand";
import { errorMessage } from "../services/engine";
import { settingsService } from "../services/settings";
import { updaterService, type UpdateInfo, type UpdateProgress } from "../services/updater";
import { useSettingsStore } from "./settingsStore";
import { toast } from "./toastStore";

export type UpdateStatus = "idle" | "checking" | "upToDate" | "available" | "downloading" | "error";

const FIRST_CHECK_DELAY_MS = 5_000;
const CHECK_INTERVAL_MS = 6 * 60 * 60 * 1000;
/** Version pour laquelle l'utilisateur a choisi « Plus tard » : pas de nouvelle fenêtre pour elle. */
const SNOOZED_KEY = "motiondesk.update.snoozed";

interface UpdaterStore {
  status: UpdateStatus;
  update: UpdateInfo | null;
  progress: UpdateProgress | null;
  error: string | null;
  lastChecked: Date | null;
  /** Fenêtre « Nouvelle mise à jour disponible » affichée. */
  prompt: boolean;
  init: () => Promise<() => void>;
  /** `silent` : vérification automatique, sans message si à jour ou en cas d'erreur. */
  check: (silent?: boolean) => Promise<void>;
  install: () => Promise<void>;
  openPrompt: () => void;
  snooze: () => void;
}

export const useUpdaterStore = create<UpdaterStore>((set, get) => ({
  status: "idle",
  update: null,
  progress: null,
  error: null,
  lastChecked: null,
  prompt: false,

  init: async () => {
    const off = await updaterService.onProgress((progress) => set({ progress }));
    const autoEnabled = async () =>
      (useSettingsStore.getState().settings ?? (await settingsService.get())).autoCheckUpdates;
    const auto = async () => {
      if (await autoEnabled()) await get().check(true);
    };
    const first = setTimeout(() => void auto(), FIRST_CHECK_DELAY_MS);
    const every = setInterval(() => void auto(), CHECK_INTERVAL_MS);
    return () => {
      off();
      clearTimeout(first);
      clearInterval(every);
    };
  },

  check: async (silent = false) => {
    const { status } = get();
    if (status === "checking" || status === "downloading") return;
    set({ status: "checking", error: null });
    try {
      const update = await updaterService.check();
      set({ update, lastChecked: new Date(), status: update ? "available" : "upToDate" });
      if (!update) {
        if (!silent) toast.success("MotionDesk est à jour");
      } else if (!silent || localStorage.getItem(SNOOZED_KEY) !== update.version) {
        set({ prompt: true });
      }
    } catch (e) {
      const error = errorMessage(e);
      set({ status: "error", error, lastChecked: new Date() });
      if (!silent) toast.error(`Mises à jour : ${error}`);
    }
  },

  install: async () => {
    if (get().status !== "available") return;
    set({ status: "downloading", progress: null, error: null });
    try {
      // En cas de succès, l'installateur ferme l'application : cette promesse ne revient pas.
      await updaterService.install();
    } catch (e) {
      const error = errorMessage(e);
      set({ status: "available", error });
      toast.error(`Mise à jour impossible : ${error}`);
    }
  },

  openPrompt: () => set({ prompt: true }),

  snooze: () => {
    const v = get().update?.version;
    if (v) localStorage.setItem(SNOOZED_KEY, v);
    set({ prompt: false });
  },
}));
