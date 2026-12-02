// État du moteur, alimenté par les événements `engine://*` (pas de sondage).
import { create } from "zustand";
import { engineService, errorMessage } from "../services/engine";
import type { EngineSnapshot, MonitorInfo } from "../types/engine";
import { toast } from "./toastStore";

interface EngineStore {
  snapshot: EngineSnapshot | null;
  monitors: MonitorInfo[];
  init: () => Promise<() => void>;
  /** Exécute une action du moteur ; une erreur est signalée par une notification. */
  run: (action: () => Promise<void>) => Promise<void>;
}

export const useEngineStore = create<EngineStore>((set) => ({
  snapshot: null,
  monitors: [],
  init: async () => {
    // La liste des écrans suit l'état du moteur (mise à jour au branchement / débranchement).
    const offState = await engineService.onState((snapshot) => set({ snapshot, monitors: snapshot.monitors }));
    const offError = await engineService.onError((e) => toast.error(e.message));
    const [snapshot, monitors] = await Promise.all([engineService.state(), engineService.monitors()]);
    set({ snapshot, monitors });
    return () => {
      offState();
      offError();
    };
  },
  run: async (action) => {
    try {
      await action();
    } catch (e) {
      toast.error(errorMessage(e));
    }
  },
}));
