//! Tests natifs de la phase 5 : masquage par une fenêtre, jeu au premier plan, verrouillage,
//! mode étendu, identifiants d'écran stables. Ils créent de vraies fenêtres sur le bureau.
//!
//!   cargo test --test auto_suspend -- --ignored --test-threads=1 --nocapture

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use motiondesk_lib::monitors::{self, SPAN_ID};
use motiondesk_lib::performance::CpuSampler;
use motiondesk_lib::video::player::PlayerOptions;
use motiondesk_lib::wallpaper::{AutoPolicy, Command, EngineEvent, EngineSnapshot, EngineStatus, SuspendReason, Target, WallpaperEngine};
use motiondesk_lib::windows::activity::Cover;
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetStockObject, BLACK_BRUSH, HBRUSH};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{keybd_event, KEYEVENTF_KEYUP, VK_MENU};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow, PeekMessageW, RegisterClassW,
    SendMessageW, SetForegroundWindow, ShowWindow, TranslateMessage, MSG, PM_REMOVE, SW_MAXIMIZE, SW_SHOW, WNDCLASSW,
    WS_OVERLAPPEDWINDOW, WS_POPUP, WS_VISIBLE,
};

fn media(name: &str) -> PathBuf {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../test-media").join(name);
    assert!(p.is_file(), "vidéo de test absente : {name}");
    std::fs::canonicalize(&p).map(|c| PathBuf::from(c.to_string_lossy().trim_start_matches(r"\\?\"))).unwrap()
}

fn engine() -> WallpaperEngine {
    motiondesk_lib::windows::enable_per_monitor_dpi();
    let emit = Arc::new(|ev: EngineEvent| {
        if let EngineEvent::Error { message, .. } = ev {
            eprintln!("erreur moteur : {message}");
        }
    });
    WallpaperEngine::start(PlayerOptions::default(), emit).expect("démarrage")
}

/// Pompe les messages du thread de test (nos fenêtres doivent rester réactives).
fn pump(ms: u64) {
    let end = Instant::now() + Duration::from_millis(ms);
    let mut msg = MSG::default();
    while Instant::now() < end {
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn wait_for(e: &WallpaperEngine, what: &str, f: impl Fn(&EngineSnapshot) -> bool) -> EngineSnapshot {
    let t0 = Instant::now();
    loop {
        e.send(Command::Refresh).unwrap();
        pump(150);
        let s = e.snapshot();
        if f(&s) {
            return s;
        }
        assert!(t0.elapsed() < Duration::from_secs(10), "délai dépassé : {what} — état {s:#?}");
    }
}

/// Aucune règle automatique : le test ne dépend pas des fenêtres ouvertes sur le bureau.
fn no_auto() -> AutoPolicy {
    AutoPolicy { pause_on_fullscreen: false, pause_when_maximized: false, suspend_on_game: false, ..AutoPolicy::default() }
}

fn playing(s: &EngineSnapshot) -> bool {
    s.status == EngineStatus::Playing && !s.screens.is_empty() && s.screens.iter().all(|x| x.width.is_some() && !x.paused)
}

unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(h, m, w, l)
}

/// Fenêtre de test : `popup` couvrant tout l'écran principal, ou fenêtre classique agrandie.
struct TestWindow(HWND);

impl TestWindow {
    fn new(fullscreen: bool) -> Self {
        unsafe {
            let hi = GetModuleHandleW(None).unwrap();
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: hi.into(),
                lpszClassName: w!("MotionDeskTestCover"),
                hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                ..Default::default()
            };
            RegisterClassW(&wc);
            let m = monitors::list().into_iter().find(|m| m.primary).unwrap();
            let (style, r) = if fullscreen {
                (WS_POPUP | WS_VISIBLE, m.rect)
            } else {
                (WS_OVERLAPPEDWINDOW, m.work)
            };
            let h = CreateWindowExW(
                Default::default(),
                w!("MotionDeskTestCover"),
                w!("MotionDesk — test de masquage"),
                style,
                r.x,
                r.y,
                r.width,
                r.height,
                None,
                None,
                Some(hi.into()),
                None,
            )
            .unwrap();
            let _ = ShowWindow(h, if fullscreen { SW_SHOW } else { SW_MAXIMIZE });
            Self(h)
        }
    }

    /// Tente de passer au premier plan (Windows peut le refuser à un processus en arrière-plan).
    fn bring_to_front(&self) -> bool {
        unsafe {
            // Contournement documenté du verrou de premier plan : simuler l'appui sur Alt.
            keybd_event(VK_MENU.0 as u8, 0, Default::default(), 0);
            keybd_event(VK_MENU.0 as u8, 0, KEYEVENTF_KEYUP, 0);
            let _ = SetForegroundWindow(self.0);
            pump(200);
            GetForegroundWindow() == self.0
        }
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
        pump(50);
    }
}

#[test]
#[ignore = "crée des fenêtres sur le bureau réel"]
fn covering_window_pauses_only_while_visible() {
    let e = engine();
    // Plein écran seulement : les fenêtres agrandies déjà ouvertes (éditeur…) ne comptent pas.
    let fs_only = AutoPolicy { pause_when_maximized: false, suspend_on_game: false, ..AutoPolicy::default() };
    e.send(Command::SetAutoPolicy(fs_only.clone())).unwrap();
    e.send(Command::Apply { target: Target::All, path: media("testsrc2-1080p.mp4") }).unwrap();
    let s = wait_for(&e, "lecture", playing);
    assert!(s.watching, "surveillance active dès qu'un fond est affecté");
    pump(800);
    let mut cpu = CpuSampler::new();
    pump(2000);
    let cpu_play = cpu.sample().unwrap();

    for fullscreen in [true, false] {
        let kind = if fullscreen { Cover::Fullscreen } else { Cover::Maximized };
        if !fullscreen {
            // Règle « fenêtre agrandie » : vérifiable seulement si le bureau n'est pas déjà masqué.
            e.send(Command::SetAutoPolicy(AutoPolicy { suspend_on_game: false, ..AutoPolicy::default() })).unwrap();
            pump(800);
            let s = wait_for(&e, "état", |s| !s.screens.is_empty());
            if let Some(c) = s.covered.iter().find(|c| c.cover == Cover::Maximized) {
                println!("bureau déjà masqué par une fenêtre agrandie de l'utilisateur ({}) : détection réelle constatée, cas simulé ignoré", c.monitor_id);
                assert!(s.screens.iter().all(|x| x.auto_paused), "écran masqué → pause");
                continue;
            }
        }
        let t0 = Instant::now();
        let win = TestWindow::new(fullscreen);
        let s = wait_for(&e, "pause automatique", |s| s.screens.iter().any(|x| x.auto_paused && x.paused));
        println!("{kind:?} : pause en {} ms ; masqués = {:?}", t0.elapsed().as_millis(), s.covered.iter().map(|c| c.cover).collect::<Vec<_>>());
        assert!(s.covered.iter().any(|c| c.cover == kind));
        assert_eq!(s.status, EngineStatus::Playing, "pause d'écran, pas suspension globale");
        assert!(!s.screens.is_empty(), "le lecteur reste prêt (reprise instantanée)");
        if fullscreen {
            pump(500);
            let mut c = CpuSampler::new();
            pump(2000);
            let cpu_covered = c.sample().unwrap();
            println!("CPU du processus : lecture {cpu_play:.2} % → écran masqué {cpu_covered:.2} %");
            assert!(cpu_covered <= cpu_play, "la pause ne doit pas coûter plus que la lecture");
        }
        let t1 = Instant::now();
        drop(win);
        wait_for(&e, "reprise", playing);
        println!("{kind:?} : reprise en {} ms", t1.elapsed().as_millis());
    }

    // Règle désactivée : une fenêtre agrandie ne met plus en pause.
    e.send(Command::SetAutoPolicy(fs_only)).unwrap();
    let win = TestWindow::new(false);
    pump(1200);
    let s = wait_for(&e, "état", |s| !s.screens.is_empty());
    assert!(s.screens.iter().all(|x| !x.paused), "pas de pause quand la règle est désactivée");
    drop(win);
    e.shutdown();
}

#[test]
#[ignore = "crée des fenêtres sur le bureau réel"]
fn foreground_game_suspends_and_releases_everything() {
    let e = engine();
    let me = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().into_owned();
    e.send(Command::SetAutoPolicy(AutoPolicy {
        pause_on_fullscreen: false,
        pause_when_maximized: false,
        game_processes: vec![me.clone()],
        ..AutoPolicy::default()
    }))
    .unwrap();
    e.send(Command::Apply { target: Target::All, path: media("testsrc2-1080p.mp4") }).unwrap();
    wait_for(&e, "lecture", playing);

    // Une petite fenêtre suffit : c'est le processus au premier plan qui compte.
    let win = TestWindow::new(false);
    if !win.bring_to_front() {
        eprintln!("Windows a refusé le premier plan au test : scénario « jeu » non vérifiable ici");
        drop(win);
        e.shutdown();
        return;
    }
    let s = wait_for(&e, "suspension jeu", |s| s.status == EngineStatus::Suspended);
    println!("jeu détecté : {:?}", s.game);
    assert_eq!(s.game.as_deref(), Some(me.as_str()));
    assert_eq!(s.suspend_reasons, vec![SuspendReason::Game]);
    assert!(s.screens.is_empty(), "lecteurs détruits pendant le jeu");
    assert!(s.watching, "la surveillance continue pour détecter la fin du jeu");

    drop(win); // le premier plan revient à une autre application
    let s = wait_for(&e, "reprise après le jeu", playing);
    assert!(s.game.is_none());
    e.shutdown();
}

#[test]
#[ignore = "affiche une vidéo sur le bureau réel"]
fn lock_rule_can_be_disabled() {
    let e = engine();
    let ctrl = HWND(e.control_hwnd() as *mut _);
    e.send(Command::SetAutoPolicy(AutoPolicy { suspend_on_lock: false, ..no_auto() })).unwrap();
    e.send(Command::Apply { target: Target::All, path: media("testsrc2-1080p.mp4") }).unwrap();
    wait_for(&e, "lecture", playing);
    unsafe { SendMessageW(ctrl, 0x02B1, Some(WPARAM(0x7)), Some(LPARAM(0))) };
    pump(600);
    let s = wait_for(&e, "état", |s| !s.screens.is_empty());
    assert_eq!(s.status, EngineStatus::Playing, "verrouillage ignoré selon la préférence");
    unsafe { SendMessageW(ctrl, 0x02B1, Some(WPARAM(0x8)), Some(LPARAM(0))) };
    e.shutdown();
}

#[test]
#[ignore = "affiche une vidéo sur le bureau réel"]
fn span_mode_uses_a_single_player_over_all_monitors() {
    let e = engine();
    let ms = monitors::list();
    let union = monitors::span(&ms).unwrap().rect;
    e.send(Command::SetAutoPolicy(no_auto())).unwrap();
    e.send(Command::Apply { target: Target::Span, path: media("testsrc2-1080p.mp4") }).unwrap();
    let s = wait_for(&e, "lecture étendue", playing);
    assert!(s.span);
    assert_eq!(s.screens.len(), 1, "un seul lecteur quel que soit le nombre d'écrans");
    assert_eq!(s.screens[0].monitor_id, SPAN_ID);
    println!("{} écran(s), zone étendue {:?}", ms.len(), union);

    // Un fond par écran remplace le mode étendu.
    e.send(Command::Apply { target: Target::All, path: media("testsrc2-1080p.mp4") }).unwrap();
    let s = wait_for(&e, "fonds par écran", |s| playing(s) && !s.span);
    assert_eq!(s.screens.len(), ms.len());
    e.shutdown();
}

#[test]
#[ignore = "affiche une vidéo sur le bureau réel"]
fn stable_monitor_ids_and_legacy_keys() {
    let e = engine();
    let m = monitors::list().into_iter().find(|m| m.primary).unwrap();
    e.send(Command::SetAutoPolicy(no_auto())).unwrap();
    // Ancienne clé (nom GDI, données de la phase 3) : toujours reconnue.
    e.send(Command::Apply { target: Target::Monitor(m.device.clone()), path: media("testsrc2-1080p.mp4") }).unwrap();
    let s = wait_for(&e, "lecture", playing);
    assert_eq!(s.screens[0].monitor_id, m.id, "l'état utilise l'identifiant stable");
    assert!(s.monitors.iter().any(|x| x.id == m.id && x.primary));
    println!("identifiant stable : {}", m.id);
    e.send(Command::Clear { target: Target::Monitor(m.id.clone()) }).unwrap();
    wait_for(&e, "arrêt", |s| s.status == EngineStatus::Idle);
    e.shutdown();
}
