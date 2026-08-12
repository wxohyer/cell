use std::sync::Arc;

use eui::CursorIcon;
use input::{InputFrame, InputManager, UiInputFrame};
use math::{UiMesh, Vec2};
use render::core::bootstrap::{BootstrapError, RenderBootstrap, initialize, resize_surface};
use render::{FrameScheduler, SurfaceErrorAction, UiMeshRenderer, surface_error_action};
use wgpu::{Color, CurrentSurfaceTexture};
use winit::{
    dpi::{LogicalPosition, LogicalSize, PhysicalSize},
    event::{Event, MouseScrollDelta, WindowEvent},
    event_loop::EventLoop,
    window::{CursorIcon as WinitCursorIcon, WindowAttributes},
};

/// MainFrame 自己的最小桌面运行接口；这里不引用 `eui_test`。
pub trait MainFrameApplication {
    fn init() -> Self
    where
        Self: Sized;

    fn font_atlas(&self) -> eui::SharedFontAtlas;
    fn image_atlas(&self) -> eui::SharedImageAtlas;
    fn apply_input(&mut self, input: &UiInputFrame);
    fn update(&mut self, size: Vec2) -> eui::UiFrame;
    fn process_frame(&mut self, frame: eui::UiFrame, size: Vec2) -> UiMesh;

    fn set_scale_factor(&mut self, _scale_factor: f32) {}

    fn handle_wheel_input(&mut self, _delta: f32, _cursor: Option<Vec2>) {}
}

