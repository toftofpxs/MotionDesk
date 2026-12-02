// Personnalisation : horloge sur le fond, icônes du bureau, écran de verrouillage, polices.
import { invoke } from "@tauri-apps/api/core";
import type { ClockSettings, FontList, ImportedFont, Settings, TaskbarMode } from "../types/settings";

export const personalizeService = {
  updateClock: (clock: ClockSettings) => invoke<Settings>("update_clock", { clock }),
  setHideDesktopIcons: (hidden: boolean) => invoke<Settings>("set_hide_desktop_icons", { hidden }),
  setTaskbarMode: (mode: TaskbarMode) => invoke<Settings>("set_taskbar_mode", { mode }),
  setLockScreen: (enabled: boolean) => invoke<Settings>("set_lock_screen", { enabled }),
  refreshLockScreen: () => invoke<void>("refresh_lock_screen"),
  listFonts: () => invoke<FontList>("list_fonts"),
  importFont: (path: string) => invoke<ImportedFont>("import_font", { path }),
  removeFont: (file: string) => invoke<void>("remove_font", { file }),
};
