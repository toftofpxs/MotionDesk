//! Énumération des écrans (rectangle physique, nom, fréquence, orientation).

use serde::Serialize;
use windows::core::BOOL;
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayDevicesW, EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, DEVMODEW, DISPLAY_DEVICEW,
    ENUM_CURRENT_SETTINGS, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};

const MONITORINFOF_PRIMARY: u32 = 1;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub fn to_win(self) -> RECT {
        RECT { left: self.x, top: self.y, right: self.x + self.width, bottom: self.y + self.height }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorInfo {
    /// Identifiant stable pendant la session (ex. `\\.\DISPLAY1`).
    pub id: String,
    pub name: String,
    pub rect: Rect,
    pub primary: bool,
    pub refresh_rate: Option<u32>,
    pub orientation: &'static str,
}

fn wide_to_string(w: &[u16]) -> String {
    let end = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..end])
}

unsafe extern "system" fn enum_proc(hmon: HMONITOR, _hdc: HDC, _rc: *mut RECT, lparam: LPARAM) -> BOOL {
    let out = &mut *(lparam.0 as *mut Vec<MonitorInfo>);
    let mut mi = MONITORINFOEXW::default();
    mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if !GetMonitorInfoW(hmon, &mut mi as *mut MONITORINFOEXW as *mut MONITORINFO).as_bool() {
        return BOOL(1);
    }
    let r = mi.monitorInfo.rcMonitor;
    let id = wide_to_string(&mi.szDevice);

    let mut dm = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
    let refresh = EnumDisplaySettingsW(windows::core::PCWSTR(mi.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm)
        .as_bool()
        .then_some(dm.dmDisplayFrequency)
        .filter(|&f| f > 1);

    // Nom lisible de l'écran : premier périphérique enfant de l'adaptateur.
    let mut dd = DISPLAY_DEVICEW { cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
    let name = if EnumDisplayDevicesW(windows::core::PCWSTR(mi.szDevice.as_ptr()), 0, &mut dd, 0).as_bool() {
        wide_to_string(&dd.DeviceString)
    } else {
        id.clone()
    };

    let (w, h) = (r.right - r.left, r.bottom - r.top);
    out.push(MonitorInfo {
        id,
        name,
        rect: Rect { x: r.left, y: r.top, width: w, height: h },
        primary: mi.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        refresh_rate: refresh,
        orientation: if w >= h { "landscape" } else { "portrait" },
    });
    BOOL(1)
}

/// Liste les écrans actifs. Les coordonnées sont physiques si le processus est DPI-aware (PMv2).
pub fn list() -> Vec<MonitorInfo> {
    let mut out: Vec<MonitorInfo> = Vec::new();
    // SAFETY: le callback n'accède qu'au Vec pointé par lparam pendant l'appel synchrone.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(enum_proc), LPARAM(&mut out as *mut _ as isize));
    }
    out.sort_by_key(|m| (!m.primary, m.rect.x, m.rect.y));
    out
}
