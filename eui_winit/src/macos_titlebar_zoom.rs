//! AppKit zoom guard for interactive content in a transparent title bar.
//!
//! Winit receives both client clicks, but AppKit can still interpret their
//! double-click as a native title-bar zoom. The window delegate hook prevents
//! that one zoom without changing the native traffic-light buttons or the
//! Workbench's explicit drag-region behavior.

use std::{
    collections::HashMap,
    ffi::{c_char, c_void},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

use math::Vec2;
use winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

const DOUBLE_CLICK_INTERVAL: Duration = Duration::from_millis(500);
const DOUBLE_CLICK_DISTANCE: f32 = 5.0;
const ZOOM_CALLBACK_WINDOW: Duration = Duration::from_millis(200);

#[derive(Default)]
struct ZoomGate {
    previous: Option<(Instant, Vec2)>,
    suppress_until: Option<Instant>,
}

impl ZoomGate {
    fn note_click(&mut self, position: Vec2, interactive: bool, now: Instant) {
        if !interactive {
            self.previous = None;
            self.suppress_until = None;
            return;
        }
        let repeated = self
            .previous
            .is_some_and(|(previous_time, previous_position)| {
                now.saturating_duration_since(previous_time) <= DOUBLE_CLICK_INTERVAL
                    && (position - previous_position).length_squared()
                        <= DOUBLE_CLICK_DISTANCE * DOUBLE_CLICK_DISTANCE
            });
        self.previous = Some((now, position));
        self.suppress_until = repeated.then_some(now + ZOOM_CALLBACK_WINDOW);
    }

    fn should_block_zoom(&mut self, now: Instant) -> bool {
        let blocked = self.suppress_until.take().is_some_and(|until| now <= until);
        if blocked {
            self.previous = None;
        }
        blocked
    }
}

#[repr(C)]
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
    fn class_addMethod(
        class: *mut c_void,
        selector: *mut c_void,
        implementation: *const c_void,
        types: *const c_char,
    ) -> i8;
}

static INSTALLED: OnceLock<bool> = OnceLock::new();
static GUARDS: OnceLock<Mutex<HashMap<usize, ZoomGate>>> = OnceLock::new();

fn guards() -> &'static Mutex<HashMap<usize, ZoomGate>> {
    GUARDS.get_or_init(|| Mutex::new(HashMap::new()))
}

unsafe extern "C" fn should_zoom(
    _delegate: *mut c_void,
    _selector: *mut c_void,
    window: *mut c_void,
    _frame: NativeRect,
) -> i8 {
    let blocked = guards().lock().is_ok_and(|mut guards| {
        guards
            .get_mut(&(window as usize))
            .is_some_and(|gate| gate.should_block_zoom(Instant::now()))
    });
    if blocked { 0 } else { 1 }
}

fn install_delegate_method() -> anyhow::Result<()> {
    let installed = INSTALLED.get_or_init(|| unsafe {
        // Winit 0.30.13 registers this delegate while constructing NSWindow.
        // Add only the optional AppKit zoom decision; Winit keeps ownership of
        // every existing window lifecycle delegate method.
        let class = objc_getClass(c"WinitWindowDelegate".as_ptr());
        let selector = sel_registerName(c"windowShouldZoom:toFrame:".as_ptr());
        !class.is_null()
            && !selector.is_null()
            && class_addMethod(
                class,
                selector,
                should_zoom as *const c_void,
                c"c@:@{CGRect={CGPoint=dd}{CGSize=dd}}".as_ptr(),
            ) != 0
    });
    anyhow::ensure!(*installed, "could not install macOS title-bar zoom guard");
    Ok(())
}

pub(crate) struct Registration {
    window: usize,
}

impl Registration {
    pub(crate) fn note_click(&self, position: Vec2, interactive: bool, now: Instant) {
        if let Ok(mut guards) = guards().lock()
            && let Some(gate) = guards.get_mut(&self.window)
        {
            gate.note_click(position, interactive, now);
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

pub(crate) fn register(window: &Window) -> anyhow::Result<Registration> {
    install_delegate_method()?;
    let handle = window.window_handle()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        anyhow::bail!("macOS overlay window has no AppKit handle");
    };
    // AppKit's callback receives NSWindow, while winit exposes its NSView.
    let ns_window = unsafe {
        objc_msgSend(
            handle.ns_view.as_ptr(),
            sel_registerName(c"window".as_ptr()),
        )
    };
    anyhow::ensure!(!ns_window.is_null(), "macOS overlay view has no window");
    let key = ns_window as usize;
    guards()
        .lock()
        .map_err(|_| anyhow::anyhow!("macOS title-bar zoom guard poisoned"))?
        .insert(key, ZoomGate::default());
    Ok(Registration { window: key })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_second_nearby_interactive_click_blocks_one_native_zoom() {
        let mut gate = ZoomGate::default();
        let now = Instant::now();
        let point = Vec2::new(1419.0, 17.0);
        gate.note_click(point, true, now);
        assert!(!gate.should_block_zoom(now));
        gate.note_click(
            point + Vec2::new(2.0, 1.0),
            true,
            now + Duration::from_millis(200),
        );
        assert!(gate.should_block_zoom(now + Duration::from_millis(201)));
        assert!(!gate.should_block_zoom(now + Duration::from_millis(202)));
    }

    #[test]
    fn ordinary_client_or_old_click_does_not_block_native_zoom() {
        let mut gate = ZoomGate::default();
        let now = Instant::now();
        let point = Vec2::new(1419.0, 17.0);
        gate.note_click(point, true, now);
        gate.note_click(point, false, now + Duration::from_millis(100));
        assert!(!gate.should_block_zoom(now + Duration::from_millis(101)));
        gate.note_click(point, true, now);
        gate.note_click(point, true, now + Duration::from_millis(501));
        assert!(!gate.should_block_zoom(now + Duration::from_millis(502)));
    }
}
