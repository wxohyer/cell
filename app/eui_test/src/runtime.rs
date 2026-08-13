use eui::CursorIcon;
use input::{InputFrame, InputManager, UiInputFrame};
use math::{UiMesh, Vec2};
use render::core::bootstrap::{BootstrapError, RenderBootstrap, initialize, resize_surface};
use render::{
    FrameScheduler, SurfaceErrorAction, UiDebugMode, UiGridRenderer, UiGridState, UiMeshRenderer,
    surface_error_action,
};
use std::sync::Arc;
use wgpu::{Color, CurrentSurfaceTexture};
use winit::{
    dpi::{LogicalPosition, LogicalSize, PhysicalSize},
    event::{Event, MouseScrollDelta, WindowEvent},
    event_loop::EventLoop,
    window::{CursorIcon as WinitCursorIcon, WindowAttributes},
};

/// 驱动演示 UI 的通用接口。
pub trait DemoUi {
    /// 创建一个新的 UI 实例。
    fn init() -> Self
    where
        Self: Sized;

    /// 访问 UI 使用的共享字体图集。
    fn font_atlas(&self) -> eui::SharedFontAtlas;

    /// 访问 UI 使用的图片图集。
    fn image_atlas(&self) -> eui::SharedImageAtlas;

    /// 更新 UI 的设备像素倍率，并使需要重建的缓存失效。
    fn set_scale_factor(&mut self, scale_factor: f32) -> bool;

    /// 将输入帧应用到 UI。
    fn apply_input(&mut self, input: &UiInputFrame);

    /// 更新 UI 状态并返回当帧的响应数据。
    fn update(&mut self, size: Vec2) -> eui::UiFrame;

    /// 根据响应数据生成绘制网格。
    fn process_frame(&mut self, frame: eui::UiFrame, size: Vec2) -> UiMesh;

    /// 当前 UI 选择的调试渲染模式。
    fn ui_debug_mode(&self) -> UiDebugMode {
        UiDebugMode::Normal
    }

    /// 处理鼠标滚轮输入，用于驱动自定义交互（如画布缩放）。
    fn handle_wheel_input(&mut self, _delta: f32, _cursor: Option<Vec2>) {}

    /// 当前帧需要绘制的 2D 网格状态。
    fn canvas_grid(&self) -> Option<UiGridState> {
        None
    }
}

