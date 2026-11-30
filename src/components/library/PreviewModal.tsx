import { useState } from "react";
import { MonitorPlay } from "lucide-react";
import { Modal } from "../Modal";
import { Thumbnail } from "../Thumbnail";
import { fileUrl } from "../../services/library";
import { formatDuration, formatResolution, formatSize } from "../../lib/format";
import type { LibraryItem } from "../../types/library";

/**
 * Aperçu dans l'interface (lecteur WebView2). Certains formats (MKV, AVI, HEVC…) ne sont pas
 * lisibles par WebView2 alors que mpv les lit en fond d'écran : on affiche alors la miniature.
 */
export function PreviewModal({ item, onClose, onApply }: { item: LibraryItem; onClose: () => void; onApply: () => void }) {
  const [unsupported, setUnsupported] = useState(false);
  return (
    <Modal title={item.name} onClose={onClose} wide>
      <div className="overflow-hidden rounded-xl bg-black">
        {unsupported ? (
          <div className="relative">
            <Thumbnail path={item.thumbnail} className="aspect-video w-full" />
            <p className="absolute inset-x-0 bottom-0 bg-black/70 p-3 text-center text-xs text-ink-300">
              Aperçu animé indisponible pour ce format dans l'interface — la lecture en fond d'écran reste possible.
            </p>
          </div>
        ) : (
          <video
            src={fileUrl(item.path)}
            poster={item.thumbnail ? fileUrl(item.thumbnail) : undefined}
            autoPlay
            muted
            loop
            playsInline
            onError={() => setUnsupported(true)}
            className="aspect-video w-full"
          />
        )}
      </div>
      <div className="mt-4 flex items-center justify-between gap-4">
        <div className="min-w-0 text-xs text-ink-400">
          <div className="truncate" title={item.path}>
            {item.path}
          </div>
          <div className="mt-1">
            {formatResolution(item.width, item.height)} · {formatDuration(item.duration)} ·{" "}
            {item.fps ? `${Math.round(item.fps)} i/s · ` : ""}
            {formatSize(item.sizeBytes)}
          </div>
        </div>
        <button
          onClick={onApply}
          className="flex shrink-0 items-center gap-2 rounded-lg bg-accent-500 px-4 py-2 text-sm font-medium hover:bg-accent-600"
        >
          <MonitorPlay size={16} /> Appliquer
        </button>
      </div>
    </Modal>
  );
}
