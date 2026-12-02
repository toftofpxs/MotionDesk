//! Exécution de yt-dlp : analyse (`-J`) et téléchargement, suivi de progression, annulation.
//!
//! * Processus lancé directement (tableau d'arguments, jamais d'interpréteur de commandes), sans
//!   fenêtre console, configuration de l'utilisateur et extensions ignorées (`--ignore-config`,
//!   `--no-plugin-dirs`), URL placée après `--` (ne peut pas être prise pour une option).
//! * Chaque processus est rattaché à un « job object » Windows fermé à l'annulation : yt-dlp,
//!   ffmpeg et Deno sont tous arrêtés, rien ne reste en arrière-plan.
//! * Le téléchargement se fait dans un dossier de travail propre à la tâche, dans le dossier
//!   partiel de MotionDesk ; il est supprimé quoi qu'il arrive.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

use super::tools::MediaTools;
use super::{audio_for, check_info, select_audio, select_variants, variant_label, AudioTrack, MediaInfo, RawInfo, VideoVariant};
use crate::database::now_ms;
use crate::downloads::manager::{Entry, MAX_ACTIVE, PARTIAL_DIR, PROGRESS_INTERVAL};
use crate::downloads::net::validate_url;
use crate::downloads::{mb, DownloadConfig, DownloadError, DownloadJob, DownloadManager, DownloadProgress, DownloadStatus, MediaChoice, MediaContext, Provider};
use crate::library::{has_video_extension, sanitize_file_name, unique_destination};
use crate::video::hwdecode;

const PROBE_TIMEOUT: Duration = Duration::from_secs(90);
const CACHE_TTL: Duration = Duration::from_secs(3600);
const CACHE_MAX: usize = 8;
const PROGRESS_TEMPLATE: &str = "download:MDPROG %(progress.status)s %(progress.downloaded_bytes)s %(progress.total_bytes)s %(progress.total_bytes_estimate)s %(progress.speed)s %(info.format_id)s";
const POST_TEMPLATE: &str = "postprocess:MDPOST %(progress.status)s %(progress.postprocessor)s";
const FILE_PRINT: &str = "after_move:MDFILE %(filepath)s";
/// Conteneurs acceptés à l'assemblage, dans l'ordre de préférence (MKV accepte tout).
const MERGE_FORMATS: &str = "mp4/webm/mkv";

// ---------------------------------------------------------------------------------------------
// Processus
// ---------------------------------------------------------------------------------------------

/// Commande prête à lancer : sans console, sortie en UTF-8, tuée si abandonnée.
pub fn tool_command(exe: &Path) -> Command {
    let mut c = Command::new(exe);
    c.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONUTF8", "1")
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

/// Arbre de processus (job object Windows) : sa fermeture termine tous les processus rattachés,
/// y compris ceux lancés par yt-dlp (ffmpeg, Deno).
pub struct ProcessTree(#[cfg(windows)] isize);

impl ProcessTree {
    #[cfg(windows)]
    pub fn attach(child: &Child) -> Option<Self> {
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::{CloseHandle, HANDLE};
        use windows::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        let process = HANDLE(child.raw_handle()?);
        unsafe {
            let job = CreateJobObjectW(None, PCWSTR::null()).ok()?;
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const core::ffi::c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
            .and_then(|_| AssignProcessToJobObject(job, process));
            if let Err(e) = ok {
                log::warn!("rattachement de yt-dlp à un job object impossible : {e}");
                let _ = CloseHandle(job);
                return None;
            }
            Some(Self(job.0 as isize))
        }
    }

    #[cfg(not(windows))]
    pub fn attach(_child: &Child) -> Option<Self> {
        Some(Self())
    }
}

#[cfg(windows)]
impl Drop for ProcessTree {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(windows::Win32::Foundation::HANDLE(self.0 as *mut core::ffi::c_void));
        }
    }
}

/// Lance la commande et attend sa fin (sortie complète), avec une limite de temps.
pub async fn output_with_timeout(mut cmd: Command, timeout: Duration) -> Result<Output, String> {
    let child = cmd.spawn().map_err(|e| format!("lancement impossible : {e}"))?;
    let _tree = ProcessTree::attach(&child);
    match tokio::time::timeout(timeout, child.wait_with_output()).await {
        Ok(r) => r.map_err(|e| e.to_string()),
        Err(_) => Err(format!("pas de réponse après {} s", timeout.as_secs())),
    }
}

