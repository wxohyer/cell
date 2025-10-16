use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use eui::{Button, ButtonEvent, Label, Panel, SharedFontAtlas, UiFrame, UiRuntime, WidgetId};
use log::{info, warn};
use math::{Point3, UiMesh, Vec2, Vec3};
use render::core::context::RenderContext;
use render::input::{InputFrame, InputManager};
use render::playground::{CameraUniformRaw, ModelBounds, PlaygroundRenderer};
use render::scene::Scene;
use render::scene::camera::{CameraKind, CameraUniform as SceneCameraUniform};
use render::{CameraController, FreeFlyController, OrbitController};
use wgpu::SurfaceConfiguration;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{CursorIcon as WinitCursorIcon, Window, WindowAttributes};

const ORBIT_LOOK_SENSITIVITY: f32 = 1.2;
const ORBIT_ZOOM_SPEED: f32 = 4.0;
const ORBIT_DEFAULT_DISTANCE: f32 = 6.0;

const FREEFLY_MOVE_SPEED: f32 = 5.0;
const FREEFLY_LOOK_SENSITIVITY: f32 = 1.5;

const UI_PANEL_PADDING: f32 = 18.0;
const UI_PANEL_SPACING: f32 = 12.0;
const INPUT_CONFIG_FILE: &str = "input.ron";

struct PlaygroundApp<'a> {
    window: Option<Arc<Window>>,
    context: Option<RenderContext<'a>>,
    surface_config: Option<SurfaceConfiguration>,
    scene: Scene,
    input: InputManager,
    orbit_controller: OrbitController,
    freefly_controller: FreeFlyController,
    controller_mode: ControllerMode,
    ui: PlaygroundUi,
    current_cursor_icon: Option<eui::CursorIcon>,
    last_frame: Instant,
    renderer: Option<PlaygroundRenderer>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum ControllerMode {
    Orbit,
    FreeFly,
}

impl<'a> PlaygroundApp<'a> {
    fn new() -> Self {
        let controller_mode = ControllerMode::Orbit;
        Self {
            window: None,
            context: None,
            surface_config: None,
            scene: Scene::default(),
            input: Self::create_input_manager(),
            orbit_controller: OrbitController::new(
                ORBIT_LOOK_SENSITIVITY,
                ORBIT_ZOOM_SPEED,
                ORBIT_DEFAULT_DISTANCE,
            ),
            freefly_controller: FreeFlyController::new(
                FREEFLY_MOVE_SPEED,
                FREEFLY_LOOK_SENSITIVITY,
            ),
            controller_mode,
            ui: PlaygroundUi::new(controller_mode),
            current_cursor_icon: None,
            last_frame: Instant::now(),
            renderer: None,
        }
    }

    fn create_input_manager() -> InputManager {
        let mut manager = InputManager::new();
        let config_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(INPUT_CONFIG_FILE);
        if let Err(err) = manager.load_config_file(&config_path) {
            warn!("加载输入配置失败（{}）：{err}", config_path.display());
        }
        manager
    }

    fn init_rendering(&mut self, window: Arc<Window>) {
        let instance = Arc::new(wgpu::Instance::default());
        let surface = instance.create_surface(window.clone()).expect("surface");

        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .expect("adapter");

        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .expect("device");

        let device = Arc::new(device);
        let queue = Arc::new(queue);

        let size = window.inner_size();
        let surface_caps = surface.get_capabilities(&adapter);
        let format = surface_caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(surface_caps.formats[0]);

        let config = SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: surface_caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };

        let mut context =
            RenderContext::new(instance, device, queue, Some(surface), Some(config.clone()));
        context.configure_surface(config.clone());

        let surface_format = config.format;
        let mut renderer = PlaygroundRenderer::new(
            context.device(),
            context.queue(),
            surface_format,
            config.width,
            config.height,
            self.ui.font_atlas(),
        );
        renderer.resize(
            context.device(),
            context.queue(),
            config.width,
            config.height,
        );

        let model_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("assets/chair/mid_century_lounge_chair_1k.gltf");
        match renderer.load_gltf(context.device(), context.queue(), &model_path) {
            Ok(bounds) => {
                self.configure_camera_for_bounds(bounds);
            }
            Err(err) => {
                warn!("加载 glTF 模型失败：{err}");
            }
        }

