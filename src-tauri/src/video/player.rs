//! Lecteur vidéo natif basé sur libmpv, rendu dans une fenêtre Win32 via `wid`.

use std::ffi::{c_void, CStr, CString};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

use serde::{Deserialize, Serialize};

use super::ffi::{self, MpvEvent, MpvEventEndFile, MpvHandle, MpvLib};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum FitMode {
    /// Remplit l'écran en rognant (équivalent CSS `cover`).
    #[default]
    Fill,
    /// Vidéo entière visible avec bandes noires (`contain`).
    Fit,
    /// Déforme la vidéo pour occuper tout l'écran.
    Stretch,
}

/// Qualité de rendu (profils mpv). Un changement nécessite de recréer le lecteur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    /// Profil `fast` : mise à l'échelle bilinéaire, coût GPU minimal.
    Performance,
    /// Réglages par défaut de `gpu-next`.
    #[default]
    Balanced,
    /// Profil `high-quality` : meilleurs filtres de mise à l'échelle, plus coûteux.
    Quality,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerOptions {
    pub hwdec: bool,
    pub muted: bool,
    pub volume: u8,
    pub fit: FitMode,
    /// Images par seconde maximales (`None` = cadence d'origine).
    pub fps_limit: Option<u32>,
    pub quality: Quality,
}

impl Default for PlayerOptions {
    fn default() -> Self {
        // Le cahier des charges impose un démarrage muet.
        Self { hwdec: true, muted: true, volume: 50, fit: FitMode::Fill, fps_limit: None, quality: Quality::Balanced }
    }
}

/// Dossier des polices importées, transmis à chaque lecteur (défini une fois au démarrage).
pub static OSD_FONTS_DIR: std::sync::OnceLock<String> = std::sync::OnceLock::new();
const CLOCK_OVERLAY_ID: &str = "1";

/// Limites de cadence proposées à l'utilisateur.
pub const FPS_LIMITS: &[u32] = &[24, 30, 60];

/// Filtre vidéo à appliquer pour respecter la limite. On ne filtre que si la source est
/// plus rapide que la limite : le filtre `fps` dupliquerait sinon des images inutilement.
pub fn fps_filter(limit: Option<u32>, source_fps: Option<f64>) -> String {
    match (limit, source_fps) {
        (Some(l), Some(src)) if src > l as f64 + 0.5 => format!("lavfi=[fps={l}]"),
        _ => String::new(),
    }
}

#[derive(Debug, Clone)]
pub enum PlayerEvent {
    FileLoaded,
    /// Une propriété observée (décodeur, pause…) a changé.
    PropertyChanged,
    Error(String),
    Shutdown,
}

/// Propriétés observées : leurs changements déclenchent une republication de l'état.
const OBSERVED: &[&str] = &["hwdec-current", "pause", "video-params/w"];

#[derive(Debug, thiserror::Error)]
pub enum PlayerError {
    #[error("libmpv indisponible : {0}")]
    Library(String),
    #[error("échec de mpv_create")]
    Create,
    #[error("mpv : {context} ({message})")]
    Mpv { context: String, message: String },
    #[error("chemin invalide : {0}")]
    InvalidPath(String),
}

struct Handle(*mut MpvHandle);
// SAFETY: l'API cliente mpv est thread-safe (hors mpv_wait_event, réservé au thread d'événements).
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

pub struct MpvPlayer {
    lib: &'static MpvLib,
    handle: Arc<Handle>,
    event_thread: Option<JoinHandle<()>>,
    closing: Arc<AtomicBool>,
}

fn cstr(s: &str) -> CString {
    // Les valeurs passées à mpv ne contiennent jamais de NUL ; on les retire par sécurité.
    CString::new(s.replace('\0', "")).expect("NUL retiré")
}

