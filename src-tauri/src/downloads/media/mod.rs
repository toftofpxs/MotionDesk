//! Fournisseur « plateformes vidéo » (YouTube, Vimeo, X, TikTok…) basé sur yt-dlp.
//!
//! * `tools.rs`  : localisation de yt-dlp, Deno et ffmpeg (inclus dans l'installation), mise à jour
//!   de yt-dlp dans une copie propre à l'utilisateur.
//! * `runner.rs` : exécution (processus séparé, arguments en tableau, jamais d'interpréteur de
//!   commandes, arbre de processus tué à l'annulation) et intégration au gestionnaire.
//! * ce fichier  : lecture du JSON de yt-dlp, sélection des variantes proposées, recommandation.
//!
//! L'URL est validée par [`super::net::validate_url`] avant d'être passée à yt-dlp (après `--`).
//! Le fichier obtenu suit le même pipeline que le HTTP direct : limite de taille, vérification
//! par libmpv, import. Rien de ce qui est téléchargé n'est exécuté.

pub mod runner;
pub mod tools;

use serde::{Deserialize, Serialize};

use crate::video::hwdecode::DecodeCaps;

pub use tools::{MediaTools, ToolsStatus};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum VideoCodec {
    H264,
    Hevc,
    Vp9,
    Av1,
    Other,
}

impl VideoCodec {
    pub fn from_vcodec(v: &str) -> Self {
        let v = v.to_ascii_lowercase();
        if v.starts_with("avc") || v.starts_with("h264") {
            VideoCodec::H264
        } else if v.starts_with("hvc") || v.starts_with("hev") || v.starts_with("h265") {
            VideoCodec::Hevc
        } else if v.starts_with("vp09") || v.starts_with("vp9") {
            VideoCodec::Vp9
        } else if v.starts_with("av01") || v.starts_with("av1") {
            VideoCodec::Av1
        } else {
            VideoCodec::Other
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            VideoCodec::H264 => "H.264",
            VideoCodec::Hevc => "HEVC",
            VideoCodec::Vp9 => "VP9",
            VideoCodec::Av1 => "AV1",
            VideoCodec::Other => "autre",
        }
    }

    /// Décodé par le GPU (si l'accélération matérielle est activée dans MotionDesk).
    pub fn hw_decoded(self, caps: &DecodeCaps, hdr: bool) -> bool {
        match self {
            VideoCodec::H264 => caps.h264,
            VideoCodec::Hevc => caps.hevc,
            VideoCodec::Vp9 => if hdr { caps.vp9_10bit } else { caps.vp9 },
            VideoCodec::Av1 => caps.av1,
            VideoCodec::Other => false,
        }
    }
}

