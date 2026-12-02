//! Intégration Win32 : couche de bureau et fenêtres natives de rendu.
pub mod activity;
pub mod desktop;
pub mod render_window;
pub mod taskbar;

/// Active la prise en charge DPI par écran (v2) pour obtenir des coordonnées physiques.
/// Tauri le fait déjà via son manifeste ; utile pour les outils de test autonomes.
pub fn enable_per_monitor_dpi() {
    use ::windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
    // SAFETY: échoue sans effet si la sensibilité DPI est déjà définie.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}
