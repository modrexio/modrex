// Tao 0.35.3 clamps a fullscreen window to the taskbar work area when it was
// maximized before entering fullscreen. Borderless fullscreen drops the
// overlapped-window styles but keeps WS_MAXIMIZE, so consuming WM_NCCALCSIZE
// for only that style signature preserves the proposed monitor rectangle.

use std::io;

use tauri::WebviewWindow;

type SubclassProc =
    Option<unsafe extern "system" fn(isize, u32, usize, isize, usize, usize) -> isize>;

const GWL_STYLE: i32 = -16;
const WM_NCDESTROY: u32 = 0x0082;
const WM_NCCALCSIZE: u32 = 0x0083;
const WS_MAXIMIZE: u32 = 0x0100_0000;
const WS_OVERLAPPEDWINDOW: u32 = 0x00cf_0000;
const SUBCLASS_ID: usize = 0x4d4f_4452;

#[link(name = "comctl32")]
unsafe extern "system" {
    fn SetWindowSubclass(hwnd: isize, callback: SubclassProc, id: usize, data: usize) -> i32;
    fn RemoveWindowSubclass(hwnd: isize, callback: SubclassProc, id: usize) -> i32;
    fn DefSubclassProc(hwnd: isize, message: u32, wparam: usize, lparam: isize) -> isize;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetWindowLongPtrW(hwnd: isize, index: i32) -> isize;
}

fn needs_client_rect_override(style: u32, has_params: bool) -> bool {
    has_params && style & WS_MAXIMIZE != 0 && style & WS_OVERLAPPEDWINDOW == 0
}

unsafe extern "system" fn window_subclass(
    hwnd: isize,
    message: u32,
    wparam: usize,
    lparam: isize,
    _id: usize,
    _data: usize,
) -> isize {
    if message == WM_NCCALCSIZE {
        // SAFETY: Windows calls this procedure with the handle of a live window.
        let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
        if needs_client_rect_override(style, wparam != 0) {
            return 0;
        }
    }

    if message == WM_NCDESTROY {
        // SAFETY: this removes the subclass install added, while the window still exists.
        unsafe {
            RemoveWindowSubclass(hwnd, Some(window_subclass), SUBCLASS_ID);
        }
    }

    // SAFETY: these are the arguments Windows passed in, forwarded unchanged.
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

pub fn install(window: &WebviewWindow) -> Result<(), Box<dyn std::error::Error>> {
    let hwnd = window.hwnd()?.0 as isize;
    // SAFETY: the handle belongs to a window that is still open, and the callback is a plain
    // function that needs no data.
    let installed = unsafe { SetWindowSubclass(hwnd, Some(window_subclass), SUBCLASS_ID, 0) };
    if installed == 0 {
        return Err(io::Error::other("SetWindowSubclass failed for the main window").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overrides_only_maximized_fullscreen_client_calculation() {
        assert!(needs_client_rect_override(WS_MAXIMIZE, true));
        assert!(!needs_client_rect_override(0, true));
        assert!(!needs_client_rect_override(
            WS_MAXIMIZE | WS_OVERLAPPEDWINDOW,
            true
        ));
        assert!(!needs_client_rect_override(WS_MAXIMIZE, false));
    }
}
