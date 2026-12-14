//! AppKit zoom guard for retained content in a transparent title bar.
//!
//! AppKit can ask its delegate before a queued winit click reaches the host.
//! Classify the native event against the last arranged control geometry instead
//! of timing two host callbacks. Explicit host zoom and the native zoom button
//! retain their ordinary behavior.

use std::{
    collections::HashMap,
    ffi::{c_char, c_void},
    sync::{Mutex, OnceLock},
};

use math::{Rect, Vec2};
use winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

#[cfg(target_arch = "aarch64")]
type NativeBool = bool;
#[cfg(not(target_arch = "aarch64"))]
type NativeBool = i8;

fn native_bool(value: bool) -> NativeBool {
    #[cfg(target_arch = "aarch64")]
    {
        value
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        i8::from(value)
    }
}

fn native_bool_is_true(value: NativeBool) -> bool {
    #[cfg(target_arch = "aarch64")]
    {
        value
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        value != 0
    }
}

#[derive(Clone, Default)]
struct ZoomGate {
    view: usize,
    regions: Vec<Rect>,
    explicit_zoom_depth: usize,
}

impl ZoomGate {
    fn should_block_zoom(&self, mouse: Option<(Vec2, isize)>) -> bool {
        let Some((point, click_count)) = mouse else {
            return false;
        };
        self.explicit_zoom_depth == 0
            && click_count >= 2
            && self.regions.iter().any(|bounds| {
                point.x >= bounds.min.x
                    && point.x <= bounds.max.x
                    && point.y >= bounds.min.y
                    && point.y <= bounds.max.y
            })
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NativePoint {
    x: f64,
    y: f64,
}

#[repr(C)]
struct NativeSize {
    width: f64,
    height: f64,
}

#[repr(C)]
struct NativeRect {
    origin: NativePoint,
    size: NativeSize,
}

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> *mut c_void;
    fn sel_registerName(name: *const c_char) -> *mut c_void;
    fn objc_msgSend(receiver: *mut c_void, selector: *mut c_void) -> *mut c_void;
    fn class_respondsToSelector(class: *mut c_void, selector: *mut c_void) -> NativeBool;
    fn class_addMethod(
        class: *mut c_void,
        selector: *mut c_void,
        implementation: *const c_void,
        types: *const c_char,
    ) -> NativeBool;
}

static INSTALLED: OnceLock<bool> = OnceLock::new();
static GUARDS: OnceLock<Mutex<HashMap<usize, ZoomGate>>> = OnceLock::new();

fn guards() -> &'static Mutex<HashMap<usize, ZoomGate>> {
    GUARDS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// AppKit invokes the delegate on its main thread. Winit's NSView is flipped,
/// so convertPoint:fromView:nil yields the host's logical top-left coordinates.
unsafe fn current_mouse_event(window: *mut c_void, view: *mut c_void) -> Option<(Vec2, isize)> {
    unsafe {
        let event = objc_msgSend(window, sel_registerName(c"currentEvent".as_ptr()));
        if event.is_null() || objc_msgSend(event, sel_registerName(c"window".as_ptr())) != window {
            return None;
        }
        let send_integer: unsafe extern "C" fn(*mut c_void, *mut c_void) -> isize =
            std::mem::transmute(objc_msgSend as *const ());
        // NSEventTypeLeftMouseDown / LeftMouseUp. Other event kinds do not
        // support clickCount and must not inherit a previous click's decision.
        if !matches!(
            send_integer(event, sel_registerName(c"type".as_ptr())),
            1 | 2
        ) {
            return None;
        }
        let click_count = send_integer(event, sel_registerName(c"clickCount".as_ptr()));
        if click_count < 2 {
            return None;
        }
        let send_point: unsafe extern "C" fn(*mut c_void, *mut c_void) -> NativePoint =
            std::mem::transmute(objc_msgSend as *const ());
        let convert_point: unsafe extern "C" fn(
            *mut c_void,
            *mut c_void,
            NativePoint,
            *mut c_void,
        ) -> NativePoint = std::mem::transmute(objc_msgSend as *const ());
        let location = send_point(event, sel_registerName(c"locationInWindow".as_ptr()));
        let send_button: unsafe extern "C" fn(*mut c_void, *mut c_void, usize) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const ());
        let hit_test: unsafe extern "C" fn(*mut c_void, *mut c_void, NativePoint) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const ());
        // Native buttons sit above the EUI surface even in very narrow windows.
        // Exempt their actual hit regions, not their highlighted state: an
        // automatic title-bar zoom may itself highlight the zoom button.
        for kind in 0..3 {
            let button = send_button(
                window,
                sel_registerName(c"standardWindowButton:".as_ptr()),
                kind,
            );
            if button.is_null() {
                continue;
            }
            let parent = objc_msgSend(button, sel_registerName(c"superview".as_ptr()));
            if parent.is_null() {
                continue;
            }
            let parent_point = convert_point(
                parent,
                sel_registerName(c"convertPoint:fromView:".as_ptr()),
                location,
                std::ptr::null_mut(),
            );
            if !hit_test(button, sel_registerName(c"hitTest:".as_ptr()), parent_point).is_null() {
                return None;
            }
        }
        let point = convert_point(
            view,
            sel_registerName(c"convertPoint:fromView:".as_ptr()),
            location,
            std::ptr::null_mut(),
        );
        let point = Vec2::new(point.x as f32, point.y as f32);
        (point.x.is_finite() && point.y.is_finite()).then_some((point, click_count))
    }
}

