//! Préférences utilisateur, stockées en JSON dans la table `settings`.
//!
//! `#[serde(default)]` garantit la compatibilité : un champ ajouté dans une version future
//! prend sa valeur par défaut, un champ inconnu est ignoré. Les données existantes ne sont
//! jamais perdues lors d'une mise à jour.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::clock::ClockSettings;
use crate::database::{Database, DbError};
use crate::video::player::{FitMode, PlayerOptions, Quality};
use crate::wallpaper::AutoPolicy;
use crate::windows::taskbar::TaskbarMode;

const KEY_SETTINGS: &str = "settings";
const KEY_ASSIGNMENTS: &str = "assignments";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// Réappliquer au démarrage les derniers fonds utilisés.
    pub restore_last_wallpaper: bool,
    /// Toujours démarrer en mode muet (recommandé).
    pub mute_on_start: bool,
    pub muted: bool,
    pub volume: u8,
    pub fit: FitMode,
    pub hwdec: bool,
    pub fps_limit: Option<u32>,
    pub quality: Quality,
    /// Copier les vidéos importées dans le dossier de stockage MotionDesk.
    pub copy_imports: bool,
    /// Dossier de stockage personnalisé (`None` = `Vidéos\MotionDesk`).
    pub storage_dir: Option<String>,
    /// Taille maximale d'un téléchargement, en Mo.
    pub max_download_mb: u32,
    /// Suspension automatique (jeu, plein écran, fenêtres agrandies, verrouillage, batterie).
    pub auto: AutoPolicy,
    /// Horloge dessinée sur le fond animé.
    pub clock: ClockSettings,
    /// Masquer les icônes du bureau tant que MotionDesk est ouvert.
    pub hide_desktop_icons: bool,
    /// Image du fond animé sur l'écran de verrouillage.
    pub lock_screen: bool,
    /// Barre des tâches : normale, masquée automatiquement ou transparente.
    pub taskbar: TaskbarMode,
    /// Rechercher une nouvelle version au démarrage (puis toutes les 6 h).
    pub auto_check_updates: bool,
}

/// Bornes acceptées pour la taille maximale d'un téléchargement (Mo).
pub const MAX_DOWNLOAD_RANGE: std::ops::RangeInclusive<u32> = 50..=51_200;

impl Default for Settings {
    fn default() -> Self {
        let p = PlayerOptions::default();
        Self {
            restore_last_wallpaper: true,
            mute_on_start: true,
            muted: true,
            volume: p.volume,
            fit: p.fit,
            hwdec: p.hwdec,
            fps_limit: p.fps_limit,
            quality: p.quality,
            copy_imports: false,
            storage_dir: None,
            max_download_mb: 4096,
            auto: AutoPolicy::default(),
            clock: ClockSettings::default(),
            hide_desktop_icons: false,
            lock_screen: false,
            taskbar: TaskbarMode::Normal,
            auto_check_updates: true,
        }
    }
}

impl Settings {
    /// Options du moteur au lancement de l'application.
    pub fn startup_player_options(&self) -> PlayerOptions {
        PlayerOptions {
            hwdec: self.hwdec,
            muted: self.mute_on_start || self.muted,
            volume: self.volume.min(100),
            fit: self.fit,
            fps_limit: self.fps_limit,
            quality: self.quality,
        }
    }
}

pub fn load(db: &Database) -> Settings {
    match db.get_setting(KEY_SETTINGS) {
        Ok(Some(json)) => serde_json::from_str(&json).unwrap_or_else(|e| {
            // Valeur illisible : on la conserve sous une autre clé plutôt que de l'écraser.
            log::error!("préférences illisibles ({e}), valeurs par défaut utilisées");
            let _ = db.set_setting(&format!("{KEY_SETTINGS}.corrupt"), &json);
            Settings::default()
        }),
        Ok(None) => Settings::default(),
        Err(e) => {
            log::error!("lecture des préférences : {e}");
            Settings::default()
        }
    }
}

pub fn save(db: &Database, s: &Settings) -> Result<(), DbError> {
    db.set_setting(KEY_SETTINGS, &serde_json::to_string(s).expect("sérialisation"))
}

/// Dernier fond par écran (identifiant d'écran → chemin).
pub fn load_assignments(db: &Database) -> BTreeMap<String, String> {
    db.get_setting(KEY_ASSIGNMENTS)
        .ok()
        .flatten()
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default()
}

pub fn save_assignments(db: &Database, a: &BTreeMap<String, String>) -> Result<(), DbError> {
    db.set_setting(KEY_ASSIGNMENTS, &serde_json::to_string(a).expect("sérialisation"))
}

/// Dossier de stockage par défaut : `%USERPROFILE%\Videos\MotionDesk`.
pub fn default_storage_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Videos")
        .join("MotionDesk")
}