fn base_args(tools: &MediaTools) -> Vec<OsString> {
    let mut a: Vec<OsString> = [
        "--ignore-config",
        "--no-plugin-dirs",
        "--no-playlist",
        "--no-warnings",
        "--no-mtime",
        "--socket-timeout",
        "30",
        "--retries",
        "5",
        "--fragment-retries",
        "5",
    ]
    .iter()
    .map(OsString::from)
    .collect();
    a.push("--cache-dir".into());
    a.push(tools.cache_dir().into_os_string());
    if let Some(deno) = tools.deno() {
        // Uniquement le Deno livré, jamais un moteur trouvé dans le PATH.
        a.push("--no-js-runtimes".into());
        a.push("--js-runtimes".into());
        let mut v = OsString::from("deno:");
        v.push(deno.as_os_str());
        a.push(v);
    }
    if let Some(ff) = tools.ffmpeg() {
        a.push("--ffmpeg-location".into());
        a.push(ff.into_os_string());
    }
    a
}

// ---------------------------------------------------------------------------------------------
// Sortie de yt-dlp
// ---------------------------------------------------------------------------------------------

#[derive(Debug, PartialEq)]
pub enum Line {
    Progress { format_id: String, finished: bool, downloaded: Option<u64>, total: Option<u64>, speed: Option<f64> },
    Post { started: bool, processor: String },
    File(PathBuf),
    Other,
}

fn num(s: &str) -> Option<f64> {
    s.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0)
}

pub fn parse_line(line: &str) -> Line {
    let line = line.trim_end_matches(['\r', '\n']);
    if let Some(rest) = line.strip_prefix("MDPROG ") {
        let mut it = rest.splitn(6, ' ');
        let (Some(status), Some(dl), Some(total), Some(est), Some(speed), Some(id)) =
            (it.next(), it.next(), it.next(), it.next(), it.next(), it.next())
        else {
            return Line::Other;
        };
        return Line::Progress {
            format_id: id.to_string(),
            finished: status == "finished",
            downloaded: num(dl).map(|v| v as u64),
            total: num(total).or_else(|| num(est)).map(|v| v as u64),
            speed: num(speed),
        };
    }
    if let Some(rest) = line.strip_prefix("MDPOST ") {
        let (status, name) = rest.split_once(' ').unwrap_or((rest, ""));
        return Line::Post { started: status == "started", processor: name.to_string() };
    }
    if let Some(p) = line.strip_prefix("MDFILE ") {
        return Line::File(PathBuf::from(p.trim()));
    }
    Line::Other
}

/// Message lisible à partir de la sortie d'erreur de yt-dlp.
pub fn friendly_error(stderr: &str) -> String {
    let err = stderr
        .lines()
        .rev()
        .find_map(|l| l.trim().strip_prefix("ERROR:"))
        .map(str::trim)
        .unwrap_or_else(|| stderr.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("erreur inconnue"));
    let low = err.to_lowercase();
    let known = [
        ("sign in to confirm your age", "vidéo soumise à une restriction d'âge : elle ne peut pas être téléchargée sans compte"),
        ("confirm you", "la plateforme demande une vérification (anti-robot) : réessayez plus tard ou mettez à jour yt-dlp"),
        ("private video", "vidéo privée"),
        ("members-only", "vidéo réservée aux membres de la chaîne"),
        ("join this channel", "vidéo réservée aux membres de la chaîne"),
        ("not available in your country", "vidéo indisponible dans votre pays"),
        ("unsupported url", "aucune vidéo reconnue à cette adresse"),
        ("requested format is not available", "cette qualité n'est plus proposée : relancez l'analyse"),
        ("http error 403", "accès refusé par la plateforme (403) : mettez à jour yt-dlp puis réessayez"),
        ("http error 404", "vidéo introuvable (404)"),
        ("http error 429", "trop de requêtes vers la plateforme (429) : réessayez dans quelques minutes"),
        ("video unavailable", "vidéo indisponible (supprimée ou rendue privée)"),
        ("is not a valid url", "adresse invalide"),
        ("drm", "vidéo protégée par DRM : téléchargement impossible"),
        ("file is larger than max-filesize", "fichier plus volumineux que la limite de téléchargement"),
    ];
    for (k, msg) in known {
        if low.contains(k) {
            return msg.to_string();
        }
    }
    // « [youtube] abc123: message » → « message ».
    let msg = match err.strip_prefix('[').and_then(|r| r.split_once("] ")) {
        Some((_, rest)) => rest.split_once(": ").map_or(rest, |(_, m)| m),
        None => err,
    };
    msg.chars().take(300).collect()
}

