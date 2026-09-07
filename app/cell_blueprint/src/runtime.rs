use std::sync::Arc;

use anyhow::Result;
use input::InputManager;
use math::Vec2;
use render::core::bootstrap::{BootstrapError, RenderBootstrap, initialize, resize_surface};
#[cfg(not(target_arch = "wasm32"))]
use render::{ActivityTransition, FrameScheduler};
use render::{SurfaceErrorAction, UiGridRenderer, UiMeshRenderer, surface_error_action};
use wgpu::{Color, CurrentSurfaceTexture};
use winit::{
    dpi::{LogicalSize, PhysicalSize},
    event::WindowEvent,
    window::Window,
};

use crate::{controls, ui::BlueprintUi};

pub fn run() -> Result<()> {
    #[cfg(not(target_arch = "wasm32"))]
    return desktop::run();

    #[cfg(target_arch = "wasm32")]
    return web::run();
}

struct State<'a> {
    window: Arc<Window>,
    bootstrap: RenderBootstrap<'a>,
    ui_renderer: UiMeshRenderer,
    grid_renderer: UiGridRenderer,
    ui: BlueprintUi,
    physical_size: PhysicalSize<u32>,
    logical_size: Vec2,
    scale_factor: f32,
    input: InputManager,
    last_tick_seconds: f64,
}

impl<'a> State<'a> {
    async fn new(window: Arc<Window>) -> Result<Self, BootstrapError> {
        let bootstrap = initialize(Arc::clone(&window)).await?;
        let scale = window.scale_factor() as f32;
        let logical_size = Vec2::new(
            bootstrap.config.width as f32 / scale,
            bootstrap.config.height as f32 / scale,
        );
        let physical_size = PhysicalSize::new(bootstrap.config.width, bootstrap.config.height);
        let mut ui_renderer = UiMeshRenderer::new(&bootstrap.context);
        ui_renderer.update_viewport(
            &bootstrap.context,
            logical_size.x.round() as u32,
            logical_size.y.round() as u32,
        );
        let grid_renderer = UiGridRenderer::new(&bootstrap.context);
        let mut ui = BlueprintUi::new();
        ui.set_scale_factor(scale);
        let mut input = InputManager::new();
        controls::configure(&mut input).expect("embedded Blueprint input.ron must be valid");
        input.set_pointer_scale_factor(scale);
        let mut state = Self {
            window,
            bootstrap,
            ui_renderer,
            grid_renderer,
            ui,
            physical_size,
            logical_size,
            scale_factor: scale,
            input,
            last_tick_seconds: now_seconds(),
        };
        state.update_gpu_state();
        Ok(state)
    }

    fn handle_window_event(&mut self, event: &WindowEvent) {
        self.input.handle_window_event(event);
    }

