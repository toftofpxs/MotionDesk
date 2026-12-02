//! Exécution des téléchargements : flux vers un fichier partiel, reprise, annulation, import.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use reqwest::{Client, StatusCode};
use serde::Serialize;
use tokio::io::AsyncWriteExt;
use url::Url;

use super::http::{self, content_length, get_following, http_status_error, net_error, parse_content_range, ResourceKind};
use super::media::{MediaInfo, MediaTools};
use super::net::{validate_url, NetPolicy};
use super::{mb, DownloadError, DownloadJob, DownloadProgress, DownloadStatus, Provider, UrlInfo};
use crate::database::now_ms;
use crate::library::unique_destination;

pub const MAX_ACTIVE: usize = 3;
/// Reprises automatiques après une coupure (si le serveur accepte Range).
pub const MAX_RESUMES: u32 = 3;
pub(in crate::downloads) const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);
pub(in crate::downloads) const PARTIAL_DIR: &str = ".motiondesk-partial";

#[derive(Debug, Clone)]
pub struct DownloadConfig {
    /// Dossier de destination (stockage MotionDesk).
    pub dest_dir: PathBuf,
    pub max_bytes: u64,
}

/// Import bloquant dans la bibliothèque ; renvoie l'identifiant de l'entrée.
pub type ImportFn = Arc<dyn Fn(&Path) -> Result<i64, String> + Send + Sync>;
pub type ConfigFn = Arc<dyn Fn() -> DownloadConfig + Send + Sync>;

pub trait DownloadSink: Send + Sync {
    /// Changement d'état d'un téléchargement (liste complète, peu fréquent).
    fn changed(&self, jobs: Vec<DownloadJob>);
    /// Progression (limitée à 4 par seconde et par téléchargement).
    fn progress(&self, p: DownloadProgress);
}

pub(in crate::downloads) struct Entry {
    pub(in crate::downloads) job: DownloadJob,
    pub(in crate::downloads) cancel: Arc<AtomicBool>,
}

/// Branchement du fournisseur « plateformes vidéo » (absent dans les tests HTTP).
#[derive(Clone)]
pub struct MediaContext {
    pub tools: Arc<MediaTools>,
    /// Accélération matérielle activée dans les préférences (influence la recommandation).
    pub hwdec: Arc<dyn Fn() -> bool + Send + Sync>,
}

/// Résultat de l'analyse d'une adresse : fichier direct ou page d'une plateforme.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Analysis {
    Direct { info: UrlInfo },
    Media { info: MediaInfo },
}

pub struct DownloadManager {
    client: Client,
    pub(in crate::downloads) policy: NetPolicy,
    pub(in crate::downloads) jobs: Mutex<Vec<Entry>>,
    pub(in crate::downloads) next_id: AtomicU64,
    pub(in crate::downloads) config: ConfigFn,
    pub(in crate::downloads) import: ImportFn,
    pub(in crate::downloads) sink: Arc<dyn DownloadSink>,
    pub(in crate::downloads) media: Mutex<Option<MediaContext>>,
    /// Dernières analyses yt-dlp (évite une seconde analyse au démarrage du téléchargement).
    pub(in crate::downloads) media_cache: Mutex<Vec<(String, Instant, MediaInfo)>>,
}

enum Attempt {
    Done,
    /// Coupure : on peut reprendre à `received`.
    Interrupted(DownloadError),
}

impl DownloadManager {
    pub fn new(
        policy: NetPolicy,
        config: ConfigFn,
        import: ImportFn,
        sink: Arc<dyn DownloadSink>,
    ) -> Result<Arc<Self>, DownloadError> {
        Ok(Arc::new(Self {
            client: http::build_client(policy)?,
            policy,
            jobs: Mutex::new(Vec::new()),
            next_id: AtomicU64::new(1),
            config,
            import,
            sink,
            media: Mutex::new(None),
            media_cache: Mutex::new(Vec::new()),
        }))
    }

    pub fn set_media(&self, ctx: MediaContext) {
        *self.media.lock() = Some(ctx);
    }

    pub fn media_tools(&self) -> Option<Arc<MediaTools>> {
        self.media.lock().as_ref().map(|c| Arc::clone(&c.tools))
    }

