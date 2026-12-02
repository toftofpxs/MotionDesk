//! Intégration au bureau Windows : localisation de la couche située derrière les icônes.
//!
//! Comportement observé d'Explorer :
//! * Le message non documenté 0x052C envoyé à `Progman` crée un `WorkerW` qui porte le
//!   fond statique, séparé de la vue des icônes (`SHELLDLL_DefView`).
//! * Windows 10 / Windows 11 jusqu'à 23H2 : ce `WorkerW` est une fenêtre top-level placée
//!   juste derrière celle qui contient `SHELLDLL_DefView`.
//! * Windows 11 24H2 et suivants : `SHELLDLL_DefView` et le `WorkerW` sont des *enfants* de
//!   `Progman`. Il faut alors s'insérer dans `Progman`, sous `SHELLDLL_DefView`.

use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, FindWindowW, GetWindowRect, IsWindow, SendMessageTimeoutW, SystemParametersInfoW,
    SMTO_NORMAL, SPI_GETDESKWALLPAPER, SPI_SETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WM_COMMAND,
};

/// Message privé d'Explorer qui provoque la création du `WorkerW` de fond d'écran.
const WM_SPAWN_WORKER: u32 = 0x052C;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Topology {
    /// Windows 10 / 11 ≤ 23H2 : on devient enfant du WorkerW top-level.
    Legacy,
    /// Windows 11 24H2+ : on devient enfant de Progman, sous SHELLDLL_DefView.
    Progman,
}

#[derive(Debug, Clone, Copy)]
pub struct DesktopLayer {
    pub topology: Topology,
    /// Fenêtre parente de nos fenêtres de rendu.
    pub parent: HWND,
    /// Fenêtre au-dessous de laquelle s'insérer dans l'ordre Z (topologie Progman).
    pub insert_after: Option<HWND>,
    pub progman: HWND,
}

impl DesktopLayer {
    pub fn is_alive(&self) -> bool {
        // SAFETY: IsWindow accepte n'importe quelle valeur.
        unsafe { IsWindow(Some(self.parent)).as_bool() && IsWindow(Some(self.progman)).as_bool() }
    }

