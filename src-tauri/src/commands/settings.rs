//! Commandes des préférences générales.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};

use super::{CmdResult, CommandError};
use crate::database::SCHEMA_VERSION;
use crate::settings::{self, Settings};
use crate::state::AppState;
use crate::wallpaper::{AutoPolicy, Command, WallpaperEngine};

pub const EVENT_SETTINGS_CHANGED: &str = "settings://changed";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    #[serde(flatten)]
    pub settings: Settings,
    /// Dossier de stockage effectif (par défaut ou personnalisé).
    pub effective_storage_dir: String,
}

pub(crate) fn view(s: Settings) -> SettingsView {
    let effective_storage_dir = settings::storage_dir(&s).display().to_string();
    SettingsView { settings: s, effective_storage_dir }
}

/// Préférences générales modifiables depuis la page Paramètres (les réglages du moteur ont
/// leurs propres commandes, appliquées immédiatement).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneralPatch {
    pub restore_last_wallpaper: Option<bool>,
    pub mute_on_start: Option<bool>,
    pub copy_imports: Option<bool>,
    /// `Some("")` rétablit le dossier par défaut.
    pub storage_dir: Option<String>,
    pub max_download_mb: Option<u32>,
    pub auto_check_updates: Option<bool>,
}

#[tauri::command]
pub fn get_settings(app: State<'_, AppState>) -> SettingsView {
    view(app.settings.lock().clone())
}

#[tauri::command]
pub fn update_settings(handle: AppHandle, app: State<'_, AppState>, patch: GeneralPatch) -> CmdResult<SettingsView> {
    let storage = match patch.storage_dir.as_deref() {
        None => None,
        Some("") => Some(None),
        Some(raw) => Some(Some(settings::validate_storage_dir(raw).map_err(CommandError::Invalid)?.display().to_string())),
    };
    if let Some(m) = patch.max_download_mb {
        if !settings::MAX_DOWNLOAD_RANGE.contains(&m) {
            return Err(CommandError::Invalid(format!(
                "taille maximale hors limites ({} à {} Mo)",
                settings::MAX_DOWNLOAD_RANGE.start(),
                settings::MAX_DOWNLOAD_RANGE.end()
            )));
        }
    }
    let s = app.update_settings(|s| {
        if let Some(v) = patch.max_download_mb {
            s.max_download_mb = v;
        }
        if let Some(v) = patch.restore_last_wallpaper {
            s.restore_last_wallpaper = v;
        }
        if let Some(v) = patch.mute_on_start {
            s.mute_on_start = v;
        }
        if let Some(v) = patch.auto_check_updates {
            s.auto_check_updates = v;
        }
        if let Some(v) = patch.copy_imports {
            s.copy_imports = v;
        }
        if let Some(v) = storage {
            s.storage_dir = v;
        }
    });
    let v = view(s);
    let _ = handle.emit(EVENT_SETTINGS_CHANGED, &v);
    Ok(v)
}

/// Rétablit toutes les préférences par défaut et les applique au moteur.
/// La bibliothèque et les fichiers ne sont pas touchés.
#[tauri::command]
pub fn reset_settings(
    handle: AppHandle,
    app: State<'_, AppState>,
    engine: State<'_, WallpaperEngine>,
) -> CmdResult<SettingsView> {
    let s = app.update_settings(|s| *s = Settings::default());
    let o = s.startup_player_options();
    for cmd in [
        Command::SetMuted(o.muted),
        Command::SetVolume(o.volume),
        Command::SetFit(o.fit),
        Command::SetHwdec(o.hwdec),
        Command::SetFpsLimit(o.fps_limit),
        Command::SetQuality(o.quality),
        Command::SetAutoPolicy(s.auto.clone()),
        Command::SetClock(s.clock.clone()),
        Command::SetTaskbar(s.taskbar),
    ] {
        engine.send(cmd)?;
    }
    if let Err(e) = super::personalize::apply_desktop_icons(&app, s.hide_desktop_icons) {
        log::warn!("icônes du bureau : {e}");
    }
    let v = view(s);
    let _ = handle.emit(EVENT_SETTINGS_CHANGED, &v);
    Ok(v)
}

/// Règles de suspension automatique : enregistrées puis appliquées immédiatement au moteur.
#[tauri::command]
pub fn update_auto_policy(
    handle: AppHandle,
    app: State<'_, AppState>,
    engine: State<'_, WallpaperEngine>,
    policy: AutoPolicy,
) -> CmdResult<SettingsView> {
    let games = settings::validate_game_processes(&policy.game_processes).map_err(CommandError::Invalid)?;
    let policy = AutoPolicy { game_processes: games, ..policy };
    engine.send(Command::SetAutoPolicy(policy.clone()))?;
    let v = view(app.update_settings(|s| s.auto = policy));
    let _ = handle.emit(EVENT_SETTINGS_CHANGED, &v);
    Ok(v)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: &'static str,
    pub data_dir: String,
    pub schema_version: i64,
    pub libmpv: Option<String>,
    pub warning: Option<String>,
}

#[tauri::command]
pub fn app_info(app: State<'_, AppState>) -> AppInfo {
    let libmpv = crate::video::ffi::lib()
        .ok()
        .map(|l| format!("API {}.{} — {}", l.api_version >> 16, l.api_version & 0xffff, l.path.display()));
    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        data_dir: app.data_dir.display().to_string(),
        schema_version: app.db.schema_version().unwrap_or(SCHEMA_VERSION),
        libmpv,
        warning: app.startup_warning.clone(),
    }
}
