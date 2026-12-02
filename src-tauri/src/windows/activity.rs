//! Détection de l'activité du bureau : écrans masqués par une fenêtre, jeu au premier plan.
//!
//! Piloté par événements : des « hooks » WinEvent (hors processus, livrés à la boucle de messages
//! du thread hôte) signalent les changements de premier plan, d'affichage, de réduction ou de
//! taille des fenêtres. Le thread hôte regroupe ces rafales (temporisation) puis appelle [`scan`],
//! qui énumère les fenêtres une seule fois. Aucun sondage périodique.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicIsize, Ordering};

use serde::Serialize;
use windows::core::{BOOL, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetAncestor, GetClassNameW, GetForegroundWindow, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId,
    IsIconic, IsWindowVisible, IsZoomed, SetTimer, GA_ROOT, GWL_EXSTYLE, WINEVENT_OUTOFCONTEXT, WS_EX_TOOLWINDOW,
    WS_EX_TRANSPARENT,
};

use crate::monitors::{MonitorInfo, Rect};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Cover {
    /// Fenêtre agrandie : le fond n'est plus visible (hors barre des tâches).
    Maximized,
    /// Fenêtre couvrant tout l'écran, barre des tâches comprise.
    Fullscreen,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Activity {
    /// Écrans masqués (identifiant stable → type de masquage).
    pub covered: BTreeMap<String, Cover>,
    /// Exécutable du jeu au premier plan, s'il y en a un.
    pub game: Option<String>,
}

/// Classe une fenêtre selon la surface de l'écran qu'elle recouvre.
pub fn classify_cover(frame: Rect, zoomed: bool, monitor: &MonitorInfo) -> Option<Cover> {
    if frame.contains(monitor.rect) {
        Some(Cover::Fullscreen)
    } else if zoomed || frame.contains(monitor.work) {
        Some(Cover::Maximized)
    } else {
        None
    }
}

/// Dossiers d'installation des magasins de jeux (en minuscules).
const GAME_DIRS: &[&str] = &[
    r"\steamapps\common\",
    r"\epic games\",
    r"\gog galaxy\games\",
    r"\gog games\",
    r"\xboxgames\",
    r"\riot games\",
    r"\ubisoft game launcher\games\",
    r"\ea games\",
    r"\origin games\",
    r"\rockstar games\",
    r"\battle.net\games\",
];
/// Lanceurs et outils installés dans ces dossiers mais qui ne sont pas des jeux.
const NOT_GAMES: &[&str] = &[
    r"\epic games\launcher\",
    r"\riot games\riot client\",
    r"\rockstar games\launcher\",
    r"\steamapps\common\steamworks shared\",
    r"\steamapps\common\steamvr\",
];

fn exe_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// Détermine si le processus au premier plan est un jeu.
/// Indices : jeu Direct3D en plein écran exclusif (signalé par Windows), liste de l'utilisateur,
/// dossier d'installation d'un magasin de jeux.
pub fn game_from_process(path: &str, user_games: &[String], d3d_fullscreen: bool) -> Option<String> {
    let name = exe_name(path).to_string();
    if name.is_empty() {
        return None;
    }
    let lower = path.to_ascii_lowercase();
    let user = user_games.iter().any(|g| g.trim().eq_ignore_ascii_case(&name));
    let store = GAME_DIRS.iter().any(|d| lower.contains(d)) && !NOT_GAMES.iter().any(|d| lower.contains(d));
    let system = lower.contains(r"\windows\") && !lower.contains(r"\windowsapps\");
    ((user || store || d3d_fullscreen) && !(system && !user)).then_some(name)
}

/// Classes de fenêtres du bureau et de l'interpréteur de commandes Windows, jamais considérées
/// comme masquant le fond.
const SHELL_CLASSES: &[&str] = &[
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "MotionDeskRenderHost",
    "MotionDeskControl",
    "NotifyIconOverflowWindow",
    "Windows.UI.Core.CoreWindow",
];

fn class_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    // SAFETY: tampon local.
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut v: u32 = 0;
    // SAFETY: attribut DWORD.
    unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut v as *mut u32 as *mut _, 4) }.is_ok() && v != 0
}

fn frame_of(hwnd: HWND) -> Option<Rect> {
    let mut r = RECT::default();
    // SAFETY: RECT local ; les bornes DWM excluent les bordures invisibles.
    unsafe {
        if DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut RECT as *mut _, std::mem::size_of::<RECT>() as u32)
            .is_err()
        {
            GetWindowRect(hwnd, &mut r).ok()?;
        }
    }
    Some(Rect::from_win(r))
}

