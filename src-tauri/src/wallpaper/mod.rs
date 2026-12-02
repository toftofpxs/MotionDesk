//! Orchestrateur du fond d'écran : façade thread-safe vers le thread hôte Win32.

mod host;

use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::Arc;
use std::thread::JoinHandle;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::clock::ClockSettings;
use crate::monitors::MonitorInfo;
use crate::video::player::{FitMode, PlayerOptions, Quality};
use crate::windows::activity::Cover;
use crate::windows::taskbar::TaskbarMode;

pub use host::Emit;

#[derive(Debug, Clone)]
pub enum Target {
    /// Chaque écran reçoit son propre lecteur.
    All,
    Monitor(String),
    /// Un seul lecteur étendu sur l'ensemble des écrans.
    Span,
}

/// Règles de suspension automatique (préférences utilisateur).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AutoPolicy {
    /// Pause d'un écran masqué par une application en plein écran.
    pub pause_on_fullscreen: bool,
    /// Pause d'un écran masqué par une fenêtre agrandie (bureau non visible).
    pub pause_when_maximized: bool,
    /// Suspension complète quand un jeu est au premier plan.
    pub suspend_on_game: bool,
    pub suspend_on_lock: bool,
    pub suspend_on_battery: bool,
    /// Exécutables supplémentaires à traiter comme des jeux (ex. `javaw.exe`).
    pub game_processes: Vec<String>,
}

impl Default for AutoPolicy {
    fn default() -> Self {
        Self {
            pause_on_fullscreen: true,
            pause_when_maximized: true,
            suspend_on_game: true,
            suspend_on_lock: true,
            suspend_on_battery: false,
            game_processes: Vec::new(),
        }
    }
}

impl AutoPolicy {
    /// Le bureau doit-il être surveillé (hooks d'événements) ?
    pub fn needs_watch(&self) -> bool {
        self.pause_on_fullscreen || self.pause_when_maximized || self.suspend_on_game
    }

    /// Ce type de masquage met-il l'écran en pause ?
    pub fn pauses_for(&self, c: Cover) -> bool {
        match c {
            Cover::Fullscreen => self.pause_on_fullscreen || self.pause_when_maximized,
            Cover::Maximized => self.pause_when_maximized,
        }
    }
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
    SetAutoPolicy(AutoPolicy),
    /// Horloge dessinée sur le fond (surcouche mpv).
    SetClock(ClockSettings),
    /// Recrée les lecteurs pour qu'ils chargent les polices nouvellement importées.
    ReloadFonts,
    /// Barre des tâches : normale, masquée automatiquement ou transparente.
    SetTaskbar(TaskbarMode),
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
    /// Jeu au premier plan.
    Game,
    /// Fonctionnement sur batterie (selon les préférences).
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
    /// En pause automatique : écran masqué par une fenêtre.
    pub auto_paused: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoveredMonitor {
    pub monitor_id: String,
    pub cover: Cover,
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
    pub monitors: Vec<MonitorInfo>,
    /// Le mode étendu (un seul lecteur sur tous les écrans) est actif.
    pub span: bool,
    pub covered: Vec<CoveredMonitor>,
    /// Jeu détecté au premier plan.
    pub game: Option<String>,
    pub on_battery: bool,
    pub auto: AutoPolicy,
    /// Surveillance du bureau active.
    pub watching: bool,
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
