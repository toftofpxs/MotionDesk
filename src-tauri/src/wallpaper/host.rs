//! Thread hôte Win32 : possède les fenêtres de rendu et les lecteurs mpv.
//!
//! Il reçoit les commandes de l'orchestrateur via un canal + `PostMessage`, et les événements
//! système via une fenêtre top-level invisible : `TaskbarCreated` (redémarrage d'Explorer),
//! `WM_DISPLAYCHANGE`, `WM_WTSSESSION_CHANGE` (verrouillage), `WM_POWERBROADCAST` (veille,
//! secteur/batterie). L'activité des fenêtres (masquage, jeu) arrive par des hooks WinEvent
//! installés uniquement lorsqu'un fond est affecté. Aucune surveillance active.
//!
//! Deux niveaux d'économie :
//! * **pause** d'un écran masqué par une fenêtre : mpv ne décode plus, reprise instantanée ;
//! * **suspension** (jeu, verrouillage, veille, batterie, manuelle) : lecteurs et fenêtres
//!   détruits, ressources libérées, position mémorisée.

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
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::RemoteDesktop::{
    WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, KillTimer, PostMessageW,
    PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, SetTimer, TranslateMessage, MSG, PBT_APMPOWERSTATUSCHANGE,
    PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND, WM_APP, WM_DISPLAYCHANGE, WM_POWERBROADCAST,
    WM_SETTINGCHANGE, WM_TIMER, WM_WTSSESSION_CHANGE, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_POPUP,
};

use super::{
    AutoPolicy, Command, CoveredMonitor, EngineEvent, EngineSnapshot, EngineStatus, ScreenState, SuspendReason, Target,
};
use crate::clock::{self, ClockScreens, ClockSettings, FontMetrics, LocalTime};
use crate::monitors::{self, MonitorInfo, Rect, SPAN_ID};
use crate::video::player::{fps_filter, MpvPlayer, PlayerEvent, PlayerOptions};
use crate::windows::activity::{self, Cover, Hooks};
use crate::windows::desktop::{self, DesktopLayer, Topology};
use crate::windows::render_window::RenderWindow;
use crate::windows::taskbar::{self, TaskbarMode};

pub const WM_APP_COMMAND: u32 = WM_APP + 1;
pub const WM_APP_REBUILD: u32 = WM_APP + 2;
pub const WM_APP_REFRESH: u32 = WM_APP + 3;
pub const WM_APP_FILE_LOADED: u32 = WM_APP + 4;
/// wParam = code de `SuspendReason`, lParam = 1 (suspendre) ou 0 (reprendre).
pub const WM_APP_SUSPEND: u32 = WM_APP + 5;
pub const WM_APP_POWER: u32 = WM_APP + 6;
const HEALTH_TIMER: usize = 1;
/// Minuteur de regroupement des événements d'activité (réarmé par les hooks).
pub const ACTIVITY_TIMER: usize = 2;
const HEALTH_INTERVAL_MS: u32 = 2000;
/// Mise à jour de l'horloge (le texte n'est renvoyé à mpv que s'il a changé).
const CLOCK_TIMER: usize = 3;
const CLOCK_INTERVAL_MS: u32 = 1000;

const WTS_SESSION_LOCK: usize = 0x7;
const WTS_SESSION_UNLOCK: usize = 0x8;

static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

pub type Emit = Arc<dyn Fn(EngineEvent) + Send + Sync>;

const REASONS: [SuspendReason; 5] =
    [SuspendReason::Manual, SuspendReason::Locked, SuspendReason::Sleep, SuspendReason::Game, SuspendReason::Battery];

fn reason_code(r: SuspendReason) -> usize {
    r as usize
}

fn reason_from_code(c: usize) -> Option<SuspendReason> {
    REASONS.into_iter().find(|r| *r as usize == c)
}

/// Un écran actif (ou l'écran virtuel étendu). Le lecteur est détruit avant la fenêtre.
struct Screen {
    player: MpvPlayer,
    window: RenderWindow,
    monitor: MonitorInfo,
    path: PathBuf,
    applied_vf: String,
    /// État de pause actuellement appliqué au lecteur.
    pause_applied: bool,
    auto_paused: bool,
    /// Dernière surcouche d'horloge envoyée au lecteur.
    clock_shown: Option<String>,
}

