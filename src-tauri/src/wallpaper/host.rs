//! Thread hôte Win32 : possède les fenêtres de rendu et les lecteurs mpv.
//!
//! Il reçoit les commandes de l'orchestrateur via un canal + `PostMessage`, et les événements
//! système via une fenêtre top-level invisible : `TaskbarCreated` (redémarrage d'Explorer),
//! `WM_DISPLAYCHANGE`, `WM_WTSSESSION_CHANGE` (verrouillage), `WM_POWERBROADCAST` (veille).
//! Aucune surveillance active : tout est piloté par événements, plus un contrôle `IsWindow`
//! toutes les 2 s uniquement lorsqu'un fond est affiché.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;

use parking_lot::Mutex;
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{
    WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, KillTimer, PostMessageW,
    PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, SetTimer, TranslateMessage, MSG, PBT_APMRESUMEAUTOMATIC,
    PBT_APMRESUMESUSPEND, PBT_APMSUSPEND, WM_APP, WM_DISPLAYCHANGE, WM_POWERBROADCAST, WM_SETTINGCHANGE, WM_TIMER,
    WM_WTSSESSION_CHANGE, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_POPUP,
};

use super::{Command, EngineEvent, EngineSnapshot, EngineStatus, ScreenState, SuspendReason, Target};
use crate::monitors::{self, MonitorInfo};
use crate::video::player::{fps_filter, MpvPlayer, PlayerEvent, PlayerOptions};
use crate::windows::desktop::{self, DesktopLayer, Topology};
use crate::windows::render_window::RenderWindow;

pub const WM_APP_COMMAND: u32 = WM_APP + 1;
pub const WM_APP_REBUILD: u32 = WM_APP + 2;
pub const WM_APP_REFRESH: u32 = WM_APP + 3;
pub const WM_APP_FILE_LOADED: u32 = WM_APP + 4;
/// wParam = code de `SuspendReason`, lParam = 1 (suspendre) ou 0 (reprendre).
pub const WM_APP_SUSPEND: u32 = WM_APP + 5;
const HEALTH_TIMER: usize = 1;
const HEALTH_INTERVAL_MS: u32 = 2000;

const WTS_SESSION_LOCK: usize = 0x7;
const WTS_SESSION_UNLOCK: usize = 0x8;

static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

pub type Emit = Arc<dyn Fn(EngineEvent) + Send + Sync>;

fn reason_code(r: SuspendReason) -> usize {
    r as usize
}

fn reason_from_code(c: usize) -> Option<SuspendReason> {
    use SuspendReason::*;
    [Manual, Locked, Sleep, Game, Fullscreen, Battery].into_iter().find(|r| *r as usize == c)
}

/// Un écran actif. L'ordre des champs compte : le lecteur est détruit avant la fenêtre.
struct Screen {
    player: MpvPlayer,
    window: RenderWindow,
    monitor: MonitorInfo,
    path: PathBuf,
    /// Filtre vidéo actuellement appliqué (évite de réinitialiser la chaîne inutilement).
    applied_vf: String,
}

struct Host {
    ctrl: HWND,
    rx: Receiver<Command>,
    emit: Emit,
    shared: Arc<Mutex<EngineSnapshot>>,
    layer: Option<DesktopLayer>,
    /// État souhaité : vidéo par identifiant d'écran. Survit aux déconnexions/redémarrages.
    assignments: BTreeMap<String, PathBuf>,
    /// Position à reprendre par écran après une reconstruction ou une suspension.
    resume_at: BTreeMap<String, f64>,
    screens: Vec<Screen>,
    opts: PlayerOptions,
    paused: bool,
    suspend: BTreeSet<SuspendReason>,
    last_error: Option<String>,
    needs_rebuild: bool,
}

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
}

fn post(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) {
    // SAFETY: PostMessage est thread-safe ; échoue sans effet si la fenêtre n'existe plus.
    unsafe {
        let _ = PostMessageW(Some(hwnd), msg, WPARAM(wparam), LPARAM(lparam));
    }
}

