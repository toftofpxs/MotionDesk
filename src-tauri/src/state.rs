//! État applicatif partagé entre les commandes Tauri.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use parking_lot::Mutex;

use crate::database::Database;
use crate::settings::{self, Settings};

pub struct AppState {
    pub db: Database,
    pub settings: Mutex<Settings>,
    /// Dernier fond par écran, persisté pour « démarrer avec le dernier fond ».
    pub assignments: Mutex<BTreeMap<String, String>>,
    pub data_dir: PathBuf,
    pub thumbnails_dir: PathBuf,
    /// Problème non bloquant survenu au démarrage (ex. base inutilisable → base temporaire).
    pub startup_warning: Option<String>,
    /// Les icônes du bureau ont été masquées par MotionDesk (à réafficher à la fermeture).
    pub icons_hidden_by_app: AtomicBool,
}

impl AppState {
    /// Modifie les préférences et les enregistre immédiatement.
    pub fn update_settings(&self, f: impl FnOnce(&mut Settings)) -> Settings {
        let mut s = self.settings.lock();
        f(&mut s);
        if let Err(e) = settings::save(&self.db, &s) {
            log::error!("enregistrement des préférences : {e}");
        }
        s.clone()
    }

    pub fn update_assignments(&self, f: impl FnOnce(&mut BTreeMap<String, String>)) {
        let mut a = self.assignments.lock();
        f(&mut a);
        if let Err(e) = settings::save_assignments(&self.db, &a) {
            log::error!("enregistrement des fonds actifs : {e}");
        }
    }
}