struct Host {
    ctrl: HWND,
    rx: Receiver<Command>,
    emit: Emit,
    shared: Arc<Mutex<EngineSnapshot>>,
    layer: Option<DesktopLayer>,
    monitors: Vec<MonitorInfo>,
    /// État souhaité : vidéo par clé d'écran (identifiant stable, ancien nom GDI ou `span`).
    assignments: BTreeMap<String, PathBuf>,
    /// Position à reprendre par écran après une reconstruction ou une suspension.
    resume_at: BTreeMap<String, f64>,
    screens: Vec<Screen>,
    opts: PlayerOptions,
    paused: bool,
    suspend: BTreeSet<SuspendReason>,
    policy: AutoPolicy,
    covered: BTreeMap<String, Cover>,
    game: Option<String>,
    on_battery: bool,
    hooks: Option<Hooks>,
    last_error: Option<String>,
    needs_rebuild: bool,
    clock: ClockSettings,
    /// Métriques verticales de la police de l'horloge (mesurées à chaque changement).
    clock_metrics: FontMetrics,
    clock_timer: bool,
    taskbar: TaskbarMode,
    /// Le masquage automatique a été activé par MotionDesk (à désactiver à la fermeture).
    autohide_by_app: bool,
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
                    log::info!("mise en veille");
                    post(hwnd, WM_APP_SUSPEND, reason_code(SuspendReason::Sleep), 1);
                }
                PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => {
                    post(hwnd, WM_APP_SUSPEND, reason_code(SuspendReason::Sleep), 0)
                }
                PBT_APMPOWERSTATUSCHANGE => post(hwnd, WM_APP_POWER, 0, 0),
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

