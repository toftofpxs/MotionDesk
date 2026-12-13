import { useEffect } from "react";
import { useDownloadsStore } from "../stores/downloadsStore";
import { useEngineStore } from "../stores/engineStore";
import { useLibraryStore } from "../stores/libraryStore";
import { useSettingsStore } from "../stores/settingsStore";
import { useUpdaterStore } from "../stores/updaterStore";

/** Branche les écouteurs d'événements (moteur, bibliothèque, réglages) pour toute la session. */
export function useAppInit() {
  useEffect(() => {
    let cancelled = false;
    const disposers: (() => void)[] = [];
    for (const init of [
      useEngineStore.getState().init,
      useLibraryStore.getState().init,
      useSettingsStore.getState().init,
      useDownloadsStore.getState().init,
      useUpdaterStore.getState().init,
    ]) {
      init()
        .then((d) => (cancelled ? d() : disposers.push(d)))
        .catch((e) => console.error(e));
    }
    return () => {
      cancelled = true;
      disposers.forEach((d) => d());
    };
  }, []);
}