unsafe extern "C" fn should_zoom(
    _delegate: *mut c_void,
    _selector: *mut c_void,
    window: *mut c_void,
    _frame: NativeRect,
) -> NativeBool {
    // Never hold the registry lock across AppKit calls: native dispatch may
    // re-enter the host. Registration and native callbacks share the main thread.
    let gate = guards()
        .lock()
        .ok()
        .and_then(|guards| guards.get(&(window as usize)).cloned());
    let Some(gate) = gate else {
        return native_bool(true);
    };
    if gate.explicit_zoom_depth > 0 {
        return native_bool(true);
    }
    let mouse = unsafe { current_mouse_event(window, gate.view as *mut c_void) };
    native_bool(!gate.should_block_zoom(mouse))
}

fn install_delegate_method() -> anyhow::Result<()> {
    let installed = INSTALLED.get_or_init(|| unsafe {
        // Winit 0.30.13 owns every existing lifecycle delegate method. Add only
        // the optional AppKit zoom decision, without replacing the delegate.
        let class = objc_getClass(c"WinitWindowDelegate".as_ptr());
        if class.is_null() {
            log::warn!(
                "macOS title-bar zoom guard skipped: ObjC class WinitWindowDelegate not found (winit upgrade compatibility check)"
            );
            return false;
        }
        let selector = sel_registerName(c"windowShouldZoom:toFrame:".as_ptr());
        if selector.is_null() {
            return false;
        }
        if native_bool_is_true(class_respondsToSelector(class, selector)) {
            log::warn!(
                "macOS title-bar zoom guard skipped: WinitWindowDelegate already implements windowShouldZoom:toFrame:"
            );
            return false;
        }
        #[cfg(target_arch = "aarch64")]
        let types = c"B@:@{CGRect={CGPoint=dd}{CGSize=dd}}";
        #[cfg(not(target_arch = "aarch64"))]
        let types = c"c@:@{CGRect={CGPoint=dd}{CGSize=dd}}";
        native_bool_is_true(class_addMethod(
            class,
            selector,
            should_zoom as *const c_void,
            types.as_ptr(),
        ))
    });
    anyhow::ensure!(*installed, "could not install macOS title-bar zoom guard");
    Ok(())
}

pub(crate) struct Registration {
    window: usize,
}

impl Registration {
    pub(crate) fn update_regions(&self, mut regions: Vec<Rect>) {
        regions.retain(|rect| {
            rect.min.x.is_finite()
                && rect.min.y.is_finite()
                && rect.max.x.is_finite()
                && rect.max.y.is_finite()
                && rect.width() > 0.0
                && rect.height() > 0.0
        });
        if let Ok(mut guards) = guards().lock()
            && let Some(gate) = guards.get_mut(&self.window)
        {
            gate.regions = regions;
        }
    }

    pub(crate) fn allow_explicit_zoom(&self) -> ExplicitZoom {
        if let Ok(mut guards) = guards().lock()
            && let Some(gate) = guards.get_mut(&self.window)
        {
            gate.explicit_zoom_depth += 1;
        }
        ExplicitZoom {
            window: self.window,
        }
    }
}

pub(crate) struct ExplicitZoom {
    window: usize,
}

