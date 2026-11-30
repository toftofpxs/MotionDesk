// Types partagés avec src-tauri/src/database et src-tauri/src/library.

export interface LibraryItem {
  id: number;
  path: string;
  name: string;
  width: number | null;
  height: number | null;
  duration: number | null;
  fps: number | null;
  format: string | null;
  videoCodec: string | null;
  sizeBytes: number;
  /** Millisecondes Unix. */
  importedAt: number;
  favorite: boolean;
  lastUsedAt: number | null;
  thumbnail: string | null;
  /** Copié dans le dossier de stockage MotionDesk. */
  managed: boolean;
  /** Fichier déplacé ou supprimé hors de MotionDesk. */
  missing: boolean;
}

export interface ImportOutcome {
  source: string;
  item: LibraryItem | null;
  duplicate: boolean;
  error: string | null;
}

export interface ImportProgress {
  done: number;
  total: number;
  current: string | null;
}