pub fn storage_dir(s: &Settings) -> PathBuf {
    s.storage_dir.as_deref().map(PathBuf::from).unwrap_or_else(default_storage_dir)
}

/// Valide un dossier de stockage : absolu, créable et accessible en écriture.
pub fn validate_storage_dir(raw: &str) -> Result<PathBuf, String> {
    let p = Path::new(raw);
    if !p.is_absolute() {
        return Err("le dossier de stockage doit être un chemin absolu".into());
    }
    if p.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err("le chemin ne doit pas contenir « .. »".into());
    }
    std::fs::create_dir_all(p).map_err(|e| format!("dossier inaccessible : {e}"))?;
    let probe = p.join(".motiondesk-write-test");
    std::fs::write(&probe, b"ok").map_err(|e| format!("dossier non accessible en écriture : {e}"))?;
    let _ = std::fs::remove_file(probe);
    Ok(p.to_path_buf())
}

/// Nombre maximal d'exécutables dans la liste des jeux.
pub const MAX_GAME_PROCESSES: usize = 100;

/// Valide et normalise la liste des exécutables de jeux : noms simples se terminant par .exe.
pub fn validate_game_processes(list: &[String]) -> Result<Vec<String>, String> {
    if list.len() > MAX_GAME_PROCESSES {
        return Err(format!("liste trop longue (maximum {MAX_GAME_PROCESSES})"));
    }
    let mut out: Vec<String> = Vec::new();
    for raw in list {
        let n = raw.trim();
        if n.is_empty() {
            continue;
        }
        let valid = n.len() <= 100
            && n.to_ascii_lowercase().ends_with(".exe")
            && !n.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']);
        if !valid {
            return Err(format!("« {n} » n'est pas un nom d'exécutable valide (ex. jeu.exe)"));
        }
        if !out.iter().any(|o| o.eq_ignore_ascii_case(n)) {
            out.push(n.to_string());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_process_list_validation() {
        let ok = validate_game_processes(&[" javaw.exe ".into(), "JAVAW.EXE".into(), "".into(), "Game.Exe".into()]).unwrap();
        assert_eq!(ok, vec!["javaw.exe".to_string(), "Game.Exe".to_string()]);
        for bad in ["jeu", r"C:\jeu.exe", "../x.exe", "a*.exe", "a|b.exe"] {
            assert!(validate_game_processes(&[bad.into()]).is_err(), "{bad}");
        }
    }

    #[test]
    fn defaults_are_safe() {
        let s = Settings::default();
        assert!(s.mute_on_start && s.muted);
        assert!(s.restore_last_wallpaper);
        assert!(!s.copy_imports);
        assert!(s.startup_player_options().muted);
    }

    #[test]
    fn mute_on_start_overrides_last_state() {
        let s = Settings { muted: false, mute_on_start: true, ..Default::default() };
        assert!(s.startup_player_options().muted);
        let s = Settings { muted: false, mute_on_start: false, ..Default::default() };
        assert!(!s.startup_player_options().muted);
    }

    #[test]
    fn forward_and_backward_compatible_json() {
        // Ancienne version : champs manquants → valeurs par défaut.
        let old: Settings = serde_json::from_str(r#"{"volume":20}"#).unwrap();
        assert_eq!(old.volume, 20);
        assert!(old.mute_on_start);
        // Version future : champ inconnu ignoré.
        let newer: Settings = serde_json::from_str(r#"{"volume":30,"futureOption":true}"#).unwrap();
        assert_eq!(newer.volume, 30);
    }

    #[test]
    fn roundtrip_through_database() {
        let db = Database::in_memory().unwrap();
        assert_eq!(load(&db), Settings::default());
        let s = Settings { volume: 77, fps_limit: Some(30), quality: Quality::Performance, ..Default::default() };
        save(&db, &s).unwrap();
        assert_eq!(load(&db), s);
        let mut a = BTreeMap::new();
        a.insert(r"\\.\DISPLAY1".to_string(), r"C:\v.mp4".to_string());
        save_assignments(&db, &a).unwrap();
        assert_eq!(load_assignments(&db), a);
    }

    #[test]
    fn corrupt_settings_are_preserved_not_overwritten() {
        let db = Database::in_memory().unwrap();
        db.set_setting(KEY_SETTINGS, "{pas du json").unwrap();
        assert_eq!(load(&db), Settings::default());
        assert_eq!(db.get_setting("settings.corrupt").unwrap().as_deref(), Some("{pas du json"));
    }

    #[test]
    fn storage_dir_validation() {
        assert!(validate_storage_dir("relatif").is_err());
        assert!(validate_storage_dir(r"C:\a\..\b").is_err());
        let d = std::env::temp_dir().join("motiondesk-storage-test");
        assert_eq!(validate_storage_dir(d.to_str().unwrap()).unwrap(), d);
        let _ = std::fs::remove_dir_all(d);
    }
}
