//! Commandes du gestionnaire de téléchargements.

use std::path::Path;
use std::sync::Arc;

use tauri::{AppHandle, Emitter, Manager, State};

use super::library::{allow_preview, EVENT_LIBRARY_CHANGED};
use super::{CmdResult, CommandError};
use crate::downloads::media::{MediaInfo, MediaTools, ToolsStatus};
use crate::downloads::{
    Analysis, DownloadConfig, DownloadError, DownloadJob, DownloadManager, DownloadProgress, DownloadSink, ImportFn, MediaChoice,
    MediaContext, NetPolicy, UrlInfo,
};
use crate::library::{import_one, ImportOptions};
use crate::settings;
use crate::state::AppState;

pub const EVENT_DOWNLOADS_CHANGED: &str = "downloads://changed";
pub const EVENT_DOWNLOAD_PROGRESS: &str = "downloads://progress";

impl From<DownloadError> for CommandError {
    fn from(e: DownloadError) -> Self {
        CommandError::Invalid(e.to_string())
    }
}

struct TauriSink(AppHandle);

impl DownloadSink for TauriSink {
    fn changed(&self, jobs: Vec<DownloadJob>) {
        let _ = self.0.emit(EVENT_DOWNLOADS_CHANGED, jobs);
    }
    fn progress(&self, p: DownloadProgress) {
        let _ = self.0.emit(EVENT_DOWNLOAD_PROGRESS, p);
    }
}

/// Crée le gestionnaire branché sur la bibliothèque et les préférences de l'application.
pub fn create_manager(handle: &AppHandle) -> Result<Arc<DownloadManager>, DownloadError> {
    let h_cfg = handle.clone();
    let config = Arc::new(move || {
        let st = h_cfg.state::<AppState>();
        let s = st.settings.lock();
        DownloadConfig { dest_dir: settings::storage_dir(&s), max_bytes: s.max_download_mb as u64 * 1024 * 1024 }
    });
    let h_imp = handle.clone();
    let import: ImportFn = Arc::new(move |path: &Path| {
        let st = h_imp.state::<AppState>();
        let dir = path.parent().ok_or("dossier de destination inconnu")?;
        let o = import_one(&st.db, path, &ImportOptions { copy_to: Some(dir), thumbnails_dir: &st.thumbnails_dir });
        match (o.item, o.error) {
            (Some(item), _) => {
                allow_preview(&h_imp, &item.record.path);
                let _ = h_imp.emit(EVENT_LIBRARY_CHANGED, ());
                Ok(item.record.id)
            }
            (None, e) => Err(e.unwrap_or_else(|| "import impossible".into())),
        }
    });
    // Politique par défaut : adresses locales et privées toujours bloquées.
    let mgr = DownloadManager::new(NetPolicy::default(), config, import, Arc::new(TauriSink(handle.clone())))?;

    // Plateformes vidéo : outils livrés dans les ressources (`tools/`), copie de yt-dlp mise à
    // jour dans les données de l'utilisateur.
    let mut bundled = Vec::new();
    if let Ok(res) = handle.path().resource_dir() {
        bundled.push(res.join("tools"));
    }
    if let Some(exe_dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
        bundled.push(exe_dir.join("tools"));
    }
    let user_dir = handle.state::<AppState>().data_dir.join("tools");
    let h_hw = handle.clone();
    mgr.set_media(MediaContext {
        tools: Arc::new(MediaTools::new(&bundled, user_dir)),
        hwdec: Arc::new(move || h_hw.state::<AppState>().settings.lock().hwdec),
    });
    Ok(mgr)
}

/// Analyse une adresse : fichier vidéo direct, ou page d'une plateforme (via yt-dlp).
#[tauri::command]
pub async fn analyze_url(mgr: State<'_, Arc<DownloadManager>>, url: String) -> CmdResult<Analysis> {
    Ok(mgr.analyze(&url).await?)
}

#[tauri::command]
pub async fn probe_media(mgr: State<'_, Arc<DownloadManager>>, url: String) -> CmdResult<MediaInfo> {
    Ok(mgr.probe_media(&url).await?)
}

#[tauri::command]
pub async fn start_media_download(
    mgr: State<'_, Arc<DownloadManager>>,
    url: String,
    format_id: String,
    with_audio: bool,
) -> CmdResult<DownloadJob> {
    if format_id.is_empty() || format_id.len() > 64 || !format_id.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) {
        return Err(CommandError::Invalid("identifiant de format invalide".into()));
    }
    Ok(mgr.inner().start_media(&url, MediaChoice { format_id, with_audio }).await?)
}

#[tauri::command]
pub async fn media_tools_status(mgr: State<'_, Arc<DownloadManager>>) -> CmdResult<ToolsStatus> {
    match mgr.media_tools() {
        Some(t) => Ok(t.status().await),
        None => Ok(ToolsStatus { problem: Some("module plateformes vidéo indisponible".into()), ..Default::default() }),
    }
}

#[tauri::command]
pub async fn update_media_tools(mgr: State<'_, Arc<DownloadManager>>) -> CmdResult<ToolsStatus> {
    let tools = mgr.media_tools().ok_or_else(|| CommandError::Invalid("module plateformes vidéo indisponible".into()))?;
    tools.update_ytdlp().await.map_err(CommandError::Invalid)
}

#[tauri::command]
pub async fn inspect_url(mgr: State<'_, Arc<DownloadManager>>, url: String) -> CmdResult<UrlInfo> {
    Ok(mgr.inspect(&url).await?)
}

#[tauri::command]
pub async fn start_download(mgr: State<'_, Arc<DownloadManager>>, url: String) -> CmdResult<DownloadJob> {
    Ok(mgr.inner().start(&url).await?)
}

#[tauri::command]
pub fn cancel_download(mgr: State<'_, Arc<DownloadManager>>, id: u64) -> CmdResult<()> {
    Ok(mgr.cancel(id)?)
}

#[tauri::command]
pub fn list_downloads(mgr: State<'_, Arc<DownloadManager>>) -> Vec<DownloadJob> {
    mgr.list()
}

#[tauri::command]
pub fn clear_downloads(mgr: State<'_, Arc<DownloadManager>>) {
    mgr.clear_finished();
}