fn monitor_device(hwnd: HWND) -> Option<String> {
    // SAFETY: lecture d'informations d'écran.
    unsafe {
        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFOEXW::default();
        mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        GetMonitorInfoW(hmon, &mut mi as *mut MONITORINFOEXW as *mut MONITORINFO).as_bool().then(|| {
            let end = mi.szDevice.iter().position(|&c| c == 0).unwrap_or(mi.szDevice.len());
            String::from_utf16_lossy(&mi.szDevice[..end])
        })
    }
}

/// Fenêtre pouvant masquer le fond : visible, non réduite, non masquée par DWM (bureaux virtuels,
/// applications suspendues), ni transparente aux clics (surcouches), ni fenêtre outil.
fn is_candidate(hwnd: HWND) -> bool {
    // SAFETY: lectures d'état de fenêtre.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return false;
        }
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if ex & (WS_EX_TRANSPARENT.0 | WS_EX_TOOLWINDOW.0) != 0 {
            return false;
        }
    }
    !is_cloaked(hwnd) && !SHELL_CLASSES.contains(&class_of(hwnd).as_str())
}

unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let v = &mut *(lparam.0 as *mut Vec<HWND>);
    v.push(hwnd);
    BOOL(1)
}

pub fn process_path(hwnd: HWND) -> Option<String> {
    // SAFETY: handle de processus en lecture limitée, fermé après usage.
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        ok.then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }
}

pub fn d3d_fullscreen_running() -> bool {
    // SAFETY: requête d'état sans effet de bord.
    unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN)
}

/// Analyse l'état actuel du bureau.
pub fn scan(monitors: &[MonitorInfo], user_games: &[String], detect_games: bool) -> Activity {
    let mut hwnds: Vec<HWND> = Vec::with_capacity(256);
    // SAFETY: le callback ne fait qu'empiler les HWND dans le Vec local.
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut hwnds as *mut _ as isize));
    }
    let mut covered = BTreeMap::new();
    for hwnd in hwnds.into_iter().filter(|h| is_candidate(*h)) {
        let (Some(frame), Some(dev)) = (frame_of(hwnd), monitor_device(hwnd)) else { continue };
        let Some(mon) = monitors.iter().find(|m| m.device.eq_ignore_ascii_case(&dev)) else { continue };
        // SAFETY: lecture d'état.
        let zoomed = unsafe { IsZoomed(hwnd) }.as_bool();
        if let Some(c) = classify_cover(frame, zoomed, mon) {
            let e = covered.entry(mon.id.clone()).or_insert(c);
            if c == Cover::Fullscreen {
                *e = Cover::Fullscreen;
            }
        }
    }
    let game = detect_games
        .then(|| {
            // SAFETY: lecture du premier plan.
            let fg = unsafe { GetForegroundWindow() };
            if fg.is_invalid() || SHELL_CLASSES.contains(&class_of(fg).as_str()) {
                return None;
            }
            game_from_process(&process_path(fg)?, user_games, d3d_fullscreen_running())
        })
        .flatten();
    Activity { covered, game }
}

// ---- Hooks d'événements --------------------------------------------------------------------

const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
const EVENT_SYSTEM_MOVESIZEEND: u32 = 0x000B;
const EVENT_SYSTEM_MINIMIZESTART: u32 = 0x0016;
const EVENT_SYSTEM_MINIMIZEEND: u32 = 0x0017;
const EVENT_OBJECT_DESTROY: u32 = 0x8001;
const EVENT_OBJECT_HIDE: u32 = 0x8003;
const EVENT_OBJECT_LOCATIONCHANGE: u32 = 0x800B;
const EVENT_OBJECT_CLOAKED: u32 = 0x8017;
const EVENT_OBJECT_UNCLOAKED: u32 = 0x8018;
const OBJID_WINDOW: i32 = 0;

/// Fenêtre de contrôle et identifiant du minuteur de regroupement, renseignés à l'installation.
static TARGET: AtomicIsize = AtomicIsize::new(0);
static TIMER_ID: AtomicIsize = AtomicIsize::new(0);
pub const DEBOUNCE_MS: u32 = 200;

