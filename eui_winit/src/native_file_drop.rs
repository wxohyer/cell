//! Sample native client coordinates at drop delivery. Winit's DroppedFile omits them,
//! and pointer-move events may be suspended while another app owns the drag.

use math::Vec2;
use winit::window::Window;

#[cfg(target_os = "macos")]
pub(crate) fn position(window: &Window) -> Option<Vec2> {
    crate::macos_titlebar_zoom::pointer_in_view(window)
}

#[cfg(target_os = "windows")]
pub(crate) fn position(window: &Window) -> Option<Vec2> {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetCursorPos(point: *mut Point) -> i32;
        fn ScreenToClient(hwnd: *mut std::ffi::c_void, point: *mut Point) -> i32;
    }

    let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    let mut point = Point { x: 0, y: 0 };
    // SAFETY: the window handle remains valid on this event loop thread and point is writable.
    if unsafe {
        GetCursorPos(&mut point) == 0 || ScreenToClient(handle.hwnd.get() as _, &mut point) == 0
    } {
        return None;
    }
    Some(Vec2::new(point.x as f32, point.y as f32) / window.scale_factor() as f32)
}

#[cfg(target_os = "linux")]
pub(crate) fn position(window: &Window) -> Option<Vec2> {
    use winit::raw_window_handle::{
        HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
    };

    let RawDisplayHandle::Xlib(display) = window.display_handle().ok()?.as_raw() else {
        return None; // No reliable client coordinates are exposed by Wayland.
    };
    let RawWindowHandle::Xlib(handle) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    let display = display.display?;
    let xlib = x11_dl::xlib::Xlib::open().ok()?;
    let (mut root, mut child, mut root_x, mut root_y, mut x, mut y, mut mask) =
        (0, 0, 0, 0, 0, 0, 0);
    // SAFETY: both Xlib handles come from this live window on the host event loop.
    let same_screen = unsafe {
        (xlib.XQueryPointer)(
            display.as_ptr().cast(),
            handle.window,
            &mut root,
            &mut child,
            &mut root_x,
            &mut root_y,
            &mut x,
            &mut y,
            &mut mask,
        )
    };
    (same_screen != 0).then(|| Vec2::new(x as f32, y as f32) / window.scale_factor() as f32)
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
pub(crate) fn position(_window: &Window) -> Option<Vec2> {
    None
}