/// Procédure de la fenêtre de contrôle. Elle ne touche jamais à l'état directement (elle peut être
/// appelée de façon réentrante pendant une opération) : elle poste des messages différés.
unsafe extern "system" fn ctrl_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let taskbar = TASKBAR_CREATED.load(Ordering::Relaxed);
    if (taskbar != 0 && msg == taskbar) || msg == WM_DISPLAYCHANGE {
        log::info!("événement système {msg:#x} → reconstruction");
        post(hwnd, WM_APP_REBUILD, 0, 0);
        return LRESULT(0);
    }
    match msg {
        WM_SETTINGCHANGE => post(hwnd, WM_APP_REFRESH, 0, 0),
        WM_WTSSESSION_CHANGE => match wparam.0 {
            WTS_SESSION_LOCK => post(hwnd, WM_APP_SUSPEND, reason_code(SuspendReason::Locked), 1),
            WTS_SESSION_UNLOCK => post(hwnd, WM_APP_SUSPEND, reason_code(SuspendReason::Locked), 0),
            _ => {}
        },
        WM_POWERBROADCAST => {
            match wparam.0 as u32 {
                PBT_APMSUSPEND => {
                    // La veille est imminente : on libère tout de suite, de façon synchrone.
                    log::info!("mise en veille");
                    post(hwnd, WM_APP_SUSPEND, reason_code(SuspendReason::Sleep), 1);
                }
                PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => {
                    post(hwnd, WM_APP_SUSPEND, reason_code(SuspendReason::Sleep), 0)
                }
                _ => {}
            }
            return LRESULT(1);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn create_control_window() -> windows::core::Result<HWND> {
    // SAFETY: enregistrement d'une classe locale et création d'une fenêtre jamais affichée.
    unsafe {
        let hinstance = GetModuleHandleW(None)?;
        let class = w!("MotionDeskControl");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(ctrl_wndproc),
            hInstance: hinstance.into(),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);
        // Top-level (et non HWND_MESSAGE) pour recevoir les diffusions système.
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class,
            w!("MotionDesk Control"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
    }
}

/// Point d'entrée du thread. `ready` reçoit le HWND de contrôle (ou une erreur).
pub fn run(
    rx: Receiver<Command>,
    emit: Emit,
    shared: Arc<Mutex<EngineSnapshot>>,
    opts: PlayerOptions,
    ready: std::sync::mpsc::Sender<Result<isize, String>>,
) {
    let ctrl = match create_control_window() {
        Ok(h) => h,
        Err(e) => {
            let _ = ready.send(Err(format!("fenêtre de contrôle : {e}")));
            return;
        }
    };
    // SAFETY: notifications de session pour notre fenêtre ; désinscription à la fin du thread.
    let wts = unsafe { WTSRegisterSessionNotification(ctrl, NOTIFY_FOR_THIS_SESSION) }.is_ok();
    if !wts {
        log::warn!("notifications de verrouillage indisponibles");
    }
    HOST.with(|h| {
        *h.borrow_mut() = Some(Host {
            ctrl,
            rx,
            emit,
            shared,
            layer: None,
            assignments: BTreeMap::new(),
            resume_at: BTreeMap::new(),
            screens: Vec::new(),
            opts,
            paused: false,
            suspend: BTreeSet::new(),
            last_error: None,
            needs_rebuild: false,
        })
    });
    // SAFETY: timer attaché à notre fenêtre.
    unsafe { SetTimer(Some(ctrl), HEALTH_TIMER, HEALTH_INTERVAL_MS, None) };
    let _ = ready.send(Ok(ctrl.0 as isize));

    let mut msg = MSG::default();
    // SAFETY: boucle de messages standard du thread propriétaire des fenêtres.
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.hwnd == ctrl {
                let handled = match msg.message {
                    WM_APP_COMMAND => {
                        if with_host(|h| h.drain_commands()) {
                            let _ = KillTimer(Some(ctrl), HEALTH_TIMER);
                            if wts {
                                let _ = WTSUnRegisterSessionNotification(ctrl);
                            }
                            let _ = DestroyWindow(ctrl);
                            PostQuitMessage(0);
                        }
                        true
                    }
                    WM_APP_REBUILD => {
                        with_host(|h| h.rebuild("événement système"));
                        true
                    }
                    WM_APP_REFRESH => {
                        with_host(|h| h.publish());
                        true
                    }
                    WM_APP_FILE_LOADED => {
                        with_host(|h| {
                            h.apply_fps_limits();
                            h.publish();
                        });
                        true
                    }
                    WM_APP_SUSPEND => {
                        if let Some(r) = reason_from_code(msg.wParam.0) {
                            with_host(|h| h.set_suspended(r, msg.lParam.0 != 0));
                        }
                        true
                    }
                    WM_TIMER if msg.wParam.0 == HEALTH_TIMER => {
                        with_host(|h| h.health_check());
                        true
                    }
                    _ => false,
                };
                if handled {
                    continue;
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    HOST.with(|h| h.borrow_mut().take());
    log::info!("thread hôte du fond d'écran terminé");
}

fn with_host<R: Default>(f: impl FnOnce(&mut Host) -> R) -> R {
    HOST.with(|h| h.borrow_mut().as_mut().map(f).unwrap_or_default())
}

impl Host {
    /// Traite les commandes en attente. Renvoie `true` si l'arrêt est demandé.
    fn drain_commands(&mut self) -> bool {
        while let Ok(cmd) = self.rx.try_recv() {
            match cmd {
                Command::Apply { target, path } => {
                    for id in self.resolve(&target) {
                        // Nouvelle vidéo : on repart du début.
                        self.resume_at.remove(&id);
                        self.assignments.insert(id, path.clone());
                    }
                    self.paused = false;
                    // Choisir un fond est une action explicite : elle lève la suspension manuelle.
                    self.suspend.remove(&SuspendReason::Manual);
                    self.rebuild("application d'un fond");
                }
                Command::Clear { target } => {
                    for id in self.resolve(&target) {
                        self.assignments.remove(&id);
                        self.resume_at.remove(&id);
                    }
                    self.rebuild("retrait d'un fond");
                }
                Command::SetPaused(p) => {
                    self.paused = p;
                    for s in &self.screens {
                        let _ = s.player.set_paused(p);
                    }
                }
                Command::SetMuted(m) => {
                    self.opts.muted = m;
                    for s in &self.screens {
                        let _ = s.player.set_muted(m);
                    }
                }
                Command::SetVolume(v) => {
                    self.opts.volume = v.min(100);
                    for s in &self.screens {
                        let _ = s.player.set_volume(self.opts.volume);
                    }
                }
                Command::SetFit(f) => {
                    self.opts.fit = f;
                    for s in &self.screens {
                        let _ = s.player.set_fit(f);
                    }
                }
                Command::SetHwdec(on) => {
                    self.opts.hwdec = on;
                    for s in &self.screens {
                        if let Err(e) = s.player.set_hwdec(on) {
                            self.report(Some(&s.monitor.id), e.to_string());
                        }
                    }
                }
                Command::SetFpsLimit(limit) => {
                    self.opts.fps_limit = limit;
                    self.apply_fps_limits();
                }
                Command::SetQuality(q) => {
                    if self.opts.quality != q {
                        self.opts.quality = q;
                        // Les profils mpv ne s'appliquent qu'à la création : on recrée les lecteurs.
                        self.rebuild("changement de qualité");
                    }
                }
                Command::Suspend(r) => self.set_suspended(r, true),
                Command::Resume(r) => self.set_suspended(r, false),
                Command::Refresh => {}
                Command::Shutdown => {
                    self.assignments.clear();
                    self.teardown();
                    self.publish();
                    return true;
                }
            }
            self.publish();
        }
        false
    }

    fn report(&self, monitor_id: Option<&str>, message: String) {
        log::error!("{monitor_id:?} : {message}");
        (self.emit)(EngineEvent::Error { monitor_id: monitor_id.map(str::to_string), message });
    }

    fn resolve(&self, target: &Target) -> Vec<String> {
        match target {
            Target::All => monitors::list().into_iter().map(|m| m.id).collect(),
            Target::Monitor(id) => vec![id.clone()],
        }
    }

    fn set_suspended(&mut self, reason: SuspendReason, on: bool) {
        let changed = if on { self.suspend.insert(reason) } else { self.suspend.remove(&reason) };
        if !changed {
            return;
        }
        log::info!("{} : {reason:?} (motifs actifs : {:?})", if on { "suspension" } else { "levée" }, self.suspend);
        let should_run = self.suspend.is_empty();
        let running = !self.screens.is_empty();
        if should_run != running {
            self.rebuild(if on { "suspension" } else { "reprise" });
        } else {
            self.publish();
        }
    }

    /// Mémorise la position de chaque lecteur, puis détruit lecteurs et fenêtres.
    /// La position n'est conservée que si l'écran doit reprendre la même vidéo.
    fn release_screens(&mut self) {
        for s in &self.screens {
            if self.assignments.get(&s.monitor.id) != Some(&s.path) {
                continue;
            }
            if let Some(p) = s.player.position() {
                self.resume_at.insert(s.monitor.id.clone(), p);
            }
        }
        self.screens.clear();
    }

    /// Détruit tous les lecteurs puis toutes les fenêtres et restaure le fond statique.
    fn teardown(&mut self) {
        let had_screens = !self.screens.is_empty();
        self.release_screens();
        if had_screens {
            desktop::refresh_static_wallpaper();
        }
    }

    /// Reconstruit l'ensemble des écrans à partir de l'état souhaité, en conservant la position.
    fn rebuild(&mut self, reason: &str) {
        let had_screens = !self.screens.is_empty();
        self.release_screens();
        self.needs_rebuild = false;
        self.last_error = None;

        if self.assignments.is_empty() || !self.suspend.is_empty() {
            // Rien à afficher, ou suspendu : aucun lecteur ne tourne, le fond statique est visible.
            if had_screens {
                desktop::refresh_static_wallpaper();
            }
            if self.assignments.is_empty() {
                self.layer = None;
            }
            self.publish();
            return;
        }
        log::info!("reconstruction ({reason}) : {} affectation(s)", self.assignments.len());

        let layer = match desktop::locate() {
            Ok(l) => l,
            Err(e) => {
                log::warn!("bureau indisponible : {e}");
                self.last_error = Some(e.to_string());
                self.needs_rebuild = true; // nouvelle tentative au prochain contrôle de santé
                self.publish();
                return;
            }
        };
        log::info!("couche de bureau : {:?} parent={:?}", layer.topology, layer.parent);
        self.layer = Some(layer);

        for monitor in monitors::list() {
            let Some(path) = self.assignments.get(&monitor.id).cloned() else { continue };
            let start = self.resume_at.remove(&monitor.id);
            match self.create_screen(&layer, monitor.clone(), path, start) {
                Ok(s) => self.screens.push(s),
                Err(e) => {
                    self.last_error = Some(e.clone());
                    self.report(Some(&monitor.id), e);
                }
            }
        }
        self.publish();
    }

    fn create_screen(
        &self,
        layer: &DesktopLayer,
        monitor: MonitorInfo,
        path: PathBuf,
        start: Option<f64>,
    ) -> Result<Screen, String> {
        if !path.is_file() {
            return Err(format!("fichier introuvable : {}", path.display()));
        }
        let window = RenderWindow::create(layer, monitor.rect.to_win()).map_err(|e| format!("fenêtre de rendu : {e}"))?;
        let emit = Arc::clone(&self.emit);
        let ctrl = self.ctrl.0 as isize;
        let mid = monitor.id.clone();
        let player = MpvPlayer::new(window.hwnd.0 as isize, &self.opts, move |ev| {
            let ctrl = HWND(ctrl as *mut _);
            match ev {
                PlayerEvent::FileLoaded => post(ctrl, WM_APP_FILE_LOADED, 0, 0),
                PlayerEvent::PropertyChanged => post(ctrl, WM_APP_REFRESH, 0, 0),
                PlayerEvent::Error(message) => {
                    log::error!("lecture {mid} : {message}");
                    emit(EngineEvent::Error { monitor_id: Some(mid.clone()), message });
                }
                PlayerEvent::Shutdown => {}
            }
        })
        .map_err(|e| e.to_string())?;
        if self.paused {
            player.set_paused(true).map_err(|e| e.to_string())?;
        }
        player.load(&path, start).map_err(|e| e.to_string())?;
        Ok(Screen { player, window, monitor, path, applied_vf: String::new() })
    }

    /// Applique la limite de cadence à chaque lecteur selon la cadence de sa source.
    fn apply_fps_limits(&mut self) {
        let limit = self.opts.fps_limit;
        let mut errors = Vec::new();
        for s in &mut self.screens {
            let vf = fps_filter(limit, s.player.get_f64("container-fps"));
            if vf != s.applied_vf {
                match s.player.set_vf(&vf) {
                    Ok(()) => s.applied_vf = vf,
                    Err(e) => errors.push((s.monitor.id.clone(), e.to_string())),
                }
            }
        }
        for (id, e) in errors {
            self.report(Some(&id), format!("limite de cadence : {e}"));
        }
    }

    /// Vérification peu coûteuse : la couche du bureau et nos fenêtres existent-elles encore ?
    fn health_check(&mut self) {
        if self.assignments.is_empty() || !self.suspend.is_empty() {
            return;
        }
        let broken = self.needs_rebuild
            || self.layer.map(|l| !l.is_alive()).unwrap_or(true)
            || self.screens.iter().any(|s| !s.window.is_alive());
        if broken {
            self.rebuild("couche de bureau perdue");
        }
    }

    fn snapshot(&self) -> EngineSnapshot {
        let status = if !self.assignments.is_empty() && !self.suspend.is_empty() {
            EngineStatus::Suspended
        } else if !self.screens.is_empty() {
            if self.paused {
                EngineStatus::Paused
            } else {
                EngineStatus::Playing
            }
        } else if self.last_error.is_some() {
            EngineStatus::Error
        } else {
            EngineStatus::Idle
        };
        EngineSnapshot {
            status,
            topology: self.layer.map(|l| match l.topology {
                Topology::Legacy => "workerw",
                Topology::Progman => "progman",
            }),
            muted: self.opts.muted,
            volume: self.opts.volume,
            fit: self.opts.fit,
            hwdec: self.opts.hwdec,
            fps_limit: self.opts.fps_limit,
            quality: self.opts.quality,
            suspend_reasons: self.suspend.iter().copied().collect(),
            last_error: self.last_error.clone(),
            screens: self
                .screens
                .iter()
                .map(|s| ScreenState {
                    monitor_id: s.monitor.id.clone(),
                    path: s.path.display().to_string(),
                    width: s.player.get_i64("width").map(|v| v as u32),
                    height: s.player.get_i64("height").map(|v| v as u32),
                    decoder: s.player.get_string("hwdec-current").filter(|v| !v.is_empty() && v != "no"),
                    source_fps: s.player.get_f64("container-fps"),
                    render_fps: s.player.get_f64("estimated-vf-fps"),
                    dropped_frames: s.player.dropped_frames(),
                    position: s.player.position(),
                    duration: s.player.get_f64("duration"),
                    paused: s.player.get_flag("pause").unwrap_or(self.paused),
                    error: None,
                })
                .collect(),
        }
    }

    fn publish(&mut self) {
        let snap = self.snapshot();
        *self.shared.lock() = snap.clone();
        (self.emit)(EngineEvent::State(snap));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suspend_reason_codes_roundtrip() {
        use SuspendReason::*;
        for r in [Manual, Locked, Sleep, Game, Fullscreen, Battery] {
            assert_eq!(reason_from_code(reason_code(r)), Some(r));
        }
        assert_eq!(reason_from_code(999), None);
    }
}