    fn update_gpu_state(&mut self) {
        let now = now_seconds();
        let elapsed = (now - self.last_tick_seconds).max(0.0);
        self.last_tick_seconds = now;
        let input = self.input.next_frame_with_delta(elapsed as f32);
        self.ui.apply_input(&input, self.logical_size);
        self.ui.tick(elapsed);
        let mesh = self.ui.build_mesh(self.logical_size);
        let mut grid = self.ui.grid_state(self.logical_size);
        // Grid fragments use physical framebuffer coordinates while EUI lays
        // out in logical pixels. Scale both the viewport and pixels-per-unit so
        // Retina surfaces stay aligned with nodes and editor chrome.
        grid.viewport.min *= self.scale_factor;
        grid.viewport.max *= self.scale_factor;
        grid.zoom *= self.scale_factor;
        grid.device_scale_factor = self.scale_factor;
        self.grid_renderer
            .update_state(&self.bootstrap.context, grid);
        self.ui_renderer
            .update_font_atlas(&self.bootstrap.context, &self.ui.font_atlas());
        self.ui_renderer
            .update_image_atlas(&self.bootstrap.context, &self.ui.image_atlas());
        self.ui_renderer.upload_mesh(&self.bootstrap.context, &mesh);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn reset_frame_clock(&mut self) {
        self.last_tick_seconds = now_seconds();
    }

    fn resize(&mut self, size: PhysicalSize<u32>) {
        if let Some(config) = resize_surface(&mut self.bootstrap, size) {
            self.physical_size = size;
            let scale = self.window.scale_factor() as f32;
            self.scale_factor = scale;
            self.input.set_pointer_scale_factor(scale);
            self.logical_size =
                Vec2::new(config.width as f32 / scale, config.height as f32 / scale);
            self.ui.set_scale_factor(scale);
            self.ui_renderer.update_viewport(
                &self.bootstrap.context,
                self.logical_size.x.round() as u32,
                self.logical_size.y.round() as u32,
            );
        }
    }

    fn reconfigure_surface(&mut self) {
        self.resize(self.physical_size);
    }

    fn render(&self) -> Result<(), CurrentSurfaceTexture> {
        self.ui_renderer.render_to_surface_with_grid(
            &self.bootstrap.context,
            Color {
                r: 0.035,
                g: 0.041,
                b: 0.052,
                a: 1.0,
            },
            Some(&self.grid_renderer),
        )
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn now_seconds() -> f64 {
    use std::sync::OnceLock;
    use std::time::Instant;

    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

#[cfg(target_arch = "wasm32")]
fn now_seconds() -> f64 {
    web_sys::window()
        .and_then(|window| window.performance())
        .map(|performance| performance.now() / 1_000.0)
        .unwrap_or(0.0)
}

fn handle_surface_error(state: &mut State<'_>, error: CurrentSurfaceTexture) -> SurfaceErrorAction {
    let action = surface_error_action(&error);
    match action {
        SurfaceErrorAction::Reconfigure => state.reconfigure_surface(),
        SurfaceErrorAction::SkipFrame | SurfaceErrorAction::PauseUntilVisible => {}
        SurfaceErrorAction::Report => log::error!("render error: {error:?}"),
    }
    action
}

#[cfg(not(target_arch = "wasm32"))]
mod desktop {
    use super::*;
    use winit::{event::Event, event_loop::EventLoop, window::WindowAttributes};

    pub fn run() -> Result<()> {
        env_logger::init();
        log::info!("starting cell_blueprint editor");
        let event_loop = EventLoop::new()?;
        let (rgba, width, height) = cell_icons::app::window_icon_rgba()?;
        let icon = winit::window::Icon::from_rgba(rgba, width, height)?;
        let attributes = WindowAttributes::default()
            .with_window_icon(Some(icon))
            .with_title("Cell Blueprint")
            .with_inner_size(LogicalSize::new(1280.0, 760.0))
            .with_min_inner_size(LogicalSize::new(880.0, 560.0));
        #[allow(deprecated)]
        let window = Arc::new(event_loop.create_window(attributes)?);
        window.set_ime_allowed(true);
        let mut state = pollster::block_on(State::new(Arc::clone(&window)))?;
        let mut scheduler = FrameScheduler::default();

        #[allow(deprecated)]
        event_loop.run(move |event, target| match event {
            Event::WindowEvent { event, window_id } if window_id == window.id() => {
                if scheduler.handle_window_event(&event) == ActivityTransition::Resumed {
                    state.reset_frame_clock();
                }
                state.handle_window_event(&event);
                match event {
                    WindowEvent::CloseRequested => target.exit(),
                    WindowEvent::Resized(size) => state.resize(size),
                    WindowEvent::ScaleFactorChanged { .. } => state.resize(window.inner_size()),
                    WindowEvent::RedrawRequested => {
                        if scheduler.is_active() {
                            state.update_gpu_state();
                        }
                        if scheduler.is_active()
                            && let Err(error) = state.render()
                            && handle_surface_error(&mut state, error)
                                == SurfaceErrorAction::PauseUntilVisible
                        {
                            scheduler.set_occluded(true);
                        }
                    }
                    _ => {}
                }
            }
            Event::Suspended => {
                scheduler.set_suspended(true);
            }
            Event::Resumed => {
                if scheduler.set_suspended(false) == ActivityTransition::Resumed {
                    state.reset_frame_clock();
                }
            }
            Event::AboutToWait => {
                scheduler.request_redraw_if_due(&window);
                target.set_control_flow(scheduler.control_flow());
            }
            _ => {}
        })?;
        Ok(())
    }
}

#[cfg(target_arch = "wasm32")]
mod web {
    use std::{cell::RefCell, rc::Rc};

    use super::*;
    use winit::{
        application::ApplicationHandler,
        event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
        platform::web::{EventLoopExtWebSys, WindowAttributesExtWebSys, WindowExtWebSys},
        window::{WindowAttributes, WindowId},
    };

    struct WebApp {
        state: Rc<RefCell<Option<State<'static>>>>,
        initializing: bool,
    }

    impl ApplicationHandler for WebApp {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            if self.initializing || self.state.borrow().is_some() {
                return;
            }
            self.initializing = true;
            set_status("正在初始化 WebGPU…");
            let attributes = WindowAttributes::default()
                .with_title("Cell Blueprint")
                .with_inner_size(LogicalSize::new(1280.0, 760.0))
                .with_append(true);
            let window = Arc::new(event_loop.create_window(attributes).expect("create canvas"));
            window.set_ime_allowed(true);
            if let Some(canvas) = window.canvas() {
                let scale = window.scale_factor();
                let size = PhysicalSize::new(
                    (canvas.client_width() as f64 * scale).round() as u32,
                    (canvas.client_height() as f64 * scale).round() as u32,
                );
                let _ = window.request_inner_size(size);
            }

            let slot = Rc::clone(&self.state);
            wasm_bindgen_futures::spawn_local(async move {
                let mut state = State::new(Arc::clone(&window))
                    .await
                    .expect("initialize WebGPU");
                state.resize(window.inner_size());
                set_status("");
                window.request_redraw();
                *slot.borrow_mut() = Some(state);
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
            if state.window.id() != window_id {
                return;
            }
            state.handle_window_event(&event);
            match event {
                WindowEvent::CloseRequested => event_loop.exit(),
                WindowEvent::Resized(size) => state.resize(size),
                WindowEvent::ScaleFactorChanged { .. } => state.resize(state.window.inner_size()),
                WindowEvent::RedrawRequested => {
                    if let Err(error) = state.render() {
                        handle_surface_error(state, error);
                    }
                }
                _ => {}
            }
        }

        fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
            if let Some(state) = self.state.borrow_mut().as_mut() {
                state.update_gpu_state();
                state.window.request_redraw();
            }
        }
    }

    pub fn run() -> Result<()> {
        console_error_panic_hook::set_once();
        console_log::init_with_level(log::Level::Info).ok();
        let event_loop = EventLoop::new()?;
        event_loop.set_control_flow(ControlFlow::Poll);
        event_loop.spawn_app(WebApp {
            state: Rc::new(RefCell::new(None)),
            initializing: false,
        });
        Ok(())
    }

    fn set_status(message: &str) {
        if let Some(element) = web_sys::window()
            .and_then(|window| window.document())
            .and_then(|document| document.query_selector(".status").ok().flatten())
        {
            element.set_text_content(Some(message));
        }
    }
}