fn merged_ext(video: &str, audio: Option<&str>) -> &'static str {
    match (video, audio) {
        ("mp4", Some("m4a")) | ("mp4", None) => "mp4",
        ("webm", Some("webm")) | ("webm", None) => "webm",
        (_, None) if video == "mkv" => "mkv",
        (_, None) => "mp4",
        _ => "mkv",
    }
}

// ---------------------------------------------------------------------------------------------
// Intégration au gestionnaire
// ---------------------------------------------------------------------------------------------

impl DownloadManager {
    fn media_ctx(&self) -> Result<MediaContext, DownloadError> {
        self.media.lock().clone().ok_or_else(|| DownloadError::Media("module plateformes vidéo indisponible".into()))
    }

    fn cached_media(&self, url: &str) -> Option<MediaInfo> {
        let mut c = self.media_cache.lock();
        c.retain(|(_, t, _)| t.elapsed() < CACHE_TTL);
        c.iter().find(|(u, _, _)| u == url).map(|(_, _, i)| i.clone())
    }

    /// Analyse une page avec yt-dlp : titre, variantes vidéo, pistes audio.
    pub async fn probe_media(&self, raw: &str) -> Result<MediaInfo, DownloadError> {
        let url = validate_url(raw, self.policy)?;
        let ctx = self.media_ctx()?;
        let exe = ctx.tools.ytdlp().ok_or_else(|| DownloadError::Media("yt-dlp introuvable".into()))?;
        let mut cmd = tool_command(&exe);
        cmd.args(base_args(&ctx.tools)).args(["--dump-single-json", "--", url.as_str()]);
        let started = Instant::now();
        let out = output_with_timeout(cmd, PROBE_TIMEOUT).await.map_err(|e| DownloadError::Media(format!("yt-dlp : {e}")))?;
        if !out.status.success() {
            return Err(DownloadError::Media(friendly_error(&String::from_utf8_lossy(&out.stderr))));
        }
        let raw_info: RawInfo = serde_json::from_slice(&out.stdout)
            .map_err(|e| DownloadError::Media(format!("réponse de yt-dlp illisible : {e}")))?;
        check_info(&raw_info).map_err(DownloadError::Media)?;
        let caps = hwdecode::caps();
        let hwdec = (ctx.hwdec)();
        let variants = select_variants(&raw_info.formats, raw_info.duration, &caps, hwdec);
        if variants.is_empty() {
            return Err(DownloadError::Media("aucun flux vidéo téléchargeable sur cette page".into()));
        }
        let info = MediaInfo {
            url: url.to_string(),
            title: raw_info.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| "Vidéo".into()),
            uploader: raw_info.uploader.clone().or(raw_info.channel.clone()),
            duration: raw_info.duration,
            site: raw_info.extractor_key.clone().unwrap_or_else(|| "Web".into()),
            audio: select_audio(&raw_info.formats, raw_info.duration),
            variants,
            can_merge_audio: ctx.tools.ffmpeg().is_some(),
            decode: caps,
            hwdec_enabled: hwdec,
        };
        log::info!(
            "analyse yt-dlp de {} : « {} », {} variantes ({} ms)",
            info.url,
            info.title,
            info.variants.len(),
            started.elapsed().as_millis()
        );
        let mut c = self.media_cache.lock();
        c.retain(|(u, _, _)| *u != info.url);
        c.push((info.url.clone(), Instant::now(), info.clone()));
        if c.len() > CACHE_MAX {
            c.remove(0);
        }
        Ok(info)
    }

    /// Démarre le téléchargement d'une variante analysée (nouvelle analyse si trop ancienne).
    pub async fn start_media(self: &Arc<Self>, raw: &str, choice: MediaChoice) -> Result<DownloadJob, DownloadError> {
        if self.active_count() >= MAX_ACTIVE {
            return Err(DownloadError::Busy(MAX_ACTIVE));
        }
        let url = validate_url(raw, self.policy)?.to_string();
        let ctx = self.media_ctx()?;
        let info = match self.cached_media(&url) {
            Some(i) => i,
            None => self.probe_media(&url).await?,
        };
        let video = info
            .variants
            .iter()
            .find(|v| v.format_id == choice.format_id)
            .cloned()
            .ok_or_else(|| DownloadError::Media("cette qualité n'est plus proposée : relancez l'analyse".into()))?;
        let audio = if choice.with_audio && !video.has_audio {
            if !info.can_merge_audio {
                return Err(DownloadError::Media("ffmpeg est absent : le son ne peut pas être ajouté".into()));
            }
            audio_for(&video.ext, &info.audio).cloned()
        } else {
            None
        };
        let expected = match (video.size, audio.as_ref().map(|a| a.size)) {
            (Some(v), Some(Some(a))) => Some(v + a),
            (Some(v), None) => Some(v),
            _ => None,
        };
        let cfg = (self.config)();
        if let Some(size) = expected {
            if size > cfg.max_bytes {
                return Err(DownloadError::TooLarge { size: mb(size), max: mb(cfg.max_bytes) });
            }
        }
        let ext = merged_ext(&video.ext, audio.as_ref().map(|a| a.ext.as_str()));
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let job = DownloadJob {
            id,
            url: url.clone(),
            final_url: url.clone(),
            provider: Provider::Media,
            file_name: sanitize_file_name(&format!("{}.{ext}", info.title)),
            format: Some(ext.to_string()),
            total_bytes: expected,
            received_bytes: 0,
            speed: None,
            status: DownloadStatus::Downloading,
            error: None,
            resumable: false,
            resumes: 0,
            library_id: None,
            created_at: now_ms(),
            title: Some(info.title.clone()),
            quality: Some(variant_label(&video, audio.is_some())),
            media: Some(choice),
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.jobs.lock().push(Entry { job: job.clone(), cancel: Arc::clone(&cancel) });
        self.notify();
        log::info!("téléchargement {id} (yt-dlp) : {url} en {}", job.quality.as_deref().unwrap_or(""));
        let me = Arc::clone(self);
        let title = info.title.clone();
        tokio::spawn(async move { me.run_media(id, url, title, video, audio, expected, cfg, cancel, ctx).await });
        Ok(job)
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_media(
        self: Arc<Self>,
        id: u64,
        url: String,
        title: String,
        video: VideoVariant,
        audio: Option<AudioTrack>,
        expected: Option<u64>,
        cfg: DownloadConfig,
        cancel: Arc<AtomicBool>,
        ctx: MediaContext,
    ) {
        let work = cfg.dest_dir.join(PARTIAL_DIR).join(format!("media-{id}-{}", now_ms()));
        let result = self.media_download(id, &url, &video, audio.as_ref(), expected, &cfg, &cancel, &ctx.tools, &work).await;
        let file = match result {
            Ok(f) => f,
            Err(None) => {
                remove_work_dir(&work).await;
                log::info!("téléchargement {id} annulé");
                self.finish(id, DownloadStatus::Cancelled, None);
                return;
            }
            Err(Some(e)) => {
                remove_work_dir(&work).await;
                log::warn!("téléchargement {id} échoué : {e}");
                self.finish(id, DownloadStatus::Failed, Some(e.to_string()));
                return;
            }
        };
        let ext = file.extension().and_then(|e| e.to_str()).unwrap_or("mp4").to_ascii_lowercase();
        let dest = unique_destination(&cfg.dest_dir, &format!("{title}.{ext}"));
        let moved = tokio::fs::rename(&file, &dest).await;
        remove_work_dir(&work).await;
        if let Err(e) = moved {
            self.finish(id, DownloadStatus::Failed, Some(DownloadError::Io(e.to_string()).to_string()));
            return;
        }
        let name = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.update(id, |j| {
            j.file_name = name;
            j.format = Some(ext.clone());
        });
        self.import_downloaded(id, dest).await;
    }

    /// `Err(None)` = annulé ; `Err(Some(e))` = échec. Renvoie le fichier produit.
    #[allow(clippy::too_many_arguments)]
    async fn media_download(
        &self,
        id: u64,
        url: &str,
        video: &VideoVariant,
        audio: Option<&AudioTrack>,
        expected: Option<u64>,
        cfg: &DownloadConfig,
        cancel: &AtomicBool,
        tools: &MediaTools,
        work: &Path,
    ) -> Result<PathBuf, Option<DownloadError>> {
        let exe = tools.ytdlp().ok_or_else(|| Some(DownloadError::Media("yt-dlp introuvable".into())))?;
        tokio::fs::create_dir_all(work).await.map_err(|e| Some(DownloadError::Io(e.to_string())))?;
        let format = match audio {
            Some(a) => format!("{}+{}", video.format_id, a.format_id),
            None => video.format_id.clone(),
        };
        let mut cmd = tool_command(&exe);
        cmd.args(base_args(tools))
            .args(["-f", &format, "--merge-output-format", MERGE_FORMATS])
            .args(["--max-filesize", &cfg.max_bytes.to_string()])
            .args(["--no-simulate", "--print", FILE_PRINT])
            .args(["--progress", "--newline", "--progress-delta", "0.25"])
            .args(["--progress-template", PROGRESS_TEMPLATE, "--progress-template", POST_TEMPLATE])
            .arg("-P")
            .arg(work)
            .args(["-o", "video.%(ext)s", "--", url]);
        let mut child = cmd.spawn().map_err(|e| Some(DownloadError::Media(format!("lancement de yt-dlp impossible : {e}"))))?;
        let tree = ProcessTree::attach(&child);

        // Sortie d'erreur lue en parallèle : yt-dlp y écrit les étapes de post-traitement
        // (transmises par le canal) et ses erreurs (dernières lignes conservées pour le message).
        let stderr = child.stderr.take();
        let (post_tx, mut post_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let err_task = tokio::spawn(async move {
            let mut tail: Vec<String> = Vec::new();
            if let Some(s) = stderr {
                let mut lines = BufReader::new(s).lines();
                while let Ok(Some(l)) = lines.next_line().await {
                    if let Line::Post { started: true, processor } = parse_line(&l) {
                        let _ = post_tx.send(processor);
                        continue;
                    }
                    if tail.len() >= 40 {
                        tail.remove(0);
                    }
                    tail.push(l);
                }
            }
            tail.join("\n")
        });
        let mut processing = false;

        let stdout = child.stdout.take().ok_or_else(|| Some(DownloadError::Media("sortie de yt-dlp indisponible".into())))?;
        let mut lines = BufReader::new(stdout).lines();
        let mut parts: HashMap<String, (u64, Option<u64>)> = HashMap::new();
        let mut final_file: Option<PathBuf> = None;
        let mut last_emit = Instant::now() - PROGRESS_INTERVAL;
        let mut speed: Option<f64> = None;
        let mut too_large: Option<u64> = None;

        let abort = |child: &mut Child, tree: Option<ProcessTree>| {
            drop(tree);
            let _ = child.start_kill();
        };

        loop {
            let line = tokio::select! {
                l = lines.next_line() => l,
                Some(processor) = post_rx.recv() => {
                    if !processing && (processor == "Merger" || processor.starts_with("Fixup")) {
                        processing = true;
                        self.update(id, |j| {
                            j.status = DownloadStatus::Processing;
                            j.speed = None;
                        });
                        self.notify();
                    }
                    continue;
                }
                _ = tokio::time::sleep(Duration::from_millis(200)) => {
                    if cancel.load(Ordering::Acquire) {
                        abort(&mut child, tree);
                        let _ = child.wait().await;
                        return Err(None);
                    }
                    continue;
                }
            };
            let line = match line {
                Ok(Some(l)) => l,
                Ok(None) => break,
                Err(e) => {
                    log::warn!("lecture de la sortie de yt-dlp : {e}");
                    break;
                }
            };
            match parse_line(&line) {
                Line::Progress { format_id, finished, downloaded, total, speed: s } => {
                    let e = parts.entry(format_id).or_insert((0, None));
                    if let Some(d) = downloaded {
                        e.0 = d;
                    }
                    if total.is_some() {
                        e.1 = total;
                    }
                    if finished {
                        e.1 = Some(e.0);
                    }
                    speed = s.or(speed);
                    let received: u64 = parts.values().map(|p| p.0).sum();
                    if received > cfg.max_bytes {
                        too_large = Some(received);
                        break;
                    }
                    // Total : tailles annoncées par yt-dlp, complétées par l'estimation de l'analyse.
                    let announced: u64 = parts.values().map(|p| p.1.unwrap_or(p.0)).sum();
                    let total = expected.map_or(announced, |x| x.max(announced)).max(received);
                    if last_emit.elapsed() >= PROGRESS_INTERVAL || finished {
                        last_emit = Instant::now();
                        self.update(id, |j| {
                            j.received_bytes = received;
                            j.total_bytes = Some(total);
                            j.speed = speed;
                        });
                        self.sink.progress(DownloadProgress { id, received_bytes: received, total_bytes: Some(total), speed });
                    }
                }
                Line::File(p) => final_file = Some(p),
                _ => {}
            }
        }
        if let Some(size) = too_large {
            abort(&mut child, tree);
            let _ = child.wait().await;
            return Err(Some(DownloadError::TooLarge { size: mb(size), max: mb(cfg.max_bytes) }));
        }
        let status = child.wait().await.map_err(|e| Some(DownloadError::Media(e.to_string())))?;
        drop(tree);
        let stderr = err_task.await.unwrap_or_default();
        if cancel.load(Ordering::Acquire) {
            return Err(None);
        }
        if !status.success() {
            return Err(Some(DownloadError::Media(friendly_error(&stderr))));
        }
        // Le chemin imprimé doit désigner un fichier du dossier de travail ; sinon on le cherche.
        let file = final_file.filter(|p| p.starts_with(work) && p.is_file()).or_else(|| find_video(work));
        file.ok_or_else(|| Some(DownloadError::Media("yt-dlp n'a produit aucun fichier vidéo".into())))
    }
}

fn find_video(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.is_file() && has_video_extension(p))
}

/// Suppression du dossier de travail (quelques essais : les fichiers d'un processus tué peuvent
/// rester verrouillés un court instant sous Windows).
async fn remove_work_dir(dir: &Path) {
    for _ in 0..10 {
        match tokio::fs::remove_dir_all(dir).await {
            Ok(()) => return,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) => tokio::time::sleep(Duration::from_millis(300)).await,
        }
    }
    log::warn!("dossier de travail non supprimé : {}", dir.display());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_progress_lines() {
        assert_eq!(
            parse_line("MDPROG downloading 1024 2638953 NA 31823.76 160"),
            Line::Progress { format_id: "160".into(), finished: false, downloaded: Some(1024), total: Some(2638953), speed: Some(31823.76) }
        );
        assert_eq!(
            parse_line("MDPROG downloading 5000 NA 90000.5 NA hls-1080p\r"),
            Line::Progress { format_id: "hls-1080p".into(), finished: false, downloaded: Some(5000), total: Some(90000), speed: None }
        );
        assert!(matches!(parse_line("MDPROG finished 10 10 NA NA 139"), Line::Progress { finished: true, .. }));
        assert_eq!(parse_line("MDPOST started Merger"), Line::Post { started: true, processor: "Merger".into() });
        assert_eq!(parse_line(r"MDFILE C:\t\video.mp4"), Line::File(PathBuf::from(r"C:\t\video.mp4")));
        assert_eq!(parse_line("MDPROG cassé"), Line::Other);
        assert_eq!(parse_line("[youtube] Extracting URL"), Line::Other);
    }

    #[test]
    fn friendly_errors() {
        assert_eq!(friendly_error("ERROR: [youtube] abc: Private video. Sign in if you've been granted access"), "vidéo privée");
        assert!(friendly_error("ERROR: Unsupported URL: https://exemple.com/").contains("aucune vidéo"));
        assert!(friendly_error("WARNING: x\nERROR: [youtube] abc: Sign in to confirm you’re not a bot").contains("vérification"));
        assert_eq!(friendly_error("ERROR: [vimeo] 123: Quelque chose d'inattendu"), "Quelque chose d'inattendu");
        assert_eq!(friendly_error(""), "erreur inconnue");
    }

    #[test]
    fn container_choice() {
        assert_eq!(merged_ext("mp4", Some("m4a")), "mp4");
        assert_eq!(merged_ext("webm", Some("webm")), "webm");
        assert_eq!(merged_ext("mp4", Some("webm")), "mkv");
        assert_eq!(merged_ext("webm", None), "webm");
    }
}
