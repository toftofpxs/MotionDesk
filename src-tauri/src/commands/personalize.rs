//! Personnalisation : horloge sur le fond, icônes du bureau, écran de verrouillage, polices.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use tauri::{AppHandle, Emitter, Manager, State};

use super::settings::{view, SettingsView, EVENT_SETTINGS_CHANGED};
use super::{CmdResult, CommandError};
use crate::clock::fonts::{self, FontList, ImportedFont};
use crate::clock::ClockSettings;
use crate::lockscreen;
use crate::monitors::{self, SPAN_ID};
use crate::state::AppState;
use crate::wallpaper::{Command, WallpaperEngine};
use crate::windows::desktop;

fn emit_view(handle: &AppHandle, v: &SettingsView) {
    let _ = handle.emit(EVENT_SETTINGS_CHANGED, v);
}

fn blocking_err(e: impl std::fmt::Display) -> CommandError {
    CommandError::Invalid(e.to_string())
}

/// Horloge : validée, appliquée immédiatement au moteur puis enregistrée.
#[tauri::command]
pub fn update_clock(
    handle: AppHandle,
    app: State<'_, AppState>,
    engine: State<'_, WallpaperEngine>,
    clock: ClockSettings,
) -> CmdResult<SettingsView> {
    let clock = clock.sanitized().map_err(CommandError::Invalid)?;
    engine.send(Command::SetClock(clock.clone()))?;
    let v = view(app.update_settings(|s| s.clock = clock));
    emit_view(&handle, &v);
    Ok(v)
}

/// Applique la préférence « masquer les icônes » à Explorer et mémorise si c'est nous qui les
/// avons masquées (pour les réafficher à la fermeture).
pub fn apply_desktop_icons(app: &AppState, hide: bool) -> Result<(), String> {
    if hide {
        if desktop::desktop_icons_visible() {
            desktop::set_desktop_icons_visible(false).map_err(|e| e.to_string())?;
            app.icons_hidden_by_app.store(true, Ordering::Release);
        }
    } else if app.icons_hidden_by_app.swap(false, Ordering::AcqRel) {
        desktop::set_desktop_icons_visible(true).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn set_hide_desktop_icons(handle: AppHandle, app: State<'_, AppState>, hidden: bool) -> CmdResult<SettingsView> {
    // Si l'utilisateur les avait déjà masquées lui-même, on les réaffiche aussi en désactivant.
    if !hidden && !desktop::desktop_icons_visible() {
        app.icons_hidden_by_app.store(true, Ordering::Release);
    }
    apply_desktop_icons(&app, hidden).map_err(CommandError::Invalid)?;
    let v = view(app.update_settings(|s| s.hide_desktop_icons = hidden));
    emit_view(&handle, &v);
    Ok(v)
}

/// Vidéo (et position actuelle) à utiliser pour l'écran de verrouillage : mode étendu, sinon
/// écran principal, sinon le premier fond actif.
fn lock_screen_source(app: &AppState, engine: &WallpaperEngine) -> Option<(PathBuf, Option<f64>)> {
    let assignments = app.assignments.lock().clone();
    let mons = monitors::list();
    let primary = mons.iter().find(|m| m.primary);
    let (key, path) = assignments
        .get_key_value(SPAN_ID)
        .or_else(|| primary.and_then(|p| assignments.iter().find(|(k, _)| monitors::matches(p, k))))
        .or_else(|| assignments.iter().next())
        .map(|(k, p)| (k.clone(), PathBuf::from(p)))?;
    let snap = engine.snapshot();
    let pos = snap
        .screens
        .iter()
        .find(|s| PathBuf::from(&s.path) == path && (key != SPAN_ID || s.monitor_id == SPAN_ID))
        .and_then(|s| s.position);
    Some((path, pos))
}

/// Met à jour l'image de l'écran de verrouillage depuis le fond actuel (bloquant).
pub fn refresh_lock_screen_blocking(handle: &AppHandle) -> Result<(), String> {
    let app = handle.state::<AppState>();
    let engine = handle.state::<WallpaperEngine>();
    let (video, at) = lock_screen_source(&app, &engine).ok_or("aucun fond animé actif")?;
    if !video.is_file() {
        return Err(format!("fichier introuvable : {}", video.display()));
    }
    lockscreen::apply_from_video(&app.data_dir, &video, at).map(|_| ())
}

/// Mise à jour en arrière-plan après un changement de fond (erreurs journalisées et signalées).
pub fn refresh_lock_screen_later(handle: &AppHandle) {
    let h = handle.clone();
    tauri::async_runtime::spawn_blocking(move || {
        // Laisse le lecteur démarrer pour lire une position cohérente.
        std::thread::sleep(std::time::Duration::from_millis(800));
        if let Err(e) = refresh_lock_screen_blocking(&h) {
            log::warn!("écran de verrouillage : {e}");
            let _ = h.emit(
                crate::EVENT_ENGINE_ERROR,
                serde_json::json!({ "kind": "error", "monitorId": null, "message": format!("Écran de verrouillage : {e}") }),
            );
        }
    });
}

#[tauri::command]
pub async fn set_lock_screen(handle: AppHandle, enabled: bool) -> CmdResult<SettingsView> {
    let h = handle.clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let app = h.state::<AppState>();
        if enabled {
            refresh_lock_screen_blocking(&h)
        } else {
            lockscreen::restore_original(&app.data_dir).map(|_| ())
        }
    })
    .await
    .map_err(blocking_err)?
    .map_err(CommandError::Invalid)?;
    let app = handle.state::<AppState>();
    let v = view(app.update_settings(|s| s.lock_screen = enabled));
    emit_view(&handle, &v);
    Ok(v)
}