    /// Rectangle de la fenêtre parente en coordonnées écran (sert à convertir les rectangles d'écran).
    pub fn parent_origin(&self) -> (i32, i32) {
        let mut r = RECT::default();
        // SAFETY: parent est un HWND potentiellement invalide : en cas d'erreur on garde (0,0).
        if unsafe { GetWindowRect(self.parent, &mut r) }.is_ok() {
            (r.left, r.top)
        } else {
            (0, 0)
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum DesktopError {
    #[error("fenêtre Progman introuvable (Explorer est-il lancé ?)")]
    NoProgman,
    #[error("couche de fond d'écran introuvable (SHELLDLL_DefView / WorkerW)")]
    NoWorker,
}

fn find_child(parent: Option<HWND>, after: Option<HWND>, class: PCWSTR) -> Option<HWND> {
    // SAFETY: recherche de fenêtres en lecture seule.
    unsafe { FindWindowExW(parent, after, class, PCWSTR::null()) }.ok().filter(|h| !h.is_invalid())
}

unsafe extern "system" fn enum_find_defview_host(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if find_child(Some(hwnd), None, w!("SHELLDLL_DefView")).is_some() {
        // Le WorkerW cible est la fenêtre top-level suivante de classe WorkerW.
        if let Some(worker) = find_child(None, Some(hwnd), w!("WorkerW")) {
            *(lparam.0 as *mut HWND) = worker;
            return BOOL(0);
        }
    }
    BOOL(1)
}

/// Localise (et crée si besoin) la couche située derrière les icônes.
pub fn locate() -> Result<DesktopLayer, DesktopError> {
    // SAFETY: appels Win32 en lecture ou messages connus vers Explorer, avec délai maximal.
    unsafe {
        let progman = FindWindowW(w!("Progman"), PCWSTR::null()).map_err(|_| DesktopError::NoProgman)?;
        if progman.is_invalid() {
            return Err(DesktopError::NoProgman);
        }
        let mut res = 0usize;
        let _ = SendMessageTimeoutW(progman, WM_SPAWN_WORKER, WPARAM(0xD), LPARAM(0x1), SMTO_NORMAL, 1000, Some(&mut res));

        // Windows 11 24H2+ : DefView et WorkerW sont enfants de Progman.
        if let Some(defview) = find_child(Some(progman), None, w!("SHELLDLL_DefView")) {
            if find_child(Some(progman), None, w!("WorkerW")).is_some() {
                return Ok(DesktopLayer {
                    topology: Topology::Progman,
                    parent: progman,
                    insert_after: Some(defview),
                    progman,
                });
            }
        }

        // Topologie historique : WorkerW top-level derrière l'hôte des icônes.
        let mut worker = HWND::default();
        let _ = EnumWindows(Some(enum_find_defview_host), LPARAM(&mut worker as *mut HWND as isize));
        if !worker.is_invalid() {
            return Ok(DesktopLayer { topology: Topology::Legacy, parent: worker, insert_after: None, progman });
        }
        Err(DesktopError::NoWorker)
    }
}

/// Force Explorer à redessiner le fond statique actuel (après la fermeture de nos fenêtres).
pub fn refresh_static_wallpaper() {
    let mut buf = [0u16; 520];
    // SAFETY: tampon de taille MAX_PATH*2 ; on réapplique la valeur actuelle sans la persister.
    unsafe {
        if SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr().cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
        {
            let _ = SystemParametersInfoW(
                SPI_SETDESKWALLPAPER,
                0,
                Some(buf.as_mut_ptr().cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            );
        }
    }
}

/// Commande du menu contextuel du bureau « Afficher les icônes du bureau » (bascule).
const CMD_TOGGLE_DESKTOP_ICONS: usize = 0x7402;
/// Bit `fHideIcons` du premier champ de bits de `SHELLSTATE`.
const HIDE_ICONS_BIT: i32 = 1 << 12;

unsafe extern "system" fn enum_find_defview(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if let Some(defview) = find_child(Some(hwnd), None, w!("SHELLDLL_DefView")) {
        *(lparam.0 as *mut HWND) = defview;
        return BOOL(0);
    }
    BOOL(1)
}

/// Vue des icônes du bureau (`SHELLDLL_DefView`), dans Progman ou dans un WorkerW.
fn find_defview() -> Option<HWND> {
    // SAFETY: recherche de fenêtres en lecture seule.
    unsafe {
        let progman = FindWindowW(w!("Progman"), PCWSTR::null()).ok().filter(|h| !h.is_invalid());
        if let Some(d) = progman.and_then(|p| find_child(Some(p), None, w!("SHELLDLL_DefView"))) {
            return Some(d);
        }
        let mut found = HWND::default();
        let _ = EnumWindows(Some(enum_find_defview), LPARAM(&mut found as *mut HWND as isize));
        (!found.is_invalid()).then_some(found)
    }
}

/// Les icônes du bureau sont-elles affichées (réglage Explorer) ?
pub fn desktop_icons_visible() -> bool {
    use windows::Win32::UI::Shell::{SHGetSetSettings, SHELLSTATEA, SSF_HIDEICONS};
    let mut ss = SHELLSTATEA::default();
    // SAFETY: lecture du réglage dans une structure locale.
    unsafe { SHGetSetSettings(Some(&mut ss), SSF_HIDEICONS, false) };
    ss._bitfield1 & HIDE_ICONS_BIT == 0
}

/// Affiche ou masque les icônes du bureau, exactement comme le menu contextuel du bureau
/// (réglage persistant d'Explorer, réversible par l'utilisateur à tout moment).
pub fn set_desktop_icons_visible(visible: bool) -> Result<(), DesktopError> {
    if desktop_icons_visible() == visible {
        return Ok(());
    }
    let defview = find_defview().ok_or(DesktopError::NoWorker)?;
    let mut res = 0usize;
    // SAFETY: commande de menu connue d'Explorer, délai maximal d'une seconde.
    unsafe {
        let _ = SendMessageTimeoutW(
            defview,
            WM_COMMAND,
            WPARAM(CMD_TOGGLE_DESKTOP_ICONS),
            LPARAM(0),
            SMTO_NORMAL,
            1000,
            Some(&mut res),
        );
    }
    Ok(())
}
