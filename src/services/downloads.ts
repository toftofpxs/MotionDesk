import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { Analysis, DownloadJob, DownloadProgress, MediaInfo, ToolsStatus, UrlInfo } from "../types/downloads";

export const downloadsService = {
  inspect: (url: string) => invoke<UrlInfo>("inspect_url", { url }),
  /** Fichier direct, ou page d'une plateforme vidéo analysée par yt-dlp. */
  analyze: (url: string) => invoke<Analysis>("analyze_url", { url }),
  probeMedia: (url: string) => invoke<MediaInfo>("probe_media", { url }),
  start: (url: string) => invoke<DownloadJob>("start_download", { url }),
  startMedia: (url: string, formatId: string, withAudio: boolean) =>
    invoke<DownloadJob>("start_media_download", { url, formatId, withAudio }),
  toolsStatus: () => invoke<ToolsStatus>("media_tools_status"),
  updateTools: () => invoke<ToolsStatus>("update_media_tools"),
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
