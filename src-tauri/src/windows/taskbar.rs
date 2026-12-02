//! Barre des tâches : masquage automatique (réglage officiel de Windows) et transparence
//! (expérimental).
//!
//! * Masquage : `SHAppBarMessage(ABM_SETSTATE, ABS_AUTOHIDE)`, exactement le réglage
//!   « Masquer automatiquement la barre des tâches » des Paramètres.
//! * Transparence : Windows n'offre aucune API. On applique à la barre (`Shell_TrayWnd`, et
//!   `Shell_SecondaryTrayWnd` des autres écrans) la politique d'accent DWM non documentée
//!   `SetWindowCompositionAttribute(WCA_ACCENT_POLICY, ACCENT_ENABLE_TRANSPARENTGRADIENT)`.
//!   Explorer la réinitialise (menu Démarrer, fenêtre agrandie…) : elle est réappliquée à chaque
//!   contrôle de santé et rafale d'activité. Sur certaines versions de Windows 11, la barre
//!   dessine son propre fond et l'effet peut être nul.

use std::ffi::c_void;

use serde::{Deserialize, Serialize};
use windows::core::{s, w, BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::Shell::{SHAppBarMessage, ABM_GETSTATE, ABM_SETSTATE, APPBARDATA};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, FindWindowW, GetClassNameW};

const ABS_AUTOHIDE: u32 = 0x1;
const ABS_ALWAYSONTOP: u32 = 0x2;
const WCA_ACCENT_POLICY: u32 = 19;
const ACCENT_DISABLED: i32 = 0;
const ACCENT_ENABLE_TRANSPARENTGRADIENT: i32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum TaskbarMode {
    /// Barre des tâches non modifiée.
    #[default]
    Normal,
    /// Masquée, réapparaît au survol du bord de l'écran.
    AutoHide,
    /// Fond transparent (expérimental).
    Transparent,
}

fn tray() -> Option<HWND> {
    // SAFETY: recherche de fenêtre en lecture seule.
    unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }.ok().filter(|h| !h.is_invalid())
}

fn appbar(hwnd: Option<HWND>, lparam: u32) -> APPBARDATA {
    APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: hwnd.unwrap_or_default(),
        lParam: LPARAM(lparam as isize),
        ..Default::default()
    }
}

pub fn autohide_enabled() -> bool {
    let mut d = appbar(tray(), 0);
    // SAFETY: structure locale initialisée.
    let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut d) } as u32;
    state & ABS_AUTOHIDE != 0
}

/// Active ou désactive le masquage automatique (réglage persistant de Windows).
pub fn set_autohide(on: bool) {
    let mut d = appbar(tray(), if on { ABS_AUTOHIDE } else { ABS_ALWAYSONTOP });
    // SAFETY: structure locale initialisée.
    unsafe { SHAppBarMessage(ABM_SETSTATE, &mut d) };
}

#[repr(C)]
struct AccentPolicy {
    state: i32,
    flags: i32,
    gradient_color: u32,
    animation_id: i32,
}

#[repr(C)]
struct WinCompAttrData {
    attribute: u32,
    data: *mut c_void,
    size: usize,
}

type SetWca = unsafe extern "system" fn(HWND, *mut WinCompAttrData) -> BOOL;

fn set_wca() -> Option<SetWca> {
    // SAFETY: user32 est chargée dans tout processus graphique ; la signature est celle utilisée
    // par Explorer et les outils de personnalisation depuis Windows 10.
    unsafe {
        let user32 = GetModuleHandleW(w!("user32.dll")).ok()?;
        let p = GetProcAddress(user32, s!("SetWindowCompositionAttribute"))?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, SetWca>(p))
    }
}

unsafe extern "system" fn collect_trays(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let mut buf = [0u16; 64];
    let n = GetClassNameW(hwnd, &mut buf) as usize;
    let class = String::from_utf16_lossy(&buf[..n.min(buf.len())]);
    if class == "Shell_TrayWnd" || class == "Shell_SecondaryTrayWnd" {
        (*(lparam.0 as *mut Vec<HWND>)).push(hwnd);
    }
    BOOL(1)
}

/// Barres des tâches de tous les écrans.
fn all_trays() -> Vec<HWND> {
    let mut v: Vec<HWND> = Vec::new();
    // SAFETY: le rappel n'écrit que dans `v`, vivant pendant l'énumération.
    unsafe {
        let _ = EnumWindows(Some(collect_trays), LPARAM(&mut v as *mut Vec<HWND> as isize));
    }
    v
}

/// Applique (ou retire) la transparence sur toutes les barres. Renvoie le nombre de barres traitées.
pub fn set_transparent(on: bool) -> usize {
    let Some(f) = set_wca() else { return 0 };
    let mut done = 0;
    for h in all_trays() {
        let mut accent = AccentPolicy {
            state: if on { ACCENT_ENABLE_TRANSPARENTGRADIENT } else { ACCENT_DISABLED },
            flags: 2,
            gradient_color: 0,
            animation_id: 0,
        };
        let mut data = WinCompAttrData {
            attribute: WCA_ACCENT_POLICY,
            data: &mut accent as *mut AccentPolicy as *mut c_void,
            size: std::mem::size_of::<AccentPolicy>(),
        };
        // SAFETY: structures locales valides pendant l'appel.
        if unsafe { f(h, &mut data) }.as_bool() {
            done += 1;
        }
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_serialization() {
        assert_eq!(serde_json::to_string(&TaskbarMode::AutoHide).unwrap(), "\"auto-hide\"");
        assert_eq!(serde_json::from_str::<TaskbarMode>("\"transparent\"").unwrap(), TaskbarMode::Transparent);
    }

    #[test]
    fn composition_api_is_available() {
        assert!(set_wca().is_some(), "SetWindowCompositionAttribute exportée par user32");
    }
}
