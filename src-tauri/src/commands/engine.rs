//! Commandes du moteur de fond d'écran. Les réglages modifiés sont persistés.

use std::path::Path;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, State};

use super::{CmdResult, CommandError};
use crate::database::now_ms;
use crate::monitors::{self, MonitorInfo, SPAN_ID};
use crate::state::AppState;
use crate::video::player::{FitMode, Quality, FPS_LIMITS};
use crate::wallpaper::{Command, EngineSnapshot, SuspendReason, Target, WallpaperEngine};

fn monitor_ids(monitor_id: &Option<String>) -> Vec<String> {
    match monitor_id {
        Some(id) if id == SPAN_ID => vec![SPAN_ID.to_string()],
        Some(id) => vec![id.clone()],
        None => monitors::list().into_iter().map(|m| m.id).collect(),
    }
}

fn target(monitor_id: Option<String>) -> Target {
    match monitor_id {
        Some(id) if id == SPAN_ID => Target::Span,
        Some(id) => Target::Monitor(id),
        None => Target::All,
    }
}

/// Valide un identifiant d'écran fourni par le frontend.
fn validate_monitor(monitor_id: &Option<String>) -> CmdResult<()> {
    if let Some(id) = monitor_id {
        if id != SPAN_ID && !monitors::list().iter().any(|m| monitors::matches(m, id)) {
            return Err(CommandError::Invalid(format!("écran inconnu : {id}")));
        }
    }
    Ok(())
}

#[tauri::command]
pub fn engine_state(engine: State<'_, WallpaperEngine>) -> EngineSnapshot {
    engine.snapshot()
}

#[tauri::command]
pub fn list_monitors() -> Vec<MonitorInfo> {
    monitors::list()
}

/// Applique une vidéo de la bibliothèque comme fond (tous les écrans ou un seul).
#[tauri::command]
pub fn apply_video(
    handle: AppHandle,
    engine: State<'_, WallpaperEngine>,
    app: State<'_, AppState>,
    id: i64,
    monitor_id: Option<String>,
) -> CmdResult<()> {
    validate_monitor(&monitor_id)?;
    let video = app.db.get_video(id)?.ok_or(CommandError::NotFound)?;
    let path = Path::new(&video.path);
    if !path.is_file() {
        return Err(CommandError::Invalid(format!("fichier introuvable : {}", video.path)));
    }
    let ids = monitor_ids(&monitor_id);
    let span = ids.first().is_some_and(|i| i == SPAN_ID);
    engine.send(Command::Apply { target: target(monitor_id), path: path.to_path_buf() })?;
    app.db.touch_last_used(id, now_ms())?;
    let _ = handle.emit(super::library::EVENT_LIBRARY_CHANGED, ());
    // Même logique que le moteur : le mode étendu remplace les fonds par écran, et inversement.
    app.update_assignments(|a| {
        if span {
            a.clear();
        } else {
            a.remove(SPAN_ID);
        }
        for m in ids {
            a.insert(m, video.path.clone());
        }
    });
    if app.settings.lock().lock_screen {
        super::personalize::refresh_lock_screen_later(&handle);
    }
    Ok(())
}

/// Retire le fond (un écran ou tous) et restaure le fond Windows statique.
#[tauri::command]
pub fn clear_wallpaper(
    engine: State<'_, WallpaperEngine>,
    app: State<'_, AppState>,
    monitor_id: Option<String>,
) -> CmdResult<()> {
    let all = monitor_id.is_none();
    let ids = monitor_ids(&monitor_id);
    engine.send(Command::Clear { target: target(monitor_id) })?;
    app.update_assignments(|a| {
        if all {
            a.clear();
        } else {
            for m in ids {
                a.remove(&m);
            }
        }
    });
    Ok(())
}

