//! Accessibility remains a host adapter; UI widgets contain no native objects.
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
mod desktop;
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux", test))]
mod tree;
use std::sync::Arc;
use winit::{event::WindowEvent, window::Window};

pub(super) struct HostAccessibility {
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    adapter: Option<desktop::DesktopAccessibility>,
}
impl HostAccessibility {
    pub fn new(window: &Arc<Window>, attach: bool, initially_enabled: bool) -> Self {
        let _ = (window, attach, initially_enabled);
        Self {
            #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
            adapter: if attach {
                Some(desktop::DesktopAccessibility::new(window, initially_enabled))
            } else {
                log::debug!(target: "cell_host_trace", "native AX publication disabled");
                None
            },
        }
    }
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    pub fn attach(&mut self, event_loop: &winit::event_loop::ActiveEventLoop) {
        if let Some(adapter) = &mut self.adapter {
            adapter.attach(event_loop);
        }
    }
    pub fn set_enabled(&mut self, enabled: bool) {
        let _ = enabled;
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        if let Some(adapter) = &mut self.adapter {
            adapter.set_enabled(enabled);
        }
    }
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    pub fn set_event_loop_proxy(
        &self,
        proxy: winit::event_loop::EventLoopProxy<crate::app::HostUserEvent>,
    ) {
        if let Some(adapter) = &self.adapter {
            adapter.set_event_loop_proxy(proxy);
        }
    }
    pub fn observe_input(&mut self, event: &WindowEvent) {
        let _ = event;
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        if let Some(adapter) = &mut self.adapter {
            adapter.observe_input(event);
        }
    }
    pub fn take_actions(&mut self) -> Vec<eui::SemanticsActionRequest> {
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        if let Some(adapter) = &mut self.adapter {
            return adapter.take_actions();
        }
        Vec::new()
    }
    pub fn publish(&mut self, changed: bool, tree: impl FnOnce() -> Option<eui::SemanticsNode>) {
        let _ = (&tree, changed);
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        if let Some(adapter) = &mut self.adapter {
            // Preserve the retained UI idle fast path: building a full semantics
            // tree is unnecessary when its cached native projection is current.
            if adapter.should_publish(changed) {
                let tree = tree();
                adapter.publish(tree);
            }
        }
    }
    pub fn needs_frame(&self) -> bool {
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        {
            self.adapter
                .as_ref()
                .is_some_and(desktop::DesktopAccessibility::needs_frame)
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        {
            false
        }
    }
}
