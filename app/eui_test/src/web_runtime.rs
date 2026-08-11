use std::{cell::RefCell, marker::PhantomData, rc::Rc, sync::Arc};

use wgpu::CurrentSurfaceTexture;
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalSize},
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    platform::web::{EventLoopExtWebSys, WindowAttributesExtWebSys, WindowExtWebSys},
    window::{WindowAttributes, WindowId},
};

use crate::runtime::{DemoUi, State};

fn set_status(message: &str) {
    if let Some(element) = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.query_selector(".status").ok().flatten())
    {
        element.set_text_content(Some(message));
    }
}

struct WebApp<U: DemoUi + 'static> {
    state: Rc<RefCell<Option<State<'static, U>>>>,
    initializing: bool,
    title: &'static str,
    window_size: (u32, u32),
    marker: PhantomData<U>,
}

impl<U: DemoUi + 'static> WebApp<U> {
    fn new(title: &'static str, window_size: (u32, u32)) -> Self {
        Self {
            state: Rc::new(RefCell::new(None)),
            initializing: false,
            title,
            window_size,
            marker: PhantomData,
        }
    }
}

impl<U: DemoUi + 'static> ApplicationHandler for WebApp<U> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.initializing || self.state.borrow().is_some() {
            return;
        }
        self.initializing = true;
        set_status("EUI · 正在初始化 WebGPU");

        let attributes = WindowAttributes::default()
            .with_title(self.title)
            .with_inner_size(LogicalSize::new(self.window_size.0, self.window_size.1))
            .with_append(true);
        let window = Arc::new(
            event_loop
                .create_window(attributes)
                .expect("failed to create Eui web canvas"),
        );
        window.set_ime_allowed(true);

        if let Some(canvas) = window.canvas() {
            let scale_factor = window.scale_factor();
            let physical_size = PhysicalSize::new(
                ((canvas.client_width() as f64) * scale_factor).round() as u32,
                ((canvas.client_height() as f64) * scale_factor).round() as u32,
            );
            let _ = window.request_inner_size(physical_size);
        }

        let state = Rc::clone(&self.state);
        wasm_bindgen_futures::spawn_local(async move {
            let mut renderer = State::<U>::new(Arc::clone(&window))
                .await
                .expect("failed to initialize Eui WebGPU renderer");
            renderer.resize(window.inner_size());
            set_status("");
            window.request_redraw();
            *state.borrow_mut() = Some(renderer);
        });
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        let mut slot = self.state.borrow_mut();
        let Some(state) = slot.as_mut() else {
            return;
        };

        if window_id != state.window_id() {
            return;
        }

        if state.input(&event) {
            return;
        }

        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => state.resize(size),
            WindowEvent::ScaleFactorChanged { .. } => state.resize(state.window_size()),
            WindowEvent::RedrawRequested => {
                if let Err(error) = state.render() {
                    set_status(&format!("EUI · WebGPU · surface {error:?}"));
                    match error {
                        CurrentSurfaceTexture::Lost | CurrentSurfaceTexture::Outdated => {
                            state.reconfigure_surface()
                        }
                        CurrentSurfaceTexture::Timeout
                        | CurrentSurfaceTexture::Occluded
                        | CurrentSurfaceTexture::Validation => {}
                        CurrentSurfaceTexture::Success(_)
                        | CurrentSurfaceTexture::Suboptimal(_) => unreachable!(),
                    }
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(state) = self.state.borrow_mut().as_mut() {
            state.advance_input();
            state.request_redraw();
        }
    }
}

pub fn run_app<U: DemoUi + 'static>(title: &'static str, window_size: (u32, u32)) {
    console_error_panic_hook::set_once();
    let event_loop = EventLoop::new().expect("failed to create Eui web event loop");
    event_loop.set_control_flow(ControlFlow::Poll);
    event_loop.spawn_app(WebApp::<U>::new(title, window_size));
}
