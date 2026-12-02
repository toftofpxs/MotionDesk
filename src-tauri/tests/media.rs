//! Tests réels du fournisseur « plateformes vidéo » (yt-dlp) : réseau et outils requis
//! (`scripts/fetch-tools.ps1`), donc ignorés par défaut.
//!
//!   cargo test --test media -- --ignored --test-threads=1 --nocapture
//!
//! Vidéo utilisée : MEDIA_TEST_URL, ou à défaut une vidéo YouTube publique en 4K60.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use motiondesk_lib::downloads::media::{MediaTools, VideoCodec};
use motiondesk_lib::downloads::{
    DownloadConfig, DownloadJob, DownloadManager, DownloadProgress, DownloadSink, DownloadStatus, ImportFn, MediaChoice, MediaContext,
    NetPolicy, Provider,
};
use parking_lot::Mutex;

const DEFAULT_URL: &str = "https://www.youtube.com/watch?v=LXb3EKWsInQ";

fn url() -> String {
    std::env::var("MEDIA_TEST_URL").unwrap_or_else(|_| DEFAULT_URL.into())
}

fn tools_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../vendor/tools")
}

#[derive(Default)]
struct Sink {
    progress: Mutex<Vec<DownloadProgress>>,
    statuses: Mutex<Vec<DownloadStatus>>,
}

impl DownloadSink for Sink {
    fn changed(&self, jobs: Vec<DownloadJob>) {
        if let Some(j) = jobs.last() {
            let mut s = self.statuses.lock();
            if s.last() != Some(&j.status) {
                s.push(j.status);
            }
        }
    }
    fn progress(&self, p: DownloadProgress) {
        self.progress.lock().push(p);
    }
}

struct Bench {
    mgr: Arc<DownloadManager>,
    sink: Arc<Sink>,
    dir: PathBuf,
    imported: Arc<Mutex<Vec<PathBuf>>>,
}

fn bench(max_bytes: u64) -> Option<Bench> {
    if !tools_dir().join("yt-dlp.exe").is_file() {
        eprintln!("outils absents : lancez scripts/fetch-tools.ps1");
        return None;
    }
    let dir = std::env::temp_dir().join(format!("motiondesk-media-{}-{}", std::process::id(), motiondesk_lib::database::now_ms()));
    std::fs::create_dir_all(&dir).unwrap();
    let imported = Arc::new(Mutex::new(Vec::new()));
    let imp = Arc::clone(&imported);
    // Import simulé : le contrôle libmpv est couvert par les tests HTTP.
    let import: ImportFn = Arc::new(move |p: &Path| {
        assert!(p.is_file() && std::fs::metadata(p).unwrap().len() > 0);
        imp.lock().push(p.to_path_buf());
        Ok(42)
    });
    let d = dir.clone();
    let sink = Arc::new(Sink::default());
    let mgr = DownloadManager::new(NetPolicy::default(), Arc::new(move || DownloadConfig { dest_dir: d.clone(), max_bytes }), import, sink.clone())
        .unwrap();
    mgr.set_media(MediaContext {
        tools: Arc::new(MediaTools::new(&[tools_dir()], dir.join("user-tools"))),
        hwdec: Arc::new(|| true),
    });
    Some(Bench { mgr, sink, dir, imported })
}

