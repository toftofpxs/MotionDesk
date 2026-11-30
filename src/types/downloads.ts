// Types partagés avec src-tauri/src/downloads.

export type ResourceKind = "video" | "webPage" | "other";
export type DownloadStatus = "downloading" | "importing" | "completed" | "failed" | "cancelled";

export interface UrlInfo {
  url: string;
  finalUrl: string;
  kind: ResourceKind;
  fileName: string;
  format: string | null;
  contentType: string | null;
  size: number | null;
  resumable: boolean;
  redirected: boolean;
}

export interface DownloadJob {
  id: number;
  url: string;
  finalUrl: string;
  provider: "directHttp";
  fileName: string;
  format: string | null;
  totalBytes: number | null;
  receivedBytes: number;
  speed: number | null;
  status: DownloadStatus;
  error: string | null;
  resumable: boolean;
  resumes: number;
  libraryId: number | null;
  createdAt: number;
}

export interface DownloadProgress {
  id: number;
  receivedBytes: number;
  totalBytes: number | null;
  speed: number | null;
}
