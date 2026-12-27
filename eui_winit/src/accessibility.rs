//! Accessibility remains a host adapter; UI widgets contain no native objects.
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "macos", test))]
mod tree;
use std::sync::Arc;
use winit::{event::WindowEvent, window::Window};

pub(super) struct HostAccessibility {
    #[cfg(target_os = "macos")]
    adapter: Option<macos::MacAccessibility>,
}
impl HostAccessibility {
    pub fn new(window: &Arc<Window>, attach: bool, initially_enabled: bool) -> Self {
        let _ = (window, attach, initially_enabled);
        Self {
            #[cfg(target_os = "macos")]
            adapter: if attach {
                match macos::MacAccessibility::new(window, initially_enabled) {
                    Ok(adapter) => Some(adapter),
                    Err(error) => {
                        log::warn!("macOS accessibility adapter unavailable: {error}");
                        None
                    }
                }
            } else {
                log::debug!(target: "cell_host_trace", "native AX publication disabled");
                None
            },
        }
    }
    pub fn set_enabled(&mut self, enabled: bool) {
        let _ = enabled;
        #[cfg(target_os = "macos")]
        if let Some(adapter) = &mut self.adapter {
            adapter.set_enabled(enabled);
        }
    }
    #[cfg(target_os = "macos")]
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
        #[cfg(target_os = "macos")]
        if let Some(adapter) = &mut self.adapter {
            adapter.observe_input(event);
        }
    }
    pub fn take_actions(&mut self) -> Vec<eui::SemanticsActionRequest> {
        #[cfg(target_os = "macos")]
        if let Some(adapter) = &mut self.adapter {
            return adapter.take_actions();
        }
        Vec::new()
    }
    pub fn publish(&mut self, changed: bool, tree: impl FnOnce() -> Option<eui::SemanticsNode>) {
        let _ = (&tree, changed);
        #[cfg(target_os = "macos")]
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
        #[cfg(target_os = "macos")]
        {
            self.adapter
                .as_ref()
                .is_some_and(macos::MacAccessibility::needs_frame)
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }
}