/// Retire `path` de tous les écrans et attend que les lecteurs l'aient libéré (fichier fermé).
pub fn release_path(engine: &WallpaperEngine, app: &AppState, path: &str) -> CmdResult<()> {
    let ids: Vec<String> =
        app.assignments.lock().iter().filter(|(_, p)| p.eq_ignore_ascii_case(path)).map(|(m, _)| m.clone()).collect();
    let playing_ids: Vec<String> = engine
        .snapshot()
        .screens
        .iter()
        .filter(|s| s.path.eq_ignore_ascii_case(path))
        .map(|s| s.monitor_id.clone())
        .collect();
    for id in ids.iter().chain(playing_ids.iter()) {
        engine.send(Command::Clear { target: Target::Monitor(id.clone()) })?;
    }
    app.update_assignments(|a| a.retain(|_, p| !p.eq_ignore_ascii_case(path)));
    let t0 = Instant::now();
    while engine.snapshot().screens.iter().any(|s| s.path.eq_ignore_ascii_case(path)) {
        if t0.elapsed() > Duration::from_secs(3) {
            return Err(CommandError::Invalid("le lecteur n'a pas libéré le fichier".into()));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

#[tauri::command]
pub fn set_paused(engine: State<'_, WallpaperEngine>, paused: bool) -> CmdResult<()> {
    Ok(engine.send(Command::SetPaused(paused))?)
}

#[tauri::command]
pub fn set_muted(engine: State<'_, WallpaperEngine>, app: State<'_, AppState>, muted: bool) -> CmdResult<()> {
    engine.send(Command::SetMuted(muted))?;
    app.update_settings(|s| s.muted = muted);
    Ok(())
}

#[tauri::command]
pub fn set_volume(engine: State<'_, WallpaperEngine>, app: State<'_, AppState>, volume: u8) -> CmdResult<()> {
    let v = volume.min(100);
    engine.send(Command::SetVolume(v))?;
    app.update_settings(|s| s.volume = v);
    Ok(())
}

#[tauri::command]
pub fn set_fit(engine: State<'_, WallpaperEngine>, app: State<'_, AppState>, fit: FitMode) -> CmdResult<()> {
    engine.send(Command::SetFit(fit))?;
    app.update_settings(|s| s.fit = fit);
    Ok(())
}

#[tauri::command]
pub fn set_hwdec(engine: State<'_, WallpaperEngine>, app: State<'_, AppState>, enabled: bool) -> CmdResult<()> {
    engine.send(Command::SetHwdec(enabled))?;
    app.update_settings(|s| s.hwdec = enabled);
    Ok(())
}

/// Valide une limite de cadence : `None` (automatique) ou une des valeurs proposées.
pub fn validate_fps_limit(limit: Option<u32>) -> CmdResult<Option<u32>> {
    match limit {
        Some(l) if !FPS_LIMITS.contains(&l) => Err(CommandError::Invalid(format!("limite non prise en charge : {l} i/s"))),
        other => Ok(other),
    }
}

#[tauri::command]
pub fn set_fps_limit(engine: State<'_, WallpaperEngine>, app: State<'_, AppState>, limit: Option<u32>) -> CmdResult<()> {
    let limit = validate_fps_limit(limit)?;
    engine.send(Command::SetFpsLimit(limit))?;
    app.update_settings(|s| s.fps_limit = limit);
    Ok(())
}

#[tauri::command]
pub fn set_quality(engine: State<'_, WallpaperEngine>, app: State<'_, AppState>, quality: Quality) -> CmdResult<()> {
    engine.send(Command::SetQuality(quality))?;
    app.update_settings(|s| s.quality = quality);
    Ok(())
}

/// Suspension manuelle : les autres motifs (verrouillage, veille, jeu…) sont gérés par le moteur.
#[tauri::command]
pub fn set_suspended(engine: State<'_, WallpaperEngine>, suspended: bool) -> CmdResult<()> {
    let r = SuspendReason::Manual;
    Ok(engine.send(if suspended { Command::Suspend(r) } else { Command::Resume(r) })?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fps_limits_are_validated() {
        assert_eq!(validate_fps_limit(None).unwrap(), None);
        assert_eq!(validate_fps_limit(Some(30)).unwrap(), Some(30));
        assert!(validate_fps_limit(Some(25)).is_err());
        assert!(validate_fps_limit(Some(0)).is_err());
    }

    #[test]
    fn unknown_monitor_is_rejected() {
        assert!(validate_monitor(&Some(r"\\.\DISPLAY999".into())).is_err());
        assert!(validate_monitor(&None).is_ok());
        assert!(validate_monitor(&Some(SPAN_ID.into())).is_ok());
        let real = monitors::list().remove(0);
        assert!(validate_monitor(&Some(real.id)).is_ok());
        assert!(validate_monitor(&Some(real.device)).is_ok(), "ancien identifiant accepté");
    }
}

/// Échantillon de performances. Appelé chaque seconde par la page Performances, uniquement
/// lorsqu'elle est affichée ; demande aussi au moteur de republier ses mesures (i/s, décodeur).
#[tauri::command]
pub fn performance_sample(
    engine: State<'_, WallpaperEngine>,
    sampler: State<'_, parking_lot::Mutex<crate::performance::PerfSampler>>,
) -> crate::performance::PerfSample {
    let _ = engine.send(Command::Refresh);
    sampler.lock().sample()
}