fn on_battery_now() -> bool {
    let mut s = SYSTEM_POWER_STATUS::default();
    // SAFETY: structure locale.
    unsafe { GetSystemPowerStatus(&mut s) }.is_ok() && s.ACLineStatus == 0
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
            monitors: monitors::list(),
            assignments: BTreeMap::new(),
            resume_at: BTreeMap::new(),
            screens: Vec::new(),
            opts,
            paused: false,
            suspend: BTreeSet::new(),
            policy: AutoPolicy::default(),
            covered: BTreeMap::new(),
            game: None,
            on_battery: on_battery_now(),
            hooks: None,
            last_error: None,
            needs_rebuild: false,
            clock: ClockSettings::default(),
            clock_metrics: FontMetrics::default(),
            clock_timer: false,
            taskbar: TaskbarMode::Normal,
            autohide_by_app: false,
        })
    });
    // SAFETY: timer attaché à notre fenêtre.
    unsafe { SetTimer(Some(ctrl), HEALTH_TIMER, HEALTH_INTERVAL_MS, None) };
    let _ = ready.send(Ok(ctrl.0 as isize));

    let mut msg = MSG::default();
    // SAFETY: boucle de messages standard du thread propriétaire des fenêtres et des hooks.
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.hwnd == ctrl {
                let handled = match msg.message {
                    WM_APP_COMMAND => {
                        if with_host(|h| h.drain_commands()) {
                            let _ = KillTimer(Some(ctrl), HEALTH_TIMER);
                            let _ = KillTimer(Some(ctrl), ACTIVITY_TIMER);
                            let _ = KillTimer(Some(ctrl), CLOCK_TIMER);
                            if wts {
                                let _ = WTSUnRegisterSessionNotification(ctrl);
                            }
                            let _ = DestroyWindow(ctrl);
                            PostQuitMessage(0);
                        }
                        true
                    }
                    WM_APP_REBUILD => {
                        with_host(|h| {
                            // Explorer redémarré ou écrans modifiés : la barre a perdu son style.
                            h.maintain_taskbar();
                            h.monitors = monitors::list();
                            h.rebuild("événement système");
                        });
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
                            with_host(|h| h.system_suspend(r, msg.lParam.0 != 0));
                        }
                        true
                    }
                    WM_APP_POWER => {
                        with_host(|h| h.update_power());
                        true
                    }
                    WM_TIMER if msg.wParam.0 == ACTIVITY_TIMER => {
                        let _ = KillTimer(Some(ctrl), ACTIVITY_TIMER);
                        with_host(|h| h.evaluate_activity());
                        true
                    }
                    WM_TIMER if msg.wParam.0 == CLOCK_TIMER => {
                        with_host(|h| h.update_clock(false));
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
                    match target {
                        Target::Span => {
                            // Un seul lecteur pour tous les écrans : remplace les fonds par écran.
                            self.assignments.clear();
                            self.resume_at.clear();
                            self.assignments.insert(SPAN_ID.into(), path);
                        }
                        t => {
                            self.assignments.remove(SPAN_ID);
                            self.resume_at.remove(SPAN_ID);
                            for id in self.resolve(&t) {
                                self.remove_keys_for(&id);
                                self.resume_at.remove(&id);
                                self.assignments.insert(id, path.clone());
                            }
                        }
                    }
                    self.paused = false;
                    self.suspend.remove(&SuspendReason::Manual);
                    self.rebuild("application d'un fond");
                }
                Command::Clear { target } => {
                    match target {
                        Target::All => {
                            self.assignments.clear();
                            self.resume_at.clear();
                        }
                        Target::Span => {
                            self.assignments.remove(SPAN_ID);
                            self.resume_at.remove(SPAN_ID);
                        }
                        Target::Monitor(id) => {
                            self.remove_keys_for(&id);
                            self.resume_at.remove(&id);
                        }
                    }
                    self.rebuild("retrait d'un fond");
                }
                Command::SetPaused(p) => {
                    self.paused = p;
                    self.apply_pause_state();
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
                Command::SetAutoPolicy(p) => {
                    self.policy = p;
                    if !self.policy.suspend_on_lock {
                        self.suspend.remove(&SuspendReason::Locked);
                    }
                    self.update_power();
                    self.update_watch();
                    self.evaluate_activity();
                }
                Command::SetClock(c) => {
                    let font_changed = c.font != self.clock.font;
                    self.clock_metrics = clock::fonts::font_metrics(&c.font);
                    if font_changed {
                        log::info!("police de l'horloge « {} » : {:?}", c.font, self.clock_metrics);
                    }
                    self.clock = c;
                    self.refresh_clock(true);
                }
                Command::SetTaskbar(mode) => self.set_taskbar(mode),
                Command::ReloadFonts => {
                    if !self.screens.is_empty() {
                        self.rebuild("nouvelles polices");
                    }
                }
                Command::Suspend(r) => self.set_suspended(r, true),
                Command::Resume(r) => self.set_suspended(r, false),
                Command::Refresh => {}
                Command::Shutdown => {
                    self.set_taskbar(TaskbarMode::Normal);
                    self.assignments.clear();
                    self.hooks = None;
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
            Target::All => self.monitors.iter().map(|m| m.id.clone()).collect(),
            Target::Monitor(id) => vec![self.monitors.iter().find(|m| monitors::matches(m, id)).map_or(id.clone(), |m| m.id.clone())],
            Target::Span => vec![SPAN_ID.into()],
        }
    }

    /// Retire toutes les clés désignant le même écran (identifiant stable ou ancien nom GDI).
    fn remove_keys_for(&mut self, id: &str) {
        let mon = self.monitors.iter().find(|m| monitors::matches(m, id)).cloned();
        self.assignments.retain(|k, _| k != id && !mon.as_ref().is_some_and(|m| monitors::matches(m, k)));
    }

    /// Suspension d'origine système : respecte les préférences (verrouillage).
    fn system_suspend(&mut self, reason: SuspendReason, on: bool) {
        if on && reason == SuspendReason::Locked && !self.policy.suspend_on_lock {
            return;
        }
        self.set_suspended(reason, on);
    }

    fn set_suspended(&mut self, reason: SuspendReason, on: bool) {
        let changed = if on { self.suspend.insert(reason) } else { self.suspend.remove(&reason) };
        if !changed {
            return;
        }
        log::info!("{} : {reason:?} (motifs actifs : {:?})", if on { "suspension" } else { "levée" }, self.suspend);
        let should_run = self.suspend.is_empty() && !self.assignments.is_empty();
        let running = !self.screens.is_empty();
        if should_run != running {
            self.rebuild(if on { "suspension" } else { "reprise" });
        } else {
            self.publish();
        }
    }

    fn update_power(&mut self) {
        self.on_battery = on_battery_now();
        let want = self.on_battery && self.policy.suspend_on_battery;
        self.set_suspended(SuspendReason::Battery, want);
    }

    /// Installe les hooks uniquement si un fond est affecté et qu'une règle les exige.
    fn update_watch(&mut self) {
        let want = !self.assignments.is_empty() && self.policy.needs_watch();
        match (want, self.hooks.is_some()) {
            (true, false) => self.hooks = Some(Hooks::install(self.ctrl, ACTIVITY_TIMER)),
            (false, true) => {
                self.hooks = None;
                self.covered.clear();
                self.game = None;
                self.suspend.remove(&SuspendReason::Game);
            }
            _ => {}
        }
    }

    /// Analyse le bureau après une rafale d'événements : écrans masqués et jeu au premier plan.
    fn evaluate_activity(&mut self) {
        self.maintain_taskbar();
        if self.hooks.is_none() {
            return;
        }
        let act = activity::scan(&self.monitors, &self.policy.game_processes, self.policy.suspend_on_game);
        let covered: BTreeMap<String, Cover> =
            act.covered.into_iter().filter(|(_, c)| self.policy.pauses_for(*c)).collect();
        let game = act.game.filter(|_| self.policy.suspend_on_game);
        let changed = covered != self.covered || game != self.game;
        if game != self.game {
            log::info!("jeu au premier plan : {game:?}");
        }
        self.covered = covered;
        self.game = game;
        self.set_suspended(SuspendReason::Game, self.game.is_some());
        self.apply_pause_state();
        if changed {
            self.publish();
        }
    }

    fn screen_covered(&self, monitor_id: &str) -> bool {
        if monitor_id == SPAN_ID {
            !self.monitors.is_empty() && self.monitors.iter().all(|m| self.covered.contains_key(&m.id))
        } else {
            self.covered.contains_key(monitor_id)
        }
    }

    /// Pause effective = pause demandée par l'utilisateur ou écran masqué.
    fn apply_pause_state(&mut self) {
        let user = self.paused;
        let flags: Vec<bool> = self.screens.iter().map(|s| self.screen_covered(&s.monitor.id)).collect();
        for (s, covered) in self.screens.iter_mut().zip(flags) {
            s.auto_paused = covered && !user;
            let want = user || covered;
            if want != s.pause_applied && s.player.set_paused(want).is_ok() {
                s.pause_applied = want;
                log::info!("écran {} : {}", s.monitor.name, if want { "pause" } else { "lecture" });
            }
        }
    }

    /// Mémorise la position de chaque lecteur, puis détruit lecteurs et fenêtres.
    /// La position n'est conservée que si l'écran doit reprendre la même vidéo.
    fn release_screens(&mut self) {
        for s in &self.screens {
            let same = self.assignment_for(&s.monitor).is_some_and(|(_, p)| p == s.path);
            if !same {
                continue;
            }
            if let Some(p) = s.player.position() {
                self.resume_at.insert(s.monitor.id.clone(), p);
            }
        }
        self.screens.clear();
    }

    fn assignment_for(&self, m: &MonitorInfo) -> Option<(String, PathBuf)> {
        if m.id == SPAN_ID {
            return self.assignments.get(SPAN_ID).map(|p| (SPAN_ID.to_string(), p.clone()));
        }
        self.assignments.iter().find(|(k, _)| monitors::matches(m, k)).map(|(k, p)| (k.clone(), p.clone()))
    }

    /// Détruit tous les lecteurs puis toutes les fenêtres et restaure le fond statique.
    fn teardown(&mut self) {
        let had_screens = !self.screens.is_empty();
        self.release_screens();
        if had_screens {
            desktop::refresh_static_wallpaper();
        }
    }

    /// Écrans à créer selon l'état souhaité : l'écran virtuel étendu, ou un par écran affecté.
    fn targets(&self) -> Vec<(MonitorInfo, PathBuf)> {
        if let Some(p) = self.assignments.get(SPAN_ID) {
            return monitors::span(&self.monitors).map(|m| vec![(m, p.clone())]).unwrap_or_default();
        }
        self.monitors.iter().filter_map(|m| self.assignment_for(m).map(|(_, p)| (m.clone(), p))).collect()
    }

    /// Reconstruit l'ensemble des écrans à partir de l'état souhaité, en conservant la position.
    fn rebuild(&mut self, reason: &str) {
        let had_screens = !self.screens.is_empty();
        self.release_screens();
        self.needs_rebuild = false;
        self.last_error = None;
        self.update_watch();

        if self.assignments.is_empty() || !self.suspend.is_empty() {
            // Rien à afficher, ou suspendu : aucun lecteur ne tourne, le fond statique est visible.
            if had_screens {
                desktop::refresh_static_wallpaper();
            }
            if self.assignments.is_empty() {
                self.layer = None;
            }
            self.refresh_clock(true);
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

        for (monitor, path) in self.targets() {
            let start = self.resume_at.remove(&monitor.id);
            match self.create_screen(&layer, monitor.clone(), path, start) {
                Ok(s) => self.screens.push(s),
                Err(e) => {
                    self.last_error = Some(e.clone());
                    self.report(Some(&monitor.id), e);
                }
            }
        }
        if had_screens && self.screens.is_empty() {
            desktop::refresh_static_wallpaper();
        }
        // État d'activité à jour pour les nouveaux lecteurs (sans attendre un événement).
        self.evaluate_activity();
        self.apply_pause_state();
        self.refresh_clock(true);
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
        // Démarre directement en pause si l'utilisateur l'a demandé ou si l'écran est masqué.
        let covered = self.screen_covered(&monitor.id);
        let pause = self.paused || covered;
        if pause {
            player.set_paused(true).map_err(|e| e.to_string())?;
        }
        player.load(&path, start).map_err(|e| e.to_string())?;
        Ok(Screen {
            player,
            window,
            monitor,
            path,
            applied_vf: String::new(),
            pause_applied: pause,
            auto_paused: covered && !self.paused,
            clock_shown: None,
        })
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
        self.maintain_taskbar();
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

    /// Applique le mode de la barre des tâches. Le masquage automatique n'est désactivé que si
    /// c'est MotionDesk qui l'avait activé (le choix de l'utilisateur dans Windows est respecté).
    fn set_taskbar(&mut self, mode: TaskbarMode) {
        let prev = self.taskbar;
        self.taskbar = mode;
        if mode == TaskbarMode::AutoHide {
            if !taskbar::autohide_enabled() {
                taskbar::set_autohide(true);
                self.autohide_by_app = true;
            }
        } else if self.autohide_by_app {
            taskbar::set_autohide(false);
            self.autohide_by_app = false;
        }
        if mode == TaskbarMode::Transparent {
            let n = taskbar::set_transparent(true);
            log::info!("barre des tâches transparente ({n} barre(s))");
        } else if prev == TaskbarMode::Transparent {
            taskbar::set_transparent(false);
        }
    }

    /// Réapplique la transparence, qu'Explorer réinitialise régulièrement (appel peu coûteux).
    fn maintain_taskbar(&self) {
        if self.taskbar == TaskbarMode::Transparent {
            taskbar::set_transparent(true);
        }
    }

    /// Arme ou arrête le minuteur de l'horloge, puis redessine (`force` : même texte renvoyé).
    fn refresh_clock(&mut self, force: bool) {
        let want = self.clock.has_content() && !self.screens.is_empty();
        if want != self.clock_timer {
            // SAFETY: minuteur attaché à notre fenêtre de contrôle.
            unsafe {
                if want {
                    SetTimer(Some(self.ctrl), CLOCK_TIMER, CLOCK_INTERVAL_MS, None);
                } else {
                    let _ = KillTimer(Some(self.ctrl), CLOCK_TIMER);
                }
            }
            self.clock_timer = want;
        }
        self.update_clock(force);
    }

    /// Envoie le texte de l'horloge aux lecteurs dont l'affichage a changé.
    fn update_clock(&mut self, force: bool) {
        let t = LocalTime::now();
        let (clock, monitors, metrics) = (&self.clock, &self.monitors, self.clock_metrics);
        for s in &mut self.screens {
            let events: Vec<String> = clock_regions(clock, monitors, &s.monitor)
                .into_iter()
                .filter_map(|r| clock::ass_event(clock, &t, r, metrics))
                .collect();
            let data = (!events.is_empty()).then(|| events.join("\n"));
            if !force && data == s.clock_shown {
                continue;
            }
            match s.player.set_overlay(data.as_deref(), s.monitor.rect.width, s.monitor.rect.height) {
                Ok(()) => s.clock_shown = data,
                Err(e) => log::warn!("horloge sur {} : {e}", s.monitor.name),
            }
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
                    render_fps: if s.pause_applied { Some(0.0) } else { s.player.get_f64("estimated-vf-fps") },
                    dropped_frames: s.player.dropped_frames(),
                    position: s.player.position(),
                    duration: s.player.get_f64("duration"),
                    paused: s.player.get_flag("pause").unwrap_or(s.pause_applied),
                    auto_paused: s.auto_paused,
                    error: None,
                })
                .collect(),
            monitors: self.monitors.clone(),
            span: self.assignments.contains_key(SPAN_ID),
            covered: self
                .covered
                .iter()
                .map(|(id, c)| CoveredMonitor { monitor_id: id.clone(), cover: *c })
                .collect(),
            game: self.game.clone(),
            on_battery: self.on_battery,
            auto: self.policy.clone(),
            watching: self.hooks.is_some(),
        }
    }

    fn publish(&mut self) {
        let snap = self.snapshot();
        *self.shared.lock() = snap.clone();
        (self.emit)(EngineEvent::State(snap));
    }
}