        self.context = Some(context);
        self.surface_config = Some(config);
        if let Some(config) = self.surface_config.as_ref() {
            if let CameraKind::Perspective(camera) = &mut self.scene.camera {
                camera.aspect = config.width as f32 / config.height as f32;
            }
        }
        self.renderer = Some(renderer);
        self.window = Some(window);
    }

    fn handle_resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        if let (Some(ctx), Some(config), Some(renderer)) = (
            self.context.as_mut(),
            self.surface_config.as_mut(),
            self.renderer.as_mut(),
        ) {
            config.width = width;
            config.height = height;
            ctx.configure_surface(config.clone());
            if let CameraKind::Perspective(camera) = &mut self.scene.camera {
                camera.aspect = width as f32 / height as f32;
            }
            renderer.resize(ctx.device(), ctx.queue(), width, height);
        }
    }

    fn toggle_controller(&mut self) {
        self.controller_mode = match self.controller_mode {
            ControllerMode::Orbit => {
                self.freefly_controller =
                    FreeFlyController::new(FREEFLY_MOVE_SPEED, FREEFLY_LOOK_SENSITIVITY);
                ControllerMode::FreeFly
            }
            ControllerMode::FreeFly => {
                self.orbit_controller = OrbitController::new(
                    ORBIT_LOOK_SENSITIVITY,
                    ORBIT_ZOOM_SPEED,
                    ORBIT_DEFAULT_DISTANCE,
                );
                ControllerMode::Orbit
            }
        };
        self.ui.set_mode(self.controller_mode);
    }

    fn apply_cursor_icon(&mut self, icon: Option<eui::CursorIcon>) {
        if self.current_cursor_icon == icon {
            return;
        }
        self.current_cursor_icon = icon;
        if let Some(window) = self.window.as_ref() {
            let mapped = icon
                .map(map_cursor_icon)
                .unwrap_or(WinitCursorIcon::Default);
            window.set_cursor(mapped);
        }
    }

    fn configure_camera_for_bounds(&mut self, bounds: ModelBounds) {
        let center = Point3::new(bounds.center[0], bounds.center[1], bounds.center[2]);
        let radius = bounds.radius.max(0.5);
        let distance = radius * 2.5;

        if let CameraKind::Perspective(camera) = &mut self.scene.camera {
            let offset = Vec3::new(distance * 0.6, distance * 0.4, distance * 0.8);
            camera.position = center + offset;
            camera.target = center;
            camera.up = Vec3::Y;
            camera.near = (radius * 0.05).max(0.01);
            camera.far = radius * 20.0;
        }

        self.orbit_controller.focus(center, distance);
    }
}

impl<'a> ApplicationHandler for PlaygroundApp<'a> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        let window = event_loop
            .create_window(
                WindowAttributes::default().with_inner_size(PhysicalSize::new(1280, 720)),
            )
            .expect("window");
        let window = Arc::new(window);

        self.init_rendering(window);
        self.last_frame = Instant::now();
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: winit::window::WindowId,
        event: WindowEvent,
    ) {
        if let Some(window) = self.window.as_ref() {
            if window.id() != window_id {
                return;
            }
        }

        let _ = self.input.handle_window_event(&event);

        match event {
            WindowEvent::CloseRequested => {
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                self.handle_resize(size.width, size.height);
            }
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                let dt = now.duration_since(self.last_frame).as_secs_f32();
                self.last_frame = now;

                let (width, height) = match self.surface_config.as_ref() {
                    Some(config) => (config.width.max(1) as f32, config.height.max(1) as f32),
                    None => return,
                };
                let screen = Vec2::new(width, height);

                let input_frame = self.input.next_frame();
                self.ui.apply_input(&input_frame);
                let ui_frame = self.ui.run_frame(screen);
                let toggle_requested = self.ui.process_events(&ui_frame);
                if toggle_requested {
                    self.toggle_controller();
                }
                let cursor_icon = ui_frame.cursor_icon;
                let ui_mesh = if toggle_requested {
                    self.ui.render(screen)
                } else {
                    ui_frame.mesh
                };
                self.apply_cursor_icon(cursor_icon);

                match self.controller_mode {
                    ControllerMode::Orbit => {
                        self.orbit_controller
                            .update(&mut self.scene.camera, &input_frame, dt)
                    }
                    ControllerMode::FreeFly => {
                        self.freefly_controller
                            .update(&mut self.scene.camera, &input_frame, dt)
                    }
                }

                if let (Some(ctx), Some(renderer)) = (self.context.as_mut(), self.renderer.as_mut())
                {
                    let camera_uniform = SceneCameraUniform::from_camera(&self.scene.camera);
                    renderer.update_camera(
                        ctx.queue(),
                        &CameraUniformRaw {
                            view_proj: camera_uniform.view_proj,
                        },
                    );
                    renderer.update_ui(ctx.device(), ctx.queue(), &ui_mesh);

                    if let Some(surface) = ctx.surface() {
                        let device = ctx.device();
                        let queue = ctx.queue();

                        let frame = match surface.get_current_texture() {
                            Ok(frame) => frame,
                            Err(err) => {
                                if matches!(
                                    err,
                                    wgpu::SurfaceError::Outdated | wgpu::SurfaceError::Lost
                                ) {
                                    if let Some(config) = self.surface_config.clone() {
                                        ctx.configure_surface(config);
                                    }
                                }
                                return;
                            }
                        };

                        let view = frame
                            .texture
                            .create_view(&wgpu::TextureViewDescriptor::default());

                        let mut encoder =
                            device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                                label: Some("render_playground.encoder"),
                            });

                        renderer.render(&mut encoder, &view);

                        queue.submit(std::iter::once(encoder.finish()));
                        frame.present();
                    }
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(window) = self.window.as_ref() {
            window.request_redraw();
        }
        event_loop.set_control_flow(winit::event_loop::ControlFlow::Wait);
    }
}