unsafe extern "system" fn on_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    // Seules les fenêtres de premier niveau nous intéressent (pas le curseur, le texte, etc.).
    if id_object != OBJID_WINDOW || id_child != 0 || hwnd.is_invalid() {
        return;
    }
    if event != EVENT_SYSTEM_FOREGROUND && GetAncestor(hwnd, GA_ROOT) != hwnd {
        return;
    }
    let target = TARGET.load(Ordering::Relaxed);
    if target != 0 {
        // Réarme le minuteur : une rafale d'événements ne provoque qu'une seule analyse.
        SetTimer(Some(HWND(target as *mut _)), TIMER_ID.load(Ordering::Relaxed) as usize, DEBOUNCE_MS, None);
    }
}

/// Hooks actifs ; désinstallés au `drop`. À créer sur le thread hôte (boucle de messages).
pub struct Hooks(Vec<HWINEVENTHOOK>);

impl Hooks {
    pub fn install(ctrl: HWND, timer_id: usize) -> Self {
        TARGET.store(ctrl.0 as isize, Ordering::Relaxed);
        TIMER_ID.store(timer_id as isize, Ordering::Relaxed);
        let events = [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
            (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        ];
        let hooks = events
            .iter()
            .filter_map(|&(a, b)| {
                // SAFETY: hook hors processus ; le callback ne touche qu'à des atomiques et SetTimer.
                let h = unsafe { SetWinEventHook(a, b, None, Some(on_event), 0, 0, WINEVENT_OUTOFCONTEXT) };
                (!h.is_invalid()).then_some(h)
            })
            .collect::<Vec<_>>();
        log::info!("surveillance du bureau active ({} hooks)", hooks.len());
        Self(hooks)
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        for h in self.0.drain(..) {
            // SAFETY: hooks installés par ce thread.
            unsafe {
                let _ = UnhookWinEvent(h);
            }
        }
        TARGET.store(0, Ordering::Relaxed);
        log::info!("surveillance du bureau arrêtée");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mon() -> MonitorInfo {
        MonitorInfo {
            id: "m1".into(),
            device: r"\\.\DISPLAY1".into(),
            name: "Écran".into(),
            rect: Rect { x: 0, y: 0, width: 1920, height: 1080 },
            work: Rect { x: 0, y: 0, width: 1920, height: 1032 },
            primary: true,
            refresh_rate: Some(60),
            orientation: "landscape",
        }
    }

    #[test]
    fn covers() {
        let m = mon();
        assert_eq!(classify_cover(Rect { x: 0, y: 0, width: 1920, height: 1080 }, false, &m), Some(Cover::Fullscreen));
        assert_eq!(classify_cover(Rect { x: 0, y: 0, width: 1920, height: 1032 }, true, &m), Some(Cover::Maximized));
        assert_eq!(classify_cover(Rect { x: 0, y: 0, width: 1920, height: 1032 }, false, &m), Some(Cover::Maximized));
        assert_eq!(classify_cover(Rect { x: 100, y: 100, width: 800, height: 600 }, false, &m), None);
        assert_eq!(classify_cover(Rect { x: 1, y: 0, width: 1919, height: 1080 }, false, &m), None, "un pixel visible");
    }

    #[test]
    fn detects_games() {
        let none: Vec<String> = vec![];
        assert_eq!(
            game_from_process(r"D:\SteamLibrary\steamapps\common\Hades\Hades.exe", &none, false).as_deref(),
            Some("Hades.exe")
        );
        assert!(game_from_process(r"C:\Program Files\Epic Games\Fortnite\FortniteClient-Win64-Shipping.exe", &none, false).is_some());
        assert!(game_from_process(r"C:\XboxGames\Forza\Content\forza.exe", &none, false).is_some());
        assert!(game_from_process(r"C:\Program Files (x86)\Epic Games\Launcher\Portal\Binaries\EpicGamesLauncher.exe", &none, false).is_none());
        assert!(game_from_process(r"C:\Riot Games\Riot Client\RiotClientServices.exe", &none, false).is_none());
        assert!(game_from_process(r"C:\Program Files\Microsoft VS Code\Code.exe", &none, false).is_none());
        assert!(game_from_process(r"C:\Windows\explorer.exe", &none, true).is_none(), "jamais l'Explorateur");
        assert!(game_from_process(r"C:\Jeux\Minecraft\javaw.exe", &none, true).is_some(), "plein écran D3D exclusif");
        let mine = vec!["JAVAW.EXE".to_string()];
        assert!(game_from_process(r"C:\Jeux\Minecraft\javaw.exe", &mine, false).is_some(), "liste utilisateur");
    }

    #[test]
    fn scan_runs_on_real_desktop() {
        let ms = crate::monitors::list();
        let a = scan(&ms, &[], true);
        println!("{a:?}");
        assert!(a.covered.keys().all(|k| ms.iter().any(|m| &m.id == k)));
    }
}
