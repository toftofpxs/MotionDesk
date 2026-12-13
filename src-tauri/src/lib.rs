//! MotionDesk — backend Rust.

pub mod clock;
pub mod commands;
pub mod database;
pub mod downloads;
pub mod library;
pub mod lockscreen;
pub mod monitors;
pub mod performance;
pub mod settings;
pub mod state;
pub mod video;
pub mod wallpaper;
pub mod windows;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;
use tauri::{App, Emitter, Manager, RunEvent};

use crate::database::Database;
use crate::state::AppState;
use crate::wallpaper::{Command, EngineEvent, Target, WallpaperEngine};

pub const EVENT_ENGINE_STATE: &str = "engine://state";
pub const EVENT_ENGINE_ERROR: &str = "engine://error";

fn open_state(app: &App) -> Result<AppState, Box<dyn std::error::Error>> {
    let data_dir = app.path().app_data_dir()?;
    let thumbnails_dir = data_dir.join("thumbnails");
    std::fs::create_dir_all(&thumbnails_dir)?;
    let db_path = data_dir.join("motiondesk.db");
    let (db, startup_warning) = match Database::open(&db_path) {
        Ok(db) => (db, None),
        Err(e) => {
            // Jamais d'écrasement : la base existante reste intacte sur le disque.
            log::error!("base de données inutilisable ({}) : {e}", db_path.display());
            let w = format!("{e}. Une base temporaire est utilisée ; le fichier d'origine n'a pas été modifié.");
            (Database::in_memory()?, Some(w))
        }
    };
    let s = settings::load(&db);
    let assignments = settings::load_assignments(&db);
    Ok(AppState {
        db,
        settings: Mutex::new(s),
        assignments: Mutex::new(assignments),
        data_dir,
        thumbnails_dir,
        startup_warning,
        icons_hidden_by_app: AtomicBool::new(false),
    })
}

