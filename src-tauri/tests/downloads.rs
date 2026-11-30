//! Tests d'intégration du gestionnaire de téléchargements contre un vrai serveur HTTP local.
//! La politique `allow_loopback` n'existe que pour ces tests (l'application bloque 127.0.0.1).
//!
//!   cargo test --test downloads -- --test-threads=1

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use motiondesk_lib::database::Database;
use motiondesk_lib::downloads::{
    DownloadConfig, DownloadError, DownloadManager, DownloadSink, ImportFn, NetPolicy, ResourceKind,
};
use motiondesk_lib::downloads::{DownloadJob, DownloadProgress, DownloadStatus};
use motiondesk_lib::library::{import_one, ImportOptions};
use parking_lot::Mutex;

// ---------------------------------------------------------------------------------------------
// Serveur HTTP de test
// ---------------------------------------------------------------------------------------------

struct Server {
    port: u16,
    hits: Arc<AtomicUsize>,
}

fn video_bytes() -> Option<Arc<Vec<u8>>> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../test-media/testsrc2-1080p.mp4");
    std::fs::read(p).ok().map(Arc::new)
}

fn parse_range(h: &str, len: usize) -> Option<(usize, usize)> {
    let r = h.strip_prefix("bytes=")?;
    let (a, b) = r.split_once('-')?;
    let a: usize = a.parse().ok()?;
    let b: usize = if b.is_empty() { len - 1 } else { b.parse::<usize>().ok()?.min(len - 1) };
    (a <= b && a < len).then_some((a, b))
}

fn write_head(s: &mut TcpStream, status: &str, headers: &[(&str, String)]) {
    let mut h = format!("HTTP/1.1 {status}\r\nConnection: close\r\n");
    for (k, v) in headers {
        h.push_str(&format!("{k}: {v}\r\n"));
    }
    h.push_str("\r\n");
    let _ = s.write_all(h.as_bytes());
}

