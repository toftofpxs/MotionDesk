//! Importe des vidéos dans la bibliothèque réelle de MotionDesk (même code que l'application).
//!
//!   cargo run --example import -- <video1> [video2 ...]

use std::path::PathBuf;

use motiondesk_lib::database::Database;
use motiondesk_lib::library::{import_one, ImportOptions};
use motiondesk_lib::settings;

fn main() {
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from).expect("APPDATA");
    let data_dir = appdata.join("app.motiondesk.desktop");
    let thumbs = data_dir.join("thumbnails");
    let db = Database::open(&data_dir.join("motiondesk.db")).expect("base de données");
    let s = settings::load(&db);
    let store = settings::storage_dir(&s);
    let opts = ImportOptions { copy_to: s.copy_imports.then_some(store.as_path()), thumbnails_dir: &thumbs };
    for arg in std::env::args().skip(1) {
        let p = std::fs::canonicalize(&arg).map(|c| PathBuf::from(c.to_string_lossy().trim_start_matches(r"\\?\")));
        let o = import_one(&db, &p.unwrap_or_else(|_| PathBuf::from(&arg)), &opts);
        match (&o.item, &o.error) {
            (Some(i), _) => println!(
                "{} « {} » {:?}x{:?} {:?}s {:?} miniature={:?}",
                if o.duplicate { "déjà présent" } else { "importé" },
                i.record.name,
                i.record.width,
                i.record.height,
                i.record.duration.map(|d| d.round()),
                i.record.video_codec,
                i.record.thumbnail
            ),
            (None, Some(e)) => println!("échec {arg} : {e}"),
            _ => {}
        }
    }
}