impl MpvPlayer {
    /// Crée une instance mpv qui rend dans la fenêtre `wid`.
    pub fn new(
        wid: isize,
        opts: &PlayerOptions,
        on_event: impl Fn(PlayerEvent) + Send + 'static,
    ) -> Result<Self, PlayerError> {
        let lib = ffi::lib().map_err(PlayerError::Library)?;
        // SAFETY: appel FFI sans précondition.
        let raw = unsafe { (lib.create)() };
        if raw.is_null() {
            return Err(PlayerError::Create);
        }
        let handle = Arc::new(Handle(raw));
        let me = Self { lib, handle, event_thread: None, closing: Arc::new(AtomicBool::new(false)) };

        let wid_s = wid.to_string();
        let hwdec = if opts.hwdec { "auto-safe" } else { "no" };
        let volume = opts.volume.min(100).to_string();
        let base: &[(&str, &str)] = &[
            // Isolation : aucune config utilisateur, aucun script, aucune entrée clavier/souris.
            ("config", "no"),
            ("load-scripts", "no"),
            ("ytdl", "no"),
            ("terminal", "no"),
            ("input-default-bindings", "no"),
            ("input-vo-keyboard", "no"),
            ("input-cursor", "no"),
            ("osc", "no"),
            ("osd-level", "0"),
            ("cursor-autohide", "no"),
            // Rendu natif Direct3D 11 dans notre HWND.
            ("wid", &wid_s),
            ("vo", "gpu-next,gpu,"),
            ("gpu-api", "d3d11"),
            ("hwdec", hwdec),
            ("background-color", "#000000"),
            // Fond d'écran : boucle infinie, démarrage muet, pas de fenêtre d'image d'attente.
            ("loop-file", "inf"),
            ("idle", "yes"),
            ("force-window", "no"),
            ("keep-open", "no"),
            ("audio-display", "no"),
            ("mute", if opts.muted { "yes" } else { "no" }),
            ("volume", &volume),
            // Boucle sans coupure : le cache de démultiplexage garde le début du fichier en
            // mémoire, le retour au début ne relit pas le disque (fichiers ≤ ~64 Mio en entier).
            ("cache", "yes"),
            ("demuxer-max-bytes", "32MiB"),
            ("demuxer-max-back-bytes", "32MiB"),
            ("demuxer-readahead-secs", "5"),
            ("sub-auto", "no"),
            ("sid", "no"),
        ];
        for (k, v) in base {
            me.set_option(k, v)?;
        }
        match opts.quality {
            Quality::Performance => me.set_option("profile", "fast")?,
            Quality::Quality => me.set_option("profile", "high-quality")?,
            Quality::Balanced => {}
        }
        me.apply_fit_option(opts.fit)?;
        // Polices importées pour l'horloge (en plus des polices du système) ; option facultative.
        if let Some(dir) = OSD_FONTS_DIR.get() {
            if let Err(e) = me.set_option("osd-fonts-dir", dir) {
                log::warn!("dossier de polices non pris en charge : {e}");
            }
        }

        // SAFETY: handle valide, options définies.
        let rc = unsafe { (lib.initialize)(me.handle.0) };
        me.check(rc, "mpv_initialize")?;
        for (i, name) in OBSERVED.iter().enumerate() {
            let n = cstr(name);
            // SAFETY: format NONE = simple notification de changement, sans donnée à libérer.
            let rc = unsafe { (lib.observe_property)(me.handle.0, i as u64 + 1, n.as_ptr(), 0) };
            me.check(rc, &format!("observation de {name}"))?;
        }
        Ok(me.spawn_events(on_event))
    }

    fn spawn_events(mut self, on_event: impl Fn(PlayerEvent) + Send + 'static) -> Self {
        let lib = self.lib;
        let handle = Arc::clone(&self.handle);
        let closing = Arc::clone(&self.closing);
        let t = std::thread::Builder::new()
            .name("mpv-events".into())
            .spawn(move || loop {
                // SAFETY: seul ce thread appelle mpv_wait_event ; le handle vit tant que ce thread n'est pas joint.
                let ev: &MpvEvent = unsafe { &*(lib.wait_event)(handle.0, -1.0) };
                match ev.event_id {
                    ffi::MPV_EVENT_SHUTDOWN => {
                        on_event(PlayerEvent::Shutdown);
                        break;
                    }
                    ffi::MPV_EVENT_FILE_LOADED => on_event(PlayerEvent::FileLoaded),
                    ffi::MPV_EVENT_PROPERTY_CHANGE => on_event(PlayerEvent::PropertyChanged),
                    ffi::MPV_EVENT_END_FILE if !ev.data.is_null() => {
                        // SAFETY: pour END_FILE, data pointe sur mpv_event_end_file.
                        let ef = unsafe { &*(ev.data as *const MpvEventEndFile) };
                        if ef.reason == ffi::MPV_END_FILE_REASON_ERROR {
                            on_event(PlayerEvent::Error(ffi::error_string(ef.error)));
                        }
                    }
                    ffi::MPV_EVENT_NONE if closing.load(Ordering::Acquire) => break,
                    _ => {}
                }
            })
            .expect("création du thread mpv-events");
        self.event_thread = Some(t);
        self
    }

