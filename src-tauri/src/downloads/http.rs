//! Client HTTP sécurisé et inspection d'une URL avant téléchargement.

use std::time::Duration;

use percent_encoding::percent_decode_str;
use reqwest::header::{HeaderMap, ACCEPT_RANGES, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, LOCATION, RANGE};
use reqwest::{Client, Response, StatusCode};
use serde::Serialize;
use url::Url;

use super::net::{check_url, GuardedResolver, NetPolicy};
use super::DownloadError;
use crate::library::{sanitize_file_name, VIDEO_EXTENSIONS};

pub const MAX_REDIRECTS: usize = 5;
const SNIFF_BYTES: usize = 64;

/// Client sans redirection automatique, sans proxy, avec résolveur filtrant.
/// La validation des certificats TLS reste celle de Windows (jamais désactivée).
pub fn build_client(policy: NetPolicy) -> Result<Client, DownloadError> {
    Client::builder()
        .user_agent(concat!("MotionDesk/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .dns_resolver(std::sync::Arc::new(GuardedResolver { policy }))
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .https_only(false)
        .build()
        .map_err(|e| DownloadError::Network(e.to_string()))
}

/// GET en suivant manuellement les redirections : chaque cible est revalidée.
pub async fn get_following(
    client: &Client,
    url: &Url,
    range_from: Option<u64>,
    range_to: Option<u64>,
    policy: NetPolicy,
) -> Result<(Url, Response), DownloadError> {
    let mut current = url.clone();
    for _ in 0..=MAX_REDIRECTS {
        check_url(&current, policy)?;
        let mut req = client.get(current.clone());
        if let Some(from) = range_from {
            let v = match range_to {
                Some(to) => format!("bytes={from}-{to}"),
                None => format!("bytes={from}-"),
            };
            req = req.header(RANGE, v);
        }
        let resp = req.send().await.map_err(net_error)?;
        if resp.status().is_redirection() {
            let loc = resp
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| DownloadError::Http("redirection sans destination".into()))?;
            let next = current.join(loc).map_err(|_| DownloadError::InvalidUrl("redirection invalide".into()))?;
            if current.scheme() == "https" && next.scheme() == "http" {
                return Err(DownloadError::InvalidUrl("redirection de HTTPS vers HTTP refusée".into()));
            }
            current = next;
            continue;
        }
        return Ok((current, resp));
    }
    Err(DownloadError::Http(format!("trop de redirections (plus de {MAX_REDIRECTS})")))
}

pub fn net_error(e: reqwest::Error) -> DownloadError {
    // Les erreurs du résolveur filtrant remontent dans la chaîne des causes.
    let mut msg = e.to_string();
    let mut src: Option<&dyn std::error::Error> = std::error::Error::source(&e);
    while let Some(s) = src {
        let m = s.to_string();
        if m.contains("refusé") {
            return DownloadError::Blocked(m);
        }
        msg = m;
        src = s.source();
    }
    if e.is_body() || msg.contains("end of file before message length") || msg.contains("connection closed") {
        DownloadError::Network("connexion fermée avant la fin du transfert".into())
    } else if e.is_timeout() {
        DownloadError::Network("le serveur ne répond pas (délai dépassé)".into())
    } else if e.is_connect() {
        DownloadError::Network(format!("connexion impossible : {msg}"))
    } else {
        DownloadError::Network(msg)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ResourceKind {
    /// Fichier vidéo téléchargeable directement.
    Video,
    /// Page HTML (lien de partage, page d'un site…) : pas un fichier.
    WebPage,
    /// Autre contenu (image, archive, exécutable…).
    Other,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UrlInfo {
    pub url: String,
    /// Adresse finale après redirections.
    pub final_url: String,
    pub kind: ResourceKind,
    pub file_name: String,
    pub format: Option<String>,
    pub content_type: Option<String>,
    pub size: Option<u64>,
    /// Le serveur accepte les requêtes Range (reprise possible).
    pub resumable: bool,
    pub redirected: bool,
}

/// Interroge le serveur avec une petite requête Range (64 octets) : accessibilité, en-têtes et
/// signature du fichier sont obtenus en un seul aller-retour, sans télécharger le contenu.
pub async fn inspect(client: &Client, url: &Url, policy: NetPolicy) -> Result<UrlInfo, DownloadError> {
    let (final_url, mut resp) = get_following(client, url, Some(0), Some(SNIFF_BYTES as u64 - 1), policy).await?;
    let status = resp.status();
    if !(status == StatusCode::OK || status == StatusCode::PARTIAL_CONTENT) {
        return Err(http_status_error(status));
    }
    let headers = resp.headers().clone();
    let resumable = status == StatusCode::PARTIAL_CONTENT || accepts_ranges(&headers);
    let size = if status == StatusCode::PARTIAL_CONTENT {
        total_from_content_range(&headers)
    } else {
        content_length(&headers)
    };

    let mut head = Vec::with_capacity(SNIFF_BYTES);
    while head.len() < SNIFF_BYTES {
        match resp.chunk().await.map_err(net_error)? {
            Some(c) => head.extend_from_slice(&c[..c.len().min(SNIFF_BYTES - head.len())]),
            None => break,
        }
    }
    drop(resp); // abandonne le reste si le serveur a ignoré Range

    let content_type = headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.split(';').next().unwrap_or("").trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let raw_name = headers
        .get(CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
        .and_then(filename_from_disposition)
        .or_else(|| filename_from_url(&final_url));
    let name_ext = raw_name.as_deref().and_then(ext_of).filter(|e| VIDEO_EXTENSIONS.contains(&e.as_str()));
    let sniffed = sniff(&head);
    let (kind, format) = classify(content_type.as_deref(), name_ext.as_deref(), sniffed);
    let file_name = final_file_name(raw_name.as_deref(), format.as_deref());

    Ok(UrlInfo {
        url: url.to_string(),
        redirected: final_url != *url,
        final_url: final_url.to_string(),
        kind,
        file_name,
        format,
        content_type,
        size,
        resumable,
    })
}

pub fn http_status_error(s: StatusCode) -> DownloadError {
    let reason = match s.as_u16() {
        401 | 403 => "accès refusé par le serveur",
        404 | 410 => "fichier introuvable sur le serveur",
        416 => "plage demandée non disponible",
        429 => "trop de requêtes, réessayez plus tard",
        500..=599 => "erreur du serveur",
        _ => "réponse inattendue",
    };
    DownloadError::Http(format!("{reason} (HTTP {})", s.as_u16()))
}

pub fn content_length(h: &HeaderMap) -> Option<u64> {
    h.get(CONTENT_LENGTH)?.to_str().ok()?.trim().parse().ok()
}

pub fn accepts_ranges(h: &HeaderMap) -> bool {
    h.get(ACCEPT_RANGES).and_then(|v| v.to_str().ok()).is_some_and(|v| v.trim().eq_ignore_ascii_case("bytes"))
}

/// `Content-Range: bytes 0-63/123456` → `(0, Some(123456))`.
pub fn parse_content_range(h: &HeaderMap) -> Option<(u64, Option<u64>)> {
    let v = h.get(CONTENT_RANGE)?.to_str().ok()?.trim();
    let rest = v.strip_prefix("bytes ")?;
    let (range, total) = rest.split_once('/')?;
    let start = range.split_once('-')?.0.trim().parse().ok()?;
    Some((start, total.trim().parse().ok()))
}

fn total_from_content_range(h: &HeaderMap) -> Option<u64> {
    parse_content_range(h).and_then(|(_, t)| t)
}

/// Nom de fichier d'un en-tête Content-Disposition (RFC 6266 : `filename*` prioritaire).
pub fn filename_from_disposition(v: &str) -> Option<String> {
    let mut plain = None;
    for part in v.split(';').map(str::trim) {
        let Some((k, val)) = part.split_once('=') else { continue };
        match k.trim().to_ascii_lowercase().as_str() {
            "filename*" => {
                // UTF-8''nom%20encodé
                let enc = val.trim().trim_matches('"');
                let encoded = enc.split_once("''").map(|(_, e)| e).unwrap_or(enc);
                let s = percent_decode_str(encoded).decode_utf8().ok()?.into_owned();
                if !s.trim().is_empty() {
                    return Some(s);
                }
            }
            "filename" => plain = Some(val.trim().trim_matches('"').to_string()).filter(|s| !s.trim().is_empty()),
            _ => {}
        }
    }
    plain
}

pub fn filename_from_url(u: &Url) -> Option<String> {
    let seg = u.path_segments()?.rev().find(|s| !s.is_empty())?;
    let s = percent_decode_str(seg).decode_utf8().ok()?.into_owned();
    (!s.trim().is_empty()).then_some(s)
}

fn ext_of(name: &str) -> Option<String> {
    std::path::Path::new(name).extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase)
}

/// Reconnaît un conteneur vidéo à ses premiers octets.
pub fn sniff(b: &[u8]) -> Option<&'static str> {
    if b.len() >= 12 && &b[4..8] == b"ftyp" {
        return Some(if &b[8..12] == b"qt  " { "mov" } else { "mp4" });
    }
    if b.len() >= 4 && b[..4] == [0x1A, 0x45, 0xDF, 0xA3] {
        return Some(if b.windows(4).any(|w| w == b"webm") { "webm" } else { "mkv" });
    }
    if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"AVI " {
        return Some("avi");
    }
    None
}

fn format_from_content_type(ct: &str) -> Option<&'static str> {
    Some(match ct {
        "video/mp4" | "video/x-m4v" => "mp4",
        "video/webm" => "webm",
        "video/x-matroska" | "video/matroska" => "mkv",
        "video/quicktime" => "mov",
        "video/x-msvideo" | "video/avi" | "video/msvideo" => "avi",
        _ => return None,
    })
}

/// Détermine la nature de la ressource. La signature du fichier prime sur les déclarations
/// du serveur ; la lecture effective est de toute façon vérifiée par libmpv après téléchargement.
pub fn classify(content_type: Option<&str>, name_ext: Option<&str>, sniffed: Option<&'static str>) -> (ResourceKind, Option<String>) {
    if let Some(f) = sniffed {
        return (ResourceKind::Video, Some(f.to_string()));
    }
    let ct = content_type.unwrap_or("");
    if ct == "text/html" || ct == "application/xhtml+xml" {
        return (ResourceKind::WebPage, None);
    }
    if let Some(f) = format_from_content_type(ct) {
        return (ResourceKind::Video, Some(f.to_string()));
    }
    let generic = ct.is_empty() || ct == "application/octet-stream" || ct == "binary/octet-stream" || ct.starts_with("video/");
    match name_ext {
        Some(e) if generic => (ResourceKind::Video, Some(e.to_string())),
        _ => (ResourceKind::Other, None),
    }
}

/// Nom final sûr, avec une extension cohérente avec le format détecté.
pub fn final_file_name(raw: Option<&str>, format: Option<&str>) -> String {
    let base = raw.map(sanitize_file_name).unwrap_or_else(|| "video".into());
    match format {
        Some(f) => {
            let has = ext_of(&base).is_some_and(|e| e == f || (f == "mp4" && e == "m4v"));
            if has {
                base
            } else {
                let stem = std::path::Path::new(&base).file_stem().and_then(|s| s.to_str()).unwrap_or("video").to_string();
                sanitize_file_name(&format!("{stem}.{f}"))
            }
        }
        None => base,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;

    #[test]
    fn parses_content_disposition() {
        assert_eq!(filename_from_disposition(r#"attachment; filename="clip.mp4""#).as_deref(), Some("clip.mp4"));
        assert_eq!(
            filename_from_disposition("attachment; filename=\"fallback.mp4\"; filename*=UTF-8''%C3%89t%C3%A9%20au%20lac.mp4")
                .as_deref(),
            Some("Été au lac.mp4")
        );
        assert_eq!(filename_from_disposition("inline"), None);
        assert_eq!(filename_from_disposition("attachment; filename=\"\""), None);
    }

    #[test]
    fn names_from_url() {
        let u = Url::parse("https://cdn.example.com/a/Mon%20clip.webm?sig=1").unwrap();
        assert_eq!(filename_from_url(&u).as_deref(), Some("Mon clip.webm"));
        assert_eq!(filename_from_url(&Url::parse("https://example.com/").unwrap()), None);
    }

    #[test]
    fn sniffs_containers() {
        let mut mp4 = vec![0, 0, 0, 0x20];
        mp4.extend_from_slice(b"ftypisom0000");
        assert_eq!(sniff(&mp4), Some("mp4"));
        let mut mov = vec![0, 0, 0, 0x14];
        mov.extend_from_slice(b"ftypqt  0000");
        assert_eq!(sniff(&mov), Some("mov"));
        let mut webm = vec![0x1A, 0x45, 0xDF, 0xA3, 0x9F, 0x42, 0x82, 0x84];
        webm.extend_from_slice(b"webm");
        assert_eq!(sniff(&webm), Some("webm"));
        assert_eq!(sniff(&[0x1A, 0x45, 0xDF, 0xA3, 0, 0, 0, 0]), Some("mkv"));
        assert_eq!(sniff(b"RIFF\x00\x00\x00\x00AVI LIST"), Some("avi"));
        assert_eq!(sniff(b"<!doctype html><html>"), None);
        assert_eq!(sniff(b"MZ\x90\x00"), None);
    }

    #[test]
    fn classifies_resources() {
        assert_eq!(classify(Some("text/html"), None, None).0, ResourceKind::WebPage);
        assert_eq!(classify(Some("text/html"), Some("mp4"), Some("mp4")).0, ResourceKind::Video, "la signature prime");
        assert_eq!(classify(Some("video/webm"), None, None), (ResourceKind::Video, Some("webm".into())));
        assert_eq!(classify(Some("application/octet-stream"), Some("mkv"), None), (ResourceKind::Video, Some("mkv".into())));
        assert_eq!(classify(Some("application/zip"), Some("mp4"), None).0, ResourceKind::Other);
        assert_eq!(classify(Some("image/png"), None, None).0, ResourceKind::Other);
        assert_eq!(classify(Some("application/x-msdownload"), None, None).0, ResourceKind::Other);
    }

    #[test]
    fn final_names_are_safe_and_consistent() {
        assert_eq!(final_file_name(Some("clip.mp4"), Some("mp4")), "clip.mp4");
        assert_eq!(final_file_name(Some("download"), Some("webm")), "download.webm");
        assert_eq!(final_file_name(Some("evil.exe"), Some("mp4")), "evil.mp4");
        assert_eq!(final_file_name(Some(r"..\..\x.mp4"), Some("mp4")), ".._.._x.mp4");
        assert_eq!(final_file_name(None, Some("mkv")), "video.mkv");
    }

    #[test]
    fn parses_ranges() {
        let mut h = HeaderMap::new();
        h.insert(CONTENT_RANGE, HeaderValue::from_static("bytes 100-199/5000"));
        h.insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
        h.insert(CONTENT_LENGTH, HeaderValue::from_static("100"));
        assert_eq!(parse_content_range(&h), Some((100, Some(5000))));
        assert!(accepts_ranges(&h));
        assert_eq!(content_length(&h), Some(100));
        h.insert(CONTENT_RANGE, HeaderValue::from_static("bytes 0-9/*"));
        assert_eq!(parse_content_range(&h), Some((0, None)));
    }
}
