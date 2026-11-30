//! Orchestrateur du fond d'écran : façade thread-safe vers le thread hôte Win32.

mod host;

use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::Arc;
use std::thread::JoinHandle;

use parking_lot::Mutex;
use serde::Serialize;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::video::player::{FitMode, PlayerOptions, Quality};

pub use host::Emit;

#[derive(Debug, Clone)]
pub enum Target {
    All,
    Monitor(String),
}

#[derive(Debug)]
pub enum Command {
    Apply { target: Target, path: PathBuf },
    Clear { target: Target },
    SetPaused(bool),
    SetMuted(bool),
    SetVolume(u8),
    SetFit(FitMode),
    SetHwdec(bool),
    SetFpsLimit(Option<u32>),
    SetQuality(Quality),
    /// Suspension réelle : lecteurs détruits, ressources libérées, position mémorisée.
    Suspend(SuspendReason),
    Resume(SuspendReason),
    /// Republie l'état courant (propriétés lues sur les lecteurs).
    Refresh,
    Shutdown,
}

/// Motif de suspension. Le moteur est suspendu tant qu'au moins un motif est actif.
#[derive(Debug, Clone, Copy, Serialize, serde::Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum SuspendReason {
    /// Demandée par l'utilisateur.
    Manual,
    /// Session Windows verrouillée.
    Locked,
    /// Mise en veille du PC.
    Sleep,
    /// Jeu détecté (phase 5).
    Game,
    /// Application en plein écran (phase 5).
    Fullscreen,
    /// Fonctionnement sur batterie (phase 5).
    Battery,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum EngineStatus {
    #[default]
    Idle,
    Playing,
    Paused,
    /// Fond affecté mais lecteurs détruits (aucun décodage).
    Suspended,
    Error,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenState {
    pub monitor_id: String,
    pub path: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub decoder: Option<String>,
    /// Cadence du fichier source.
    pub source_fps: Option<f64>,
    /// Cadence réellement produite après filtrage (mesurée par mpv).
    pub render_fps: Option<f64>,
    pub dropped_frames: Option<i64>,
    pub position: Option<f64>,
    pub duration: Option<f64>,
    pub paused: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct EngineSnapshot {
    pub status: EngineStatus,
    pub topology: Option<&'static str>,
    pub muted: bool,
    pub volume: u8,
    pub fit: FitMode,
    pub hwdec: bool,
    pub fps_limit: Option<u32>,
    pub quality: Quality,
    pub suspend_reasons: Vec<SuspendReason>,
    pub last_error: Option<String>,
    pub screens: Vec<ScreenState>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum EngineEvent {
    State(EngineSnapshot),
    #[serde(rename_all = "camelCase")]
    Error { monitor_id: Option<String>, message: String },
}

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("le moteur de fond d'écran n'a pas pu démarrer : {0}")]
    Start(String),
    #[error("le moteur de fond d'écran est arrêté")]
    Stopped,
}

/// Façade clonable (via `Arc`) utilisée par les commandes Tauri.
pub struct WallpaperEngine {
    tx: mpsc::Sender<Command>,
    ctrl: isize,
    shared: Arc<Mutex<EngineSnapshot>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl WallpaperEngine {
    pub fn start(opts: PlayerOptions, emit: Emit) -> Result<Self, EngineError> {
        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let shared = Arc::new(Mutex::new(EngineSnapshot {
            muted: opts.muted,
            volume: opts.volume,
            fit: opts.fit,
            hwdec: opts.hwdec,
            fps_limit: opts.fps_limit,
            quality: opts.quality,
            ..Default::default()
        }));
        let shared2 = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("wallpaper-host".into())
            .spawn(move || host::run(rx, emit, shared2, opts, ready_tx))
            .map_err(|e| EngineError::Start(e.to_string()))?;
        let ctrl = ready_rx
            .recv()
            .map_err(|e| EngineError::Start(e.to_string()))?
            .map_err(EngineError::Start)?;
        Ok(Self { tx, ctrl, shared, thread: Mutex::new(Some(thread)) })
    }

    pub fn send(&self, cmd: Command) -> Result<(), EngineError> {
        self.tx.send(cmd).map_err(|_| EngineError::Stopped)?;
        // SAFETY: PostMessage est thread-safe ; si la fenêtre n'existe plus, l'appel échoue sans effet.
        unsafe { PostMessageW(Some(HWND(self.ctrl as *mut _)), host::WM_APP_COMMAND, WPARAM(0), LPARAM(0)) }
            .map_err(|_| EngineError::Stopped)
    }

    /// HWND de la fenêtre de contrôle (tests d'intégration : simulation de messages système).
    #[doc(hidden)]
    pub fn control_hwnd(&self) -> isize {
        self.ctrl
    }

    pub fn snapshot(&self) -> EngineSnapshot {
        self.shared.lock().clone()
    }

    /// Arrêt synchrone : détruit lecteurs et fenêtres, restaure le bureau, joint le thread.
    pub fn shutdown(&self) {
        if let Some(t) = self.thread.lock().take() {
            if self.send(Command::Shutdown).is_ok() {
                let _ = t.join();
            }
        }
    }
}

impl Drop for WallpaperEngine {
    fn drop(&mut self) {
        self.shutdown();
    }
}
