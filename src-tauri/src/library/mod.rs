//! Bibliothèque de fonds d'écran : import, métadonnées, miniatures, suppression.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::database::{now_ms, Database, NewVideo, VideoRecord};
use crate::video::probe;

/// Extensions vidéo acceptées (la lecture effective dépend des codecs disponibles dans libmpv).
pub const VIDEO_EXTENSIONS: &[&str] = &["mp4", "m4v", "mkv", "webm", "mov", "avi"];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryItem {
    #[serde(flatten)]
    pub record: VideoRecord,
    /// Le fichier n'existe plus à son emplacement (déplacé ou supprimé hors de MotionDesk).
    pub missing: bool,
}

impl From<VideoRecord> for LibraryItem {
    fn from(record: VideoRecord) -> Self {
        let missing = !Path::new(&record.path).is_file();
        Self { record, missing }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportOutcome {
    pub source: String,
    pub item: Option<LibraryItem>,
    /// L'entrée existait déjà (aucun doublon créé).
    pub duplicate: bool,
    pub error: Option<String>,
}

pub fn has_video_extension(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| VIDEO_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Chemin canonique sans le préfixe `\\?\`.
pub fn canonical(p: &Path) -> std::io::Result<PathBuf> {
    let c = std::fs::canonicalize(p)?;
    let s = c.to_string_lossy();
    Ok(match s.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
        _ => c,
    })
}

const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2",
    "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Nom de fichier sûr pour Windows : pas de séparateurs, de caractères interdits, de noms
/// réservés, de points/espaces finaux ; longueur bornée. Partagé avec les téléchargements.
pub fn sanitize_file_name(raw: &str) -> String {
    let mut s: String = raw
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if (c as u32) < 32 => '_',
            c => c,
        })
        .collect();
    s = s.trim().trim_end_matches(['.', ' ']).to_string();
    let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    if s.is_empty() || RESERVED.contains(&stem.as_str()) {
        s = format!("video_{s}");
    }
    if s.chars().count() > 150 {
        let ext = Path::new(&s).extension().and_then(|e| e.to_str()).map(|e| format!(".{e}")).unwrap_or_default();
        let keep: String = s.chars().take(150 - ext.chars().count()).collect();
        s = format!("{keep}{ext}");
    }
    s
}

/// Destination libre dans `dir` : « nom.mp4 », puis « nom (2).mp4 », etc.
pub fn unique_destination(dir: &Path, file_name: &str) -> PathBuf {
    let name = sanitize_file_name(file_name);
    let p = Path::new(&name);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("video").to_string();
    let ext = p.extension().and_then(|e| e.to_str()).map(|e| format!(".{e}")).unwrap_or_default();
    let mut candidate = dir.join(&name);
    let mut n = 2;
    while candidate.exists() {
        candidate = dir.join(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    candidate
}

/// Nom lisible tiré du nom de fichier.
pub fn display_name(p: &Path) -> String {
    p.file_stem().and_then(|s| s.to_str()).map(|s| s.replace(['_'], " ").trim().to_string()).unwrap_or_default()
}

pub struct ImportOptions<'a> {
    /// Copier dans ce dossier (stockage MotionDesk) ; `None` = référencer le fichier en place.
    pub copy_to: Option<&'a Path>,
    pub thumbnails_dir: &'a Path,
}

/// Importe un fichier. Opération potentiellement longue (copie, décodage) : à appeler hors du
/// thread principal.
pub fn import_one(db: &Database, source: &Path, opts: &ImportOptions<'_>) -> ImportOutcome {
    let src_s = source.display().to_string();
    let fail = |e: String| ImportOutcome { source: src_s.clone(), item: None, duplicate: false, error: Some(e) };

    if !source.is_absolute() {
        return fail("chemin relatif refusé".into());
    }
    if !has_video_extension(source) {
        return fail("format non pris en charge".into());
    }
    let src = match canonical(source) {
        Ok(p) if p.is_file() => p,
        _ => return fail("fichier introuvable".into()),
    };
    let src_str = src.display().to_string();
    if let Ok(Some(existing)) = db.find_by_path(&src_str) {
        return ImportOutcome { source: src_s, item: Some(existing.into()), duplicate: true, error: None };
    }

    // Analyse d'abord : on ne copie pas un fichier illisible.
    let info = match probe::probe(&src, None) {
        Ok(i) => i,
        Err(e) => return fail(e),
    };

    let (final_path, managed) = match opts.copy_to {
        Some(dir) if !src.starts_with(dir) => {
            if let Err(e) = std::fs::create_dir_all(dir) {
                return fail(format!("dossier de stockage : {e}"));
            }
            let file_name = src.file_name().and_then(|n| n.to_str()).unwrap_or("video.mp4");
            // Même nom et même taille déjà présents dans le stockage : on réutilise ce fichier.
            let same = dir.join(sanitize_file_name(file_name));
            let src_len = std::fs::metadata(&src).map(|m| m.len()).ok();
            let dest = if same.is_file() && std::fs::metadata(&same).map(|m| m.len()).ok() == src_len {
                same
            } else {
                let dest = unique_destination(dir, file_name);
                if let Err(e) = std::fs::copy(&src, &dest) {
                    let _ = std::fs::remove_file(&dest);
                    return fail(format!("copie impossible : {e}"));
                }
                dest
            };
            (dest, true)
        }
        Some(_) => (src.clone(), true),
        None => (src.clone(), false),
    };
    let final_str = final_path.display().to_string();
    if let Ok(Some(existing)) = db.find_by_path(&final_str) {
        return ImportOutcome { source: src_s, item: Some(existing.into()), duplicate: true, error: None };
    }

    let ext = final_path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    let new = NewVideo {
        path: final_str,
        name: display_name(&src),
        width: info.width,
        height: info.height,
        duration: info.duration,
        fps: info.fps,
        format: ext,
        video_codec: info.video_codec,
        size_bytes: std::fs::metadata(&final_path).map(|m| m.len()).unwrap_or(0),
        imported_at: now_ms(),
        managed,
    };
    let record = match db.insert_video(&new) {
        Ok(r) => r,
        Err(e) => return fail(e.to_string()),
    };

    // Miniature : un échec n'annule pas l'import (la carte affichera un visuel par défaut).
    let thumb = probe::thumbnail_path(opts.thumbnails_dir, record.id);
    let record = match probe::probe(&final_path, Some(&thumb)) {
        Ok(_) => {
            let t = thumb.display().to_string();
            let _ = db.set_thumbnail(record.id, Some(&t));
            VideoRecord { thumbnail: Some(t), ..record }
        }
        Err(e) => {
            log::warn!("miniature de {} : {e}", record.path);
            record
        }
    };
    ImportOutcome { source: src_s, item: Some(record.into()), duplicate: false, error: None }
}

/// Envoie un fichier à la Corbeille (récupérable) plutôt que de le supprimer définitivement.
pub fn move_to_recycle_bin(path: &Path) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{
        SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SHFILEOPSTRUCTW,
    };
    if !path.is_absolute() || !path.is_file() {
        return Err("fichier introuvable".into());
    }
    // Double terminaison NUL exigée par SHFileOperation.
    let mut from: Vec<u16> = path.as_os_str().encode_wide_vec();
    from.extend([0, 0]);
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI).0 as u16,
        ..Default::default()
    };
    // SAFETY: structure initialisée, chaîne doublement terminée vivante pendant l'appel.
    let rc = unsafe { SHFileOperationW(&mut op) };
    if rc != 0 || op.fAnyOperationsAborted.as_bool() {
        return Err(format!("envoi à la Corbeille impossible (code {rc})"));
    }
    Ok(())
}

trait EncodeWide {
    fn encode_wide_vec(&self) -> Vec<u16>;
}

impl EncodeWide for std::ffi::OsStr {
    fn encode_wide_vec(&self) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        self.encode_wide().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_dangerous_names() {
        assert_eq!(sanitize_file_name(r"..\..\Windows\evil.mp4"), ".._.._Windows_evil.mp4");
        assert_eq!(sanitize_file_name("a<b>c:d\"e|f?g*.mp4"), "a_b_c_d_e_f_g_.mp4");
        assert_eq!(sanitize_file_name("CON.mp4"), "video_CON.mp4");
        assert_eq!(sanitize_file_name("nul"), "video_nul");
        assert_eq!(sanitize_file_name("clip.mp4. . "), "clip.mp4");
        assert_eq!(sanitize_file_name("   "), "video_");
        assert_eq!(sanitize_file_name("tab\there.mp4"), "tab_here.mp4");
        let long = format!("{}.mp4", "x".repeat(300));
        let s = sanitize_file_name(&long);
        assert!(s.chars().count() <= 150 && s.ends_with(".mp4"));
    }

    #[test]
    fn unique_destination_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("motiondesk-uniq-{}", now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = unique_destination(&dir, "clip.mp4");
        assert_eq!(a, dir.join("clip.mp4"));
        std::fs::write(&a, b"1").unwrap();
        let b = unique_destination(&dir, "clip.mp4");
        assert_eq!(b, dir.join("clip (2).mp4"));
        std::fs::write(&b, b"2").unwrap();
        assert_eq!(unique_destination(&dir, "clip.mp4"), dir.join("clip (3).mp4"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn extension_filter() {
        assert!(has_video_extension(Path::new(r"C:\a\B.MKV")));
        assert!(!has_video_extension(Path::new(r"C:\a\b.exe")));
        assert!(!has_video_extension(Path::new(r"C:\a\noext")));
    }

    #[test]
    fn import_rejects_bad_input_without_touching_db() {
        let db = Database::in_memory().unwrap();
        let tmp = std::env::temp_dir();
        let opts = ImportOptions { copy_to: None, thumbnails_dir: &tmp };
        assert!(import_one(&db, Path::new("rel.mp4"), &opts).error.is_some());
        assert!(import_one(&db, Path::new(r"C:\x\virus.exe"), &opts).error.is_some());
        assert!(import_one(&db, Path::new(r"C:\nexiste\pas.mp4"), &opts).error.is_some());
        assert!(db.list_videos().unwrap().is_empty());
    }

    #[test]
    fn imports_and_copies_real_video() {
        let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../test-media/testsrc2-1080p.mp4");
        if !src.is_file() || crate::video::ffi::lib().is_err() {
            eprintln!("vidéo de test ou libmpv absente : test ignoré");
            return;
        }
        let root = std::env::temp_dir().join(format!("motiondesk-import-{}", now_ms()));
        let (store, thumbs) = (root.join("store"), root.join("thumbs"));
        let db = Database::in_memory().unwrap();
        let opts = ImportOptions { copy_to: Some(&store), thumbnails_dir: &thumbs };

        let out = import_one(&db, &src, &opts);
        assert!(out.error.is_none(), "{:?}", out.error);
        let item = out.item.unwrap();
        assert!(item.record.managed && !item.missing);
        assert!(item.record.path.starts_with(&store.display().to_string()));
        assert_eq!(item.record.width, Some(1920));
        assert_eq!(item.record.format.as_deref(), Some("mp4"));
        assert!(Path::new(item.record.thumbnail.as_deref().unwrap()).is_file());

        // Réimport du même fichier : pas de doublon ni de seconde copie.
        let again = import_one(&db, &src, &opts);
        assert!(again.duplicate, "{again:?}");
        assert_eq!(db.list_videos().unwrap().len(), 1);
        assert_eq!(std::fs::read_dir(&store).unwrap().count(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod recycle_tests {
    use super::*;

    /// Laisse un fichier texte de 2 octets dans la Corbeille : exécution manuelle.
    #[test]
    #[ignore = "dépose un fichier de test dans la Corbeille"]
    fn moves_file_to_recycle_bin() {
        let f = std::env::temp_dir().join(format!("motiondesk-test-corbeille-{}.txt", now_ms()));
        std::fs::write(&f, b"ok").unwrap();
        move_to_recycle_bin(&f).unwrap();
        assert!(!f.exists(), "le fichier doit avoir quitté son dossier");
        assert!(move_to_recycle_bin(Path::new(r"C:\nexiste\pas.txt")).is_err());
        assert!(move_to_recycle_bin(Path::new("relatif.txt")).is_err());
    }
}