pub fn run_app<U: MainFrameApplication + 'static>(title: &str, window_size: (u32, u32)) {
    let _ = env_logger::try_init();

    let event_loop = EventLoop::new().expect("failed to create event loop");
    let attributes = WindowAttributes::default()
        .with_title(title)
        .with_inner_size(LogicalSize::new(window_size.0, window_size.1))
        .with_min_inner_size(LogicalSize::new(900, 600));
    #[allow(deprecated)]
    let window = event_loop
        .create_window(attributes)
        .expect("failed to create MainFrame window");
    window.set_ime_allowed(true);
    let window = Arc::new(window);

    let mut state = pollster::block_on(State::<U>::new(window.clone()))
        .expect("failed to initialize MainFrame renderer");
    let mut scheduler = FrameScheduler::default();

    #[allow(deprecated)]
    event_loop
        .run(move |event, target| match event {
            Event::WindowEvent { event, window_id } if window_id == window.id() => {
                scheduler.handle_window_event(&event);
                state.input(&event);
                match event {
                    WindowEvent::CloseRequested => target.exit(),
                    WindowEvent::Resized(size) => state.resize(size),
                    WindowEvent::ScaleFactorChanged { .. } => {
                        state.resize(window.inner_size());
                    }
                    WindowEvent::RedrawRequested => {
                        if scheduler.is_active() {
                            state.advance_input();
                        }
                        if scheduler.is_active()
                            && let Err(error) = state.render()
                        {
                            match surface_error_action(&error) {
                                SurfaceErrorAction::Reconfigure => state.reconfigure_surface(),
                                SurfaceErrorAction::SkipFrame => {}
                                SurfaceErrorAction::PauseUntilVisible => {
                                    scheduler.set_occluded(true);
                                }
                                SurfaceErrorAction::Report => {
                                    eprintln!("render error: {error:?}");
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            Event::Suspended => {
                scheduler.set_suspended(true);
            }
            Event::Resumed => {
                scheduler.set_suspended(false);
            }
            Event::AboutToWait => {
                scheduler.request_redraw_if_due(&window);
                target.set_control_flow(scheduler.control_flow());
            }
            _ => {}
        })
        .expect("MainFrame event loop exited with an error");
}

struct State<'a, U: MainFrameApplication> {
    window: Arc<winit::window::Window>,
    bootstrap: RenderBootstrap<'a>,
    ui_renderer: UiMeshRenderer,
    ui: U,
    physical_size: PhysicalSize<u32>,
    logical_size: Vec2,
    current_cursor_icon: Option<CursorIcon>,
    input: InputManager,
    last_input: InputFrame,
}

impl<'a, U: MainFrameApplication> State<'a, U> {
    async fn new(window: Arc<winit::window::Window>) -> Result<Self, BootstrapError> {
        let bootstrap = initialize(window.clone()).await?;
        let scale_factor = window.scale_factor() as f32;
        let logical_size = Vec2::new(
            bootstrap.config.width as f32 / scale_factor,
            bootstrap.config.height as f32 / scale_factor,
        );

        let mut ui_renderer = UiMeshRenderer::new(&bootstrap.context);
        ui_renderer.update_viewport(
            &bootstrap.context,
            logical_size.x.round() as u32,
            logical_size.y.round() as u32,
        );

        let mut ui = U::init();
        ui.set_scale_factor(scale_factor);
        ui_renderer.update_font_atlas(&bootstrap.context, &ui.font_atlas());
        ui_renderer.update_image_atlas(&bootstrap.context, &ui.image_atlas());

        let physical_size = PhysicalSize::new(bootstrap.config.width, bootstrap.config.height);
        let mut input = InputManager::new();
        input.set_pointer_scale_factor(scale_factor);

        let mut state = Self {
            window,
            bootstrap,
            ui_renderer,
            ui,
            physical_size,
            logical_size,
            current_cursor_icon: None,
            input,
            last_input: InputFrame::default(),
        };
        state.update_ui();
        Ok(state)
    }

    fn input(&mut self, event: &WindowEvent) {
        self.input.handle_window_event(event);
        if let WindowEvent::MouseWheel { delta, .. } = event {
            let amount = match delta {
                MouseScrollDelta::LineDelta(_, y) => *y,
                MouseScrollDelta::PixelDelta(position) => position.y as f32 / 36.0,
            };
            if amount.abs() > f32::EPSILON {
                self.ui
                    .handle_wheel_input(amount, self.input.pointer_position());
            }
        }
    }

    fn advance_input(&mut self) {
        self.last_input = self.input.next_frame();
        self.update_ui();
    }

    fn update_ui(&mut self) {
        self.ui.apply_input(self.last_input.ui());
        let frame = self.ui.update(self.logical_size);
        let cursor_icon = frame.cursor_icon;
        let ime_position = frame.ime_position;
        let mesh = self.ui.process_frame(frame, self.logical_size);

        self.ui_renderer
            .update_font_atlas(&self.bootstrap.context, &self.ui.font_atlas());
        self.ui_renderer
            .update_image_atlas(&self.bootstrap.context, &self.ui.image_atlas());
        self.ui_renderer.upload_mesh(&self.bootstrap.context, &mesh);
        self.apply_cursor_icon(cursor_icon);

        if let Some(position) = ime_position {
            self.window.set_ime_allowed(true);
            self.window.set_ime_cursor_area(
                LogicalPosition::new(position.x as f64, position.y as f64),
                LogicalSize::new(1.0, 24.0),
            );
        } else {
            self.window.set_ime_allowed(false);
        }
    }

    fn apply_cursor_icon(&mut self, icon: Option<CursorIcon>) {
        if self.current_cursor_icon == icon {
            return;
        }
        self.current_cursor_icon = icon;
        self.window.set_cursor(
            icon.map(map_cursor_icon)
                .unwrap_or(WinitCursorIcon::Default),
        );
    }

    fn resize(&mut self, new_size: PhysicalSize<u32>) {
        if let Some(config) = resize_surface(&mut self.bootstrap, new_size) {
            self.physical_size = new_size;
            let scale_factor = self.window.scale_factor() as f32;
            self.logical_size = Vec2::new(
                config.width as f32 / scale_factor,
                config.height as f32 / scale_factor,
            );
            self.input.set_pointer_scale_factor(scale_factor);
            self.ui.set_scale_factor(scale_factor);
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

    fn render(&mut self) -> Result<(), CurrentSurfaceTexture> {
        self.ui_renderer.render_to_surface(
            &self.bootstrap.context,
            Color {
                r: 0.94,
                g: 0.95,
                b: 0.97,
                a: 1.0,
            },
        )
    }
}

fn map_cursor_icon(icon: CursorIcon) -> WinitCursorIcon {
    match icon {
        CursorIcon::Default => WinitCursorIcon::Default,
        CursorIcon::EwResize => WinitCursorIcon::EwResize,
        CursorIcon::NsResize => WinitCursorIcon::NsResize,
        CursorIcon::NeswResize => WinitCursorIcon::NeswResize,
        CursorIcon::NwseResize => WinitCursorIcon::NwseResize,
    }
}
