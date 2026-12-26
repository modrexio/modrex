use std::env;

/// Picks how WebKit hands frames to the window. Call before startup creates worker threads,
/// because it can write to the process environment. Returns whether it settled on GPU buffers.
pub fn configure_frame_transport() -> bool {
    let chosen_by_user = env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_some()
        || env::var_os("WEBKIT_DMABUF_RENDERER_FORCE_SHM").is_some();
    if chosen_by_user {
        return false;
    }
    if gpu_transport_is_safe(webkit_version(), on_wayland()) {
        return true;
    }
    // SAFETY: run calls this first, before any other thread exists that could read the environment.
    unsafe {
        env::set_var("WEBKIT_DMABUF_RENDERER_FORCE_SHM", "1");
    }
    false
}

/// Shared memory copies every frame through the CPU, which drops a maximized window to about
/// 25 fps. GPU buffers avoid that, but before WebKitGTK 2.54.2 they crash on NVIDIA under
/// Wayland (WebKit bug 324551), and on X11 allocating them can still fail.
fn gpu_transport_is_safe(webkit: (u32, u32, u32), wayland: bool) -> bool {
    wayland && webkit >= (2, 54, 2)
}

/// The version loaded at runtime, which differs from the one Modrex was built against.
fn webkit_version() -> (u32, u32, u32) {
    // SAFETY: these take no arguments and return constants of the loaded library.
    unsafe {
        (
            webkit2gtk_sys::webkit_get_major_version(),
            webkit2gtk_sys::webkit_get_minor_version(),
            webkit2gtk_sys::webkit_get_micro_version(),
        )
    }
}

/// GTK has not opened a display yet, so this reads the variables it will choose from.
fn on_wayland() -> bool {
    let wayland_allowed =
        env::var("GDK_BACKEND").map_or(true, |backends| backends.starts_with("wayland"));
    wayland_allowed && env::var_os("WAYLAND_DISPLAY").is_some()
}

#[cfg(test)]
mod tests {
    use super::gpu_transport_is_safe;

    #[test]
    fn gpu_transport_needs_wayland_and_a_fixed_webkit() {
        assert!(gpu_transport_is_safe((2, 54, 2), true));
        assert!(gpu_transport_is_safe((2, 56, 0), true));
        assert!(!gpu_transport_is_safe((2, 54, 1), true));
        assert!(!gpu_transport_is_safe((2, 52, 6), true));
        assert!(!gpu_transport_is_safe((2, 54, 2), false));
    }
}
