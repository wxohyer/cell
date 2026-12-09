//! Platform clipboard adapters. The retained scene owns edit authorization.
use eui::{ClipboardCompletion, ClipboardFailure, ClipboardOperation, ClipboardRequest};
use std::sync::{Arc, Mutex};
use winit::window::Window;

type Completions = Arc<Mutex<Vec<ClipboardCompletion>>>;

fn lock_or_recover<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(super) struct HostClipboard {
    completions: Completions,
    #[cfg(not(target_arch = "wasm32"))]
    native: Option<arboard::Clipboard>,
    #[cfg(target_arch = "wasm32")]
    web: web::BrowserClipboard,
}

impl HostClipboard {
    pub fn new(window: &Arc<Window>) -> Self {
        let _ = window;
        Self {
            completions: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            native: arboard::Clipboard::new().ok(),
            #[cfg(target_arch = "wasm32")]
            web: web::BrowserClipboard::new(window),
        }
    }

    pub fn has_completions(&self) -> bool {
        !lock_or_recover(&self.completions).is_empty()
    }
    pub fn take_completions(&mut self) -> Vec<ClipboardCompletion> {
        std::mem::take(&mut *lock_or_recover(&self.completions))
    }
    pub fn collect_commands(&mut self, input: &mut input::InputManager) {
        let _ = input;
        #[cfg(target_arch = "wasm32")]
        self.web.collect_commands(input);
    }
    pub fn observe_input(&mut self, event: &winit::event::WindowEvent) {
        let _ = event;
        #[cfg(target_arch = "wasm32")]
        self.web.observe_input(event);
    }
    pub fn publish(
        &mut self,
        context: Option<(
            eui::ClipboardSessionId,
            eui::ClipboardTarget,
            eui::ClipboardSnapshot,
        )>,
    ) {
        let _ = &context;
        #[cfg(target_arch = "wasm32")]
        self.web.publish(context);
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
            lock_or_recover(&self.completions).push(request.completion(result));
            window.request_redraw();
        }
        #[cfg(target_arch = "wasm32")]
        {
            if self.web.take_write_receipt(&request) {
                lock_or_recover(&self.completions).push(request.completion(Ok(None)));
                window.request_redraw();
            } else {
                web::execute(request, window, &self.completions);
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod web {
    use super::*;
    use std::{cell::RefCell, rc::Rc};
    use wasm_bindgen::{JsCast, JsValue, closure::Closure};
    use winit::platform::web::WindowExtWebSys;

    #[derive(Clone)]
    struct Offer {
        session: eui::ClipboardSessionId,
        target: eui::ClipboardTarget,
        snapshot: eui::ClipboardSnapshot,
    }
    struct WriteReceipt {
        offer: Offer,
        operation: ClipboardOperation,
    }
    type NativeCommands = Rc<RefCell<Vec<(input::UiInputCommand, Option<String>)>>>;
    type ClipboardCallback = Closure<dyn FnMut(web_sys::ClipboardEvent)>;

    pub(super) struct BrowserClipboard {
        canvas: Option<web_sys::HtmlCanvasElement>,
        paste: ClipboardCallback,
        commands: NativeCommands,
        writes: Vec<(&'static str, ClipboardCallback)>,
        offer: Rc<RefCell<Option<Offer>>>,
        receipts: Rc<RefCell<Vec<WriteReceipt>>>,
        command_modifier: bool,
    }
    impl BrowserClipboard {
        pub fn new(window: &Arc<Window>) -> Self {
            let canvas = window.canvas();
            let commands = Rc::new(RefCell::new(Vec::new()));
            let queue = Rc::downgrade(&commands);
            let weak_window = Arc::downgrade(window);
            let paste = Closure::wrap(Box::new(move |event: web_sys::ClipboardEvent| {
                if let (Some(queue), Some(window)) = (queue.upgrade(), weak_window.upgrade()) {
                    let Some(data) = event.clipboard_data() else { return };
                    // getData returns "" both for empty text and for an absent MIME type.
                    if !data.types().iter().any(|ty| ty.as_string().as_deref() == Some("text/plain")) {
                        return;
                    }
                    let Ok(text) = data.get_data("text/plain") else { return };
                    event.prevent_default();
                    queue
                        .borrow_mut()
                        .push((input::UiInputCommand::Paste, Some(text)));
                    window.request_redraw();
                }
            }) as Box<dyn FnMut(_)>);
            if let Some(canvas) = &canvas
                && let Err(error) =
                    canvas.add_event_listener_with_callback("paste", paste.as_ref().unchecked_ref())
            {
                log::warn!("cannot attach clipboard listener: {error:?}");
            }

            let offer: Rc<RefCell<Option<Offer>>> = Rc::default();
            let receipts = Rc::default();
            let mut writes = Vec::new();
            for (name, command) in [
                ("copy", input::UiInputCommand::Copy),
                ("cut", input::UiInputCommand::Cut),
            ] {
                let cached = Rc::clone(&offer);
                let queue = Rc::clone(&commands);
                let results: Rc<RefCell<Vec<WriteReceipt>>> = Rc::clone(&receipts);
                let window = Arc::downgrade(window);
                let callback = Closure::wrap(Box::new(move |event: web_sys::ClipboardEvent| {
                    // Context-menu copy/cut may have no preceding key event.
                    // Always route the command, even when synchronous data or
                    // a fresh selection snapshot is unavailable.
                    event.prevent_default();
                    queue.borrow_mut().push((command, None));
                    if let Some(window) = window.upgrade() {
                        window.request_redraw();
                    }
                    let Some(offer) = cached.borrow().clone() else {
                        return;
                    };
                    let Some(text) = offer.snapshot.selected_text.clone() else {
                        return;
                    };
                    let Some(data) = event.clipboard_data() else {
                        return;
                    };
                    if data.set_data("text/plain", &text).is_err() {
                        return;
                    }
                    event.prevent_default();
                    let operation =
                        if command == input::UiInputCommand::Cut && offer.snapshot.can_cut {
                            ClipboardOperation::Cut
                        } else {
                            ClipboardOperation::Copy
                        };
                    results.borrow_mut().push(WriteReceipt { offer, operation });
                }) as Box<dyn FnMut(_)>);
                if let Some(canvas) = &canvas {
                    let _ = canvas
                        .add_event_listener_with_callback(name, callback.as_ref().unchecked_ref());
                }
                writes.push((name, callback));
            }
            Self {
                canvas,
                paste,
                commands,
                writes,
                offer,
                receipts,
                command_modifier: false,
            }
        }
        pub fn publish(
            &mut self,
            context: Option<(
                eui::ClipboardSessionId,
                eui::ClipboardTarget,
                eui::ClipboardSnapshot,
            )>,
        ) {
            *self.offer.borrow_mut() = context.map(|(session, target, snapshot)| Offer {
                session,
                target,
                snapshot,
            });
            // Receipts unmatched in the frame they were collected must not be
            // reused by a later clipboard gesture with coincidentally equal text.
            self.receipts.borrow_mut().clear();
        }
        pub fn observe_input(&mut self, event: &winit::event::WindowEvent) {
            use winit::{
                event::{ElementState, WindowEvent},
                keyboard::Key,
            };
            match event {
                WindowEvent::ModifiersChanged(modifiers) => {
                    let state = modifiers.state();
                    self.command_modifier = state.super_key() || state.control_key();
                }
                WindowEvent::KeyboardInput { event, .. }
                    if event.state == ElementState::Released => {}
                WindowEvent::KeyboardInput { event, .. }
                    if self.command_modifier
                        && matches!(&event.logical_key, Key::Character(key) if key.eq_ignore_ascii_case("c") || key.eq_ignore_ascii_case("x")) =>
                    {}
                WindowEvent::RedrawRequested => {}
                _ => {
                    self.offer.borrow_mut().take();
                }
            }
        }
        pub fn take_write_receipt(&mut self, request: &ClipboardRequest) -> bool {
            let mut receipts = self.receipts.borrow_mut();
            let matching = receipts.iter().position(|receipt| {
                receipt.offer.session == request.session
                    && Some(receipt.offer.target) == request.target
                    && receipt.operation == request.operation
                    && receipt.offer.snapshot.selected_text == request.text
            });
            if let Some(index) = matching {
                receipts.remove(index);
                true
            } else {
                false
            }
        }
        pub fn collect_commands(&mut self, input: &mut input::InputManager) {
            for (command, text) in self.commands.take() {
                input.clipboard_command(command, text);
            }
        }
    }
    impl Drop for BrowserClipboard {
        fn drop(&mut self) {
            if let Some(canvas) = &self.canvas {
                let _ = canvas.remove_event_listener_with_callback(
                    "paste",
                    self.paste.as_ref().unchecked_ref(),
                );
                for (name, callback) in &self.writes {
                    let _ = canvas.remove_event_listener_with_callback(
                        name,
                        callback.as_ref().unchecked_ref(),
                    );
                }
            }
        }
    }

    fn failure(error: JsValue) -> ClipboardFailure {
        if js_sys::Reflect::get(&error, &"name".into())
            .ok()
            .and_then(|value| value.as_string())
            .as_deref()
            == Some("NotAllowedError")
        {
            ClipboardFailure::PermissionDenied
        } else {
            ClipboardFailure::Platform(format!("{error:?}"))
        }
    }
    fn start(request: &ClipboardRequest) -> Result<js_sys::Promise, ClipboardFailure> {
        let window = web_sys::window().ok_or(ClipboardFailure::Unavailable)?;
        let clipboard =
            js_sys::Reflect::get(&window.navigator(), &"clipboard".into()).map_err(failure)?;
        if clipboard.is_null() || clipboard.is_undefined() {
            return Err(ClipboardFailure::Unavailable);
        }
        let method = if request.operation == ClipboardOperation::Paste {
            "readText"
        } else {
            "writeText"
        };
        let function = js_sys::Reflect::get(&clipboard, &method.into())
            .map_err(failure)?
            .dyn_into::<js_sys::Function>()
            .map_err(|_| ClipboardFailure::Unavailable)?;
        let promise = if request.operation == ClipboardOperation::Paste {
            function.call0(&clipboard)
        } else {
            function.call1(
                &clipboard,
                &request
                    .text
                    .as_deref()
                    .ok_or(ClipboardFailure::InvalidResponse)?
                    .into(),
            )
        }
        .map_err(failure)?;
        promise
            .dyn_into()
            .map_err(|_| ClipboardFailure::InvalidResponse)
    }
    pub(super) fn execute(
        request: ClipboardRequest,
        window: &Arc<Window>,
        completions: &Completions,
    ) {
        // Invoke within the current browser callback; do not defer creation of
        // the Promise and unnecessarily lose transient user activation.
        let promise = start(&request);
        let queue = Arc::downgrade(completions);
        let window = Arc::downgrade(window);
        wasm_bindgen_futures::spawn_local(async move {
            let result = match promise {
                Ok(promise) => wasm_bindgen_futures::JsFuture::from(promise)
                    .await
                    .map_err(failure)
                    .and_then(|value| {
                        if request.operation == ClipboardOperation::Paste {
                            value
                                .as_string()
                                .map(Some)
                                .ok_or(ClipboardFailure::InvalidResponse)
                        } else {
                            Ok(None)
                        }
                    }),
                Err(error) => Err(error),
            };
            if let (Some(queue), Some(window)) = (queue.upgrade(), window.upgrade()) {
                lock_or_recover(&queue).push(request.completion(result));
                window.request_redraw();
            }
        });
    }
}