/// Zones (repère de la fenêtre de rendu) où dessiner l'horloge pour l'écran `screen`.
/// En mode étendu, une zone par écran physique concerné.
fn clock_regions(clock: &ClockSettings, monitors: &[MonitorInfo], screen: &MonitorInfo) -> Vec<Rect> {
    let wanted = |m: &MonitorInfo| clock.screens == ClockScreens::All || m.primary;
    if screen.id == SPAN_ID {
        return monitors
            .iter()
            .filter(|m| wanted(m))
            .map(|m| Rect { x: m.rect.x - screen.rect.x, y: m.rect.y - screen.rect.y, ..m.rect })
            .collect();
    }
    if wanted(screen) {
        vec![Rect { x: 0, y: 0, ..screen.rect }]
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mon(id: &str, x: i32, primary: bool) -> MonitorInfo {
        let rect = Rect { x, y: 0, width: 1920, height: 1080 };
        MonitorInfo {
            id: id.into(),
            device: id.into(),
            name: id.into(),
            rect,
            work: rect,
            primary,
            refresh_rate: None,
            orientation: "landscape",
        }
    }

    #[test]
    fn clock_regions_per_screen_and_span() {
        let mons = vec![mon("a", -1920, false), mon("b", 0, true)];
        let all = ClockSettings::default();
        let primary = ClockSettings { screens: ClockScreens::Primary, ..Default::default() };
        assert_eq!(clock_regions(&all, &mons, &mons[0]), vec![Rect { x: 0, y: 0, width: 1920, height: 1080 }]);
        assert!(clock_regions(&primary, &mons, &mons[0]).is_empty());
        let span = monitors::span(&mons).unwrap();
        let r = clock_regions(&primary, &mons, &span);
        assert_eq!(r, vec![Rect { x: 1920, y: 0, width: 1920, height: 1080 }]);
        assert_eq!(clock_regions(&all, &mons, &span).len(), 2);
    }

    #[test]
    fn suspend_reason_codes_roundtrip() {
        for r in REASONS {
            assert_eq!(reason_from_code(reason_code(r)), Some(r));
        }
        assert_eq!(reason_from_code(999), None);
    }
}
