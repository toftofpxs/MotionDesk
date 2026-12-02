//! Gestionnaire de téléchargements de vidéos depuis une URL.
//!
//! # Fournisseurs
//! * [`Provider::DirectHttp`] : lien direct vers un fichier vidéo (client HTTP filtrant maison).
//! * [`Provider::Media`] : page d'une plateforme vidéo (YouTube, Vimeo…) via yt-dlp, voir [`media`].
//!   yt-dlp est lancé comme processus séparé avec un tableau d'arguments (jamais via un
//!   interpréteur de commandes), reçoit une URL déjà validée par [`net::validate_url`], et le
//!   fichier obtenu suit le même pipeline (limite de taille, vérification libmpv, import).
//!   À utiliser **dans le respect des conditions d'utilisation des services et des droits sur
//!   les contenus**.
//!
//! Le contenu téléchargé n'est jamais exécuté : il est seulement analysé et lu par libmpv.

pub mod http;
mod manager;
pub mod media;
pub mod net;

use serde::{Deserialize, Serialize};

pub use http::{ResourceKind, UrlInfo};
pub use manager::{Analysis, DownloadConfig, DownloadManager, DownloadSink, ImportFn, MediaContext};
pub use net::NetPolicy;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Provider {
    DirectHttp,
    Media,
}

/// Choix fait pour un téléchargement via une plateforme (conservé pour « Réessayer »).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaChoice {
    pub format_id: String,
    pub with_audio: bool,
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum DownloadError {
    #[error("adresse invalide : {0}")]
    InvalidUrl(String),
    #[error("adresse locale ou privée refusée : {0}")]
    Blocked(String),
    #[error("erreur réseau : {0}")]
    Network(String),
    /// Coupure définitive (après les reprises éventuelles).
    #[error("{0}")]
    Interrupted(String),
    #[error("{0}")]
    Http(String),
    #[error("{0}")]
    NotVideo(String),
    #[error("fichier trop volumineux ({size} Mo, limite {max} Mo)")]
    TooLarge { size: u64, max: u64 },
    #[error("écriture sur le disque impossible : {0}")]
    Io(String),
    #[error("trop de téléchargements simultanés (maximum {0})")]
    Busy(usize),
    #[error("téléchargement introuvable")]
    NotFound,
    /// Erreur rapportée par yt-dlp (message déjà rendu lisible).
    #[error("{0}")]
    Media(String),
}

impl DownloadError {
    /// Message sans le préfixe de catégorie (pour composer des messages lisibles).
    pub fn detail(&self) -> String {
        match self {
            DownloadError::Network(m) | DownloadError::Http(m) | DownloadError::Interrupted(m) => m.clone(),
            e => e.to_string(),
        }
    }

    /// Erreur susceptible de disparaître en réessayant (coupure réseau, erreur 5xx).
    pub fn is_transient(&self) -> bool {
        match self {
            DownloadError::Network(_) => true,
            DownloadError::Http(m) => m.contains("HTTP 5") || m.contains("HTTP 429"),
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DownloadStatus {
    Downloading,
    /// Assemblage image + son par ffmpeg (plateformes vidéo).
    Processing,
    /// Vérification par libmpv, miniature et ajout à la bibliothèque.
    Importing,
    Completed,
    Failed,
    Cancelled,
}

impl DownloadStatus {
    pub fn is_active(self) -> bool {
        matches!(self, DownloadStatus::Downloading | DownloadStatus::Processing | DownloadStatus::Importing)
    }

    /// Étapes pendant lesquelles l'annulation est possible.
    pub fn is_cancellable(self) -> bool {
        matches!(self, DownloadStatus::Downloading | DownloadStatus::Processing)
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadJob {
    pub id: u64,
    pub url: String,
    pub final_url: String,
    pub provider: Provider,
    pub file_name: String,
    pub format: Option<String>,
    pub total_bytes: Option<u64>,
    pub received_bytes: u64,
    /// Débit moyen récent, en octets par seconde.
    pub speed: Option<f64>,
    pub status: DownloadStatus,
    pub error: Option<String>,
    pub resumable: bool,
    /// Nombre de reprises après coupure.
    pub resumes: u32,
    pub library_id: Option<i64>,
    pub created_at: i64,
    /// Titre de la vidéo (plateformes) ; `None` pour un lien direct.
    pub title: Option<String>,
    /// Qualité choisie, lisible (« 2160p60 · VP9 · avec son »).
    pub quality: Option<String>,
    pub media: Option<MediaChoice>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgress {
    pub id: u64,
    pub received_bytes: u64,
    pub total_bytes: Option<u64>,
    pub speed: Option<f64>,
}

pub fn mb(bytes: u64) -> u64 {
    bytes.div_ceil(1024 * 1024)
}
