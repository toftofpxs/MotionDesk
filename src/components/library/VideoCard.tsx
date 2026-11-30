import { AlertTriangle, Eye, MonitorPlay, Star, Trash2 } from "lucide-react";
import { Thumbnail } from "../Thumbnail";
import { formatDate, formatDuration, formatRelative, formatResolution, formatSize } from "../../lib/format";
import type { LibraryItem } from "../../types/library";

interface Props {
  item: LibraryItem;
  active: boolean;
  onApply: () => void;
  onPreview: () => void;
  onFavorite: () => void;
  onRemove: () => void;
}

export function VideoCard({ item, active, onApply, onPreview, onFavorite, onRemove }: Props) {
  return (
    <article
      className={`group flex flex-col overflow-hidden rounded-2xl border bg-ink-850 transition-all hover:-translate-y-0.5 hover:shadow-xl hover:shadow-black/40 ${
        active ? "border-accent-500/70" : "border-white/5 hover:border-white/10"
      }`}
    >
      <div className="relative aspect-video overflow-hidden bg-ink-800">
        <Thumbnail path={item.thumbnail} className="size-full transition-transform duration-300 group-hover:scale-[1.03]" />
        <span className="absolute right-2 bottom-2 rounded-md bg-black/70 px-1.5 py-0.5 text-[11px] font-medium tabular-nums">
          {formatDuration(item.duration)}
        </span>
        {active && (
          <span className="absolute top-2 left-2 rounded-md bg-accent-500 px-2 py-0.5 text-[11px] font-medium">Actif</span>
        )}
        {item.missing && (
          <span className="absolute inset-0 grid place-items-center bg-black/70 text-xs text-amber-300">
            <span className="flex items-center gap-1.5">
              <AlertTriangle size={14} /> Fichier introuvable
            </span>
          </span>
        )}
        <button
          onClick={onFavorite}
          aria-label={item.favorite ? "Retirer des favoris" : "Ajouter aux favoris"}
          title={item.favorite ? "Retirer des favoris" : "Ajouter aux favoris"}
          className={`absolute top-2 right-2 grid size-8 place-items-center rounded-full bg-black/60 transition-opacity ${
            item.favorite ? "text-amber-300" : "text-white opacity-0 group-hover:opacity-100 focus:opacity-100"
          }`}
        >
          <Star size={16} fill={item.favorite ? "currentColor" : "none"} />
        </button>
        <div className="absolute inset-x-0 bottom-0 flex translate-y-full gap-2 bg-gradient-to-t from-black/80 to-transparent p-3 pt-8 transition-transform group-focus-within:translate-y-0 group-hover:translate-y-0">
          <button
            onClick={onApply}
            disabled={item.missing}
            className="flex flex-1 items-center justify-center gap-1.5 rounded-lg bg-accent-500 py-1.5 text-xs font-medium hover:bg-accent-600 disabled:opacity-40"
          >
            <MonitorPlay size={14} /> Appliquer
          </button>
          <button
            onClick={onPreview}
            disabled={item.missing}
            aria-label="Prévisualiser"
            title="Prévisualiser"
            className="rounded-lg bg-white/10 px-2.5 hover:bg-white/20 disabled:opacity-40"
          >
            <Eye size={15} />
          </button>
          <button onClick={onRemove} aria-label="Supprimer" title="Supprimer" className="rounded-lg bg-white/10 px-2.5 hover:bg-red-600">
            <Trash2 size={15} />
          </button>
        </div>
      </div>
      <div className="flex flex-col gap-1.5 p-3.5">
        <h3 className="truncate text-sm font-medium" title={item.name}>
          {item.name}
        </h3>
        <div className="flex flex-wrap gap-x-3 gap-y-1 text-[11px] text-ink-400">
          <span>{formatResolution(item.width, item.height)}</span>
          <span className="uppercase">
            {item.format ?? "—"}
            {item.videoCodec ? ` · ${item.videoCodec}` : ""}
          </span>
          <span>{formatSize(item.sizeBytes)}</span>
        </div>
        <div className="flex justify-between text-[11px] text-ink-400">
          <span title="Date d'importation">Importé le {formatDate(item.importedAt)}</span>
          <span title="Dernière utilisation">{formatRelative(item.lastUsedAt)}</span>
        </div>
      </div>
    </article>
  );
}
