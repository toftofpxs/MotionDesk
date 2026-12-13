import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export interface UpdateInfo {
  version: string;
  currentVersion: string;
  /** AAAA-MM-JJ. */
  date: string | null;
  notes: string | null;
}

export interface UpdateProgress {
  downloaded: number;
  total: number | null;
}

export const updaterService = {
  /** `null` : l'application est à jour. */
  check: () => invoke<UpdateInfo | null>("check_update"),
  /** Télécharge, vérifie la signature puis lance l'installateur (l'application se ferme). */
  install: () => invoke<void>("install_update"),
  onProgress: (cb: (p: UpdateProgress) => void): Promise<UnlistenFn> =>
    listen<UpdateProgress>("updater://progress", (e) => cb(e.payload)),
};
