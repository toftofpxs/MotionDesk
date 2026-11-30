//! Commandes de la bibliothèque.

use std::path::{Path, PathBuf};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use super::engine::release_path;
use super::{CmdResult, CommandError};
use crate::library::{self, ImportOptions, ImportOutcome, LibraryItem};
use crate::settings;
use crate::state::AppState;
use crate::wallpaper::WallpaperEngine;

pub const EVENT_LIBRARY_CHANGED: &str = "library://changed";
pub const EVENT_IMPORT_PROGRESS: &str = "library://import-progress";
/// Nombre maximal de fichiers par import (protection contre un glisser-déposer accidentel massif).
const MAX_IMPORT: usize = 200;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ImportProgress<'a> {
    done: usize,
    total: usize,
    current: Option<&'a str>,
}

/// Autorise l'aperçu d'un fichier de la bibliothèque dans l'interface (protocole asset).
pub fn allow_preview(app: &AppHandle, path: &str) {
    if let Err(e) = app.asset_protocol_scope().allow_file(path) {
        log::warn!("aperçu non autorisé pour {path} : {e}");
    }
}

#[tauri::command]
pub fn list_videos(app: State<'_, AppState>) -> CmdResult<Vec<LibraryItem>> {
    Ok(app.db.list_videos()?.into_iter().map(LibraryItem::from).collect())
}

/// Importe des fichiers (explorateur ou glisser-déposer). Travail lourd exécuté hors du thread
/// principal ; la progression est diffusée par événements.
#[tauri::command]
pub async fn import_videos(handle: AppHandle, paths: Vec<String>) -> CmdResult<Vec<ImportOutcome>> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    if paths.len() > MAX_IMPORT {
        return Err(CommandError::Invalid(format!("trop de fichiers à la fois (maximum {MAX_IMPORT})")));
    }
    let h = handle.clone();
    let outcomes = tauri::async_runtime::spawn_blocking(move || {
        let state = h.state::<AppState>();
        let (copy, store) = {
            let s = state.settings.lock();
            (s.copy_imports, settings::storage_dir(&s))
        };
        let opts = ImportOptions { copy_to: copy.then_some(store.as_path()), thumbnails_dir: &state.thumbnails_dir };
        let total = paths.len();
        let mut out = Vec::with_capacity(total);
        for (i, p) in paths.iter().enumerate() {
            let _ = h.emit(EVENT_IMPORT_PROGRESS, ImportProgress { done: i, total, current: Some(p) });
            let o = library::import_one(&state.db, Path::new(p), &opts);
            if let Some(item) = &o.item {
                allow_preview(&h, &item.record.path);
            }
            if let Some(e) = &o.error {
                log::warn!("import de {p} : {e}");
            }
            out.push(o);
        }
        let _ = h.emit(EVENT_IMPORT_PROGRESS, ImportProgress { done: total, total, current: None });
        out
    })
    .await
    .map_err(|e| CommandError::Invalid(format!("import interrompu : {e}")))?;
    let _ = handle.emit(EVENT_LIBRARY_CHANGED, ());
    Ok(outcomes)
}

#[tauri::command]
pub fn set_favorite(handle: AppHandle, app: State<'_, AppState>, id: i64, favorite: bool) -> CmdResult<()> {
    if !app.db.set_favorite(id, favorite)? {
        return Err(CommandError::NotFound);
    }
    let _ = handle.emit(EVENT_LIBRARY_CHANGED, ());
    Ok(())
}

#[tauri::command]
pub fn rename_video(handle: AppHandle, app: State<'_, AppState>, id: i64, name: String) -> CmdResult<()> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 200 {
        return Err(CommandError::Invalid("nom invalide (1 à 200 caractères)".into()));
    }
    if !app.db.rename_video(id, name)? {
        return Err(CommandError::NotFound);
    }
    let _ = handle.emit(EVENT_LIBRARY_CHANGED, ());
    Ok(())
}

/// Retire une entrée. Si `delete_file`, le fichier est envoyé à la Corbeille (récupérable).
/// Seul le chemin enregistré en base peut être supprimé : aucun chemin arbitraire n'est accepté.
#[tauri::command]
pub async fn remove_video(handle: AppHandle, id: i64, delete_file: bool) -> CmdResult<()> {
    let h = handle.clone();
    tauri::async_runtime::spawn_blocking(move || -> CmdResult<()> {
        let app = h.state::<AppState>();
        let engine = h.state::<WallpaperEngine>();
        let video = app.db.get_video(id)?.ok_or(CommandError::NotFound)?;
        release_path(&engine, &app, &video.path)?;
        if delete_file && Path::new(&video.path).is_file() {
            library::move_to_recycle_bin(Path::new(&video.path)).map_err(CommandError::Invalid)?;
        }
        if let Some(t) = &video.thumbnail {
            // Ne supprime que des miniatures situées dans notre dossier.
            let t = PathBuf::from(t);
            if t.starts_with(&app.thumbnails_dir) {
                let _ = std::fs::remove_file(t);
            }
        }
        app.db.delete_video(id)?;
        Ok(())
    })
    .await
    .map_err(|e| CommandError::Invalid(e.to_string()))??;
    let _ = handle.emit(EVENT_LIBRARY_CHANGED, ());
    Ok(())
}
