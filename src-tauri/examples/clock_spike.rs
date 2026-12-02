//! Vérification de la personnalisation sans l'interface Tauri ni modification du système.
//!
//!   cargo run --example clock_spike -- <video> <dossier de sortie>
//!
//! * joue la vidéo dans une fenêtre de test avec l'horloge, puis enregistre une capture
//!   `clock.png` (rendu mpv, surcouche comprise) dans le dossier de sortie ;
//! * lit l'état des icônes du bureau et copie l'image actuelle de l'écran de verrouillage
//!   (lecture seule : rien n'est modifié).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use motiondesk_lib::clock::{self, ClockLang, ClockSettings, LocalTime};
use motiondesk_lib::monitors::Rect;
use motiondesk_lib::video::player::{MpvPlayer, PlayerOptions};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, PeekMessageW, RegisterClassExW, TranslateMessage,
    MSG, PM_REMOVE, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE,
};

unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(h, m, w, l)
}

const W: i32 = 1280;
const H: i32 = 720;

fn pump_for(d: Duration) {
    let end = Instant::now() + d;
    let mut msg = MSG::default();
    while Instant::now() < end {
        // SAFETY: boucle de messages du thread propriétaire de la fenêtre.
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let video = PathBuf::from(args.next().expect("usage: clock_spike <video> <sortie>"));
    let out = PathBuf::from(args.next().expect("usage: clock_spike <video> <sortie>"));
    std::fs::create_dir_all(&out).unwrap();
    motiondesk_lib::windows::enable_per_monitor_dpi();

    println!("icônes du bureau visibles : {}", motiondesk_lib::windows::desktop::desktop_icons_visible());
    match motiondesk_lib::lockscreen::backup_original(&out) {
        Ok(()) => println!("image de l'écran de verrouillage lue : {}", out.join("lockscreen").display()),
        Err(e) => println!("lecture de l'écran de verrouillage impossible : {e}"),
    }
    let fonts = motiondesk_lib::clock::fonts::system_families();
    println!("{} familles de polices, Bahnschrift Light présente : {}", fonts.len(), fonts.iter().any(|f| f == "Bahnschrift Light"));

    // SAFETY: fenêtre de test locale, détruite à la fin.
    let hwnd = unsafe {
        let hinstance = GetModuleHandleW(None).unwrap();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: hinstance.into(),
            lpszClassName: w!("MotionDeskClockSpike"),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("MotionDeskClockSpike"),
            w!("clock spike"),
            WS_POPUP | WS_VISIBLE,
            40,
            40,
            W,
            H,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
        .unwrap()
    };
    let player = MpvPlayer::new(hwnd.0 as isize, &PlayerOptions::default(), |_| {}).expect("lecteur");
    player.load(&video, None).unwrap();
    let font = args.next().unwrap_or_else(|| ClockSettings::default().font);
    let c = if font == "saved" {
        // Réglages réels de l'utilisateur (lecture seule).
        let appdata = PathBuf::from(std::env::var_os("APPDATA").unwrap()).join("app.motiondesk.desktop");
        let db = motiondesk_lib::database::Database::open(&appdata.join("motiondesk.db")).unwrap();
        let s = motiondesk_lib::settings::load(&db).clock;
        println!("réglages enregistrés : {}", serde_json::to_string(&s).unwrap());
        s
    } else {
        ClockSettings { enabled: true, language: ClockLang::En, show_date: true, font, ..Default::default() }
    };
    let ev = clock::ass_event(&c, &LocalTime::now(), Rect { x: 0, y: 0, width: W, height: H }, clock::fonts::font_metrics(&c.font)).unwrap();
    println!("surcouche : {ev}");
    pump_for(Duration::from_millis(1500));
    player.set_overlay(Some(&ev), W, H).expect("osd-overlay");
    pump_for(Duration::from_millis(1500));
    let png = out.join("clock.png");
    player.command(&["screenshot-to-file", png.to_str().unwrap(), "window"]).expect("capture");
    pump_for(Duration::from_millis(500));
    println!("capture : {} ({})", png.display(), png.is_file());
    drop(player);
    // SAFETY: fenêtre créée ci-dessus.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}