fn main() {
    env_logger::init();
    let event_loop = EventLoop::new().expect("event loop");
    let mut app = PlaygroundApp::new();
    info!("starting render playground");
    event_loop.run_app(&mut app).expect("run app");
}

struct PlaygroundUi {
    runtime: UiRuntime,
    status_label: WidgetId,
    toggle_button: WidgetId,
    current_mode: ControllerMode,
}

impl PlaygroundUi {
    fn new(initial_mode: ControllerMode) -> Self {
        let mut panel = Panel::new();
        panel.set_padding(UI_PANEL_PADDING);
        panel.set_spacing(UI_PANEL_SPACING);

        let status_label = panel.push(Label::new(""));
        let toggle_button = panel.push(Button::new(""));

        let runtime = UiRuntime::new(eui::UiScene::new(panel));
        let mut ui = Self {
            runtime,
            status_label,
            toggle_button,
            current_mode: initial_mode,
        };
        ui.set_mode(initial_mode);
        ui
    }

    fn font_atlas(&self) -> SharedFontAtlas {
        self.runtime.font_atlas()
    }

    fn apply_input(&mut self, input: &InputFrame) {
        input.ui().apply(&mut self.runtime);
    }

    fn run_frame(&mut self, size: Vec2) -> UiFrame {
        self.runtime.update(size)
    }

    fn process_events(&mut self, frame: &UiFrame) -> bool {
        frame
            .button_events
            .iter()
            .any(|(id, event)| *id == self.toggle_button && matches!(event, ButtonEvent::Clicked))
    }

    fn render(&mut self, size: Vec2) -> UiMesh {
        self.runtime.render(size)
    }

    fn set_mode(&mut self, mode: ControllerMode) {
        self.current_mode = mode;

        let scene = self.runtime.scene_mut();
        let panel = scene.root_mut();

        if let Some(widget) = panel.child_mut(self.status_label) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                let text = match self.current_mode {
                    ControllerMode::Orbit => "当前控制器：轨道相机",
                    ControllerMode::FreeFly => "当前控制器：自由飞行",
                };
                label.set_text(text);
            }
        }

        if let Some(widget) = panel.child_mut(self.toggle_button) {
            if let Some(button) = widget.as_any_mut().downcast_mut::<Button>() {
                let label = match self.current_mode {
                    ControllerMode::Orbit => "切换到自由飞行模式",
                    ControllerMode::FreeFly => "切换到轨道模式",
                };
                button.set_label(label);
            }
        }
    }
}

fn map_cursor_icon(icon: eui::CursorIcon) -> WinitCursorIcon {
    match icon {
        eui::CursorIcon::Default => WinitCursorIcon::Default,
        eui::CursorIcon::EwResize => WinitCursorIcon::EwResize,
        eui::CursorIcon::NsResize => WinitCursorIcon::NsResize,
        eui::CursorIcon::NeswResize => WinitCursorIcon::NeswResize,
        eui::CursorIcon::NwseResize => WinitCursorIcon::NwseResize,
    }
}
