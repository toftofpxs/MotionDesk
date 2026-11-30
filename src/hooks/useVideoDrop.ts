import { useEffect, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { VIDEO_EXTENSIONS } from "../types/engine";

export function isVideoPath(p: string): boolean {
  const ext = p.split(".").pop()?.toLowerCase() ?? "";
  return (VIDEO_EXTENSIONS as readonly string[]).includes(ext);
}

/** Glisser-déposer natif (chemins réels du système de fichiers, pas des blobs). */
export function useVideoDrop(onDrop: (paths: string[]) => void) {
  const [hovering, setHovering] = useState(false);
  useEffect(() => {
    let off: (() => void) | undefined;
    let cancelled = false;
    getCurrentWebview()
      .onDragDropEvent((e) => {
        const p = e.payload;
        if (p.type === "enter" || p.type === "over") setHovering(true);
        else if (p.type === "leave") setHovering(false);
        else if (p.type === "drop") {
          setHovering(false);
          const videos = p.paths.filter(isVideoPath);
          if (videos.length) onDrop(videos);
        }
      })
      .then((u) => (cancelled ? u() : (off = u)));
    return () => {
      cancelled = true;
      off?.();
    };
  }, [onDrop]);
  return hovering;
}