#[tauri::command]
pub async fn refresh_lock_screen(handle: AppHandle) -> CmdResult<()> {
    let h = handle.clone();
    tauri::async_runtime::spawn_blocking(move || refresh_lock_screen_blocking(&h))
        .await
        .map_err(blocking_err)?
        .map_err(CommandError::Invalid)
}

#[tauri::command]
pub async fn list_fonts(handle: AppHandle) -> CmdResult<FontList> {
    let dir = fonts::fonts_dir(&handle.state::<AppState>().data_dir);
    tauri::async_runtime::spawn_blocking(move || FontList { system: fonts::system_families(), imported: fonts::list_imported(&dir) })
        .await
        .map_err(blocking_err)
}

#[tauri::command]
pub async fn import_font(handle: AppHandle, path: String) -> CmdResult<ImportedFont> {
    let dir = fonts::fonts_dir(&handle.state::<AppState>().data_dir);
    let font = tauri::async_runtime::spawn_blocking(move || fonts::import(&dir, Path::new(&path)))
        .await
        .map_err(blocking_err)?
        .map_err(CommandError::Invalid)?;
    let _ = handle.asset_protocol_scope().allow_file(&font.path);
    fonts::register_private(Path::new(&font.path));
    // Rapport ligne/em à remesurer si la police importée est déjà celle de l'horloge.
    let clock = handle.state::<AppState>().settings.lock().clock.clone();
    handle.state::<WallpaperEngine>().send(Command::SetClock(clock))?;
    // Les lecteurs chargent le dossier des polices à leur création.
    handle.state::<WallpaperEngine>().send(Command::ReloadFonts)?;
    Ok(font)
}

#[tauri::command]
pub fn remove_font(app: State<'_, AppState>, file: String) -> CmdResult<()> {
    fonts::remove(&fonts::fonts_dir(&app.data_dir), &file).map_err(CommandError::Invalid)
}

/// Barre des tâches : appliquée par le thread hôte (réapplication et restauration à la fermeture).
#[tauri::command]
pub fn set_taskbar_mode(
    handle: AppHandle,
    app: State<'_, AppState>,
    engine: State<'_, WallpaperEngine>,
    mode: crate::windows::taskbar::TaskbarMode,
) -> CmdResult<SettingsView> {
    engine.send(Command::SetTaskbar(mode))?;
    let v = view(app.update_settings(|s| s.taskbar = mode));
    emit_view(&handle, &v);
    Ok(v)
}
