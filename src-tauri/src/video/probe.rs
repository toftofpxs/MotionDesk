//! Analyse d'un fichier vidéo avec libmpv (FFmpeg intégré) : métadonnées et miniature JPEG.
//!
//! Une instance mpv éphémère, sans fenêtre ni audio (`vo=image`), décode une seule image à
//! 10 % de la durée et l'écrit dans un dossier temporaire. Aucun programme externe n'est lancé.

use std::ffi::{c_char, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;

use super::ffi::{self, MpvHandle, MpvLib};

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MediaInfo {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration: Option<f64>,
    pub fps: Option<f64>,
    pub video_codec: Option<String>,
}

const TIMEOUT: Duration = Duration::from_secs(30);
/// Largeur maximale des miniatures (le ratio est conservé).
pub const THUMB_WIDTH: u32 = 480;

struct Core {
    lib: &'static MpvLib,
    h: *mut MpvHandle,
}

impl Drop for Core {
    fn drop(&mut self) {
        // SAFETY: handle créé par mpv_create, détruit une seule fois.
        unsafe { (self.lib.terminate_destroy)(self.h) }
    }
}

fn c(s: &str) -> CString {
    CString::new(s.replace('\0', "")).expect("NUL retiré")
}

impl Core {
    fn opt(&self, k: &str, v: &str) -> Result<(), String> {
        let (k2, v2) = (c(k), c(v));
        // SAFETY: chaînes valides pendant l'appel.
        let rc = unsafe { (self.lib.set_option_string)(self.h, k2.as_ptr(), v2.as_ptr()) };
        if rc < 0 {
            Err(format!("option {k} : {}", ffi::error_string(rc)))
        } else {
            Ok(())
        }
    }

    fn get_str(&self, name: &str) -> Option<String> {
        let n = c(name);
        // SAFETY: chaîne libérée par mpv_free.
        unsafe {
            let p = (self.lib.get_property_string)(self.h, n.as_ptr());
            if p.is_null() {
                return None;
            }
            let s = CStr::from_ptr(p).to_string_lossy().into_owned();
            (self.lib.free)(p as *mut c_void);
            Some(s).filter(|s| !s.is_empty())
        }
    }

    fn get_f64(&self, name: &str) -> Option<f64> {
        let n = c(name);
        let mut out = 0f64;
        // SAFETY: double valide pour MPV_FORMAT_DOUBLE.
        let rc = unsafe { (self.lib.get_property)(self.h, n.as_ptr(), ffi::MPV_FORMAT_DOUBLE, &mut out as *mut f64 as *mut c_void) };
        (rc >= 0 && out.is_finite()).then_some(out)
    }

    fn get_i64(&self, name: &str) -> Option<i64> {
        let n = c(name);
        let mut out = 0i64;
        // SAFETY: int64 valide pour MPV_FORMAT_INT64.
        let rc = unsafe { (self.lib.get_property)(self.h, n.as_ptr(), ffi::MPV_FORMAT_INT64, &mut out as *mut i64 as *mut c_void) };
        (rc >= 0).then_some(out)
    }
}

/// Image JPEG à extraire : position et largeur maximale.
struct FrameSpec<'a> {
    dest: &'a Path,
    /// Valeur de l'option `start` de mpv (`10%`, `12.5`…).
    start: String,
    max_width: Option<u32>,
    quality: u8,
}

/// Analyse `path`. Si `thumbnail` est fourni, y écrit une miniature JPEG.
pub fn probe(path: &Path, thumbnail: Option<&Path>) -> Result<MediaInfo, String> {
    run(path, thumbnail.map(|dest| FrameSpec { dest, start: "10%".into(), max_width: Some(THUMB_WIDTH), quality: 82 }))
}

/// Extrait une image en pleine définition à `at` secondes (10 % de la durée par défaut).
pub fn extract_frame(path: &Path, at: Option<f64>, dest: &Path) -> Result<MediaInfo, String> {
    let start = match at {
        Some(t) if t.is_finite() && t > 0.0 => format!("{t:.3}"),
        _ => "10%".into(),
    };
    run(path, Some(FrameSpec { dest, start, max_width: None, quality: 95 }))
}