    fn check(&self, rc: i32, context: &str) -> Result<(), PlayerError> {
        if rc >= 0 {
            Ok(())
        } else {
            Err(PlayerError::Mpv { context: context.to_string(), message: ffi::error_string(rc) })
        }
    }

    fn set_option(&self, name: &str, value: &str) -> Result<(), PlayerError> {
        let (n, v) = (cstr(name), cstr(value));
        // SAFETY: chaînes valides pendant l'appel.
        let rc = unsafe { (self.lib.set_option_string)(self.handle.0, n.as_ptr(), v.as_ptr()) };
        self.check(rc, &format!("option {name}={value}"))
    }

    pub fn set_property(&self, name: &str, value: &str) -> Result<(), PlayerError> {
        let (n, v) = (cstr(name), cstr(value));
        // SAFETY: chaînes valides pendant l'appel.
        let rc = unsafe { (self.lib.set_property_string)(self.handle.0, n.as_ptr(), v.as_ptr()) };
        self.check(rc, &format!("propriété {name}={value}"))
    }

    pub fn command(&self, args: &[&str]) -> Result<(), PlayerError> {
        let owned: Vec<CString> = args.iter().map(|a| cstr(a)).collect();
        let mut ptrs: Vec<*const i8> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        // SAFETY: tableau terminé par NULL, chaînes vivantes pendant l'appel. Pas de shell : arguments bruts.
        let rc = unsafe { (self.lib.command)(self.handle.0, ptrs.as_mut_ptr()) };
        self.check(rc, &format!("commande {}", args.first().unwrap_or(&"")))
    }

    pub fn get_f64(&self, name: &str) -> Option<f64> {
        let n = cstr(name);
        let mut out: f64 = 0.0;
        // SAFETY: out est un double valide pour MPV_FORMAT_DOUBLE.
        let rc = unsafe {
            (self.lib.get_property)(self.handle.0, n.as_ptr(), ffi::MPV_FORMAT_DOUBLE, &mut out as *mut f64 as *mut c_void)
        };
        (rc >= 0).then_some(out)
    }

    pub fn get_i64(&self, name: &str) -> Option<i64> {
        let n = cstr(name);
        let mut out: i64 = 0;
        // SAFETY: out est un int64 valide pour MPV_FORMAT_INT64.
        let rc = unsafe {
            (self.lib.get_property)(self.handle.0, n.as_ptr(), ffi::MPV_FORMAT_INT64, &mut out as *mut i64 as *mut c_void)
        };
        (rc >= 0).then_some(out)
    }

    pub fn get_flag(&self, name: &str) -> Option<bool> {
        let n = cstr(name);
        let mut out: i32 = 0;
        // SAFETY: out est un int valide pour MPV_FORMAT_FLAG.
        let rc = unsafe {
            (self.lib.get_property)(self.handle.0, n.as_ptr(), ffi::MPV_FORMAT_FLAG, &mut out as *mut i32 as *mut c_void)
        };
        (rc >= 0).then_some(out != 0)
    }

    pub fn get_string(&self, name: &str) -> Option<String> {
        let n = cstr(name);
        // SAFETY: la chaîne renvoyée est libérée avec mpv_free.
        unsafe {
            let p = (self.lib.get_property_string)(self.handle.0, n.as_ptr());
            if p.is_null() {
                return None;
            }
            let s = CStr::from_ptr(p).to_string_lossy().into_owned();
            (self.lib.free)(p as *mut c_void);
            Some(s)
        }
    }

    /// Charge un fichier local. `start` en secondes permet de reprendre après une recréation.
    pub fn load(&self, path: &Path, start: Option<f64>) -> Result<(), PlayerError> {
        let p = path.to_str().ok_or_else(|| PlayerError::InvalidPath(path.display().to_string()))?;
        match start {
            Some(t) if t > 0.0 => {
                let opt = format!("start={t:.3}");
                // loadfile <url> <flags> <index> <options>  (mpv ≥ 0.38)
                self.command(&["loadfile", p, "replace", "-1", &opt])
            }
            _ => self.command(&["loadfile", p, "replace"]),
        }
    }

    pub fn stop(&self) -> Result<(), PlayerError> {
        self.command(&["stop"])
    }

