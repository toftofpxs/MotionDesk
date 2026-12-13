//! Mises à jour de l'application (GitHub Releases + tauri-plugin-updater).
//!
//! Le manifeste `latest.json` publié avec chaque release indique la dernière version et la
//! signature de l'installateur. L'installateur téléchargé n'est exécuté qu'après vérification
//! de cette signature contre la clé publique embarquée (`plugins.updater.pubkey`).

use parking_lot::Mutex;
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_updater::{Update, UpdaterExt};

use super::{CmdResult, CommandError};

pub const EVENT_UPDATE_PROGRESS: &str = "updater://progress";

/// Mise à jour trouvée lors de la dernière vérification, prête à être installée.
#[derive(Default)]
pub struct UpdaterState {
    pending: Mutex<Option<Update>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub current_version: String,
    /// AAAA-MM-JJ.
    pub date: Option<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    downloaded: u64,
    total: Option<u64>,
}

fn friendly(e: tauri_plugin_updater::Error) -> CommandError {
    use tauri_plugin_updater::Error as E;
    log::warn!("mise à jour : {e}");
    let msg = match e {
        E::ReleaseNotFound => "aucune version publiée trouvée sur GitHub".to_string(),
        E::Reqwest(_) | E::Network(_) => "serveur de mises à jour injoignable, vérifiez votre connexion".to_string(),
        E::Minisign(_) | E::Base64(_) | E::SignatureUtf8(_) => {
            "signature de la mise à jour invalide : installation refusée".to_string()
        }
        E::TargetNotFound(_) | E::TargetsNotFound(_) => "aucun installateur Windows dans cette version".to_string(),
        other => other.to_string(),
    };
    CommandError::Invalid(msg)
}

/// Interroge GitHub. `None` : l'application est à jour.
#[tauri::command]
pub async fn check_update(app: AppHandle, state: State<'_, UpdaterState>) -> CmdResult<Option<UpdateInfo>> {
    let updater = app.updater().map_err(friendly)?;
    let update = updater.check().await.map_err(friendly)?;
    let info = update.as_ref().map(|u| UpdateInfo {
        version: u.version.clone(),
        current_version: u.current_version.clone(),
        date: u.date.map(|d| d.date().to_string()),
        notes: u.body.clone().filter(|b| !b.trim().is_empty()),
    });
    *state.pending.lock() = update;
    Ok(info)
}

/// Télécharge, vérifie et lance l'installateur. Sous Windows l'application se ferme ensuite
/// (le bureau est restauré avant) et l'installateur la relance.
#[tauri::command]
pub async fn install_update(app: AppHandle, state: State<'_, UpdaterState>) -> CmdResult<()> {
    if state.pending.lock().is_none() {
        return Err(CommandError::Invalid("aucune mise à jour à installer, relancez la vérification".into()));
    }
    // L'installateur passe par `std::process::exit` : le nettoyage de fermeture (fonds, icônes,
    // téléchargements) est fait ici, juste avant.
    let exit_handle = app.clone();
    let updater = app
        .updater_builder()
        .on_before_exit(move || crate::cleanup_before_exit(&exit_handle))
        .build()
        .map_err(friendly)?;
    // Nouvelle vérification avec ce gestionnaire : le crochet de sortie est attaché à la mise à jour.
    let Some(update) = updater.check().await.map_err(friendly)? else {
        return Err(CommandError::Invalid("cette version n'est plus disponible".into()));
    };

    let mut downloaded: u64 = 0;
    let mut last_emit: u64 = 0;
    let progress_handle = app.clone();
    log::info!("installation de la mise à jour {}", update.version);
    update
        .download_and_install(
            move |chunk, total| {
                downloaded += chunk as u64;
                // ~200 événements au plus pour un gros installateur.
                let step = total.map_or(512 * 1024, |t| (t / 200).max(64 * 1024));
                if downloaded - last_emit >= step || total == Some(downloaded) {
                    last_emit = downloaded;
                    let _ = progress_handle.emit(EVENT_UPDATE_PROGRESS, Progress { downloaded, total });
                }
            },
            || log::info!("mise à jour téléchargée et vérifiée"),
        )
        .await
        .map_err(friendly)?;
    Ok(())
}
