//! Fenêtre Win32 de rendu, enfant de la couche de bureau. mpv y crée sa surface D3D11.

use std::sync::Once;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, FillRect, GetStockObject, BLACK_BRUSH, HBRUSH, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, IsWindow, RegisterClassExW, SetLayeredWindowAttributes, SetParent,
    SetWindowLongPtrW, GWL_STYLE, WS_POPUP,
    SetWindowPos, CS_HREDRAW, CS_VREDRAW, HWND_BOTTOM, LWA_ALPHA, SWP_NOACTIVATE, SWP_SHOWWINDOW, WM_ERASEBKGND,
    WM_NCHITTEST, WM_PAINT, WNDCLASSEXW, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_DISABLED,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TRANSPARENT, WS_VISIBLE,
};

use super::desktop::{DesktopLayer, Topology};

const CLASS_NAME: PCWSTR = w!("MotionDeskRenderHost");

fn ctx(what: &str, e: windows::core::Error) -> windows::core::Error {
    windows::core::Error::new(e.code(), format!("{what} : {}", e.message()))
}
const HTTRANSPARENT: isize = -1;

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        // Ne jamais capter la souris : les clics traversent vers les icônes.
        WM_NCHITTEST => LRESULT(HTTRANSPARENT),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            // Fond noir tant que mpv n'a pas produit d'image.
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            FillRect(hdc, &ps.rcPaint, HBRUSH(GetStockObject(BLACK_BRUSH).0));
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn register_class() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let hinstance = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: hinstance.into(),
            lpszClassName: CLASS_NAME,
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            ..Default::default()
        };
        RegisterClassExW(&wc);
    });
}

/// Fenêtre de rendu possédée : détruite automatiquement au `drop`.
pub struct RenderWindow {
    pub hwnd: HWND,
}

impl RenderWindow {
    /// Crée la fenêtre dans la couche de bureau, positionnée sur `screen_rect` (coordonnées écran).
    pub fn create(layer: &DesktopLayer, screen_rect: RECT) -> windows::core::Result<Self> {
        register_class();
        let (ox, oy) = layer.parent_origin();
        let (x, y) = (screen_rect.left - ox, screen_rect.top - oy);
        let (w, h) = (screen_rect.right - screen_rect.left, screen_rect.bottom - screen_rect.top);

        // Sous 24H2, Progman est composé via DirectComposition (WS_EX_NOREDIRECTIONBITMAP) :
        // un enfant doit être « layered » pour être composé et visible.
        let ex = match layer.topology {
            Topology::Progman => WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED,
            Topology::Legacy => WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
        };
        // SAFETY: classe enregistrée, parent vérifié par l'appelant.
        unsafe {
            let hinstance = GetModuleHandleW(None).map_err(|e| ctx("GetModuleHandle", e))?;
            // Création locale en popup puis ré-parentage : la création directe d'un enfant d'une
            // fenêtre d'Explorer échoue sous 24H2.
            let hwnd = CreateWindowExW(
                ex,
                CLASS_NAME,
                w!("MotionDesk Wallpaper"),
                WS_POPUP | WS_DISABLED | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                x,
                y,
                w,
                h,
                None,
                None,
                Some(hinstance.into()),
                None,
            )
            .map_err(|e| ctx("CreateWindowEx", e))?;
            let me = Self { hwnd };
            if layer.topology == Topology::Progman {
                SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)
                    .map_err(|e| ctx("SetLayeredWindowAttributes", e))?;
            }
            let style = (WS_CHILD | WS_VISIBLE | WS_DISABLED | WS_CLIPCHILDREN | WS_CLIPSIBLINGS).0;
            SetWindowLongPtrW(hwnd, GWL_STYLE, style as isize);
            SetParent(hwnd, Some(layer.parent)).map_err(|e| ctx("SetParent", e))?;
            me.place(layer, screen_rect).map_err(|e| ctx("SetWindowPos", e))?;
            Ok(me)
        }
    }

    /// (Re)positionne la fenêtre et la replace correctement dans l'ordre Z.
    pub fn place(&self, layer: &DesktopLayer, screen_rect: RECT) -> windows::core::Result<()> {
        let (ox, oy) = layer.parent_origin();
        let after = layer.insert_after.unwrap_or(HWND_BOTTOM);
        // SAFETY: hwnd possédé par nous.
        unsafe {
            SetWindowPos(
                self.hwnd,
                Some(after),
                screen_rect.left - ox,
                screen_rect.top - oy,
                screen_rect.right - screen_rect.left,
                screen_rect.bottom - screen_rect.top,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        }
    }

    pub fn is_alive(&self) -> bool {
        // SAFETY: IsWindow accepte n'importe quelle valeur.
        unsafe { IsWindow(Some(self.hwnd)).as_bool() }
    }
}

impl Drop for RenderWindow {
    fn drop(&mut self) {
        if self.is_alive() {
            // SAFETY: fenêtre créée par ce thread.
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}