    /// Fichier direct si le serveur renvoie une vidéo ; sinon (page web, refus du serveur aux
    /// clients non navigateurs…) analyse par yt-dlp quand il est disponible.
    pub async fn analyze(&self, raw: &str) -> Result<Analysis, DownloadError> {
        validate_url(raw, self.policy)?;
        let direct = self.inspect(raw).await;
        let try_media = match &direct {
            Ok(info) => info.kind == ResourceKind::WebPage,
            Err(DownloadError::InvalidUrl(_) | DownloadError::Blocked(_)) => false,
            Err(_) => true,
        };
        if try_media && self.media.lock().is_some() {
            match self.probe_media(raw).await {
                Ok(info) => return Ok(Analysis::Media { info }),
                // Une page web sans vidéo reconnue : l'erreur de yt-dlp est la plus parlante.
                Err(e) if direct.as_ref().is_ok_and(|i| i.kind == ResourceKind::WebPage) => return Err(e),
                Err(e) => log::info!("analyse yt-dlp sans résultat pour {raw} : {e}"),
            }
        }
        direct.map(|info| Analysis::Direct { info })
    }

    pub(in crate::downloads) fn active_count(&self) -> usize {
        self.jobs.lock().iter().filter(|e| e.job.status.is_active()).count()
    }

    /// Valide l'URL et interroge le serveur, sans rien télécharger.
    pub async fn inspect(&self, raw: &str) -> Result<UrlInfo, DownloadError> {
        let url = validate_url(raw, self.policy)?;
        let info = http::inspect(&self.client, &url, self.policy).await?;
        Ok(info)
    }

    pub fn list(&self) -> Vec<DownloadJob> {
        self.jobs.lock().iter().map(|e| e.job.clone()).collect()
    }

    pub fn get(&self, id: u64) -> Option<DownloadJob> {
        self.jobs.lock().iter().find(|e| e.job.id == id).map(|e| e.job.clone())
    }