fn run(path: &Path, thumbnail: Option<FrameSpec<'_>>) -> Result<MediaInfo, String> {
    let lib = ffi::lib()?;
    let src = path.to_str().ok_or("chemin non UTF-8")?;
    // SAFETY: appel FFI sans précondition.
    let h = unsafe { (lib.create)() };
    if h.is_null() {
        return Err("mpv_create a échoué".into());
    }
    let core = Core { lib, h };

    let tmp = thumbnail.as_ref().map(|_| std::env::temp_dir().join(format!("motiondesk-thumb-{}-{}", std::process::id(), unique())));
    if let Some(t) = &tmp {
        std::fs::create_dir_all(t).map_err(|e| format!("dossier temporaire : {e}"))?;
    }
    let result = (|| {
        for (k, v) in [
            ("config", "no"),
            ("terminal", "no"),
            ("load-scripts", "no"),
            ("ytdl", "no"),
            ("input-default-bindings", "no"),
            ("ao", "null"),
            ("aid", "no"),
            ("sid", "no"),
            ("hwdec", "no"),
            ("idle", "no"),
            ("keep-open", "no"),
        ] {
            core.opt(k, v)?;
        }
        match (&tmp, &thumbnail) {
            (Some(dir), Some(spec)) => {
                core.opt("vo", "image")?;
                core.opt("vo-image-format", "jpg")?;
                core.opt("vo-image-jpeg-quality", &spec.quality.to_string())?;
                core.opt("vo-image-outdir", dir.to_str().ok_or("chemin temporaire non UTF-8")?)?;
                core.opt("frames", "1")?;
                core.opt("start", &spec.start)?;
                if let Some(w) = spec.max_width {
                    core.opt("vf", &format!("lavfi=[scale=w='min({w},iw)':h=-2]"))?;
                }
                core.opt("pause", "no")?;
            }
            _ => {
                // Métadonnées seules : rien n'est décodé, on s'arrête après le chargement.
                core.opt("vo", "null")?;
                core.opt("pause", "yes")?;
            }
        }
        // SAFETY: handle configuré.
        let rc = unsafe { (lib.initialize)(h) };
        if rc < 0 {
            return Err(format!("mpv_initialize : {}", ffi::error_string(rc)));
        }
        let (cmd, file) = (c("loadfile"), c(src));
        let mut argv: [*const c_char; 3] = [cmd.as_ptr(), file.as_ptr(), std::ptr::null()];
        // SAFETY: tableau terminé par NULL ; aucun interpréteur de commandes.
        let rc = unsafe { (lib.command)(h, argv.as_mut_ptr()) };
        if rc < 0 {
            return Err(format!("chargement : {}", ffi::error_string(rc)));
        }

        let mut info: Option<MediaInfo> = None;
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if Instant::now() > deadline {
                return Err("analyse trop longue (délai dépassé)".into());
            }
            // SAFETY: seul ce thread attend les événements de cette instance.
            let ev = unsafe { &*(lib.wait_event)(h, 1.0) };
            match ev.event_id {
                ffi::MPV_EVENT_FILE_LOADED => {
                    let codec = core.get_str("current-tracks/video/codec");
                    if codec.is_none() {
                        return Err("aucune piste vidéo dans ce fichier".into());
                    }
                    info = Some(MediaInfo {
                        width: core.get_i64("current-tracks/video/demux-w").map(|v| v as u32),
                        height: core.get_i64("current-tracks/video/demux-h").map(|v| v as u32),
                        duration: core.get_f64("duration"),
                        fps: core.get_f64("current-tracks/video/demux-fps").or_else(|| core.get_f64("container-fps")),
                        video_codec: codec,
                    });
                    if tmp.is_none() {
                        break;
                    }
                }
                ffi::MPV_EVENT_END_FILE => {
                    if !ev.data.is_null() {
                        // SAFETY: data pointe sur mpv_event_end_file.
                        let ef = unsafe { &*(ev.data as *const ffi::MpvEventEndFile) };
                        if ef.reason == ffi::MPV_END_FILE_REASON_ERROR {
                            return Err(format!("fichier illisible : {}", ffi::error_string(ef.error)));
                        }
                    }
                    break;
                }
                ffi::MPV_EVENT_SHUTDOWN => break,
                _ => {}
            }
        }
        let info = info.ok_or("format non reconnu")?;
        if let (Some(dir), Some(dest)) = (&tmp, thumbnail.as_ref().map(|s| s.dest)) {
            let jpg = std::fs::read_dir(dir)
                .map_err(|e| e.to_string())?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .find(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("jpg")))
                .ok_or("miniature non produite")?;
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::copy(&jpg, dest).map_err(|e| format!("écriture de la miniature : {e}"))?;
        }
        Ok(info)
    })();
    drop(core);
    if let Some(t) = tmp {
        let _ = std::fs::remove_dir_all(t);
    }
    result
}

fn unique() -> u128 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    t ^ N.fetch_add(1, Ordering::Relaxed) as u128
}

/// Dossier des miniatures sous le dossier de données de l'application.
pub fn thumbnail_path(dir: &Path, id: i64) -> PathBuf {
    dir.join(format!("{id}.jpg"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn media(name: &str) -> Option<PathBuf> {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../test-media").join(name);
        p.is_file().then_some(p)
    }

    #[test]
    fn probes_metadata_and_writes_thumbnail() {
        let Some(p) = media("testsrc2-1080p.mp4") else {
            eprintln!("vidéo de test absente : test ignoré");
            return;
        };
        if ffi::lib().is_err() {
            eprintln!("libmpv absente : test ignoré");
            return;
        }
        let out = std::env::temp_dir().join(format!("motiondesk-probe-{}.jpg", unique()));
        let info = probe(&p, Some(&out)).unwrap();
        assert_eq!((info.width, info.height), (Some(1920), Some(1080)));
        assert_eq!(info.video_codec.as_deref(), Some("h264"));
        assert!((info.duration.unwrap() - 8.0).abs() < 0.2, "{:?}", info.duration);
        assert!((info.fps.unwrap() - 30.0).abs() < 0.5);
        let bytes = std::fs::read(&out).unwrap();
        assert_eq!(&bytes[..2], &[0xFF, 0xD8], "JPEG valide");
        std::fs::remove_file(out).unwrap();
    }

    #[test]
    fn probes_metadata_only() {
        let Some(p) = media("testsrc2-1080p60.mp4") else { return };
        if ffi::lib().is_err() {
            return;
        }
        let info = probe(&p, None).unwrap();
        assert_eq!(info.width, Some(1920));
        assert!((info.fps.unwrap() - 60.0).abs() < 0.5);
    }

    #[test]
    fn rejects_non_video_files() {
        if ffi::lib().is_err() {
            return;
        }
        let f = std::env::temp_dir().join(format!("motiondesk-fake-{}.mp4", unique()));
        std::fs::write(&f, b"ceci n'est pas une video").unwrap();
        assert!(probe(&f, None).is_err());
        std::fs::remove_file(f).unwrap();
    }
}