async fn wait_done(m: &DownloadManager, id: u64, limit: Duration) -> DownloadJob {
    let t0 = Instant::now();
    loop {
        let j = m.get(id).unwrap();
        if !j.status.is_active() {
            return j;
        }
        assert!(t0.elapsed() < limit, "délai dépassé : {j:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn partial_entries(dir: &Path) -> usize {
    std::fs::read_dir(dir.join(".motiondesk-partial")).map(|r| r.count()).unwrap_or(0)
}

#[tokio::test]
#[ignore]
async fn tools_status() {
    let Some(b) = bench(u64::MAX) else { return };
    let s = b.mgr.media_tools().unwrap().status().await;
    println!("{s:?}");
    assert!(s.available && s.deno && s.ffmpeg, "{s:?}");
    assert!(!s.ytdlp_updated_copy);
}

#[tokio::test]
#[ignore]
async fn analyze_lists_qualities() {
    let Some(b) = bench(u64::MAX) else { return };
    let a = b.mgr.analyze(&url()).await.unwrap();
    let motiondesk_lib::downloads::Analysis::Media { info } = a else { panic!("page attendue : {a:?}") };
    println!("« {} » ({}, {:?} s) — GPU {:?}", info.title, info.site, info.duration, info.decode);
    for v in &info.variants {
        println!(
            "  {:>4}p{:<3} {:<6} hdr={:<5} audio={:<5} hw={:<5} {:>10?} {}{}",
            v.height,
            v.fps,
            v.codec.label(),
            v.hdr,
            v.has_audio,
            v.hw_decode,
            v.size,
            v.format_id,
            if v.recommended { "  ← conseillé" } else { "" }
        );
    }
    assert!(!info.variants.is_empty());
    assert!(info.can_merge_audio && !info.audio.is_empty());
    if url() == DEFAULT_URL {
        assert!(info.variants.iter().any(|v| v.height == 2160 && v.fps == 60), "4K60 attendue");
        assert!(info.variants.iter().any(|v| v.codec == VideoCodec::H264));
    }
    // Une adresse locale n'est jamais transmise à yt-dlp.
    assert!(b.mgr.analyze("http://127.0.0.1/watch?v=x").await.is_err());
    assert!(b.mgr.probe_media("http://192.168.1.1/").await.is_err());
}

#[tokio::test]
#[ignore]
async fn downloads_low_quality_with_audio() {
    let Some(b) = bench(u64::MAX) else { return };
    let info = b.mgr.probe_media(&url()).await.unwrap();
    // Plus petite variante vidéo seule, avec ajout du son (assemblage ffmpeg).
    let v = info.variants.iter().filter(|v| !v.has_audio && v.codec == VideoCodec::H264).min_by_key(|v| v.height).unwrap();
    let job = b.mgr.start_media(&url(), MediaChoice { format_id: v.format_id.clone(), with_audio: true }).await.unwrap();
    assert_eq!(job.provider, Provider::Media);
    assert!(job.quality.as_deref().unwrap().contains("avec son"), "{:?}", job.quality);
    let done = wait_done(&b.mgr, job.id, Duration::from_secs(300)).await;
    assert_eq!(done.status, DownloadStatus::Completed, "{:?}", done.error);
    assert_eq!(done.library_id, Some(42));
    let files = b.imported.lock().clone();
    assert_eq!(files.len(), 1);
    let f = &files[0];
    println!("fichier : {} ({} octets)", f.display(), std::fs::metadata(f).unwrap().len());
    assert_eq!(f.parent().unwrap(), b.dir);
    assert_eq!(f.extension().unwrap(), "mp4");
    assert!(!b.sink.progress.lock().is_empty());
    assert!(b.sink.statuses.lock().contains(&DownloadStatus::Processing), "{:?}", b.sink.statuses.lock());
    assert_eq!(partial_entries(&b.dir), 0, "dossier de travail supprimé");
}

#[tokio::test]
#[ignore]
async fn cancel_kills_and_cleans_up() {
    let Some(b) = bench(u64::MAX) else { return };
    let info = b.mgr.probe_media(&url()).await.unwrap();
    let v = info.variants.iter().max_by_key(|v| (v.height, v.size)).unwrap();
    let job = b.mgr.start_media(&url(), MediaChoice { format_id: v.format_id.clone(), with_audio: true }).await.unwrap();
    // Attend le début effectif du transfert.
    let t0 = Instant::now();
    while b.mgr.get(job.id).unwrap().received_bytes == 0 {
        assert!(t0.elapsed() < Duration::from_secs(60), "aucun octet reçu");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    b.mgr.cancel(job.id).unwrap();
    let done = wait_done(&b.mgr, job.id, Duration::from_secs(30)).await;
    assert_eq!(done.status, DownloadStatus::Cancelled);
    assert!(b.imported.lock().is_empty());
    assert_eq!(partial_entries(&b.dir), 0, "dossier de travail supprimé après annulation");
}

#[tokio::test]
#[ignore]
async fn size_limit_is_enforced() {
    let Some(b) = bench(10 * 1024 * 1024) else { return };
    let info = b.mgr.probe_media(&url()).await.unwrap();
    let big = info.variants.iter().find(|v| v.size.is_some_and(|s| s > 50 * 1024 * 1024)).unwrap();
    let e = b.mgr.start_media(&url(), MediaChoice { format_id: big.format_id.clone(), with_audio: false }).await.unwrap_err();
    assert!(e.to_string().contains("trop volumineux"), "{e}");
}
