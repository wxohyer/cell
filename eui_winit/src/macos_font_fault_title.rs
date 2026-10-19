//! Make the existing native title readable during a font failure, independent
//! of the unavailable glyph atlas. Only completed recovery restores the chrome.
use std::ffi::{c_char, c_void};
use winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::{Window, WindowId},
};

#[cfg(target_arch = "aarch64")]
type NativeBool = bool;
#[cfg(not(target_arch = "aarch64"))]
type NativeBool = i8;

// AppKit NSWindowTitleVisibility is an NSInteger enum, visible = 0 in NSWindow.h.
const NS_WINDOW_TITLE_VISIBLE: isize = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TitleChrome {
    visibility: isize,
    transparent: bool,
}

#[derive(Default)]
struct ChromeBackup {
    original: Option<TitleChrome>,
}
impl ChromeBackup {
    fn capture_once(&mut self, original: TitleChrome) -> bool {
        if self.original.is_some() {
            return false;
        }
        self.original = Some(original);
        true
    }
    fn restored(&mut self) {
        self.original = None;
    }
}

#[derive(Default)]
pub(super) struct FontFaultTitle {
    backup: ChromeBackup,
    window: Option<WindowId>,
}

impl FontFaultTitle {
    /// Called only on the AppKit Host thread. Capture the original properties
    /// once; repeated faults must not replace them with the emergency chrome.
    pub(super) fn reveal(&mut self, window: &Window) -> anyhow::Result<()> {
        if self.backup.original.is_some() {
            anyhow::ensure!(
                self.window == Some(window.id()),
                "font title belongs to another window"
            );
            return Ok(());
        }
        let native = native_window(window)?;
        // SAFETY: native_window borrows this live winit NSView/NSWindow; the Host
        // invokes this synchronously on its AppKit event-handler thread.
        let original = unsafe { read_chrome(native) };
        self.backup.capture_once(original);
        self.window = Some(window.id());
        unsafe {
            write_chrome(
                native,
                TitleChrome {
                    visibility: NS_WINDOW_TITLE_VISIBLE,
                    transparent: false,
                },
            );
        }
        Ok(())
    }

    /// This is intentionally explicit, not Drop: closing a failed window must
    /// neither hide its error early nor make late AppKit calls after teardown.
    pub(super) fn restore_after_recovery(&mut self, window: &Window) -> anyhow::Result<()> {
        let Some(original) = self.backup.original else {
            return Ok(());
        };
        anyhow::ensure!(
            self.window == Some(window.id()),
            "font title belongs to another window"
        );
        let native = native_window(window)?;
        // SAFETY: same live window and event-handler thread as reveal; no saved
        // raw pointers or native objects cross this call or survive in the state.
        unsafe { write_chrome(native, original) };
        self.backup.restored();
        self.window = None;
        Ok(())
    }
}

#[link(name = "objc")]
unsafe extern "C" {
    fn sel_registerName(name: *const c_char) -> *mut c_void;
    fn objc_msgSend(receiver: *mut c_void, selector: *mut c_void) -> *mut c_void;
}

fn native_window(window: &Window) -> anyhow::Result<*mut c_void> {
    let RawWindowHandle::AppKit(handle) = window.window_handle()?.as_raw() else {
        anyhow::bail!("font fault title requires an AppKit window");
    };
    // SAFETY: private callers are on the main Host thread; winit retains the
    // view/window for the duration of the call. This does not create a window.
    let native = unsafe {
        objc_msgSend(
            handle.ns_view.as_ptr(),
            sel_registerName(c"window".as_ptr()),
        )
    };
    anyhow::ensure!(!native.is_null(), "font fault NSView has no NSWindow");
    Ok(native)
}

unsafe fn read_chrome(window: *mut c_void) -> TitleChrome {
    unsafe {
        let send_integer: unsafe extern "C" fn(*mut c_void, *mut c_void) -> isize =
            std::mem::transmute(objc_msgSend as *const ());
        let send_bool: unsafe extern "C" fn(*mut c_void, *mut c_void) -> NativeBool =
            std::mem::transmute(objc_msgSend as *const ());
        let transparent = send_bool(
            window,
            sel_registerName(c"titlebarAppearsTransparent".as_ptr()),
        );
        #[cfg(target_arch = "aarch64")]
        let transparent = transparent;
        #[cfg(not(target_arch = "aarch64"))]
        let transparent = transparent != 0;
        TitleChrome {
            visibility: send_integer(window, sel_registerName(c"titleVisibility".as_ptr())),
            transparent,
        }
    }
}

unsafe fn write_chrome(window: *mut c_void, chrome: TitleChrome) {
    unsafe {
        let set_integer: unsafe extern "C" fn(*mut c_void, *mut c_void, isize) =
            std::mem::transmute(objc_msgSend as *const ());
        let set_bool: unsafe extern "C" fn(*mut c_void, *mut c_void, NativeBool) =
            std::mem::transmute(objc_msgSend as *const ());
        #[cfg(target_arch = "aarch64")]
        let transparent = chrome.transparent;
        #[cfg(not(target_arch = "aarch64"))]
        let transparent = i8::from(chrome.transparent);
        set_bool(
            window,
            sel_registerName(c"setTitlebarAppearsTransparent:".as_ptr()),
            transparent,
        );
        set_integer(
            window,
            sel_registerName(c"setTitleVisibility:".as_ptr()),
            chrome.visibility,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_faults_preserve_original_chrome_and_failed_recovery_does_not_restore_it() {
        let original = TitleChrome {
            visibility: 1,
            transparent: true,
        };
        let emergency = TitleChrome {
            visibility: 0,
            transparent: false,
        };
        let mut backup = ChromeBackup::default();
        let mut recovery = crate::ui_font_preparation::UiFontPreparation::default();
        assert!(recovery.reject(eui::FontLoadError::AtlasCapacity));
        assert!(backup.capture_once(original));
        assert!(recovery.begin_recovery());
        assert!(!recovery.reject(eui::FontLoadError::AtlasDimensions));
        assert!(!backup.capture_once(emergency));
        assert!(!recovery.recovered());
        assert_eq!(backup.original, Some(original));
        recovery.replacement_prepared();
        assert!(recovery.recovered());
        assert_eq!(backup.original, Some(original));
        backup.restored();
        assert_eq!(backup.original, None);
        assert!(
            backup.capture_once(emergency),
            "a later fault starts a new window qualification"
        );
        assert_eq!(backup.original, Some(emergency));
    }
}