/// 运行一个基于 [`DemoUi`] 的窗口化示例。
pub fn run_app<U: DemoUi + 'static>(title: &str, window_size: (u32, u32)) {
    env_logger::init();

    let event_loop = EventLoop::new().expect("failed to create event loop");
    let window_attributes = WindowAttributes::default()
        .with_title(title)
        // Demo sizes are UI/logical pixels. Using PhysicalSize here made the
        // interface half-sized on a 2x Retina display while input and layout
        // correctly used logical coordinates.
        .with_inner_size(LogicalSize::new(window_size.0, window_size.1));
    #[allow(deprecated)]
    let window = event_loop
        .create_window(window_attributes)
        .expect("failed to build window");
    window.set_ime_allowed(true);
    let window = Arc::new(window);

    let mut state = pollster::block_on(State::<U>::new(window.clone()))
        .expect("failed to initialize eui_test renderer");
    let mut scheduler = FrameScheduler::default();

    #[allow(deprecated)]
    event_loop
        .run(move |event, target| match event {
            Event::WindowEvent { event, window_id } if window_id == window.id() => {
                scheduler.handle_window_event(&event);
                if !state.input(&event) {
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
                                && let Err(err) = state.render()
                            {
                                match surface_error_action(&err) {
                                    SurfaceErrorAction::Reconfigure => state.reconfigure_surface(),
                                    SurfaceErrorAction::SkipFrame => {}
                                    SurfaceErrorAction::PauseUntilVisible => {
                                        scheduler.set_occluded(true);
                                    }
                                    SurfaceErrorAction::Report => {
                                        log::error!("render error: {err:?}");
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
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
        .expect("event loop exited with error");
}

pub(crate) struct State<'a, U: DemoUi> {
    window: Arc<winit::window::Window>,
    bootstrap: RenderBootstrap<'a>,
    ui_renderer: UiMeshRenderer,
    grid_renderer: UiGridRenderer,
    grid_enabled: bool,
    ui: U,
    size: PhysicalSize<u32>,
    ui_size: Vec2,
    current_cursor_icon: Option<CursorIcon>,
    input: InputManager,
    last_input: InputFrame,
    clear_color: Color,
}

impl<'a, U: DemoUi> State<'a, U> {
    pub(crate) async fn new(window: Arc<winit::window::Window>) -> Result<Self, BootstrapError> {
        let bootstrap = initialize(window.clone()).await?;
        #[cfg(target_arch = "wasm32")]
        let validation_scope = bootstrap
            .context
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let mut ui_renderer = UiMeshRenderer::new(&bootstrap.context);
        let scale_factor = window.scale_factor() as f32;
        let ui_size = Vec2::new(
            bootstrap.config.width as f32 / scale_factor,
            bootstrap.config.height as f32 / scale_factor,
        );
        ui_renderer.update_viewport(
            &bootstrap.context,
            ui_size.x.round() as u32,
            ui_size.y.round() as u32,
        );
        let grid_renderer = UiGridRenderer::new(&bootstrap.context);

        let mut ui = U::init();
        ui.set_scale_factor(scale_factor);
        let atlas = ui.font_atlas();
        ui_renderer.update_font_atlas(&bootstrap.context, &atlas);
        let images = ui.image_atlas();
        ui_renderer.update_image_atlas(&bootstrap.context, &images);

        let size = PhysicalSize::new(bootstrap.config.width, bootstrap.config.height);
        let mut input = InputManager::new();
        input.set_pointer_scale_factor(scale_factor);
        let mut state = Self {
            window,
            bootstrap,
            ui_renderer,
            grid_renderer,
            grid_enabled: false,
            ui,
            size,
            ui_size,
            current_cursor_icon: None,
            input,
            last_input: InputFrame::default(),
            clear_color: Color {
                r: 0.05,
                g: 0.05,
                b: 0.06,
                a: 1.0,
            },
        };

        // Prime the renderer with the initial UI mesh.
        state.update_ui();
        #[cfg(target_arch = "wasm32")]
        if let Some(error) = validation_scope.pop().await {
            panic!("Eui WebGPU resource validation failed: {error}");
        }
        Ok(state)
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn window_id(&self) -> winit::window::WindowId {
        self.window.id()
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn window_size(&self) -> PhysicalSize<u32> {
        self.window.inner_size()
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn request_redraw(&self) {
        self.window.request_redraw();
    }

    pub(crate) fn input(&mut self, event: &WindowEvent) -> bool {
        self.input.handle_window_event(event);
        if let WindowEvent::MouseWheel { delta, .. } = event {
            let amount = match delta {
                MouseScrollDelta::LineDelta(_, y) => *y,
                MouseScrollDelta::PixelDelta(pos) => pos.y as f32,
            };
            if amount.abs() > f32::EPSILON {
                let cursor = self.input.pointer_position();
                self.ui.handle_wheel_input(amount, cursor);
            }
        }
        false
    }

    pub(crate) fn advance_input(&mut self) {
        let frame = self.input.next_frame();
        self.last_input = frame;
        self.update_ui();
    }

    fn update_ui(&mut self) {
        self.ui.apply_input(self.last_input.ui());
        let screen = self.ui_size;
        let frame = self.ui.update(screen);
        let cursor_icon = frame.cursor_icon;
        let ime_position = frame.ime_position;
        let mesh = self.ui.process_frame(frame, screen);

        if let Some(state) = self.ui.canvas_grid() {
            self.grid_renderer
                .update_state(&self.bootstrap.context, state);
            self.grid_enabled = true;
        } else {
            self.grid_renderer.clear_state();
            self.grid_enabled = false;
        }

        let atlas = self.ui.font_atlas();
        self.ui_renderer
            .update_font_atlas(&self.bootstrap.context, &atlas);
        let images = self.ui.image_atlas();
        self.ui_renderer
            .update_image_atlas(&self.bootstrap.context, &images);
        self.ui_renderer.upload_mesh(&self.bootstrap.context, &mesh);
        self.ui_renderer.set_debug_mode(self.ui.ui_debug_mode());
        self.apply_cursor_icon(cursor_icon);

        if let Some(pos) = ime_position {
            self.window.set_ime_allowed(true);
            self.window.set_ime_cursor_area(
                LogicalPosition::new(pos.x as f64, pos.y as f64),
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
        let mapped = icon
            .map(map_cursor_icon)
            .unwrap_or(WinitCursorIcon::Default);
        self.window.set_cursor(mapped);
    }

    pub(crate) fn resize(&mut self, new_size: PhysicalSize<u32>) {
        if let Some(config) = resize_surface(&mut self.bootstrap, new_size) {
            self.size = new_size;
            let scale_factor = self.window.scale_factor() as f32;
            self.ui.set_scale_factor(scale_factor);
            self.ui_size = Vec2::new(
                config.width as f32 / scale_factor,
                config.height as f32 / scale_factor,
            );
            self.input.set_pointer_scale_factor(scale_factor);
            self.ui_renderer.update_viewport(
                &self.bootstrap.context,
                self.ui_size.x.round() as u32,
                self.ui_size.y.round() as u32,
            );
        }
    }

    pub(crate) fn reconfigure_surface(&mut self) {
        if let Some(config) = resize_surface(&mut self.bootstrap, self.size) {
            let scale_factor = self.window.scale_factor() as f32;
            self.ui.set_scale_factor(scale_factor);
            self.ui_size = Vec2::new(
                config.width as f32 / scale_factor,
                config.height as f32 / scale_factor,
            );
            self.input.set_pointer_scale_factor(scale_factor);
            self.ui_renderer.update_viewport(
                &self.bootstrap.context,
                self.ui_size.x.round() as u32,
                self.ui_size.y.round() as u32,
            );
        }
    }

    pub(crate) fn render(&mut self) -> Result<(), CurrentSurfaceTexture> {
        let grid = if self.grid_enabled {
            Some(&self.grid_renderer)
        } else {
            None
        };
        self.ui_renderer.render_to_surface_with_grid(
            &self.bootstrap.context,
            self.clear_color,
            grid,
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
