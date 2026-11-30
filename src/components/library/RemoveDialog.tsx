import { useState } from "react";
import { Modal } from "../Modal";
import type { LibraryItem } from "../../types/library";

export function RemoveDialog(props: { item: LibraryItem; onCancel: () => void; onConfirm: (deleteFile: boolean) => void }) {
  const [deleteFile, setDeleteFile] = useState(false);
  const { item } = props;
  return (
    <Modal title="Retirer de la bibliothèque" onClose={props.onCancel}>
      <p className="text-sm text-ink-300">
        « {item.name} » sera retiré de la bibliothèque. S'il est affiché en fond d'écran, il sera arrêté.
      </p>
      {!item.missing && (
        <label className="mt-4 flex cursor-pointer items-start gap-3 rounded-lg bg-ink-800 p-3 text-sm">
          <input
            type="checkbox"
            checked={deleteFile}
            onChange={(e) => setDeleteFile(e.target.checked)}
            className="mt-0.5 accent-red-500"
          />
          <span>
            Supprimer aussi le fichier
            <span className="mt-0.5 block break-all text-xs text-ink-400">Envoyé à la Corbeille (récupérable) : {item.path}</span>
          </span>
        </label>
      )}
      <div className="mt-5 flex justify-end gap-2">
        <button onClick={props.onCancel} className="rounded-lg bg-ink-700 px-4 py-2 text-sm hover:bg-ink-600">
          Annuler
        </button>
        <button
          onClick={() => props.onConfirm(deleteFile)}
          className="rounded-lg bg-red-600 px-4 py-2 text-sm font-medium hover:bg-red-500"
        >
          {deleteFile ? "Retirer et supprimer" : "Retirer"}
        </button>
      </div>
    </Modal>
  );
}
