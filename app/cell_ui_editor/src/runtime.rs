use std::{
    env,
    sync::Arc,
    time::{Duration, Instant},
};

use cell_perf::{FrameTimer, PerfSession};
use eui::CursorIcon;
use input::{InputFrame, InputManager, UiInputFrame};
use math::{UiMesh, Vec2};
use render::{
    FrameScheduler, SurfaceErrorAction, UiMeshRenderer,
    core::bootstrap::{BootstrapError, RenderBootstrap, initialize, resize_surface},
    surface_error_action,
};
use wgpu::{Color, CurrentSurfaceTexture};
use winit::{
    dpi::{LogicalPosition, LogicalSize, PhysicalSize},
    event::{Event, MouseScrollDelta, WindowEvent},
    event_loop::EventLoop,
    window::{CursorIcon as WinitCursorIcon, WindowAttributes},
};

use crate::ui::UiEditor;

pub trait CellUiEditorApplication {
    fn init() -> Self
    where
        Self: Sized;
    fn font_atlas(&self) -> eui::SharedFontAtlas;
    fn image_atlas(&self) -> eui::SharedImageAtlas;
    fn apply_input(&mut self, input: &UiInputFrame);
    fn update(&mut self, size: Vec2) -> eui::UiFrame;
    fn process_frame(&mut self, frame: eui::UiFrame, size: Vec2) -> ProcessedUiFrame;
    fn prepare_benchmark(&mut self, _scenario: &str) {}
    fn benchmark_step(&mut self, _scenario: &str, _sequence: u64) -> BenchmarkStep {
        BenchmarkStep::default()
    }
    fn take_performance_stages(&mut self) -> Vec<(String, Duration)> {
        Vec::new()
    }
    fn set_scale_factor(&mut self, _scale_factor: f32) {}
    fn handle_wheel_input(&mut self, _delta: f32, _cursor: Option<Vec2>) {}
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BenchmarkStep {
    pub acted: bool,
    pub document_nodes: usize,
}

pub struct ProcessedUiFrame {
    pub mesh: UiMesh,
    pub mesh_changed: bool,
}

pub fn run() -> anyhow::Result<()> {
    let _ = env_logger::try_init();
    let event_loop = EventLoop::new()?;
    let attributes = WindowAttributes::default()
        .with_title("Cell UI Editor · EUI Declarative")
        .with_inner_size(LogicalSize::new(1440, 860))
        .with_min_inner_size(LogicalSize::new(1100, 700));
    #[allow(deprecated)]
    let window = Arc::new(event_loop.create_window(attributes)?);
    window.set_ime_allowed(true);
    let mut state = pollster::block_on(State::<UiEditor>::new(window.clone()))?;
    let mut scheduler = FrameScheduler::default();
    #[allow(deprecated)]
    event_loop.run(move |event, target| match event {
        Event::WindowEvent { event, window_id } if window_id == window.id() => {
            scheduler.handle_window_event(&event);
            state.input(&event);
            match event {
                WindowEvent::CloseRequested => target.exit(),
                WindowEvent::Resized(size) => state.resize(size),
                WindowEvent::ScaleFactorChanged { .. } => state.resize(window.inner_size()),
                WindowEvent::RedrawRequested => {
                    if scheduler.is_active()
                        && let Err(error) = state.render_frame(scheduler.is_focused())
                    {
                        match surface_error_action(&error) {
                            SurfaceErrorAction::Reconfigure => state.reconfigure_surface(),
                            SurfaceErrorAction::SkipFrame => {}
                            SurfaceErrorAction::PauseUntilVisible => {
                                scheduler.set_occluded(true);
                            }
                            SurfaceErrorAction::Report => {
                                log::error!("render error: {error:?}");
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
    })?;
    Ok(())
}

struct State<'a, U: CellUiEditorApplication> {
    window: Arc<winit::window::Window>,
    bootstrap: RenderBootstrap<'a>,
    renderer: UiMeshRenderer,
    ui: U,
    physical_size: PhysicalSize<u32>,
    logical_size: Vec2,
    cursor_icon: Option<CursorIcon>,
    input: InputManager,
    last_input: InputFrame,
    perf: Option<PerfSession>,
    last_frame_started: Option<Instant>,
    benchmark_scenario: String,
    benchmark_sequence: u64,
}

impl<'a, U: CellUiEditorApplication> State<'a, U> {
    async fn new(window: Arc<winit::window::Window>) -> Result<Self, BootstrapError> {
        let bootstrap = initialize(window.clone()).await?;
        let scale = window.scale_factor() as f32;
        let logical_size = Vec2::new(
            bootstrap.config.width as f32 / scale,
            bootstrap.config.height as f32 / scale,
        );
        let physical_size = PhysicalSize::new(bootstrap.config.width, bootstrap.config.height);
        let mut renderer = UiMeshRenderer::new(&bootstrap.context);
        renderer.update_viewport(
            &bootstrap.context,
            logical_size.x.round() as u32,
            logical_size.y.round() as u32,
        );
        let benchmark_scenario =
            env::var("CELL_PERF_SCENARIO").unwrap_or_else(|_| "cell_ui_editor/idle/default".into());
        let mut ui = U::init();
        if env::var_os("CELL_PERF_OUTPUT").is_some() {
            ui.prepare_benchmark(&benchmark_scenario);
        }
        ui.set_scale_factor(scale);
        renderer.update_font_atlas(&bootstrap.context, &ui.font_atlas());
        renderer.update_image_atlas(&bootstrap.context, &ui.image_atlas());
        let mut input = InputManager::new();
        input.set_pointer_scale_factor(scale);
        let mut perf = PerfSession::from_env("cell_ui_editor/idle/default");
        if let Some(perf) = perf.as_mut() {
            let info = &bootstrap.adapter_info;
            perf.metadata("gpu_name", info.name.clone());
            perf.metadata("gpu_backend", format!("{:?}", info.backend));
            perf.metadata("gpu_device_type", format!("{:?}", info.device_type));
            perf.metadata(
                "window_physical",
                format!("{}x{}", physical_size.width, physical_size.height),
            );
            perf.metadata(
                "window_logical",
                format!("{:.0}x{:.0}", logical_size.x, logical_size.y),
            );
            perf.metadata("scale_factor", scale.to_string());
            perf.metadata(
                "present_mode",
                format!("{:?}", bootstrap.config.present_mode),
            );
        }
        let mut state = Self {
            window,
            bootstrap,
            renderer,
            ui,
            physical_size,
            logical_size,
            cursor_icon: None,
            input,
            last_input: InputFrame::default(),
            perf,
            last_frame_started: None,
            benchmark_scenario,
            benchmark_sequence: 0,
        };
        state.update_ui(None);
        Ok(state)
    }
    fn input(&mut self, event: &WindowEvent) {
        self.input.handle_window_event(event);
        if let WindowEvent::MouseWheel { delta, .. } = event {
            let amount = match delta {
                MouseScrollDelta::LineDelta(_, y) => *y,
                MouseScrollDelta::PixelDelta(p) => p.y as f32 / 36.0,
            };
            if amount.abs() > f32::EPSILON {
                self.ui
                    .handle_wheel_input(amount, self.input.pointer_position());
            }
        }
    }
    fn update_ui(&mut self, mut timer: Option<&mut FrameTimer>) {
        let started = Instant::now();
        self.ui.apply_input(self.last_input.ui());
        record_stage(&mut timer, "input.apply", started);

        let started = Instant::now();
        let frame = self.ui.update(self.logical_size);
        record_stage(&mut timer, "ui.update", started);
        if let Some(timer) = timer.as_deref_mut() {
            timer.stage_duration("ui.layout", frame.timings.layout);
            timer.stage_duration("ui.interaction", frame.timings.interaction);
            timer.stage_duration("ui.mesh", frame.timings.mesh);
        }
        let icon = frame.cursor_icon;
        let ime = frame.ime_position;

        let started = Instant::now();
        let processed = self.ui.process_frame(frame, self.logical_size);
        record_stage(&mut timer, "ui.process_frame", started);
        if let Some(timer) = timer.as_deref_mut() {
            timer.counter("mesh.changed", usize::from(processed.mesh_changed));
            timer.counter("mesh.vertices", processed.mesh.vertices.len());
            timer.counter("mesh.indices", processed.mesh.indices.len());
            timer.counter("mesh.glyphs", processed.mesh.glyphs.len());
            timer.counter("mesh.primitive_ranges", processed.mesh.primitives.len());
        }

        let started = Instant::now();
        self.renderer
            .update_font_atlas(&self.bootstrap.context, &self.ui.font_atlas());
        record_stage(&mut timer, "gpu.font_atlas_sync", started);

        let started = Instant::now();
        self.renderer
            .update_image_atlas(&self.bootstrap.context, &self.ui.image_atlas());
        record_stage(&mut timer, "gpu.image_atlas_sync", started);

        if processed.mesh_changed {
            let started = Instant::now();
            self.renderer
                .upload_mesh(&self.bootstrap.context, &processed.mesh);
            record_stage(&mut timer, "gpu.mesh_upload", started);
        }
        self.apply_cursor(icon);
        if let Some(p) = ime {
            self.window.set_ime_allowed(true);
            self.window.set_ime_cursor_area(
                LogicalPosition::new(p.x as f64, p.y as f64),
                LogicalSize::new(1.0, 24.0),
            );
        } else {
            self.window.set_ime_allowed(false);
        }
    }
    fn apply_cursor(&mut self, icon: Option<CursorIcon>) {
        if self.cursor_icon == icon {
            return;
        }
        self.cursor_icon = icon;
        self.window
            .set_cursor(icon.map(map_cursor).unwrap_or(WinitCursorIcon::Default));
    }
    fn resize(&mut self, size: PhysicalSize<u32>) {
        if let Some(config) = resize_surface(&mut self.bootstrap, size) {
            self.physical_size = size;
            let scale = self.window.scale_factor() as f32;
            self.logical_size =
                Vec2::new(config.width as f32 / scale, config.height as f32 / scale);
            self.input.set_pointer_scale_factor(scale);
            self.ui.set_scale_factor(scale);
            self.renderer.update_viewport(
                &self.bootstrap.context,
                self.logical_size.x.round() as u32,
                self.logical_size.y.round() as u32,
            );
        }
    }
    fn reconfigure_surface(&mut self) {
        self.resize(self.physical_size);
    }
    fn render_frame(&mut self, collect_performance: bool) -> Result<(), CurrentSurfaceTexture> {
        let frame_started = Instant::now();
        let mut timer = collect_performance
            .then(|| self.perf.as_ref().map(PerfSession::next_frame))
            .flatten();
        if let (Some(previous), Some(timer)) = (self.last_frame_started, timer.as_mut()) {
            timer.frame_interval(frame_started.duration_since(previous));
        }
        self.last_frame_started = collect_performance.then_some(frame_started);

        if timer.is_some() {
            let started = Instant::now();
            let step = self
                .ui
                .benchmark_step(&self.benchmark_scenario, self.benchmark_sequence);
            self.benchmark_sequence += 1;
            record_stage(&mut timer.as_mut(), "scenario.step", started);
            if let Some(timer) = timer.as_mut() {
                timer.counter("scenario.action", usize::from(step.acted));
                timer.counter("document.nodes", step.document_nodes);
                for (name, elapsed) in self.ui.take_performance_stages() {
                    timer.stage_duration(name, elapsed);
                }
            }
        }

        let started = Instant::now();
        self.last_input = self.input.next_frame();
        record_stage(&mut timer.as_mut(), "input.advance", started);
        self.update_ui(timer.as_mut());

        let started = Instant::now();
        let result = self.renderer.render_to_surface(
            &self.bootstrap.context,
            Color {
                r: 0.035,
                g: 0.05,
                b: 0.075,
                a: 1.0,
            },
        );
        record_stage(&mut timer.as_mut(), "gpu.surface_render_cpu", started);

        let completed = if let (Some(perf), Some(timer)) = (self.perf.as_mut(), timer) {
            match perf.record(timer.finish()) {
                Ok(completed) => completed,
                Err(error) => {
                    log::error!("failed to write performance report: {error}");
                    true
                }
            }
        } else {
            false
        };
        if completed {
            self.perf = None;
        }
        result
    }
}

fn record_stage(timer: &mut Option<&mut FrameTimer>, name: &str, started: Instant) {
    if let Some(timer) = timer.as_deref_mut() {
        timer.stage(name, started);
    }
}

fn map_cursor(icon: CursorIcon) -> WinitCursorIcon {
    match icon {
        CursorIcon::Default => WinitCursorIcon::Default,
        CursorIcon::EwResize => WinitCursorIcon::EwResize,
        CursorIcon::NsResize => WinitCursorIcon::NsResize,
        CursorIcon::NeswResize => WinitCursorIcon::NeswResize,
        CursorIcon::NwseResize => WinitCursorIcon::NwseResize,
    }
}
