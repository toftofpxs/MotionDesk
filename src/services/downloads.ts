import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { DownloadJob, DownloadProgress, UrlInfo } from "../types/downloads";

export const downloadsService = {
  inspect: (url: string) => invoke<UrlInfo>("inspect_url", { url }),
  start: (url: string) => invoke<DownloadJob>("start_download", { url }),
  cancel: (id: number) => invoke<void>("cancel_download", { id }),
  list: () => invoke<DownloadJob[]>("list_downloads"),
  clear: () => invoke<void>("clear_downloads"),
  onChanged: (cb: (jobs: DownloadJob[]) => void): Promise<UnlistenFn> =>
    listen<DownloadJob[]>("downloads://changed", (e) => cb(e.payload)),
  onProgress: (cb: (p: DownloadProgress) => void): Promise<UnlistenFn> =>
    listen<DownloadProgress>("downloads://progress", (e) => cb(e.payload)),
};

/** Vérification locale minimale ; la validation réelle (sécurité) est faite par le backend. */
export function looksLikeUrl(s: string): boolean {
  return /^https?:\/\/\S+$/i.test(s.trim());
}
