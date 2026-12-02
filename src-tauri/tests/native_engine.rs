//! Tests d'intégration natifs : ils affichent réellement une vidéo sur le bureau.
//! Exécution manuelle uniquement (session Windows ouverte, Explorer actif) :
//!
//!   cargo run --example make_test_video -- ../test-media/testsrc2-1080p.mp4 1920 1080 8
//!   cargo run --example make_test_video -- ../test-media/testsrc2-1080p60.mp4 1920 1080 6 testsrc2 60
//!   cargo test --test native_engine -- --ignored --test-threads=1 --nocapture

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use motiondesk_lib::performance::{self, CpuSampler};
use motiondesk_lib::video::player::{FitMode, PlayerOptions, Quality};
use motiondesk_lib::wallpaper::{
    AutoPolicy, Command, EngineEvent, EngineSnapshot, EngineStatus, SuspendReason, Target, WallpaperEngine,
};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, FindWindowW, SendMessageW};

fn media(name: &str) -> PathBuf {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../test-media").join(name);
    assert!(p.is_file(), "vidéo de test absente : {name} (voir l'en-tête du fichier)");
    std::fs::canonicalize(&p).map(|c| PathBuf::from(c.to_string_lossy().trim_start_matches(r"\\?\"))).unwrap()
}

fn engine() -> WallpaperEngine {
    motiondesk_lib::windows::enable_per_monitor_dpi();
    let emit = Arc::new(|ev: EngineEvent| {
        if let EngineEvent::Error { message, .. } = ev {
            eprintln!("erreur moteur : {message}");
        }
    });
    let e = WallpaperEngine::start(PlayerOptions::default(), emit).expect("démarrage");
    // Règles automatiques neutralisées : ces tests ne doivent pas dépendre des fenêtres ouvertes.
    e.send(Command::SetAutoPolicy(AutoPolicy {
        pause_on_fullscreen: false,
        pause_when_maximized: false,
        suspend_on_game: false,
        ..AutoPolicy::default()
    }))
    .unwrap();
    e
}

fn wait_for(e: &WallpaperEngine, what: &str, f: impl Fn(&EngineSnapshot) -> bool) -> EngineSnapshot {
    let t0 = Instant::now();
    loop {
        e.send(Command::Refresh).unwrap();
        std::thread::sleep(Duration::from_millis(250));
        let s = e.snapshot();
        if f(&s) {
            return s;
        }
        assert!(t0.elapsed() < Duration::from_secs(12), "délai dépassé : {what} — état {s:#?}");
    }
}

fn playing(s: &EngineSnapshot) -> bool {
    s.status == EngineStatus::Playing && !s.screens.is_empty() && s.screens.iter().all(|x| x.width.is_some())
}

/// Nombre de fenêtres de rendu MotionDesk présentes dans la couche du bureau.
fn render_windows_in_desktop() -> usize {
    unsafe {
        let Ok(progman) = FindWindowW(w!("Progman"), PCWSTR::null()) else { return 0 };
        let mut n = 0;
        let mut after: Option<HWND> = None;
        // 24H2+ : enfants de Progman. Ancienne topologie : enfants d'un WorkerW top-level.
        let mut parents = vec![progman];
        let mut wk: Option<HWND> = None;
        while let Ok(h) = FindWindowExW(None, wk, w!("WorkerW"), PCWSTR::null()) {
            parents.push(h);
            wk = Some(h);
        }
        for p in parents {
            after = None;
            while let Ok(h) = FindWindowExW(Some(p), after, w!("MotionDeskRenderHost"), PCWSTR::null()) {
                n += 1;
                after = Some(h);
            }
        }
        let _ = after;
        n
    }
}

/// Mesure l'utilisation CPU moyenne du processus pendant `secs` secondes.
fn cpu_over(secs: u64) -> f64 {
    let mut s = CpuSampler::new();
    std::thread::sleep(Duration::from_secs(secs));
    s.sample().unwrap()
}

fn mib(b: u64) -> f64 {
    b as f64 / 1048576.0
}

#[test]
#[ignore = "affiche une vidéo sur le bureau réel"]
fn plays_pauses_loops_and_restores() {
    let e = engine();
    e.send(Command::Apply { target: Target::All, path: media("testsrc2-1080p.mp4") }).unwrap();

    let s = wait_for(&e, "lecture", playing);
    assert!(s.muted, "doit démarrer en muet");
    assert!(s.topology.is_some());
    assert_eq!(render_windows_in_desktop(), s.screens.len());
    let scr = &s.screens[0];
    println!("décodeur={:?} {:?}x{:?} source={:?} i/s topologie={:?}", scr.decoder, scr.width, scr.height, scr.source_fps, s.topology);
    assert_eq!((scr.width, scr.height), (Some(1920), Some(1080)));

    e.send(Command::SetPaused(true)).unwrap();
    let s = wait_for(&e, "pause", |s| s.screens.iter().all(|x| x.paused));
    assert_eq!(s.status, EngineStatus::Paused);
    e.send(Command::SetPaused(false)).unwrap();
    wait_for(&e, "reprise", |s| s.status == EngineStatus::Playing && s.screens.iter().all(|x| !x.paused));

    e.send(Command::SetMuted(false)).unwrap();
    e.send(Command::SetVolume(35)).unwrap();
    wait_for(&e, "son", |s| !s.muted && s.volume == 35);

    for f in [FitMode::Fit, FitMode::Stretch, FitMode::Fill] {
        e.send(Command::SetFit(f)).unwrap();
        wait_for(&e, "cadrage", |s| s.fit == f);
    }

    // Boucle : vidéo de 8 s observée ~2 tours ; la position doit être revenue au début
    // et la jonction ne doit pas perdre d'images.
    let d0 = wait_for(&e, "compteur", |s| s.screens[0].dropped_frames.is_some()).screens[0].dropped_frames.unwrap();
    let mut wrapped = false;
    let mut last = 0.0;
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(18) {
        std::thread::sleep(Duration::from_millis(200));
        e.send(Command::Refresh).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        if let Some(p) = e.snapshot().screens.first().and_then(|x| x.position) {
            wrapped |= p + 2.0 < last;
            last = p;
        }
    }
    let s = wait_for(&e, "boucle", |s| s.status == EngineStatus::Playing);
    let dropped = s.screens[0].dropped_frames.unwrap() - d0;
    println!("boucle : retour au début={wrapped}, images perdues sur 18 s = {dropped}");
    assert!(wrapped, "la position n'est jamais revenue au début");
    assert!(dropped <= 3, "{dropped} images perdues pendant la boucle");
    assert!(s.last_error.is_none(), "erreur : {:?}", s.last_error);

    e.send(Command::Clear { target: Target::All }).unwrap();
    let s = wait_for(&e, "arrêt", |s| s.status == EngineStatus::Idle);
    assert!(s.screens.is_empty());
    assert_eq!(render_windows_in_desktop(), 0, "fenêtre de rendu restée dans le bureau");
    e.shutdown();
}

#[test]
#[ignore = "affiche une vidéo sur le bureau réel"]
fn suspend_releases_resources_and_resumes_at_position() {
    let e = engine();
    e.send(Command::Apply { target: Target::All, path: media("testsrc2-1080p.mp4") }).unwrap();
    wait_for(&e, "lecture", playing);
    std::thread::sleep(Duration::from_secs(2));

    let cpu_play = cpu_over(3);
    let mem_play = performance::memory().unwrap();

    let pos_before = wait_for(&e, "position", |s| s.screens[0].position.is_some()).screens[0].position.unwrap();
    e.send(Command::Suspend(SuspendReason::Manual)).unwrap();
    let s = wait_for(&e, "suspension", |s| s.status == EngineStatus::Suspended);
    assert!(s.screens.is_empty(), "aucun lecteur ne doit subsister");
    assert_eq!(s.suspend_reasons, vec![SuspendReason::Manual]);
    assert_eq!(render_windows_in_desktop(), 0, "la fenêtre de rendu doit être détruite");

    std::thread::sleep(Duration::from_secs(1));
    let cpu_susp = cpu_over(3);
    let mem_susp = performance::memory().unwrap();
    println!(
        "CPU lecture {cpu_play:.2} % → suspendu {cpu_susp:.2} % | RAM privée {:.0} → {:.0} Mio | working set {:.0} → {:.0} Mio",
        mib(mem_play.private_bytes),
        mib(mem_susp.private_bytes),
        mib(mem_play.working_set),
        mib(mem_susp.working_set)
    );
    assert!(cpu_susp < 0.5, "le processus doit être quasi inactif une fois suspendu ({cpu_susp:.2} %)");
    assert!(cpu_susp < cpu_play / 3.0, "la suspension doit réduire nettement le CPU");
    assert!(mem_susp.working_set < mem_play.working_set, "la mémoire doit être libérée");

    // Pendant la suspension, la position n'avance pas : la reprise se fait au même endroit.
    std::thread::sleep(Duration::from_secs(2));
    e.send(Command::Resume(SuspendReason::Manual)).unwrap();
    let s = wait_for(&e, "reprise", |s| playing(s) && s.screens[0].position.is_some());
    let pos_after = s.screens[0].position.unwrap();
    println!("position avant suspension {pos_before:.2} s, après reprise {pos_after:.2} s");
    assert!((pos_after - pos_before).abs() < 1.5, "reprise trop loin de la position mémorisée");
    assert_eq!(render_windows_in_desktop(), 1.max(s.screens.len()));
    e.shutdown();
}

#[test]
#[ignore = "affiche une vidéo sur le bureau réel"]
fn lock_and_sleep_events_suspend_the_engine() {
    let e = engine();
    let ctrl = HWND(e.control_hwnd() as *mut _);
    let send = |msg: u32, wp: usize| unsafe {
        SendMessageW(ctrl, msg, Some(WPARAM(wp)), Some(LPARAM(0)));
    };
    const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
    const WM_POWERBROADCAST: u32 = 0x0218;

    e.send(Command::Apply { target: Target::All, path: media("testsrc2-1080p.mp4") }).unwrap();
    wait_for(&e, "lecture", playing);

    // Verrouillage simulé (message identique à celui envoyé par Windows).
    send(WM_WTSSESSION_CHANGE, 0x7);
    let s = wait_for(&e, "verrouillage", |s| s.status == EngineStatus::Suspended);
    assert_eq!(s.suspend_reasons, vec![SuspendReason::Locked]);
    send(WM_WTSSESSION_CHANGE, 0x8);
    wait_for(&e, "déverrouillage", playing);

    // Veille puis sortie de veille.
    send(WM_POWERBROADCAST, 0x4);
    let s = wait_for(&e, "veille", |s| s.status == EngineStatus::Suspended);
    assert_eq!(s.suspend_reasons, vec![SuspendReason::Sleep]);
    send(WM_POWERBROADCAST, 0x12);
    wait_for(&e, "réveil", playing);

    // Motifs cumulés : le déverrouillage ne relance pas un moteur suspendu manuellement.
    e.send(Command::Suspend(SuspendReason::Manual)).unwrap();
    send(WM_WTSSESSION_CHANGE, 0x7);
    send(WM_WTSSESSION_CHANGE, 0x8);
    let s = wait_for(&e, "suspension manuelle maintenue", |s| s.suspend_reasons == vec![SuspendReason::Manual]);
    assert_eq!(s.status, EngineStatus::Suspended);
    // Appliquer un fond est une action explicite qui lève la suspension manuelle.
    e.send(Command::Apply { target: Target::All, path: media("testsrc2-1080p.mp4") }).unwrap();
    wait_for(&e, "reprise par application", playing);
    e.shutdown();
}

#[test]
#[ignore = "affiche une vidéo sur le bureau réel"]
fn fps_limit_hwdec_and_quality() {
    let e = engine();
    e.send(Command::Apply { target: Target::All, path: media("testsrc2-1080p60.mp4") }).unwrap();
    let s = wait_for(&e, "lecture 60 i/s", |s| {
        playing(s) && s.screens[0].source_fps.is_some_and(|f| f > 59.0) && s.screens[0].decoder.is_some()
    });
    let hw = s.screens[0].decoder.clone();
    println!("source {:?} i/s, décodeur {hw:?}", s.screens[0].source_fps);

    e.send(Command::SetFpsLimit(Some(30))).unwrap();
    let s = wait_for(&e, "limite 30", |s| s.screens[0].render_fps.is_some_and(|f| (f - 30.0).abs() < 2.0));
    println!("limite 30 → rendu {:?} i/s, décodeur {:?}", s.screens[0].render_fps, s.screens[0].decoder);
    assert_eq!(s.fps_limit, Some(30));

    e.send(Command::SetFpsLimit(None)).unwrap();
    let s = wait_for(&e, "sans limite", |s| s.screens[0].render_fps.is_some_and(|f| f > 55.0));
    println!("automatique → rendu {:?} i/s", s.screens[0].render_fps);

    e.send(Command::SetHwdec(false)).unwrap();
    wait_for(&e, "décodage logiciel", |s| !s.hwdec && s.screens[0].decoder.is_none());
    e.send(Command::SetHwdec(true)).unwrap();
    wait_for(&e, "décodage matériel", |s| s.hwdec && s.screens[0].decoder == hw);

    let pos = wait_for(&e, "position", |s| s.screens[0].position.is_some()).screens[0].position.unwrap();
    for q in [Quality::Performance, Quality::Quality, Quality::Balanced] {
        e.send(Command::SetQuality(q)).unwrap();
        let s = wait_for(&e, "qualité", |s| s.quality == q && playing(s));
        assert!(s.last_error.is_none(), "{:?}", s.last_error);
    }
    let s = wait_for(&e, "position", |s| s.screens[0].position.is_some());
    // Les recréations conservent la position (elle continue d'avancer, sans retour à zéro).
    println!("position avant changements de qualité {pos:.2} s, après {:.2?} s", s.screens[0].position);
    e.shutdown();
}

#[test]
#[ignore = "affiche une vidéo sur le bureau réel"]
fn applying_a_new_video_starts_from_the_beginning() {
    let e = engine();
    e.send(Command::Apply { target: Target::All, path: media("testsrc2-1080p.mp4") }).unwrap();
    wait_for(&e, "avancement", |s| playing(s) && s.screens[0].position.is_some_and(|p| p > 3.0));
    e.send(Command::Apply { target: Target::All, path: media("degrade-anime-1080p.mp4") }).unwrap();
    let s = wait_for(&e, "nouvelle vidéo", |s| {
        playing(s) && s.screens[0].path.ends_with("degrade-anime-1080p.mp4") && s.screens[0].position.is_some()
    });
    let p = s.screens[0].position.unwrap();
    assert!(p < 2.0, "la nouvelle vidéo doit démarrer au début (position {p:.2} s)");
    e.shutdown();
}

#[test]
#[ignore = "utilise le bureau réel"]
fn missing_file_is_reported_not_fatal() {
    let e = engine();
    e.send(Command::Apply { target: Target::All, path: PathBuf::from(r"C:\nexiste\pas.mp4") }).unwrap();
    let s = wait_for(&e, "erreur", |s| s.status == EngineStatus::Error);
    assert!(s.last_error.unwrap().contains("introuvable"));
    e.shutdown();
}
