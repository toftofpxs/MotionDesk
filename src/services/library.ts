import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { ImportOutcome, ImportProgress, LibraryItem } from "../types/library";

export const libraryService = {
  list: () => invoke<LibraryItem[]>("list_videos"),
  import: (paths: string[]) => invoke<ImportOutcome[]>("import_videos", { paths }),
  setFavorite: (id: number, favorite: boolean) => invoke<void>("set_favorite", { id, favorite }),
  rename: (id: number, name: string) => invoke<void>("rename_video", { id, name }),
  remove: (id: number, deleteFile: boolean) => invoke<void>("remove_video", { id, deleteFile }),

  onChanged: (cb: () => void): Promise<UnlistenFn> => listen("library://changed", () => cb()),
  onProgress: (cb: (p: ImportProgress) => void): Promise<UnlistenFn> =>
    listen<ImportProgress>("library://import-progress", (e) => cb(e.payload)),
};

/** URL d'affichage d'un fichier local autorisé (miniature ou vidéo de la bibliothèque). */
export const fileUrl = (path: string) => convertFileSrc(path);
