import { useState } from "react";
import { Film } from "lucide-react";
import { fileUrl } from "../services/library";

/** Miniature générée par le moteur ; visuel neutre si absente ou illisible. */
export function Thumbnail({ path, className = "" }: { path: string | null; className?: string }) {
  const [broken, setBroken] = useState(false);
  if (!path || broken) {
    return (
      <div className={`grid place-items-center bg-gradient-to-br from-ink-700 to-ink-800 text-ink-400 ${className}`}>
        <Film size={28} />
      </div>
    );
  }
  return <img src={fileUrl(path)} alt="" loading="lazy" draggable={false} onError={() => setBroken(true)} className={`object-cover ${className}`} />;
}