/// Variante vidéo proposée à l'utilisateur.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VideoVariant {
    pub format_id: String,
    pub codec: VideoCodec,
    pub width: Option<u32>,
    pub height: u32,
    /// Images par seconde arrondies (30, 60…).
    pub fps: u32,
    pub hdr: bool,
    /// Le format contient déjà le son (pas d'assemblage nécessaire).
    pub has_audio: bool,
    /// Taille exacte ou estimée, en octets.
    pub size: Option<u64>,
    pub size_exact: bool,
    pub ext: String,
    pub hw_decode: bool,
    /// Variante conseillée pour ce couple définition / fréquence.
    pub recommended: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AudioTrack {
    pub format_id: String,
    pub ext: String,
    pub codec: String,
    pub bitrate_kbps: Option<f64>,
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaInfo {
    /// Adresse analysée (celle saisie, validée).
    pub url: String,
    pub title: String,
    pub uploader: Option<String>,
    pub duration: Option<f64>,
    /// Site reconnu par yt-dlp (« Youtube », « Vimeo »…).
    pub site: String,
    pub variants: Vec<VideoVariant>,
    /// Meilleures pistes audio séparées (au plus une par conteneur : m4a, webm…).
    pub audio: Vec<AudioTrack>,
    pub can_merge_audio: bool,
    pub decode: DecodeCaps,
    pub hwdec_enabled: bool,
}

// ---------------------------------------------------------------------------------------------
// JSON de yt-dlp (-J) : seuls les champs utiles, tous optionnels.
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct RawInfo {
    #[serde(rename = "_type")]
    pub kind: Option<String>,
    pub title: Option<String>,
    pub uploader: Option<String>,
    pub channel: Option<String>,
    pub duration: Option<f64>,
    pub extractor_key: Option<String>,
    pub is_live: Option<bool>,
    pub live_status: Option<String>,
    #[serde(default)]
    pub formats: Vec<RawFormat>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RawFormat {
    pub format_id: String,
    pub ext: Option<String>,
    pub vcodec: Option<String>,
    pub acodec: Option<String>,
    #[serde(default, deserialize_with = "de_count")]
    pub width: Option<u32>,
    #[serde(default, deserialize_with = "de_count")]
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub tbr: Option<f64>,
    pub abr: Option<f64>,
    #[serde(default, deserialize_with = "de_count")]
    pub filesize: Option<u64>,
    #[serde(default, deserialize_with = "de_count")]
    pub filesize_approx: Option<u64>,
    pub protocol: Option<String>,
    pub dynamic_range: Option<String>,
    pub format_note: Option<String>,
    #[serde(default, deserialize_with = "de_pref")]
    pub language_preference: Option<i64>,
}

/// Nombre positif, entier ou flottant selon les extracteurs (`1080`, `1080.0`) ; sinon absent.
fn de_count<'de, D: serde::Deserializer<'de>, T: TryFrom<u64>>(d: D) -> Result<Option<T>, D::Error> {
    let v = Option::<serde_json::Value>::deserialize(d)?;
    Ok(v.and_then(|v| v.as_f64()).filter(|x| x.is_finite() && *x >= 0.0).and_then(|x| T::try_from(x as u64).ok()))
}

fn de_pref<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
    let v = Option::<serde_json::Value>::deserialize(d)?;
    Ok(v.and_then(|v| v.as_f64()).filter(|x| x.is_finite()).map(|x| x as i64))
}

impl RawFormat {
    fn vcodec(&self) -> Option<&str> {
        self.vcodec.as_deref().filter(|v| *v != "none")
    }
    fn acodec(&self) -> Option<&str> {
        self.acodec.as_deref().filter(|a| *a != "none")
    }
    fn explicit_none(v: &Option<String>) -> bool {
        v.as_deref() == Some("none")
    }
    /// Format contenant de l'image (codec connu, ou inconnu mais avec une hauteur).
    fn is_video(&self) -> bool {
        !Self::explicit_none(&self.vcodec) && (self.vcodec().is_some() || self.height.is_some()) && self.ext.as_deref() != Some("mhtml")
    }
    fn is_audio_only(&self) -> bool {
        Self::explicit_none(&self.vcodec) && self.acodec().is_some()
    }
    fn is_drc(&self) -> bool {
        self.format_id.contains("-drc") || self.format_note.as_deref().is_some_and(|n| n.contains("DRC"))
    }
    /// Téléchargement HTTP progressif (plus fiable et reprenable) plutôt que HLS/DASH.
    fn is_progressive(&self) -> bool {
        matches!(self.protocol.as_deref(), Some("https") | Some("http") | None)
    }
    fn size(&self, duration: Option<f64>) -> (Option<u64>, bool) {
        if let Some(s) = self.filesize {
            return (Some(s), true);
        }
        if let Some(s) = self.filesize_approx {
            return (Some(s), false);
        }
        let est = match (self.tbr, duration) {
            (Some(kbps), Some(d)) if kbps > 0.0 && d > 0.0 => Some((kbps * 1000.0 / 8.0 * d) as u64),
            _ => None,
        };
        (est, false)
    }
}

/// Erreurs de contenu détectées dans le JSON (avant toute sélection).
pub fn check_info(raw: &RawInfo) -> Result<(), String> {
    if matches!(raw.kind.as_deref(), Some("playlist") | Some("multi_video")) {
        return Err("cette adresse désigne une playlist : ouvrez une vidéo en particulier et copiez son lien".into());
    }
    if raw.is_live == Some(true) || matches!(raw.live_status.as_deref(), Some("is_live") | Some("is_upcoming")) {
        return Err("les directs (lives) ne peuvent pas être téléchargés".into());
    }
    Ok(())
}

pub fn round_fps(fps: Option<f64>) -> u32 {
    match fps {
        Some(f) if f > 0.0 => {
            // 29.97 → 30, 59.94 → 60, 23.976 → 24.
            f.round() as u32
        }
        _ => 30,
    }
}

/// Construit la liste des variantes : une par (codec, définition, fréquence, HDR, son), en gardant
/// la meilleure source (progressive, taille connue, débit le plus élevé), triées de la meilleure
/// définition à la plus faible, la variante recommandée en premier dans chaque groupe.
pub fn select_variants(formats: &[RawFormat], duration: Option<f64>, caps: &DecodeCaps, hwdec: bool) -> Vec<VideoVariant> {
    use std::collections::HashMap;
    type Key = (VideoCodec, u32, u32, bool, bool);
    let mut best: HashMap<Key, &RawFormat> = HashMap::new();
    for f in formats.iter().filter(|f| f.is_video()) {
        let Some(height) = f.height.filter(|h| *h > 0) else { continue };
        let codec = f.vcodec().map(VideoCodec::from_vcodec).unwrap_or(VideoCodec::Other);
        let hdr = f.dynamic_range.as_deref().is_some_and(|d| d != "SDR");
        let key = (codec, height, round_fps(f.fps), hdr, f.acodec().is_some());
        let better = |a: &RawFormat, b: &RawFormat| {
            let score = |x: &RawFormat| (x.is_progressive(), x.filesize.is_some(), (x.tbr.unwrap_or(0.0) * 1000.0) as u64);
            score(a) > score(b)
        };
        match best.get(&key) {
            Some(cur) if !better(f, cur) => {}
            _ => {
                best.insert(key, f);
            }
        }
    }
    let mut out: Vec<VideoVariant> = best
        .into_iter()
        .map(|((codec, height, fps, hdr, has_audio), f)| {
            let (size, size_exact) = f.size(duration);
            VideoVariant {
                format_id: f.format_id.clone(),
                codec,
                width: f.width,
                height,
                fps,
                hdr,
                has_audio,
                size,
                size_exact,
                ext: f.ext.clone().unwrap_or_else(|| "mp4".into()),
                hw_decode: hwdec && codec.hw_decoded(caps, hdr),
                recommended: false,
            }
        })
        .collect();

    // Recommandation par (définition, fréquence) : SDR d'abord (un fond d'écran HDR sur un bureau
    // SDR paraît terne), puis décodage GPU, puis codec le plus efficace pour ce cas.
    let rank = |v: &VideoVariant| -> (bool, bool, u8, bool) {
        let codec_pref = if v.hw_decode {
            match v.codec {
                VideoCodec::Av1 => 4,
                VideoCodec::Vp9 => 3,
                VideoCodec::Hevc => 2,
                VideoCodec::H264 => 1,
                VideoCodec::Other => 0,
            }
        } else {
            // Décodage par le processeur : H.264 est de loin le moins coûteux.
            match v.codec {
                VideoCodec::H264 => 4,
                VideoCodec::Vp9 => 3,
                VideoCodec::Hevc => 2,
                VideoCodec::Av1 => 1,
                VideoCodec::Other => 0,
            }
        };
        (!v.hdr, v.hw_decode, codec_pref, v.has_audio)
    };
    out.sort_by(|a, b| {
        (b.height, b.fps).cmp(&(a.height, a.fps)).then_with(|| rank(b).cmp(&rank(a))).then_with(|| a.format_id.cmp(&b.format_id))
    });
    let mut last: Option<(u32, u32)> = None;
    for v in &mut out {
        if last != Some((v.height, v.fps)) {
            v.recommended = true;
            last = Some((v.height, v.fps));
        }
    }
    out
}

/// Meilleure piste audio séparée par conteneur (hors pistes « DRC » à dynamique compressée),
/// en privilégiant la langue d'origine.
pub fn select_audio(formats: &[RawFormat], duration: Option<f64>) -> Vec<AudioTrack> {
    use std::collections::BTreeMap;
    let mut best: BTreeMap<String, &RawFormat> = BTreeMap::new();
    for f in formats.iter().filter(|f| f.is_audio_only() && !f.is_drc()) {
        let ext = f.ext.clone().unwrap_or_default();
        let score = |x: &RawFormat| {
            (x.language_preference.unwrap_or(0), x.is_progressive(), (x.abr.or(x.tbr).unwrap_or(0.0) * 1000.0) as u64)
        };
        match best.get(&ext) {
            Some(cur) if score(f) <= score(cur) => {}
            _ => {
                best.insert(ext, f);
            }
        }
    }
    best.into_iter()
        .map(|(ext, f)| AudioTrack {
            format_id: f.format_id.clone(),
            ext,
            codec: f.acodec().unwrap_or("").to_string(),
            bitrate_kbps: f.abr.or(f.tbr),
            size: f.size(duration).0,
        })
        .collect()
}

/// Piste audio à associer à une vidéo : même famille de conteneur si possible (m4a avec mp4,
/// webm avec webm) pour éviter un passage en MKV, sinon la meilleure disponible.
pub fn audio_for<'a>(video_ext: &str, audio: &'a [AudioTrack]) -> Option<&'a AudioTrack> {
    let wanted = if video_ext == "webm" { "webm" } else { "m4a" };
    audio
        .iter()
        .find(|a| a.ext == wanted)
        .or_else(|| audio.iter().max_by(|a, b| a.bitrate_kbps.unwrap_or(0.0).total_cmp(&b.bitrate_kbps.unwrap_or(0.0))))
}

