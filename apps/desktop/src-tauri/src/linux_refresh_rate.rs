use std::ffi::{CStr, c_char, c_int};

use gtk::{gdk, prelude::*};
use tauri::Manager;

use crate::linux_page_surface;

const FRAME_CAP: &CStr = c"PreferPageRenderingUpdatesNear60FPS";

/// Lets the main window draw at the refresh rate of its screen. Two separate limits hold it at
/// 60 fps, one in WebKit and one in GTK, and lifting only one changes nothing. Call before any
/// window is shown.
pub fn install(app: &tauri::App) -> tauri::Result<()> {
    let display = gdk::Display::default().expect("GTK opens a display before setup runs");
    // GTK falls back to X11 when the Wayland socket is dead, and X11 has no subsurfaces.
    if !display.backend().is_wayland() {
        return Ok(());
    }
    let window = app
        .get_webview_window("main")
        .expect("Tauri creates the configured windows before setup");
    window.with_webview(|webview| {
        let view = webview.inner();
        match linux_page_surface::install(view.clone().upcast()) {
            Ok(()) => lift_webkit_cap(view.as_ptr()),
            Err(error) => log::warn!("The page stays at 60 fps: {error}"),
        }
    })
}

fn lift_webkit_cap(view: *mut webkit2gtk_sys::WebKitWebView) {
    // SAFETY: the caller passes a live web view, which owns its settings, and the features are
    // only read before the list that owns them is released.
    unsafe {
        let features = webkit_settings_get_all_features();
        let cap = (0..webkit_feature_list_get_length(features))
            .map(|index| webkit_feature_list_get(features, index))
            .find(|feature| CStr::from_ptr(webkit_feature_get_identifier(*feature)) == FRAME_CAP);
        match cap {
            Some(cap) => {
                let settings = webkit2gtk_sys::webkit_web_view_get_settings(view);
                webkit_settings_set_feature_enabled(settings, cap, 0);
            }
            None => log::warn!("WebKit has no {FRAME_CAP:?} setting, so pages stay at 60 fps"),
        }
        webkit_feature_list_unref(features);
    }
}

#[repr(C)]
struct FeatureList([u8; 0]);

#[repr(C)]
struct Feature([u8; 0]);

// Added in WebKitGTK 2.42, and webkit2gtk-sys stops at 2.40.
unsafe extern "C" {
    fn webkit_settings_get_all_features() -> *mut FeatureList;
    fn webkit_settings_set_feature_enabled(
        settings: *mut webkit2gtk_sys::WebKitSettings,
        feature: *mut Feature,
        enabled: c_int,
    );
    fn webkit_feature_list_get_length(list: *mut FeatureList) -> usize;
    fn webkit_feature_list_get(list: *mut FeatureList, index: usize) -> *mut Feature;
    fn webkit_feature_list_unref(list: *mut FeatureList);
    fn webkit_feature_get_identifier(feature: *mut Feature) -> *const c_char;
}
