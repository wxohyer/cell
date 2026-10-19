//! Narrow native-dialog bridge: exact weak parent, valid running AppKit context,
//! and an ordinary safe Waker that only schedules the existing Host service turn.
use crate::{HostWaker, NativeHostWindow};
use std::{
    sync::Arc,
    task::{Wake, Waker},
};
use winit::{
    raw_window_handle::{HasDisplayHandle, HasWindowHandle},
    window::Window,
};

/// Upgrade only for creation. Never guess NSApplication.mainWindow/windows.first.
/// macOS rejects unsupported context before rfd can take its sync fallback branch.
pub fn parent(window: &NativeHostWindow) -> Result<Arc<Window>, String> {
    let window = window.upgrade().ok_or("文件选择器的主窗口已不存在")?;
    #[cfg(target_os = "macos")]
    macos::require_running_main_thread()?;
    {
        let handle = window.window_handle().map_err(|error| error.to_string())?;
        window.display_handle().map_err(|error| error.to_string())?;
        #[cfg(target_os = "macos")]
        macos::require_attached_window(handle.as_raw())?;
        #[cfg(not(target_os = "macos"))]
        let _ = handle;
    }
    log::debug!(target: "cell_host_trace", "native_dialog_parent window={:?} inner_size={:?} explicit_parent=true mac_running_main_thread_checked={}", window.id(), window.inner_size(), cfg!(target_os = "macos"));
    Ok(window)
}

struct ProxyWake(HostWaker);
impl Wake for ProxyWake {
    fn wake(self: Arc<Self>) {
        (self.0)();
    }
    fn wake_by_ref(self: &Arc<Self>) {
        (self.0)();
    }
}

/// The supplied HostWaker must enqueue work, never synchronously poll the App.
pub fn waker(wake: HostWaker) -> Waker {
    Waker::from(Arc::new(ProxyWake(wake)))
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::{c_char, c_void};
    use winit::raw_window_handle::RawWindowHandle;
    #[cfg(target_arch = "aarch64")]
    type NativeBool = bool;
    #[cfg(not(target_arch = "aarch64"))]
    type NativeBool = i8;
    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend(receiver: *mut c_void, selector: *mut c_void) -> *mut c_void;
    }
    unsafe fn truth(receiver: *mut c_void, selector: *const c_char) -> bool {
        unsafe {
            let send: unsafe extern "C" fn(*mut c_void, *mut c_void) -> NativeBool =
                std::mem::transmute(objc_msgSend as *const ());
            let result = send(receiver, sel_registerName(selector));
            #[cfg(target_arch = "aarch64")]
            {
                result
            }
            #[cfg(not(target_arch = "aarch64"))]
            {
                result != 0
            }
        }
    }
    pub(super) fn require_running_main_thread() -> Result<(), String> {
        // SAFETY: NSObject class lookups/NSThread.isMainThread are thread-safe.
        // No window is touched before the actual main-thread fact is checked.
        unsafe {
            let thread = objc_getClass(c"NSThread".as_ptr());
            if thread.is_null() || !truth(thread, c"isMainThread".as_ptr()) {
                return Err("文件选择器必须在主窗口事件线程创建".into());
            }
            let class = objc_getClass(c"NSApplication".as_ptr());
            if class.is_null() {
                return Err("AppKit 应用尚未就绪".into());
            }
            let app = objc_msgSend(class, sel_registerName(c"sharedApplication".as_ptr()));
            if app.is_null() || !truth(app, c"isRunning".as_ptr()) {
                return Err("应用事件循环尚未运行，拒绝同步文件选择回退".into());
            }
        }
        Ok(())
    }
    pub(super) fn require_attached_window(handle: RawWindowHandle) -> Result<(), String> {
        let RawWindowHandle::AppKit(handle) = handle else {
            return Err("文件选择器没有有效AppKit主窗口".into());
        };
        // SAFETY: the parent Arc is alive; the preceding guard proved AppKit's
        // event thread. This borrowed pointer is never retained or stored here.
        let window = unsafe {
            objc_msgSend(
                handle.ns_view.as_ptr(),
                sel_registerName(c"window".as_ptr()),
            )
        };
        if window.is_null() {
            return Err("文件选择器主视图未附着窗口".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn proxy_waker_only_notifies_and_accepts_late_completion_without_app_access() {
        let (send, receive) = std::sync::mpsc::channel();
        let wake = waker(Arc::new(move || {
            let _ = send.send(());
        }));
        wake.wake_by_ref();
        assert!(receive.try_recv().is_ok());
        drop(receive); // Host/consumer retired; a late notification stays harmless.
        wake.wake();
    }
    #[test]
    fn absent_parent_is_rejected_before_any_platform_dialog_is_created() {
        assert!(parent(&NativeHostWindow::new()).is_err());
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn non_main_thread_is_rejected_before_nsapplication_or_dialog_creation() {
        let result = std::thread::spawn(macos::require_running_main_thread)
            .join()
            .unwrap();
        assert!(result.is_err());
    }
}
