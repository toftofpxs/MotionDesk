import { create } from "zustand";
import { downloadsService } from "../services/downloads";
import type { DownloadJob } from "../types/downloads";

interface DownloadsStore {
  jobs: DownloadJob[];
  init: () => Promise<() => void>;
}

export const useDownloadsStore = create<DownloadsStore>((set, get) => ({
  jobs: [],
  init: async () => {
    const offChanged = await downloadsService.onChanged((jobs) => set({ jobs }));
    const offProgress = await downloadsService.onProgress((p) =>
      set({
        jobs: get().jobs.map((j) =>
          j.id === p.id ? { ...j, receivedBytes: p.receivedBytes, totalBytes: p.totalBytes ?? j.totalBytes, speed: p.speed } : j,
        ),
      }),
    );
    set({ jobs: await downloadsService.list() });
    return () => {
      offChanged();
      offProgress();
    };
  },
}));

export const activeDownloads = (jobs: DownloadJob[]) =>
  jobs.filter((j) => j.status === "downloading" || j.status === "processing" || j.status === "importing").length;
