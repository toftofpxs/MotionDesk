//! Énumération des écrans : identifiant stable, nom, rectangles, fréquence, orientation.
//!
//! L'identifiant est le chemin d'interface du moniteur (`\\?\DISPLAY#GSM5B09#…`), stable pour
//! un écran physique branché sur un même port. Le nom GDI (`\\.\DISPLAY1`) peut changer après un
//! débranchement : il n'est conservé que comme information et pour migrer d'anciennes données.

use serde::Serialize;
use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayDevicesW, EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, DEVMODEW, DISPLAY_DEVICEW,
    ENUM_CURRENT_SETTINGS, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};

const MONITORINFOF_PRIMARY: u32 = 1;
const EDD_GET_DEVICE_INTERFACE_NAME: u32 = 1;
/// Identifiant réservé au mode « un seul lecteur étendu sur tous les écrans ».
pub const SPAN_ID: &str = "span";

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub fn from_win(r: RECT) -> Self {
        Self { x: r.left, y: r.top, width: r.right - r.left, height: r.bottom - r.top }
    }

    pub fn to_win(self) -> RECT {
        RECT { left: self.x, top: self.y, right: self.x + self.width, bottom: self.y + self.height }
    }

    pub fn right(self) -> i32 {
        self.x + self.width
    }

    pub fn bottom(self) -> i32 {
        self.y + self.height
    }

    /// `self` contient entièrement `other`.
    pub fn contains(self, other: Rect) -> bool {
        self.x <= other.x && self.y <= other.y && self.right() >= other.right() && self.bottom() >= other.bottom()
    }

    pub fn union(self, o: Rect) -> Rect {
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Rect { x, y, width: self.right().max(o.right()) - x, height: self.bottom().max(o.bottom()) - y }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MonitorInfo {
    /// Identifiant stable de l'écran physique.
    pub id: String,
    /// Nom GDI courant (`\\.\DISPLAY1`).
    pub device: String,
    pub name: String,
    pub rect: Rect,
    /// Zone de travail (sans la barre des tâches).
    pub work: Rect,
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
    let device = wide_to_string(&mi.szDevice);
    let dev_ptr = PCWSTR(mi.szDevice.as_ptr());

    let mut dm = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
    let refresh = EnumDisplaySettingsW(dev_ptr, ENUM_CURRENT_SETTINGS, &mut dm)
        .as_bool()
        .then_some(dm.dmDisplayFrequency)
        .filter(|&f| f > 1);

    // Moniteur rattaché à cette sortie : nom lisible et identifiant d'interface stable.
    let mut dd = DISPLAY_DEVICEW { cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
    let (name, id) = if EnumDisplayDevicesW(dev_ptr, 0, &mut dd, EDD_GET_DEVICE_INTERFACE_NAME).as_bool() {
        let iface = wide_to_string(&dd.DeviceID);
        (wide_to_string(&dd.DeviceString), if iface.is_empty() { device.clone() } else { iface })
    } else {
        (device.clone(), device.clone())
    };

    let rect = Rect::from_win(mi.monitorInfo.rcMonitor);
    out.push(MonitorInfo {
        id,
        device,
        name,
        rect,
        work: Rect::from_win(mi.monitorInfo.rcWork),
        primary: mi.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        refresh_rate: refresh,
        orientation: if rect.width >= rect.height { "landscape" } else { "portrait" },
    });
    BOOL(1)
}

/// Liste les écrans actifs. Les coordonnées sont physiques (processus DPI-aware PMv2).
pub fn list() -> Vec<MonitorInfo> {
    let mut out: Vec<MonitorInfo> = Vec::new();
    // SAFETY: le callback n'accède qu'au Vec pointé par lparam pendant l'appel synchrone.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(enum_proc), LPARAM(&mut out as *mut _ as isize));
    }
    out.sort_by_key(|m| (!m.primary, m.rect.x, m.rect.y));
    // Deux sorties sans identifiant d'interface : on garantit l'unicité.
    let mut seen = std::collections::HashSet::new();
    for m in &mut out {
        if !seen.insert(m.id.clone()) {
            m.id = format!("{}|{}", m.id, m.device);
        }
    }
    out
}

/// Écran virtuel couvrant tous les écrans (mode étendu).
pub fn span(monitors: &[MonitorInfo]) -> Option<MonitorInfo> {
    let first = monitors.first()?;
    let rect = monitors.iter().skip(1).fold(first.rect, |acc, m| acc.union(m.rect));
    Some(MonitorInfo {
        id: SPAN_ID.into(),
        device: SPAN_ID.into(),
        name: "Tous les écrans (étendu)".into(),
        rect,
        work: rect,
        primary: false,
        refresh_rate: monitors.iter().filter_map(|m| m.refresh_rate).max(),
        orientation: if rect.width >= rect.height { "landscape" } else { "portrait" },
    })
}

/// Retrouve l'écran correspondant à une clé enregistrée (identifiant stable ou ancien nom GDI).
pub fn matches(m: &MonitorInfo, key: &str) -> bool {
    m.id == key || m.device.eq_ignore_ascii_case(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, width: w, height: h }
    }

    #[test]
    fn rect_geometry() {
        let a = r(0, 0, 1920, 1080);
        let b = r(1920, -200, 1080, 1920);
        assert_eq!(a.union(b), r(0, -200, 3000, 1920));
        assert!(a.contains(r(0, 0, 1920, 1040)));
        assert!(!a.contains(r(-1, 0, 1920, 1080)));
        assert!(r(-8, -8, 1936, 1096).contains(a), "fenêtre agrandie avec bordures invisibles");
    }

    #[test]
    fn span_covers_all_monitors() {
        let mk = |id: &str, rect: Rect| MonitorInfo {
            id: id.into(),
            device: id.into(),
            name: id.into(),
            rect,
            work: rect,
            primary: id == "a",
            refresh_rate: Some(60),
            orientation: "landscape",
        };
        let s = span(&[mk("a", r(0, 0, 1920, 1080)), mk("b", r(-1280, 100, 1280, 1024))]).unwrap();
        assert_eq!(s.id, SPAN_ID);
        assert_eq!(s.rect, r(-1280, 0, 3200, 1124));
        assert!(span(&[]).is_none());
    }

    #[test]
    fn real_monitors_have_unique_stable_ids() {
        let list = list();
        assert!(!list.is_empty(), "au moins un écran");
        let ids: std::collections::HashSet<_> = list.iter().map(|m| &m.id).collect();
        assert_eq!(ids.len(), list.len());
        for m in &list {
            assert!(m.rect.contains(m.work), "zone de travail incluse dans l'écran");
            assert!(matches(m, &m.device) && matches(m, &m.id));
            println!("{} | {} | {} | {:?}", m.name, m.device, m.id, m.rect);
        }
    }
}