/// Sert `data` en respectant Range si `ranges`. `cut` : n'envoie que la moitié du corps d'une
/// réponse complète puis ferme (coupure réseau simulée). `slow` : envoi par paquets espacés.
fn serve_bytes(s: &mut TcpStream, data: &[u8], ct: &str, range: Option<&str>, ranges: bool, cut: bool, slow: bool, extra: &[(&str, String)]) {
    let len = data.len();
    let mut headers: Vec<(&str, String)> = vec![("Content-Type", ct.to_string())];
    if ranges {
        headers.push(("Accept-Ranges", "bytes".into()));
    }
    headers.extend(extra.iter().cloned());
    let (status, body): (&str, &[u8]) = match range.filter(|_| ranges).and_then(|r| parse_range(r, len)) {
        Some((a, b)) => {
            headers.push(("Content-Range", format!("bytes {a}-{b}/{len}")));
            ("206 Partial Content", &data[a..=b])
        }
        None => ("200 OK", data),
    };
    headers.push(("Content-Length", body.len().to_string()));
    write_head(s, status, &headers);
    let send = if cut && status.starts_with("200") { &body[..body.len() / 2] } else { body };
    if slow {
        for c in send.chunks(64 * 1024) {
            if s.write_all(c).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    } else {
        let _ = s.write_all(send);
    }
}

fn handle(mut s: TcpStream, video: Arc<Vec<u8>>, port: u16) {
    let mut reader = BufReader::new(s.try_clone().unwrap());
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
    let mut range = None;
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h).is_err() || h == "\r\n" || h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            if k.eq_ignore_ascii_case("range") {
                range = Some(v.trim().to_string());
            }
        }
    }
    let r = range.as_deref();
    let redirect = |s: &mut TcpStream, to: &str| write_head(s, "302 Found", &[("Location", to.to_string()), ("Content-Length", "0".into())]);
    match path.as_str() {
        "/video.mp4" => serve_bytes(&mut s, &video, "video/mp4", r, true, false, false, &[]),
        "/dl" => serve_bytes(
            &mut s,
            &video,
            "application/octet-stream",
            r,
            true,
            false,
            false,
            &[("Content-Disposition", "attachment; filename*=UTF-8''Mon%20clip%20%C3%A9t%C3%A9.mp4".into())],
        ),
        "/page" => {
            let body = b"<!doctype html><html><body><video src=x.mp4></video></body></html>";
            serve_bytes(&mut s, body, "text/html; charset=utf-8", r, false, false, false, &[]);
        }
        "/redirect" => redirect(&mut s, "/video.mp4"),
        "/redirect-abs" => redirect(&mut s, &format!("http://127.0.0.1:{port}/video.mp4")),
        "/redirect-private" => redirect(&mut s, "http://10.0.0.1/x.mp4"),
        "/redirect-metadata" => redirect(&mut s, "http://169.254.169.254/latest/meta-data"),
        "/redirect-file" => redirect(&mut s, "file:///C:/Windows/win.ini"),
        "/redirect-loop" => redirect(&mut s, "/redirect-loop"),
        "/flaky.mp4" => serve_bytes(&mut s, &video, "video/mp4", r, true, r.is_none(), false, &[]),
        "/cut-noranges.mp4" => serve_bytes(&mut s, &video, "video/mp4", r, false, true, false, &[]),
        "/slow.mp4" => serve_bytes(&mut s, &video, "video/mp4", r, true, false, true, &[]),
        "/fake.mp4" => {
            let body = "<html>pas une vidéo</html>".repeat(40);
            serve_bytes(&mut s, body.as_bytes(), "video/mp4", r, true, false, false, &[]);
        }
        "/huge.mp4" => {
            let total: u64 = 10 * 1024 * 1024 * 1024;
            write_head(
                &mut s,
                "206 Partial Content",
                &[
                    ("Content-Type", "video/mp4".into()),
                    ("Accept-Ranges", "bytes".into()),
                    ("Content-Range", format!("bytes 0-63/{total}")),
                    ("Content-Length", "64".into()),
                ],
            );
            let _ = s.write_all(&video[..64]);
        }
        "/nolength.mp4" => {
            write_head(&mut s, "200 OK", &[("Content-Type", "video/mp4".into())]);
            let _ = s.write_all(&video);
        }
        "/image.png" => serve_bytes(&mut s, b"\x89PNG\r\n\x1a\n0000", "image/png", r, false, false, false, &[]),
        _ => write_head(&mut s, "404 Not Found", &[("Content-Length", "0".into())]),
    }
    let _ = s.flush();
}

fn server(video: Arc<Vec<u8>>) -> Server {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let h2 = Arc::clone(&hits);
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            h2.fetch_add(1, Ordering::Relaxed);
            let v = Arc::clone(&video);
            std::thread::spawn(move || handle(s, v, port));
        }
    });
    Server { port, hits }
}

// ---------------------------------------------------------------------------------------------
// Banc d'essai
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
struct Sink {
    progress: Mutex<Vec<DownloadProgress>>,
    changes: AtomicUsize,
}

impl DownloadSink for Sink {
    fn changed(&self, _jobs: Vec<DownloadJob>) {
        self.changes.fetch_add(1, Ordering::Relaxed);
    }
    fn progress(&self, p: DownloadProgress) {
        self.progress.lock().push(p);
    }
}

struct Bench {
    mgr: Arc<DownloadManager>,
    sink: Arc<Sink>,
    db: Arc<Database>,
    dir: PathBuf,
    base: String,
    video: Arc<Vec<u8>>,
    srv: Server,
}