impl Drop for ExplicitZoom {
    fn drop(&mut self) {
        if let Ok(mut guards) = guards().lock()
            && let Some(gate) = guards.get_mut(&self.window)
        {
            gate.explicit_zoom_depth = gate.explicit_zoom_depth.saturating_sub(1);
        }
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        if let Ok(mut guards) = guards().lock() {
            guards.remove(&self.window);
        }
    }
}

// Winit does not include coordinates in DroppedFile. During an external drag
// CursorMoved can be stale, so sample AppKit in the flipped winit view.
pub(crate) fn pointer_in_view(window: &Window) -> Option<Vec2> {
    let RawWindowHandle::AppKit(handle) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    let view = handle.ns_view.as_ptr();
    // SAFETY: called on the event loop thread with a live NSView. Both selectors
    // return NSPoint and the nil source view denotes window coordinates.
    unsafe {
        let window = objc_msgSend(view, sel_registerName(c"window".as_ptr()));
        if window.is_null() {
            return None;
        }
        let point: unsafe extern "C" fn(*mut c_void, *mut c_void) -> NativePoint =
            std::mem::transmute(objc_msgSend as *const ());
        let convert: unsafe extern "C" fn(
            *mut c_void,
            *mut c_void,
            NativePoint,
            *mut c_void,
        ) -> NativePoint = std::mem::transmute(objc_msgSend as *const ());
        let local = convert(
            view,
            sel_registerName(c"convertPoint:fromView:".as_ptr()),
            point(
                window,
                sel_registerName(c"mouseLocationOutsideOfEventStream".as_ptr()),
            ),
            std::ptr::null_mut(),
        );
        Some(Vec2::new(local.x as f32, local.y as f32))
    }
}

pub(crate) fn register(window: &Window) -> anyhow::Result<Registration> {
    install_delegate_method()?;
    let handle = window.window_handle()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        anyhow::bail!("macOS overlay window has no AppKit handle");
    };
    let view = handle.ns_view.as_ptr();
    let ns_window = unsafe { objc_msgSend(view, sel_registerName(c"window".as_ptr())) };
    anyhow::ensure!(!ns_window.is_null(), "macOS overlay view has no window");
    let key = ns_window as usize;
    guards()
        .lock()
        .map_err(|_| anyhow::anyhow!("macOS title-bar zoom guard poisoned"))?
        .insert(
            key,
            ZoomGate {
                view: view as usize,
                ..ZoomGate::default()
            },
        );
    let registration = Registration { window: key };
    unsafe {
        // Winit assigned its delegate before registration. Refresh AppKit's
        // optional-method cache after adding windowShouldZoom:toFrame:.
        let delegate = objc_msgSend(ns_window, sel_registerName(c"delegate".as_ptr()));
        anyhow::ensure!(!delegate.is_null(), "macOS overlay window has no delegate");
        let set_delegate: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) =
            std::mem::transmute(objc_msgSend as *const ());
        let selector = sel_registerName(c"setDelegate:".as_ptr());
        // Winit retains this delegate independently of NSWindow's weak slot.
        set_delegate(ns_window, selector, std::ptr::null_mut());
        set_delegate(ns_window, selector, delegate);
    }
    Ok(registration)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_click_count_and_current_control_coverage_block_repeated_zoom_callbacks() {
        let gate = ZoomGate {
            regions: vec![Rect::from_min_max(
                Vec2::new(1400., 4.),
                Vec2::new(1430., 30.),
            )],
            ..ZoomGate::default()
        };
        let point = Vec2::new(1419., 17.);
        assert!(!gate.should_block_zoom(Some((point, 1))));
        assert!(gate.should_block_zoom(Some((point, 2))));
        assert!(gate.should_block_zoom(Some((point, 2))));
    }

    #[test]
    fn client_points_non_mouse_actions_and_explicit_zoom_are_not_blocked() {
        let mut gate = ZoomGate {
            regions: vec![Rect::from_min_max(
                Vec2::new(1400., 4.),
                Vec2::new(1430., 30.),
            )],
            ..ZoomGate::default()
        };
        assert!(!gate.should_block_zoom(None));
        assert!(!gate.should_block_zoom(Some((Vec2::new(62., 17.), 2))));
        assert!(!gate.should_block_zoom(Some((Vec2::new(1419., 80.), 2))));
        gate.explicit_zoom_depth = 1;
        assert!(!gate.should_block_zoom(Some((Vec2::new(1419., 17.), 2))));
    }
}