    pub fn set_paused(&self, paused: bool) -> Result<(), PlayerError> {
        self.set_property("pause", if paused { "yes" } else { "no" })
    }

    pub fn set_muted(&self, muted: bool) -> Result<(), PlayerError> {
        self.set_property("mute", if muted { "yes" } else { "no" })
    }

    pub fn set_volume(&self, volume: u8) -> Result<(), PlayerError> {
        self.set_property("volume", &volume.min(100).to_string())
    }

    fn apply_fit_option(&self, fit: FitMode) -> Result<(), PlayerError> {
        let (keepaspect, panscan) = fit_values(fit);
        self.set_option("keepaspect", keepaspect)?;
        self.set_option("panscan", panscan)
    }

    pub fn set_fit(&self, fit: FitMode) -> Result<(), PlayerError> {
        let (keepaspect, panscan) = fit_values(fit);
        self.set_property("keepaspect", keepaspect)?;
        self.set_property("panscan", panscan)
    }

    /// Active/désactive le décodage matériel à chaud (mpv réinitialise uniquement le décodeur).
    pub fn set_hwdec(&self, enabled: bool) -> Result<(), PlayerError> {
        self.set_property("hwdec", if enabled { "auto-safe" } else { "no" })
    }

    /// Chaîne de filtres vidéo (`""` pour aucun filtre).
    pub fn set_vf(&self, vf: &str) -> Result<(), PlayerError> {
        self.set_property("vf", vf)
    }

    /// Surcouche de texte ASS (horloge) dans un repère de `res_x`×`res_y` pixels ;
    /// `None` la retire. mpv la redessine même quand la vidéo est en pause.
    pub fn set_overlay(&self, ass_event: Option<&str>, res_x: i32, res_y: i32) -> Result<(), PlayerError> {
        match ass_event {
            Some(ev) => self.command(&[
                "osd-overlay",
                CLOCK_OVERLAY_ID,
                "ass-events",
                ev,
                &res_x.max(1).to_string(),
                &res_y.max(1).to_string(),
            ]),
            None => self.command(&["osd-overlay", CLOCK_OVERLAY_ID, "none"]),
        }
    }

    pub fn position(&self) -> Option<f64> {
        self.get_f64("time-pos")
    }

    /// Images perdues (sortie + décodeur) depuis le chargement.
    pub fn dropped_frames(&self) -> Option<i64> {
        let vo = self.get_i64("frame-drop-count")?;
        Some(vo + self.get_i64("decoder-frame-drop-count").unwrap_or(0))
    }
}

pub fn fit_values(fit: FitMode) -> (&'static str, &'static str) {
    match fit {
        FitMode::Fill => ("yes", "1.0"),
        FitMode::Fit => ("yes", "0.0"),
        FitMode::Stretch => ("no", "0.0"),
    }
}

impl Drop for MpvPlayer {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::Release);
        // `quit` provoque MPV_EVENT_SHUTDOWN ; le réveil couvre le cas où le cœur est déjà arrêté.
        let _ = self.command(&["quit"]);
        // SAFETY: handle valide.
        unsafe { (self.lib.wakeup)(self.handle.0) };
        if let Some(t) = self.event_thread.take() {
            let _ = t.join();
        }
        // SAFETY: plus aucun thread n'utilise le handle ; mpv libère décodeurs, VO et fenêtre interne.
        unsafe { (self.lib.terminate_destroy)(self.handle.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_modes_map_to_mpv_options() {
        assert_eq!(fit_values(FitMode::Fill), ("yes", "1.0"));
        assert_eq!(fit_values(FitMode::Fit), ("yes", "0.0"));
        assert_eq!(fit_values(FitMode::Stretch), ("no", "0.0"));
    }

    #[test]
    fn default_options_start_muted() {
        assert!(PlayerOptions::default().muted);
    }

    #[test]
    fn fps_filter_only_drops_frames() {
        assert_eq!(fps_filter(None, Some(60.0)), "");
        assert_eq!(fps_filter(Some(30), Some(60.0)), "lavfi=[fps=30]");
        assert_eq!(fps_filter(Some(30), Some(30.0)), "", "source déjà à la limite");
        assert_eq!(fps_filter(Some(30), Some(29.97)), "");
        assert_eq!(fps_filter(Some(60), Some(24.0)), "", "pas de duplication d'images");
        assert_eq!(fps_filter(Some(24), None), "", "cadence inconnue : pas de filtre");
    }
}