/// Libellé court d'une variante : « 2160p60 · VP9 · HDR ».
pub fn variant_label(v: &VideoVariant, with_audio: bool) -> String {
    let mut s = format!("{}p{}", v.height, if v.fps > 30 { v.fps.to_string() } else { String::new() });
    s.push_str(" · ");
    s.push_str(v.codec.label());
    if v.hdr {
        s.push_str(" · HDR");
    }
    if with_audio || v.has_audio {
        s.push_str(" · avec son");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(clippy::too_many_arguments)]
    fn f(id: &str, ext: &str, v: &str, a: &str, h: Option<u32>, fps: Option<f64>, tbr: f64, size: Option<u64>, proto: &str, dr: &str) -> RawFormat {
        RawFormat {
            format_id: id.into(),
            ext: Some(ext.into()),
            vcodec: Some(v.into()),
            acodec: Some(a.into()),
            width: h.map(|h| h * 16 / 9),
            height: h,
            fps,
            tbr: Some(tbr),
            abr: None,
            filesize: size,
            filesize_approx: None,
            protocol: Some(proto.into()),
            dynamic_range: (!dr.is_empty()).then(|| dr.into()),
            format_note: None,
            language_preference: None,
        }
    }

    /// Extrait réel (réduit) d'une vidéo YouTube 4K60 HDR.
    fn youtube() -> Vec<RawFormat> {
        vec![
            f("sb0", "mhtml", "none", "none", Some(180), Some(0.2), 0.0, None, "mhtml", ""),
            f("139", "m4a", "none", "mp4a.40.5", None, None, 48.8, Some(1_915_378), "https", ""),
            f("140-drc", "m4a", "none", "mp4a.40.2", None, None, 129.0, Some(5_079_986), "https", ""),
            f("140", "m4a", "none", "mp4a.40.2", None, None, 129.4, Some(5_079_985), "https", ""),
            f("251", "webm", "none", "opus", None, None, 132.5, Some(5_199_989), "https", ""),
            f("18", "mp4", "avc1.42001E", "mp4a.40.2", Some(360), Some(30.0), 449.0, None, "https", "SDR"),
            f("312", "mp4", "avc1.64002A", "none", Some(1080), Some(60.0), 6321.0, None, "m3u8_native", "SDR"),
            f("299", "mp4", "avc1.64002A", "none", Some(1080), Some(60.0), 4230.0, Some(165_950_262), "https", "SDR"),
            f("303", "webm", "vp9", "none", Some(1080), Some(60.0), 3081.0, Some(120_876_127), "https", "SDR"),
            f("699", "mp4", "av01.0.09M.10.0.110.09.16.09.0", "none", Some(1080), Some(60.0), 5101.0, Some(200_100_703), "https", "HDR10"),
            f("628", "mp4", "vp09.00.51.08", "none", Some(2160), Some(60.0), 28033.0, None, "m3u8_native", "SDR"),
            f("315", "webm", "vp9", "none", Some(2160), Some(60.0), 24040.0, Some(942_927_341), "https", "SDR"),
            f("337", "webm", "vp9.2", "none", Some(2160), Some(60.0), 28894.0, Some(1_133_302_195), "https", "HDR10"),
            f("701", "mp4", "av01.0.13M.10.0.110.09.16.09.0", "none", Some(2160), Some(60.0), 24632.0, Some(966_132_483), "https", "HDR10"),
        ]
    }

    const ALL: DecodeCaps = DecodeCaps { h264: true, vp9: true, vp9_10bit: true, av1: true, hevc: true };
    const OLD: DecodeCaps = DecodeCaps { h264: true, vp9: false, vp9_10bit: false, av1: false, hevc: false };

    #[test]
    fn variants_are_deduplicated_and_sorted() {
        let v = select_variants(&youtube(), Some(314.0), &ALL, true);
        assert!(v.iter().all(|x| x.format_id != "sb0"), "storyboards exclus");
        assert!(v.iter().all(|x| x.format_id != "312" && x.format_id != "628"), "HTTP progressif préféré au HLS");
        assert_eq!(v[0].height, 2160);
        assert_eq!(v.last().unwrap().height, 360);
        let heights: Vec<u32> = v.iter().map(|x| x.height).collect();
        assert!(heights.windows(2).all(|w| w[0] >= w[1]));
    }

    #[test]
    fn recommends_sdr_and_hardware_codec() {
        let v = select_variants(&youtube(), Some(314.0), &ALL, true);
        let rec: Vec<&str> = v.iter().filter(|x| x.recommended).map(|x| x.format_id.as_str()).collect();
        // 4K : AV1 n'existe qu'en HDR → VP9 SDR ; 1080p : VP9 SDR (AV1 HDR écarté).
        assert_eq!(rec, vec!["315", "303", "18"]);

        let old = select_variants(&youtube(), Some(314.0), &OLD, true);
        let rec_old: Vec<&str> = old.iter().filter(|x| x.recommended).map(|x| x.format_id.as_str()).collect();
        assert_eq!(rec_old, vec!["315", "299", "18"], "sans VP9 matériel : H.264 en 1080p");
        assert!(!old.iter().any(|x| x.hw_decode && x.codec == VideoCodec::Vp9));

        let soft = select_variants(&youtube(), Some(314.0), &ALL, false);
        assert!(soft.iter().all(|x| !x.hw_decode), "accélération désactivée dans MotionDesk");
    }

    #[test]
    fn audio_selection_skips_drc_and_matches_container() {
        let a = select_audio(&youtube(), Some(314.0));
        assert_eq!(a.len(), 2);
        assert_eq!(audio_for("mp4", &a).unwrap().format_id, "140");
        assert_eq!(audio_for("webm", &a).unwrap().format_id, "251");
        assert_eq!(audio_for("mkv", &a).unwrap().format_id, "140");
        assert!(audio_for("mp4", &[]).is_none());
    }

    #[test]
    fn size_is_estimated_from_bitrate() {
        let v = select_variants(&youtube(), Some(100.0), &ALL, true);
        let mux = v.iter().find(|x| x.format_id == "18").unwrap();
        assert!(mux.has_audio);
        assert_eq!(mux.size, Some(5_612_500));
        assert!(!mux.size_exact);
    }

    #[test]
    fn codecs_and_fps() {
        assert_eq!(VideoCodec::from_vcodec("avc1.64002A"), VideoCodec::H264);
        assert_eq!(VideoCodec::from_vcodec("vp09.02.51.10"), VideoCodec::Vp9);
        assert_eq!(VideoCodec::from_vcodec("av01.0.13M"), VideoCodec::Av1);
        assert_eq!(VideoCodec::from_vcodec("hvc1.2.4"), VideoCodec::Hevc);
        assert_eq!(round_fps(Some(59.94)), 60);
        assert_eq!(round_fps(Some(23.976)), 24);
        assert_eq!(round_fps(None), 30);
        assert!(!VideoCodec::Vp9.hw_decoded(&DecodeCaps { vp9: true, ..Default::default() }, true), "HDR = VP9 10 bits");
    }

    #[test]
    fn rejects_playlists_and_lives() {
        let mut r: RawInfo = serde_json::from_str(r#"{"_type":"playlist","formats":[]}"#).unwrap();
        assert!(check_info(&r).is_err());
        r.kind = Some("video".into());
        r.live_status = Some("is_live".into());
        assert!(check_info(&r).is_err());
        r.live_status = Some("was_live".into());
        assert!(check_info(&r).is_ok());
    }

    #[test]
    fn tolerant_number_parsing() {
        let r: RawInfo = serde_json::from_str(
            r#"{"title":"t","formats":[{"format_id":"a","height":720.0,"width":"?","filesize":-1,"filesize_approx":1.5e6,"language_preference":-1}]}"#,
        )
        .unwrap();
        let f = &r.formats[0];
        assert_eq!((f.height, f.width, f.filesize, f.filesize_approx, f.language_preference), (Some(720), None, None, Some(1_500_000), Some(-1)));
    }

    #[test]
    fn unknown_codec_with_height_is_video() {
        let mut x = f("hls-1080", "mp4", "", "", Some(1080), None, 5000.0, None, "m3u8_native", "");
        x.vcodec = None;
        x.acodec = None;
        let v = select_variants(&[x], Some(10.0), &ALL, true);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].codec, VideoCodec::Other);
        assert!(v[0].recommended);
    }

    #[test]
    fn labels() {
        let v = select_variants(&youtube(), Some(314.0), &ALL, true);
        assert_eq!(variant_label(&v[0], true), "2160p60 · VP9 · avec son");
        let hdr = v.iter().find(|x| x.format_id == "701").unwrap();
        assert_eq!(variant_label(hdr, false), "2160p60 · AV1 · HDR");
    }
}
