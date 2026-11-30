import { useCallback, useMemo, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { FolderOpen, Loader2, Search, Star, Upload } from "lucide-react";
import { Segmented } from "../components/Card";
import { PreviewModal } from "../components/library/PreviewModal";
import { RemoveDialog } from "../components/library/RemoveDialog";
import { VideoCard } from "../components/library/VideoCard";
import { MonitorSelect } from "../components/MonitorSelect";
import { useVideoDrop } from "../hooks/useVideoDrop";
import { engineService, errorMessage } from "../services/engine";
import { libraryService } from "../services/library";
import { useEngineStore } from "../stores/engineStore";
import { useLibraryStore } from "../stores/libraryStore";
import { toast } from "../stores/toastStore";
import { VIDEO_EXTENSIONS } from "../types/engine";
import type { LibraryItem } from "../types/library";

type Sort = "recent" | "name" | "used";
const SORTS: { value: Sort; label: string }[] = [
  { value: "recent", label: "Récents" },
  { value: "used", label: "Utilisés" },
  { value: "name", label: "Nom" },
];

const normalize = (s: string) => s.normalize("NFD").replace(/\p{Diacritic}/gu, "").toLowerCase();

export function LibraryPage() {
  const { items, loaded, progress, importPaths } = useLibraryStore();
  const screens = useEngineStore((s) => s.snapshot?.screens ?? []);
  const [query, setQuery] = useState("");
  const [favoritesOnly, setFavoritesOnly] = useState(false);
  const [sort, setSort] = useState<Sort>("recent");
  const [target, setTarget] = useState("all");
  const [preview, setPreview] = useState<LibraryItem | null>(null);
  const [removing, setRemoving] = useState<LibraryItem | null>(null);

  const activePaths = useMemo(() => new Set(screens.map((s) => s.path.toLowerCase())), [screens]);

  const visible = useMemo(() => {
    const q = normalize(query.trim());
    const list = items.filter((i) => (!favoritesOnly || i.favorite) && (!q || normalize(i.name).includes(q)));
    const sorted = [...list];
    if (sort === "name") sorted.sort((a, b) => a.name.localeCompare(b.name, "fr", { sensitivity: "base" }));
    if (sort === "used") sorted.sort((a, b) => (b.lastUsedAt ?? 0) - (a.lastUsedAt ?? 0));
    return sorted;
  }, [items, query, favoritesOnly, sort]);

  const hovering = useVideoDrop(useCallback((paths: string[]) => void importPaths(paths), [importPaths]));

  const pick = async () => {
    const sel = await open({
      multiple: true,
      directory: false,
      filters: [{ name: "Vidéos", extensions: [...VIDEO_EXTENSIONS] }],
    });
    const paths = Array.isArray(sel) ? sel : sel ? [sel] : [];
    if (paths.length) await importPaths(paths);
  };

  const apply = async (item: LibraryItem) => {
    try {
      await engineService.applyVideo(item.id, target === "all" ? undefined : target);
      toast.success(`« ${item.name} » appliqué`);
      setPreview(null);
    } catch (e) {
      toast.error(errorMessage(e));
    }
  };

  const remove = async (item: LibraryItem, deleteFile: boolean) => {
    setRemoving(null);
    try {
      await libraryService.remove(item.id, deleteFile);
      toast.success(deleteFile ? "Retiré et envoyé à la Corbeille" : "Retiré de la bibliothèque");
    } catch (e) {
      toast.error(errorMessage(e));
    }
  };

  return (
    <div className="relative mx-auto flex max-w-6xl flex-col gap-5 p-8 animate-fade-in">
      <header className="flex flex-wrap items-end justify-between gap-4">
        <div>
          <h1 className="text-2xl font-semibold tracking-tight">Bibliothèque</h1>
          <p className="mt-1 text-sm text-ink-400">
            {items.length === 0 ? "Aucune vidéo" : `${items.length} vidéo${items.length > 1 ? "s" : ""}`}
            {favoritesOnly || query ? ` · ${visible.length} affichée${visible.length > 1 ? "s" : ""}` : ""}
          </p>
        </div>
        <div className="flex items-center gap-2">
          <MonitorSelect value={target} onChange={setTarget} />
          <button
            onClick={pick}
            disabled={!!progress}
            className="flex items-center gap-2 rounded-lg bg-accent-500 px-4 py-2 text-sm font-medium hover:bg-accent-600 disabled:opacity-50"
          >
            <FolderOpen size={16} /> Importer
          </button>
        </div>
      </header>

      <div className="flex flex-wrap items-center gap-3">
        <label className="flex min-w-64 flex-1 items-center gap-2 rounded-lg border border-white/5 bg-ink-850 px-3 py-2 focus-within:border-accent-500/60">
          <Search size={16} className="text-ink-400" />
          <input
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Rechercher par nom…"
            className="flex-1 bg-transparent text-sm outline-none placeholder:text-ink-400"
            aria-label="Rechercher par nom"
          />
        </label>
        <button
          onClick={() => setFavoritesOnly((v) => !v)}
          aria-pressed={favoritesOnly}
          className={`flex items-center gap-2 rounded-lg px-3 py-2 text-sm transition-colors ${
            favoritesOnly ? "bg-amber-400/15 text-amber-300" : "bg-ink-850 text-ink-300 hover:text-ink-100"
          }`}
        >
          <Star size={15} fill={favoritesOnly ? "currentColor" : "none"} /> Favoris
        </button>
        <Segmented value={sort} options={SORTS} onChange={setSort} />
      </div>

      {progress && (
        <div className="flex items-center gap-3 rounded-xl bg-ink-850 p-3 text-sm">
          <Loader2 size={16} className="animate-spin text-accent-400" />
          <span className="flex-1 truncate">
            Import {Math.min(progress.done + 1, progress.total)}/{progress.total} — {progress.current?.split(/[\\/]/).pop()}
          </span>
          <div className="h-1.5 w-40 overflow-hidden rounded-full bg-ink-700">
            <div className="h-full bg-accent-500 transition-all" style={{ width: `${(progress.done / progress.total) * 100}%` }} />
          </div>
        </div>
      )}

      {loaded && items.length === 0 ? (
        <button
          onClick={pick}
          className="flex flex-col items-center gap-3 rounded-2xl border-2 border-dashed border-white/10 py-20 text-center hover:border-white/20"
        >
          <Upload className="text-accent-400" />
          <span className="font-medium">Importez vos premières vidéos</span>
          <span className="text-xs text-ink-400">Cliquez ou glissez des fichiers ici — MP4, MKV, WebM, MOV, AVI</span>
        </button>
      ) : visible.length === 0 && loaded ? (
        <p className="py-16 text-center text-sm text-ink-400">Aucune vidéo ne correspond à ces critères.</p>
      ) : (
        <div className="grid grid-cols-[repeat(auto-fill,minmax(250px,1fr))] gap-4">
          {visible.map((item) => (
            <VideoCard
              key={item.id}
              item={item}
              active={activePaths.has(item.path.toLowerCase())}
              onApply={() => apply(item)}
              onPreview={() => setPreview(item)}
              onFavorite={() =>
                libraryService.setFavorite(item.id, !item.favorite).catch((e) => toast.error(errorMessage(e)))
              }
              onRemove={() => setRemoving(item)}
            />
          ))}
        </div>
      )}

      {hovering && (
        <div className="pointer-events-none fixed inset-0 z-30 grid place-items-center bg-accent-500/10 backdrop-blur-[2px]">
          <div className="rounded-2xl border-2 border-dashed border-accent-500 bg-ink-900/90 px-10 py-8 text-center">
            <Upload className="mx-auto mb-2 text-accent-400" />
            <p className="font-medium">Déposez pour importer</p>
          </div>
        </div>
      )}

      {preview && <PreviewModal item={preview} onClose={() => setPreview(null)} onApply={() => apply(preview)} />}
      {removing && (
        <RemoveDialog item={removing} onCancel={() => setRemoving(null)} onConfirm={(del) => remove(removing, del)} />
      )}
    </div>
  );
}