    /// Démarre un téléchargement après une nouvelle inspection de l'URL.
    pub async fn start(self: &Arc<Self>, raw: &str) -> Result<DownloadJob, DownloadError> {
        if self.active_count() >= MAX_ACTIVE {
            return Err(DownloadError::Busy(MAX_ACTIVE));
        }
        let info = self.inspect(raw).await?;
        match info.kind {
            ResourceKind::Video => {}
            ResourceKind::WebPage => {
                return Err(DownloadError::NotVideo(
                    "cette adresse est une page web, pas un fichier vidéo : utilisez le lien direct du fichier (.mp4, .webm…)"
                        .into(),
                ))
            }
            ResourceKind::Other => {
                return Err(DownloadError::NotVideo(format!(
                    "cette adresse ne désigne pas une vidéo prise en charge ({})",
                    info.content_type.as_deref().unwrap_or("type inconnu")
                )))
            }
        }
        let cfg = (self.config)();
        if let Some(size) = info.size {
            if size > cfg.max_bytes {
                return Err(DownloadError::TooLarge { size: mb(size), max: mb(cfg.max_bytes) });
            }
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let job = DownloadJob {
            id,
            url: info.url.clone(),
            final_url: info.final_url.clone(),
            provider: Provider::DirectHttp,
            file_name: info.file_name.clone(),
            format: info.format.clone(),
            total_bytes: info.size,
            received_bytes: 0,
            speed: None,
            status: DownloadStatus::Downloading,
            error: None,
            resumable: info.resumable,
            resumes: 0,
            library_id: None,
            created_at: now_ms(),
            title: None,
            quality: None,
            media: None,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.jobs.lock().push(Entry { job: job.clone(), cancel: Arc::clone(&cancel) });
        self.notify();
        let me = Arc::clone(self);
        tokio::spawn(async move { me.run(id, info, cfg, cancel).await });
        Ok(job)
    }

    /// Demande l'annulation ; le fichier partiel est supprimé par la tâche.
    pub fn cancel(&self, id: u64) -> Result<(), DownloadError> {
        let jobs = self.jobs.lock();
        let e = jobs.iter().find(|e| e.job.id == id).ok_or(DownloadError::NotFound)?;
        if e.job.status.is_cancellable() {
            e.cancel.store(true, Ordering::Release);
        }
        Ok(())
    }

    /// Retire les téléchargements terminés, échoués ou annulés de la liste.
    pub fn clear_finished(&self) {
        self.jobs.lock().retain(|e| e.job.status.is_active());
        self.notify();
    }

    /// Annule tout (fermeture de l'application).
    pub fn cancel_all(&self) {
        for e in self.jobs.lock().iter() {
            e.cancel.store(true, Ordering::Release);
        }
    }

    pub(in crate::downloads) fn notify(&self) {
        self.sink.changed(self.list());
    }

    pub(in crate::downloads) fn update(&self, id: u64, f: impl FnOnce(&mut DownloadJob)) {
        if let Some(e) = self.jobs.lock().iter_mut().find(|e| e.job.id == id) {
            f(&mut e.job);
        }
    }

    pub(in crate::downloads) fn finish(&self, id: u64, status: DownloadStatus, error: Option<String>) {
        self.update(id, |j| {
            j.status = status;
            j.error = error;
            j.speed = None;
        });
        self.notify();
    }

    async fn run(self: Arc<Self>, id: u64, info: UrlInfo, cfg: DownloadConfig, cancel: Arc<AtomicBool>) {
        let partial_dir = cfg.dest_dir.join(PARTIAL_DIR);
        let part = partial_dir.join(format!("{id}-{}.part", now_ms()));
        let result = self.download(id, &info, &cfg, &cancel, &partial_dir, &part).await;
        match result {
            Ok(()) => {}
            Err(None) => {
                let _ = tokio::fs::remove_file(&part).await;
                log::info!("téléchargement {id} annulé");
                self.finish(id, DownloadStatus::Cancelled, None);
                return;
            }
            Err(Some(e)) => {
                let _ = tokio::fs::remove_file(&part).await;
                log::warn!("téléchargement {id} échoué : {e}");
                self.finish(id, DownloadStatus::Failed, Some(e.to_string()));
                return;
            }
        }

        // Fichier complet : nom définitif (jamais d'écrasement), puis vérification et import.
        let dest = unique_destination(&cfg.dest_dir, &info.file_name);
        if let Err(e) = tokio::fs::rename(&part, &dest).await {
            let _ = tokio::fs::remove_file(&part).await;
            self.finish(id, DownloadStatus::Failed, Some(DownloadError::Io(e.to_string()).to_string()));
            return;
        }
        self.import_downloaded(id, dest).await;
    }

    /// Vérification par libmpv et ajout à la bibliothèque d'un fichier complet ; un fichier
    /// illisible est supprimé.
    pub(in crate::downloads) async fn import_downloaded(&self, id: u64, dest: PathBuf) {
        self.update(id, |j| {
            j.status = DownloadStatus::Importing;
            j.speed = None;
        });
        self.notify();
        let import = Arc::clone(&self.import);
        let d2 = dest.clone();
        let imported = tokio::task::spawn_blocking(move || import(&d2)).await.unwrap_or_else(|e| Err(e.to_string()));
        match imported {
            Ok(library_id) => {
                log::info!("téléchargement {id} terminé : {}", dest.display());
                self.update(id, |j| j.library_id = Some(library_id));
                self.finish(id, DownloadStatus::Completed, None);
            }
            Err(e) => {
                // Contenu illisible : il n'a rien à faire sur le disque.
                let _ = tokio::fs::remove_file(&dest).await;
                self.finish(id, DownloadStatus::Failed, Some(format!("le fichier reçu n'est pas une vidéo lisible : {e}")));
            }
        }
    }

    /// `Err(None)` = annulé ; `Err(Some(e))` = échec.
    async fn download(
        &self,
        id: u64,
        info: &UrlInfo,
        cfg: &DownloadConfig,
        cancel: &AtomicBool,
        partial_dir: &Path,
        part: &Path,
    ) -> Result<(), Option<DownloadError>> {
        let io = |e: std::io::Error| Some(DownloadError::Io(e.to_string()));
        tokio::fs::create_dir_all(partial_dir).await.map_err(io)?;
        let mut file = tokio::fs::File::create(part).await.map_err(io)?;
        let url = Url::parse(&info.url).map_err(|_| Some(DownloadError::InvalidUrl(info.url.clone())))?;
        let mut received: u64 = 0;
        let mut resumes = 0u32;
        let mut retries = 0u32;

        loop {
            if cancel.load(Ordering::Acquire) {
                return Err(None);
            }
            let from = (received > 0).then_some(received);
            let outcome = match get_following(&self.client, &url, from, None, self.policy).await {
                Ok((_, resp)) => self.receive(id, resp, &mut file, &mut received, cfg, cancel).await,
                Err(e) => Err(Some(e)),
            };
            let err = match outcome {
                Ok(Attempt::Done) => break,
                Ok(Attempt::Interrupted(e)) => e,
                Err(None) => return Err(None),
                Err(Some(e)) if e.is_transient() => e,
                Err(Some(e)) => return Err(Some(e)),
            };
            // Coupure : reprise si possible.
            let can_resume = info.resumable && received > 0;
            if can_resume && resumes < MAX_RESUMES {
                resumes += 1;
                self.update(id, |j| j.resumes = resumes);
                log::info!("téléchargement {id} : reprise {resumes}/{MAX_RESUMES} à {received} octets ({err})");
            } else if received == 0 && retries < 2 {
                retries += 1;
            } else {
                let pct = self.get(id).and_then(|j| j.total_bytes).filter(|t| *t > 0).map(|t| received * 100 / t);
                let at = pct.map(|p| format!(" à {p} %")).unwrap_or_default();
                let hint = if info.resumable { "" } else { " — ce serveur ne permet pas la reprise" };
                return Err(Some(DownloadError::Interrupted(format!("Téléchargement interrompu{at} : {}{hint}", err.detail()))));
            }
            let wait = Duration::from_millis(500 * 2u64.pow(resumes.max(retries)));
            for _ in 0..(wait.as_millis() / 100) {
                if cancel.load(Ordering::Acquire) {
                    return Err(None);
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
        file.flush().await.map_err(io)?;
        file.sync_all().await.map_err(io)?;
        Ok(())
    }

    async fn receive(
        &self,
        id: u64,
        mut resp: reqwest::Response,
        file: &mut tokio::fs::File,
        received: &mut u64,
        cfg: &DownloadConfig,
        cancel: &AtomicBool,
    ) -> Result<Attempt, Option<DownloadError>> {
        let io = |e: std::io::Error| Some(DownloadError::Io(e.to_string()));
        let status = resp.status();
        let total = match status {
            StatusCode::PARTIAL_CONTENT => {
                let (start, total) = parse_content_range(resp.headers())
                    .ok_or_else(|| Some(DownloadError::Http("réponse partielle sans Content-Range".into())))?;
                if start != *received {
                    // Le serveur ne reprend pas où on l'attend : on recommence proprement.
                    rewind(file).await.map_err(io)?;
                    *received = 0;
                    return Ok(Attempt::Interrupted(DownloadError::Http("reprise refusée par le serveur".into())));
                }
                total
            }
            StatusCode::OK => {
                if *received > 0 {
                    // Range ignoré : le serveur renvoie tout, on repart de zéro.
                    rewind(file).await.map_err(io)?;
                    *received = 0;
                }
                content_length(resp.headers())
            }
            s => return Err(Some(http_status_error(s))),
        };
        if let Some(t) = total {
            if t > cfg.max_bytes {
                return Err(Some(DownloadError::TooLarge { size: mb(t), max: mb(cfg.max_bytes) }));
            }
            self.update(id, |j| j.total_bytes = Some(t));
        }

        let mut last_emit = Instant::now() - PROGRESS_INTERVAL;
        let (mut win_start, mut win_bytes) = (Instant::now(), 0u64);
        let mut speed: Option<f64> = None;
        loop {
            if cancel.load(Ordering::Acquire) {
                return Err(None);
            }
            let chunk = match resp.chunk().await {
                Ok(Some(c)) => c,
                Ok(None) => break,
                Err(e) => return Ok(Attempt::Interrupted(net_error(e))),
            };
            if *received + chunk.len() as u64 > cfg.max_bytes {
                return Err(Some(DownloadError::TooLarge { size: mb(*received + chunk.len() as u64), max: mb(cfg.max_bytes) }));
            }
            file.write_all(&chunk).await.map_err(io)?;
            *received += chunk.len() as u64;
            win_bytes += chunk.len() as u64;
            let el = win_start.elapsed().as_secs_f64();
            if el >= 0.5 {
                let inst = win_bytes as f64 / el;
                speed = Some(speed.map_or(inst, |s| s * 0.6 + inst * 0.4));
                win_start = Instant::now();
                win_bytes = 0;
            }
            if last_emit.elapsed() >= PROGRESS_INTERVAL {
                last_emit = Instant::now();
                let r = *received;
                self.update(id, |j| {
                    j.received_bytes = r;
                    j.speed = speed;
                });
                self.sink.progress(DownloadProgress { id, received_bytes: r, total_bytes: total, speed });
            }
        }
        let r = *received;
        self.update(id, |j| j.received_bytes = r);
        self.sink.progress(DownloadProgress { id, received_bytes: r, total_bytes: total, speed });
        match total {
            Some(t) if r < t => Ok(Attempt::Interrupted(DownloadError::Network(format!(
                "connexion fermée par le serveur ({} sur {} octets)",
                r, t
            )))),
            _ => Ok(Attempt::Done),
        }
    }
}

/// Vide le fichier partiel et replace le curseur au début.
async fn rewind(file: &mut tokio::fs::File) -> std::io::Result<()> {
    use tokio::io::AsyncSeekExt;
    file.set_len(0).await?;
    file.seek(std::io::SeekFrom::Start(0)).await?;
    Ok(())
}