pub fn run() {
    let app = tauri::Builder::default()
        .plugin(
            tauri_plugin_log::Builder::new()
                .clear_targets()
                .level(log::LevelFilter::Info)
                .target(tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::LogDir {
                    file_name: Some("motiondesk".into()),
                }))
                .target(tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::Stdout))
                .max_file_size(2_000_000)
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(commands::updater::UpdaterState::default())
        .setup(|app| {
            // libmpv : d'abord dans les ressources de l'installation, puis à côté de l'exécutable.
            if let Ok(res) = app.path().resource_dir() {
                video::ffi::set_search_dirs(vec![res.clone(), res.join("libmpv")]);
            }
            match video::ffi::lib() {
                Ok(l) => log::info!(
                    "libmpv chargée : {} (API {}.{})",
                    l.path.display(),
                    l.api_version >> 16,
                    l.api_version & 0xffff
                ),
                Err(e) => log::error!("libmpv indisponible : {e}"),
            }

            let state = open_state(app)?;

            // Polices importées pour l'horloge : dossier chargé par chaque lecteur mpv.
            let fonts_dir = clock::fonts::fonts_dir(&state.data_dir);
            if std::fs::create_dir_all(&fonts_dir).is_ok() {
                let _ = video::player::OSD_FONTS_DIR.set(fonts_dir.display().to_string());
                clock::fonts::register_imported(&fonts_dir);
            }

            // Aperçus : uniquement le dossier des miniatures et les fichiers de la bibliothèque.
            let scope = app.asset_protocol_scope();
            scope.allow_directory(&state.thumbnails_dir, false)?;
            for v in state.db.list_videos().unwrap_or_default() {
                let _ = scope.allow_file(&v.path);
            }
            // Aperçu de l'horloge avec les polices importées.
            scope.allow_directory(&fonts_dir, false)?;

            let handle = app.handle().clone();
            let emit: wallpaper::Emit = Arc::new(move |ev: EngineEvent| {
                let res = match &ev {
                    EngineEvent::State(s) => handle.emit(EVENT_ENGINE_STATE, s),
                    EngineEvent::Error { .. } => handle.emit(EVENT_ENGINE_ERROR, &ev),
                };
                if let Err(e) = res {
                    log::warn!("émission d'événement impossible : {e}");
                }
            });
            let (opts, restore, auto, clock, hide_icons, taskbar) = {
                let s = state.settings.lock();
                (s.startup_player_options(), s.restore_last_wallpaper, s.auto.clone(), s.clock.clone(), s.hide_desktop_icons, s.taskbar)
            };
            let engine = WallpaperEngine::start(opts, emit)?;
            engine.send(Command::SetAutoPolicy(auto))?;
            engine.send(Command::SetClock(clock))?;
            engine.send(Command::SetTaskbar(taskbar))?;
            if hide_icons {
                if let Err(e) = commands::personalize::apply_desktop_icons(&state, true) {
                    log::warn!("icônes du bureau : {e}");
                }
            }

            // Migration : anciennes clés « \.DISPLAYn » → identifiants d'écran stables.
            let current = monitors::list();
            state.update_assignments(|a| {
                let old: Vec<(String, String)> = std::mem::take(a).into_iter().collect();
                for (k, p) in old {
                    let key = current.iter().find(|m| monitors::matches(m, &k)).map_or(k, |m| m.id.clone());
                    a.insert(key, p);
                }
            });

            if restore {
                for (monitor, path) in state.assignments.lock().iter() {
                    if Path::new(path).is_file() {
                        log::info!("restauration du fond {path} sur {monitor}");
                        let target = if monitor == monitors::SPAN_ID { Target::Span } else { Target::Monitor(monitor.clone()) };
                        let _ = engine.send(Command::Apply { target, path: path.into() });
                    }
                }
            }
            app.manage(parking_lot::Mutex::new(performance::PerfSampler::new()));
            app.manage(state);
            app.manage(engine);
            let downloads = commands::downloads::create_manager(app.handle())?;
            app.manage(downloads);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::engine::engine_state,
            commands::engine::list_monitors,
            commands::engine::apply_video,
            commands::engine::clear_wallpaper,
            commands::engine::set_paused,
            commands::engine::set_muted,
            commands::engine::set_volume,
            commands::engine::set_fit,
            commands::engine::set_hwdec,
            commands::engine::set_fps_limit,
            commands::engine::set_quality,
            commands::engine::set_suspended,
            commands::engine::performance_sample,
            commands::settings::update_auto_policy,
            commands::personalize::update_clock,
            commands::personalize::set_hide_desktop_icons,
            commands::personalize::set_taskbar_mode,
            commands::personalize::set_lock_screen,
            commands::personalize::refresh_lock_screen,
            commands::personalize::list_fonts,
            commands::personalize::import_font,
            commands::personalize::remove_font,
            commands::library::list_videos,
            commands::library::import_videos,
            commands::library::set_favorite,
            commands::library::rename_video,
            commands::library::remove_video,
            commands::settings::get_settings,
            commands::settings::update_settings,
            commands::settings::reset_settings,
            commands::settings::app_info,
            commands::downloads::inspect_url,
            commands::downloads::start_download,
            commands::downloads::cancel_download,
            commands::downloads::list_downloads,
            commands::downloads::clear_downloads,
            commands::downloads::analyze_url,
            commands::downloads::probe_media,
            commands::downloads::start_media_download,
            commands::downloads::media_tools_status,
            commands::downloads::update_media_tools,
            commands::updater::check_update,
            commands::updater::install_update,
        ])
        .build(tauri::generate_context!())
        .expect("erreur lors de la construction de MotionDesk");

    app.run(|app, event| {
        if let RunEvent::Exit = event {
            cleanup_before_exit(app);
            log::info!("MotionDesk fermé proprement");
        }
    });
}

/// Remet le bureau dans son état normal. Appelé à la fermeture, et juste avant l'installation
/// d'une mise à jour (l'installateur quitte le processus sans passer par `RunEvent::Exit`).
pub(crate) fn cleanup_before_exit(app: &tauri::AppHandle) {
    // Téléchargements en cours : annulés, fichiers partiels supprimés par leurs tâches.
    if let Some(d) = app.try_state::<std::sync::Arc<downloads::DownloadManager>>() {
        d.cancel_all();
    }
    // Restaure le bureau : lecteurs et fenêtres détruits, fond statique redessiné.
    if let Some(engine) = app.try_state::<WallpaperEngine>() {
        engine.shutdown();
    }
    // Icônes masquées par MotionDesk : réaffichées, le bureau redevient normal.
    if let Some(state) = app.try_state::<AppState>() {
        if state.icons_hidden_by_app.load(Ordering::Acquire) {
            let _ = crate::windows::desktop::set_desktop_icons_visible(true);
        }
    }
}
