//! Outils externes : yt-dlp, Deno (moteur JavaScript exigé par yt-dlp pour YouTube) et ffmpeg
//! (assemblage image + son). Ils sont livrés dans l'installation (`<ressources>/tools`).
//!
//! yt-dlp doit suivre les changements des plateformes : sa mise à jour (`yt-dlp -U`, qui vérifie
//! elle-même les sommes SHA-256 publiées) se fait sur une **copie** dans les données de
//! l'utilisateur (`<données>/tools/yt-dlp.exe`), le dossier d'installation n'étant pas modifié.
//! Cette copie est utilisée en priorité dès qu'elle existe.

use std::path::{Path, PathBuf};
use std::time::Duration;

use parking_lot::Mutex;
use serde::Serialize;

use super::runner::{output_with_timeout, tool_command};

pub const YTDLP: &str = "yt-dlp.exe";
pub const DENO: &str = "deno.exe";
pub const FFMPEG: &str = "ffmpeg.exe";

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ToolsStatus {
    pub available: bool,
    pub ytdlp_version: Option<String>,
    /// La copie mise à jour par l'utilisateur est utilisée (et non celle de l'installation).
    pub ytdlp_updated_copy: bool,
    pub deno: bool,
    pub ffmpeg: bool,
    /// Raison de l'indisponibilité, le cas échéant.
    pub problem: Option<String>,
}

pub struct MediaTools {
    bundled_dir: Option<PathBuf>,
    user_dir: PathBuf,
    version: Mutex<Option<String>>,
}

fn existing(p: PathBuf) -> Option<PathBuf> {
    p.is_file().then_some(p)
}

impl MediaTools {
    /// `bundled_dirs` : dossiers candidats de l'installation (le premier contenant yt-dlp est retenu).
    pub fn new(bundled_dirs: &[PathBuf], user_dir: PathBuf) -> Self {
        let bundled_dir = bundled_dirs.iter().find(|d| d.join(YTDLP).is_file()).cloned();
        match &bundled_dir {
            Some(d) => log::info!("outils vidéo : {}", d.display()),
            None => log::warn!("outils vidéo introuvables (scripts/fetch-tools.ps1) dans {bundled_dirs:?}"),
        }
        Self { bundled_dir, user_dir, version: Mutex::new(None) }
    }

    fn user_ytdlp(&self) -> PathBuf {
        self.user_dir.join(YTDLP)
    }

    /// yt-dlp à utiliser : copie mise à jour, sinon celle de l'installation.
    pub fn ytdlp(&self) -> Option<PathBuf> {
        existing(self.user_ytdlp()).or_else(|| self.bundled_dir.as_ref().and_then(|d| existing(d.join(YTDLP))))
    }

    pub fn deno(&self) -> Option<PathBuf> {
        self.bundled_dir.as_ref().and_then(|d| existing(d.join(DENO)))
    }

    pub fn ffmpeg(&self) -> Option<PathBuf> {
        self.bundled_dir.as_ref().and_then(|d| existing(d.join(FFMPEG)))
    }

    /// Cache de yt-dlp (signatures, identifiants clients) : dans les données de MotionDesk.
    pub fn cache_dir(&self) -> PathBuf {
        self.user_dir.join("cache")
    }

    pub async fn status(&self) -> ToolsStatus {
        let Some(ytdlp) = self.ytdlp() else {
            return ToolsStatus {
                problem: Some("yt-dlp n'est pas installé avec cette copie de MotionDesk".into()),
                ..Default::default()
            };
        };
        let cached = self.version.lock().clone();
        let version = match cached {
            Some(v) => Some(v),
            None => {
                let v = read_version(&ytdlp).await;
                *self.version.lock() = v.clone();
                v
            }
        };
        let deno = self.deno().is_some();
        ToolsStatus {
            available: version.is_some(),
            ytdlp_version: version.clone(),
            ytdlp_updated_copy: self.user_ytdlp().is_file(),
            deno,
            ffmpeg: self.ffmpeg().is_some(),
            problem: if version.is_none() {
                Some("yt-dlp ne démarre pas (fichier endommagé ou bloqué par l'antivirus ?)".into())
            } else if !deno {
                Some("Deno manquant : certaines vidéos YouTube seront indisponibles".into())
            } else {
                None
            },
        }
    }

    /// Met à jour yt-dlp (copie utilisateur). Renvoie le nouveau statut.
    pub async fn update_ytdlp(&self) -> Result<ToolsStatus, String> {
        let user = self.user_ytdlp();
        if !user.is_file() {
            let src = self.ytdlp().ok_or("yt-dlp introuvable")?;
            tokio::fs::create_dir_all(&self.user_dir).await.map_err(|e| e.to_string())?;
            let tmp = self.user_dir.join("yt-dlp.exe.new");
            tokio::fs::copy(&src, &tmp).await.map_err(|e| format!("copie de yt-dlp impossible : {e}"))?;
            tokio::fs::rename(&tmp, &user).await.map_err(|e| e.to_string())?;
        }
        let mut cmd = tool_command(&user);
        cmd.args(["--ignore-config", "--update"]);
        let out = output_with_timeout(cmd, Duration::from_secs(180)).await?;
        let text = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        log::info!("mise à jour de yt-dlp : {}", text.trim());
        *self.version.lock() = None;
        if !out.status.success() {
            let msg = text.lines().find(|l| l.starts_with("ERROR:")).unwrap_or("échec de la mise à jour").trim_start_matches("ERROR:").trim();
            return Err(format!("mise à jour de yt-dlp impossible : {msg}"));
        }
        Ok(self.status().await)
    }
}

async fn read_version(exe: &Path) -> Option<String> {
    let mut cmd = tool_command(exe);
    cmd.args(["--ignore-config", "--version"]);
    match output_with_timeout(cmd, Duration::from_secs(30)).await {
        Ok(o) if o.status.success() => {
            let v = String::from_utf8_lossy(&o.stdout).trim().to_string();
            (!v.is_empty()).then_some(v)
        }
        Ok(o) => {
            log::warn!("yt-dlp --version : {}", String::from_utf8_lossy(&o.stderr).trim());
            None
        }
        Err(e) => {
            log::warn!("yt-dlp --version : {e}");
            None
        }
    }
}
