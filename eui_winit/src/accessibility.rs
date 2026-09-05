//! Accessibility remains a host adapter; UI widgets contain no native objects.
#[cfg(target_os = "macos")]
mod macos;
use std::sync::Arc;
use winit::{event::WindowEvent, window::Window};

pub(super) struct HostAccessibility {
    #[cfg(target_os = "macos")]
    adapter: Option<macos::MacAccessibility>,
}
impl HostAccessibility {
    pub fn new(window: &Arc<Window>) -> Self {
        let _ = window;
        Self {
            #[cfg(target_os = "macos")]
            adapter: match macos::MacAccessibility::new(window) {
                Ok(adapter) => Some(adapter),
                Err(error) => {
                    log::warn!("macOS accessibility adapter unavailable: {error}");
                    None
                }
            },
        }
    }
    #[cfg(target_os = "macos")]
    pub fn set_event_loop_proxy(
        &self,
        proxy: winit::event_loop::EventLoopProxy<crate::HostUserEvent>,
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
    pub fn collect_actions(&mut self, runtime: &mut eui::UiRuntime, event_count: usize) {
        let _ = (&runtime, event_count);
        #[cfg(target_os = "macos")]
        if let Some(adapter) = &mut self.adapter {
            adapter.collect_actions(runtime, event_count);
        }
    }
    pub fn publish(&mut self, scene: &eui::UiScene, changed: bool) {
        let _ = (scene, changed);
        #[cfg(target_os = "macos")]
        if let Some(adapter) = &mut self.adapter {
            adapter.publish(scene, changed);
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
