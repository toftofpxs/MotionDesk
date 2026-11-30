// Bibliothèque : rechargée sur l'événement `library://changed` (pas de sondage).
import { create } from "zustand";
import { errorMessage } from "../services/engine";
import { libraryService } from "../services/library";
import type { ImportOutcome, ImportProgress, LibraryItem } from "../types/library";
import { toast } from "./toastStore";

interface LibraryStore {
  items: LibraryItem[];
  loaded: boolean;
  progress: ImportProgress | null;
  init: () => Promise<() => void>;
  refresh: () => Promise<void>;
  importPaths: (paths: string[]) => Promise<ImportOutcome[]>;
}

export const useLibraryStore = create<LibraryStore>((set, get) => ({
  items: [],
  loaded: false,
  progress: null,
  refresh: async () => {
    try {
      set({ items: await libraryService.list(), loaded: true });
    } catch (e) {
      toast.error(`Bibliothèque : ${errorMessage(e)}`);
    }
  },
  init: async () => {
    const offChanged = await libraryService.onChanged(() => void get().refresh());
    const offProgress = await libraryService.onProgress((p) =>
      set({ progress: p.done >= p.total ? null : p }),
    );
    await get().refresh();
    return () => {
      offChanged();
      offProgress();
    };
  },
  importPaths: async (paths) => {
    try {
      const out = await libraryService.import(paths);
      const ok = out.filter((o) => o.item && !o.duplicate).length;
      const dup = out.filter((o) => o.duplicate).length;
      const failed = out.filter((o) => o.error);
      if (ok) toast.success(ok === 1 ? "1 vidéo importée" : `${ok} vidéos importées`);
      if (dup) toast.info(dup === 1 ? "Déjà dans la bibliothèque" : `${dup} vidéos déjà présentes`);
      for (const f of failed.slice(0, 3)) toast.error(`${f.source.split(/[\/]/).pop()} : ${f.error}`);
      return out;
    } catch (e) {
      toast.error(`Import : ${errorMessage(e)}`);
      return [];
    } finally {
      set({ progress: null });
    }
  },
}));