fn bench(policy: NetPolicy, max_bytes: u64) -> Option<Bench> {
    let video = video_bytes()?;
    if motiondesk_lib::video::ffi::lib().is_err() {
        return None;
    }
    let srv = server(Arc::clone(&video));
    let dir = std::env::temp_dir().join(format!("motiondesk-dl-{}-{}", std::process::id(), srv.port));
    std::fs::create_dir_all(&dir).unwrap();
    let db = Arc::new(Database::in_memory().unwrap());
    let thumbs = dir.join("thumbs");
    let (d2, db2) = (dir.clone(), Arc::clone(&db));
    let import: ImportFn = Arc::new(move |p: &Path| {
        let o = import_one(&db2, p, &ImportOptions { copy_to: Some(&d2), thumbnails_dir: &thumbs });
        match (o.item, o.error) {
            (Some(i), _) => Ok(i.record.id),
            (None, e) => Err(e.unwrap_or_default()),
        }
    });
    let d3 = dir.clone();
    let sink = Arc::new(Sink::default());
    let mgr = DownloadManager::new(
        policy,
        Arc::new(move || DownloadConfig { dest_dir: d3.clone(), max_bytes }),
        import,
        sink.clone(),
    )
    .unwrap();
    let base = format!("http://127.0.0.1:{}", srv.port);
    Some(Bench { mgr, sink, db, dir, base, video, srv })
}

const TEST: NetPolicy = NetPolicy { allow_loopback: true };
const GB: u64 = 1024 * 1024 * 1024;

