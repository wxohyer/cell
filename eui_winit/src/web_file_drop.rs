//! Opt-in canvas file drop. Translate browser coordinates and obtain File handles only
//! for the duration of the DOM drop callback; the application decides whether to read them.

use std::{cell::RefCell, rc::Weak, sync::Arc};
use wasm_bindgen::{JsCast, closure::Closure};
use winit::{platform::web::WindowExtWebSys, window::Window};

use crate::{app::EuiApplication, host_state::HostState};

pub(crate) struct WebFileDrop {
    canvas: web_sys::HtmlCanvasElement,
    callback: Closure<dyn FnMut(web_sys::DragEvent)>,
}

impl WebFileDrop {
    pub(crate) fn install<U: EuiApplication>(
        window: &Arc<Window>,
        owner: Weak<RefCell<Option<HostState<'static, U>>>>,
    ) -> anyhow::Result<Self> {
        let canvas = window
            .canvas()
            .ok_or_else(|| anyhow::anyhow!("browser canvas missing"))?;
        let surface = canvas.clone();
        let redraw = Arc::downgrade(window);
        let callback =
            Closure::<dyn FnMut(web_sys::DragEvent)>::new(move |event: web_sys::DragEvent| {
                let Some(data) = event.data_transfer() else {
                    return;
                };
                if !data
                    .types()
                    .iter()
                    .any(|item| item.as_string().as_deref() == Some("Files"))
                {
                    return;
                }
                // Prevent opening a dragged file in the current browser tab.
                event.prevent_default();
                let Some(owner) = owner.upgrade() else { return };
                let Ok(mut host) = owner.try_borrow_mut() else {
                    return;
                };
                let Some(state) = host.as_mut() else { return };
                let rect = surface.get_bounding_client_rect();
                if rect.width() <= 0. || rect.height() <= 0. {
                    return;
                }
                let position = math::Vec2::new(
                    ((f64::from(event.client_x()) - rect.left()) / rect.width()) as f32
                        * state.logical_size.x,
                    ((f64::from(event.client_y()) - rect.top()) / rect.height()) as f32
                        * state.logical_size.y,
                );
                let accepted = state.app.web_can_drop_files(position);
                data.set_drop_effect(if accepted { "copy" } else { "none" });
                if event.type_() == "drop"
                    && accepted
                    && let Some(files) = data.files()
                {
                    state.app.web_drop_files(files, position);
                    drop(host);
                    if let Some(window) = redraw.upgrade() {
                        window.request_redraw();
                    }
                }
            });
        let binding = Self { canvas, callback };
        for kind in ["dragover", "drop"] {
            binding
                .canvas
                .add_event_listener_with_callback(kind, binding.callback.as_ref().unchecked_ref())
                .map_err(|error| anyhow::anyhow!("install browser {kind} listener: {error:?}"))?;
        }
        Ok(binding)
    }
}

impl Drop for WebFileDrop {
    fn drop(&mut self) {
        for kind in ["dragover", "drop"] {
            let _ = self
                .canvas
                .remove_event_listener_with_callback(kind, self.callback.as_ref().unchecked_ref());
        }
    }
}
