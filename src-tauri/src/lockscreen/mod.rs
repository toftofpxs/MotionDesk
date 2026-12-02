//! Écran de verrouillage : image tirée du fond animé.
//!
//! Windows n'accepte qu'une image fixe sur l'écran de verrouillage (aucune application tierce ne
//! peut y lire une vidéo). MotionDesk extrait donc l'image en cours de la vidéo, en pleine
//! définition, et la transmet à l'API WinRT `Windows.System.UserProfile.LockScreen`.
//! L'image d'origine est sauvegardée à la première activation pour pouvoir la rétablir.

use std::path::{Path, PathBuf};

use crate::video::probe;

const BACKUP_NAME: &str = "original.jpg";

pub fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join("lockscreen")
}

fn hs(p: &Path) -> windows::core::HSTRING {
    windows::core::HSTRING::from(p.as_os_str())
}

/// Définit l'image de l'écran de verrouillage (appel bloquant, hors thread d'interface).
pub fn set_image(path: &Path) -> Result<(), String> {
    use windows::Storage::StorageFile;
    use windows::System::UserProfile::LockScreen;
    let file = StorageFile::GetFileFromPathAsync(&hs(path))
        .and_then(|op| op.join())
        .map_err(|e| format!("image inaccessible : {}", e.message()))?;
    LockScreen::SetImageFileAsync(&file)
        .and_then(|op| op.join())
        .map_err(|e| format!("Windows a refusé l'image de l'écran de verrouillage : {}", e.message()))
}

/// Copie l'image actuelle de l'écran de verrouillage (une seule fois : la première est l'originale).
pub fn backup_original(data_dir: &Path) -> Result<(), String> {
    use windows::Storage::Streams::DataReader;
    use windows::System::UserProfile::LockScreen;
    let dest = dir(data_dir).join(BACKUP_NAME);
    if dest.is_file() {
        return Ok(());
    }
    let bytes = (|| -> windows::core::Result<Vec<u8>> {
        let stream = LockScreen::GetImageStream()?;
        let size = u32::try_from(stream.Size()?).unwrap_or(u32::MAX).min(64 * 1024 * 1024);
        let reader = DataReader::CreateDataReader(&stream)?;
        let n = reader.LoadAsync(size)?.join()?;
        let mut buf = vec![0u8; n as usize];
        reader.ReadBytes(&mut buf)?;
        Ok(buf)
    })()
    .map_err(|e| format!("lecture de l'image actuelle : {}", e.message()))?;
    if bytes.is_empty() {
        return Err("image actuelle vide".into());
    }
    std::fs::create_dir_all(dir(data_dir)).map_err(|e| e.to_string())?;
    std::fs::write(&dest, bytes).map_err(|e| format!("sauvegarde de l'image d'origine : {e}"))
}

/// Rétablit l'image sauvegardée à la première activation, si elle existe.
pub fn restore_original(data_dir: &Path) -> Result<bool, String> {
    let backup = dir(data_dir).join(BACKUP_NAME);
    if !backup.is_file() {
        return Ok(false);
    }
    set_image(&backup)?;
    Ok(true)
}

/// Extrait l'image de `video` à `at` secondes et l'applique à l'écran de verrouillage.
pub fn apply_from_video(data_dir: &Path, video: &Path, at: Option<f64>) -> Result<PathBuf, String> {
    let d = dir(data_dir);
    std::fs::create_dir_all(&d).map_err(|e| format!("dossier de l'écran de verrouillage : {e}"))?;
    if let Err(e) = backup_original(data_dir) {
        // Non bloquant : l'utilisateur pourra toujours rechoisir une image dans Windows.
        log::warn!("image d'origine non sauvegardée : {e}");
    }
    // Nom unique à chaque fois : Windows met en cache l'image par chemin.
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let dest = d.join(format!("frame-{stamp}.jpg"));
    probe::extract_frame(video, at, &dest)?;
    set_image(&dest)?;
    // Anciennes images : supprimées (Windows a copié l'image dans son propre dossier).
    if let Ok(rd) = std::fs::read_dir(&d) {
        for p in rd.filter_map(|e| e.ok().map(|e| e.path())) {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            if name.starts_with("frame-") && p != dest {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
    log::info!("écran de verrouillage mis à jour depuis {}", video.display());
    Ok(dest)
}