async fn wait_done(m: &DownloadManager, id: u64) -> DownloadJob {
    let t0 = Instant::now();
    loop {
        let j = m.get(id).unwrap();
        if !j.status.is_active() {
            return j;
        }
        assert!(t0.elapsed() < Duration::from_secs(60), "délai dépassé : {j:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Fichiers présents dans le dossier de destination (hors miniatures et partiels).
fn files_in(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect()
}

fn partials_in(dir: &Path) -> usize {
    std::fs::read_dir(dir.join(".motiondesk-partial")).map(|r| r.count()).unwrap_or(0)
}

macro_rules! bench_or_skip {
    ($policy:expr, $max:expr) => {
        match bench($policy, $max) {
            Some(b) => b,
            None => {
                eprintln!("vidéo de test ou libmpv absente : test ignoré");
                return;
            }
        }
    };
}

// ---------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn inspects_direct_video_page_and_other_types() {
    let b = bench_or_skip!(TEST, 4 * GB);
    let v = b.mgr.inspect(&format!("{}/video.mp4", b.base)).await.unwrap();
    assert_eq!(v.kind, ResourceKind::Video);
    assert_eq!(v.format.as_deref(), Some("mp4"));
    assert_eq!(v.size, Some(b.video.len() as u64));
    assert!(v.resumable);
    assert_eq!(v.file_name, "video.mp4");

    let d = b.mgr.inspect(&format!("{}/dl", b.base)).await.unwrap();
    assert_eq!(d.kind, ResourceKind::Video, "octet-stream reconnu par signature");
    assert_eq!(d.file_name, "Mon clip été.mp4");

    assert_eq!(b.mgr.inspect(&format!("{}/page", b.base)).await.unwrap().kind, ResourceKind::WebPage);
    assert_eq!(b.mgr.inspect(&format!("{}/image.png", b.base)).await.unwrap().kind, ResourceKind::Other);

    let r = b.mgr.inspect(&format!("{}/redirect", b.base)).await.unwrap();
    assert!(r.redirected && r.final_url.ends_with("/video.mp4"));

    let e = b.mgr.inspect(&format!("{}/missing.mp4", b.base)).await.unwrap_err();
    assert!(e.to_string().contains("404"), "{e}");
    let _ = std::fs::remove_dir_all(&b.dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn downloads_verifies_and_imports_into_library() {
    let b = bench_or_skip!(TEST, 4 * GB);
    let job = b.mgr.start(&format!("{}/dl", b.base)).await.unwrap();
    let done = wait_done(&b.mgr, job.id).await;
    assert_eq!(done.status, DownloadStatus::Completed, "{:?}", done.error);
    assert_eq!(done.received_bytes, b.video.len() as u64);

    let item = b.db.get_video(done.library_id.unwrap()).unwrap().unwrap();
    assert!(item.path.ends_with("Mon clip été.mp4"), "{}", item.path);
    assert_eq!(std::fs::read(&item.path).unwrap(), *b.video, "contenu identique octet pour octet");
    assert_eq!((item.width, item.height), (Some(1920), Some(1080)));
    assert!(item.thumbnail.as_deref().is_some_and(|t| Path::new(t).is_file()), "miniature générée");
    assert!(item.managed);
    assert_eq!(partials_in(&b.dir), 0, "aucun fichier partiel résiduel");
    assert!(!b.sink.progress.lock().is_empty(), "progression émise");

    // Deuxième téléchargement du même fichier : nom unique, aucun écrasement.
    let j2 = b.mgr.start(&format!("{}/dl", b.base)).await.unwrap();
    let d2 = wait_done(&b.mgr, j2.id).await;
    assert_eq!(d2.status, DownloadStatus::Completed, "{:?}", d2.error);
    let p2 = b.db.get_video(d2.library_id.unwrap()).unwrap().unwrap().path;
    assert!(p2.ends_with("Mon clip été (2).mp4"), "{p2}");
    let _ = std::fs::remove_dir_all(&b.dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn follows_safe_redirects_and_blocks_dangerous_ones() {
    let b = bench_or_skip!(TEST, 4 * GB);
    let j = b.mgr.start(&format!("{}/redirect-abs", b.base)).await.unwrap();
    assert_eq!(wait_done(&b.mgr, j.id).await.status, DownloadStatus::Completed);

    for (path, expect) in [
        ("/redirect-private", "10.0.0.1"),
        ("/redirect-metadata", "169.254.169.254"),
        ("/redirect-file", "file"),
        ("/redirect-loop", "trop de redirections"),
    ] {
        let e = b.mgr.inspect(&format!("{}{path}", b.base)).await.unwrap_err();
        assert!(e.to_string().contains(expect), "{path} : {e}");
        assert!(b.mgr.start(&format!("{}{path}", b.base)).await.is_err());
    }
    let _ = std::fs::remove_dir_all(&b.dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn default_policy_blocks_loopback_before_any_connection() {
    let b = bench_or_skip!(NetPolicy::default(), 4 * GB);
    let before = b.srv.hits.load(Ordering::Relaxed);
    for u in [format!("{}/video.mp4", b.base), format!("http://localhost:{}/video.mp4", b.srv.port)] {
        let e = b.mgr.inspect(&u).await.unwrap_err();
        assert!(matches!(e, DownloadError::Blocked(_)), "{u} : {e}");
    }
    assert_eq!(b.srv.hits.load(Ordering::Relaxed), before, "le serveur local n'a jamais été contacté");
    let _ = std::fs::remove_dir_all(&b.dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn resumes_after_connection_cut_with_range() {
    let b = bench_or_skip!(TEST, 4 * GB);
    let j = b.mgr.start(&format!("{}/flaky.mp4", b.base)).await.unwrap();
    let done = wait_done(&b.mgr, j.id).await;
    assert_eq!(done.status, DownloadStatus::Completed, "{:?}", done.error);
    assert!(done.resumes >= 1, "au moins une reprise attendue");
    let path = b.db.get_video(done.library_id.unwrap()).unwrap().unwrap().path;
    assert_eq!(std::fs::read(path).unwrap(), *b.video, "fichier reconstitué identique");
    let _ = std::fs::remove_dir_all(&b.dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn interrupted_download_without_range_is_reported() {
    let b = bench_or_skip!(TEST, 4 * GB);
    let j = b.mgr.start(&format!("{}/cut-noranges.mp4", b.base)).await.unwrap();
    let done = wait_done(&b.mgr, j.id).await;
    assert_eq!(done.status, DownloadStatus::Failed);
    let err = done.error.unwrap();
    println!("message affiché : {err}");
    assert!(err.contains("interrompu") && err.contains("reprise") && !err.contains("erreur réseau"), "{err}");
    assert!(files_in(&b.dir).is_empty() && partials_in(&b.dir) == 0, "aucun fichier incomplet conservé");
    let _ = std::fs::remove_dir_all(&b.dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_stops_and_cleans_up() {
    let b = bench_or_skip!(TEST, 4 * GB);
    let j = b.mgr.start(&format!("{}/slow.mp4", b.base)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(600)).await;
    let mid = b.mgr.get(j.id).unwrap();
    assert!(mid.received_bytes > 0 && mid.received_bytes < b.video.len() as u64, "{mid:?}");
    b.mgr.cancel(j.id).unwrap();
    let done = wait_done(&b.mgr, j.id).await;
    assert_eq!(done.status, DownloadStatus::Cancelled);
    assert!(files_in(&b.dir).is_empty() && partials_in(&b.dir) == 0);
    assert!(b.db.list_videos().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&b.dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn rejects_pages_and_non_videos_and_cleans_fake_files() {
    let b = bench_or_skip!(TEST, 4 * GB);
    let e = b.mgr.start(&format!("{}/page", b.base)).await.unwrap_err();
    assert!(e.to_string().contains("page web"), "{e}");
    assert!(b.mgr.start(&format!("{}/image.png", b.base)).await.is_err());

    // Le serveur prétend servir du MP4 mais envoie du HTML : refusé après vérification libmpv.
    let j = b.mgr.start(&format!("{}/fake.mp4", b.base)).await.unwrap();
    let done = wait_done(&b.mgr, j.id).await;
    assert_eq!(done.status, DownloadStatus::Failed);
    assert!(done.error.unwrap().contains("pas une vidéo lisible"));
    assert!(files_in(&b.dir).is_empty(), "le faux fichier est supprimé");
    let _ = std::fs::remove_dir_all(&b.dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn enforces_size_limit_announced_or_streamed() {
    let b = bench_or_skip!(TEST, 1024 * 1024);
    let e = b.mgr.start(&format!("{}/huge.mp4", b.base)).await.unwrap_err();
    assert!(matches!(e, DownloadError::TooLarge { .. }), "{e}");

    // Taille non annoncée : la limite est appliquée pendant le flux.
    let j = b.mgr.start(&format!("{}/nolength.mp4", b.base)).await.unwrap();
    let done = wait_done(&b.mgr, j.id).await;
    assert_eq!(done.status, DownloadStatus::Failed);
    assert!(done.error.unwrap().contains("trop volumineux"));
    assert!(files_in(&b.dir).is_empty() && partials_in(&b.dir) == 0);
    let _ = std::fs::remove_dir_all(&b.dir);
}

// ---------------------------------------------------------------------------------------------
// Internet réel (exécution manuelle : cargo test --test downloads -- --ignored --nocapture)
// ---------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
#[ignore = "nécessite Internet"]
async fn real_internet_download_and_tls_validation() {
    let b = bench_or_skip!(NetPolicy::default(), 4 * GB);
    // Big Buck Bunny (Blender Foundation, CC BY 3.0) : vidéo libre de 1 Mo.
    let url = "https://test-videos.co.uk/vids/bigbuckbunny/mp4/h264/360/Big_Buck_Bunny_360_10s_1MB.mp4";
    let info = b.mgr.inspect(url).await.unwrap();
    println!("inspection : {:?} {:?} {:?} reprise={}", info.kind, info.format, info.size, info.resumable);
    assert_eq!(info.kind, ResourceKind::Video);
    let j = b.mgr.start(url).await.unwrap();
    let done = wait_done(&b.mgr, j.id).await;
    assert_eq!(done.status, DownloadStatus::Completed, "{:?}", done.error);
    let item = b.db.get_video(done.library_id.unwrap()).unwrap().unwrap();
    println!("importé : {} {:?}x{:?} {:?} s", item.name, item.width, item.height, item.duration);

    let page = b.mgr.inspect("https://example.com/").await.unwrap();
    assert_eq!(page.kind, ResourceKind::WebPage);

    // Certificats invalides : refus systématique (validation TLS jamais désactivée).
    for bad in ["https://expired.badssl.com/", "https://self-signed.badssl.com/", "https://wrong.host.badssl.com/"] {
        let e = b.mgr.inspect(bad).await.unwrap_err();
        println!("{bad} → {e}");
        assert!(matches!(e, DownloadError::Network(_)), "{bad} : {e}");
    }
    let _ = std::fs::remove_dir_all(&b.dir);
}
