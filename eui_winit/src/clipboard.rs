//! Platform clipboard adapters. The retained scene owns edit authorization.
#[cfg(not(target_arch = "wasm32"))]
use eui::ClipboardOperation;
use eui::{ClipboardCompletion, ClipboardFailure, ClipboardRequest};
use std::sync::{Arc, Mutex};
use winit::window::Window;

type Completions = Arc<Mutex<Vec<ClipboardCompletion>>>;

pub(super) struct HostClipboard {
    completions: Completions,
    #[cfg(not(target_arch = "wasm32"))]
    native: Option<arboard::Clipboard>,
}

impl HostClipboard {
    pub fn new(window: &Arc<Window>) -> Self {
        let _ = window;
        Self {
            completions: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            native: arboard::Clipboard::new().ok(),
        }
    }

    pub fn has_completions(&self) -> bool {
        !self.completions.lock().unwrap().is_empty()
    }
    pub fn take_completions(&mut self) -> Vec<ClipboardCompletion> {
        std::mem::take(&mut *self.completions.lock().unwrap())
    }
    pub fn collect_commands(&mut self, input: &mut input::InputManager) {
        let _ = input;
    }
    pub fn observe_input(&mut self, event: &winit::event::WindowEvent) {
        let _ = event;
    }
    pub fn publish(&mut self, scene: &eui::UiScene) {
        let _ = scene;
    }
    pub fn execute(&mut self, request: ClipboardRequest, window: &Arc<Window>) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let result = self
                .native
                .as_mut()
                .ok_or(ClipboardFailure::Unavailable)
                .and_then(|clipboard| {
                    match request.operation {
                        ClipboardOperation::Copy | ClipboardOperation::Cut => clipboard
                            .set_text(
                                request
                                    .text
                                    .clone()
                                    .ok_or(ClipboardFailure::InvalidResponse)?,
                            )
                            .map(|()| None),
                        ClipboardOperation::Paste => clipboard.get_text().map(Some),
                    }
                    .map_err(|error| ClipboardFailure::Platform(error.to_string()))
                });
            self.completions
                .lock()
                .unwrap()
                .push(request.completion(result));
            window.request_redraw();
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.completions
                .lock()
                .unwrap()
                .push(request.completion(Err(ClipboardFailure::Unavailable)));
            window.request_redraw();
        }
    }
}
