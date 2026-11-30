//! Prototype phase 1 : affiche une vidéo derrière les icônes sans l'interface Tauri.
//!
//!   cargo run --example desktop_spike -- <video> [secondes]
//!
//! Affiche la topologie détectée, joue la vidéo sur tous les écrans pendant N secondes
//! (défaut 20), puis s'arrête proprement et restaure le fond statique.

use std::sync::Arc;
use std::time::Duration;

use motiondesk_lib::video::player::PlayerOptions;
use motiondesk_lib::wallpaper::{Command, EngineEvent, Target, WallpaperEngine};

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("usage: desktop_spike <video> [secondes]");
    let secs: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(20);
    motiondesk_lib::windows::enable_per_monitor_dpi();

    for m in motiondesk_lib::monitors::list() {
        println!("écran {} « {} » {:?} principal={} {:?} Hz", m.id, m.name, m.rect, m.primary, m.refresh_rate);
    }
    let emit = Arc::new(|ev: EngineEvent| match ev {
        EngineEvent::State(s) => println!("état: {}", serde_json::to_string(&s).unwrap()),
        EngineEvent::Error { monitor_id, message } => eprintln!("ERREUR {monitor_id:?}: {message}"),
    });
    let engine = WallpaperEngine::start(PlayerOptions::default(), emit).expect("démarrage moteur");
    engine.send(Command::Apply { target: Target::All, path: path.into() }).unwrap();
    std::thread::sleep(Duration::from_secs(3));
    // Re-publie l'état une fois le fichier chargé (décodeur, résolution).
    engine.send(Command::SetVolume(50)).unwrap();
    std::thread::sleep(Duration::from_secs(secs.saturating_sub(3)));
    println!("arrêt…");
    engine.shutdown();
    println!("terminé");
}
