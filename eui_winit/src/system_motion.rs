//! Read-only host OS "Reduce Motion" accessibility preference detection.
//!
//! On macOS, queries `NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion`
//! via lightweight Objective-C runtime FFI without adding external crate dependencies or
//! touching the `accesskit` bridge. On non-macOS, Web (`wasm32`), and headless platforms,
//! safely returns `false`.

/// Returns `true` when the host operating system reports that the user prefers
/// reduced motion (macOS "Reduce Motion" display accessibility setting).
#[cfg(target_os = "macos")]
pub fn system_prefers_reduced_motion() -> bool {
    use std::ffi::{c_char, c_void};

    #[cfg(target_arch = "aarch64")]
    type NativeBool = bool;
    #[cfg(not(target_arch = "aarch64"))]
    type NativeBool = i8;

    #[inline]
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

    #[link(name = "AppKit", kind = "framework")]
    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend(receiver: *mut c_void, selector: *mut c_void) -> *mut c_void;
    }

    // SAFETY: Read-only AppKit query against the process-wide NSWorkspace singleton.
    // Guards null class/instance/selector and verifies `respondsToSelector:` before
    // invoking `accessibilityDisplayShouldReduceMotion`.
    unsafe {
        let cls = objc_getClass(c"NSWorkspace".as_ptr());
        if cls.is_null() {
            return false;
        }
        let shared_sel = sel_registerName(c"sharedWorkspace".as_ptr());
        if shared_sel.is_null() {
            return false;
        }
        let workspace = objc_msgSend(cls, shared_sel);
        if workspace.is_null() {
            return false;
        }
        let reduce_sel = sel_registerName(c"accessibilityDisplayShouldReduceMotion".as_ptr());
        let responds_sel = sel_registerName(c"respondsToSelector:".as_ptr());
        if reduce_sel.is_null() || responds_sel.is_null() {
            return false;
        }
        let responds: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> NativeBool =
            std::mem::transmute(objc_msgSend as *const ());
        if !native_bool_is_true(responds(workspace, responds_sel, reduce_sel)) {
            return false;
        }
        let get_bool: unsafe extern "C" fn(*mut c_void, *mut c_void) -> NativeBool =
            std::mem::transmute(objc_msgSend as *const ());
        native_bool_is_true(get_bool(workspace, reduce_sel))
    }
}

/// Returns `false` on non-macOS, Web (`wasm32`), and headless platforms.
#[cfg(not(target_os = "macos"))]
pub fn system_prefers_reduced_motion() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_prefers_reduced_motion_is_callable_without_panicking() {
        let _ = system_prefers_reduced_motion();
        #[cfg(not(target_os = "macos"))]
        assert!(!system_prefers_reduced_motion());
    }
}
