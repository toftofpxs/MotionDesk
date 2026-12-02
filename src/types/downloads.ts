// Types partagés avec src-tauri/src/downloads.

export type ResourceKind = "video" | "webPage" | "other";
export type DownloadStatus = "downloading" | "processing" | "importing" | "completed" | "failed" | "cancelled";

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

export type VideoCodec = "h264" | "hevc" | "vp9" | "av1" | "other";

export interface VideoVariant {
  formatId: string;
  codec: VideoCodec;
  width: number | null;
  height: number;
  fps: number;
  hdr: boolean;
  hasAudio: boolean;
  size: number | null;
  sizeExact: boolean;
  ext: string;
  hwDecode: boolean;
  recommended: boolean;
}

export interface AudioTrack {
  formatId: string;
  ext: string;
  codec: string;
  bitrateKbps: number | null;
  size: number | null;
}

export interface DecodeCaps {
  h264: boolean;
  vp9: boolean;
  vp910bit: boolean;
  av1: boolean;
  hevc: boolean;
}

export interface MediaInfo {
  url: string;
  title: string;
  uploader: string | null;
  duration: number | null;
  site: string;
  variants: VideoVariant[];
  audio: AudioTrack[];
  canMergeAudio: boolean;
  decode: DecodeCaps;
  hwdecEnabled: boolean;
}

export type Analysis = { kind: "direct"; info: UrlInfo } | { kind: "media"; info: MediaInfo };

export interface MediaChoice {
  formatId: string;
  withAudio: boolean;
}

export interface ToolsStatus {
  available: boolean;
  ytdlpVersion: string | null;
  ytdlpUpdatedCopy: boolean;
  deno: boolean;
  ffmpeg: boolean;
  problem: string | null;
}

export interface DownloadJob {
  id: number;
  url: string;
  finalUrl: string;
  provider: "directHttp" | "media";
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
  title: string | null;
  quality: string | null;
  media: MediaChoice | null;
}

export interface DownloadProgress {
  id: number;
  receivedBytes: number;
  totalBytes: number | null;
  speed: number | null;
}
