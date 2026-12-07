//! Per-window GPU/UI host state, surface lifecycle, and frame rendering pipeline.

use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use eui::CursorIcon;
use input::{InputConfig, InputFrame, InputManager};
use math::Vec2;
use render::core::frame_resources::{FrameResourceBudget, GpuReadbackSignal};
use render::core::upload_scheduler::UploadScheduler;
use render::{
    FrameScheduler, UiDebugMode, UiMeshRenderer,
    core::bootstrap::{RenderBootstrap, initialize_with_optional_features, resize_surface},
    frame_time_seconds,
};
use wgpu::{Color, CurrentSurfaceTexture};
use winit::{
    dpi::{LogicalPosition, LogicalSize, PhysicalSize},
    event::WindowEvent,
    window::Window,
};
#[cfg(not(target_arch = "wasm32"))]
use winit::event::{ElementState, MouseButton};
#[cfg(not(target_arch = "wasm32"))]
use winit::event_loop::ControlFlow;

use crate::app::{
    EuiApplication, HostFrameStats, UiGpuFrame, UiSurfaceGpuFrame, WindowChromeHitTest,
    WindowTitleBarStyle, accessibility_changed, drain_external_image_retirements,
    route_accessibility_actions,
};
use crate::frame_admission::{
    arm_readback_generation, host_has_upload_and_present_slots, host_resource_fairness_retry,
    host_submission_admission, host_submission_backpressure, host_surface_frame_admission,
    host_ui_frame_admission, map_cursor, readback_generation_submitted,
    resource_completion_epoch_progress, resource_completion_redraw, window_event_needs_ui_frame,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::native_loop::native_frame_control_flow;
use crate::{
    accessibility, clipboard, input_trace, surface_graph, surface_settling, ui_font_preparation,
    ui_preparation_retry,
};
#[cfg(target_os = "macos")]
use crate::{macos_drawable_recovery, macos_font_fault_title, macos_titlebar_zoom};
#[cfg(not(target_arch = "wasm32"))]
use crate::startup_visibility;

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OverlayTitleBarAction {
    BeginDrag,
    ToggleMaximize,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
pub(crate) struct OverlayTitleBarInteraction {
    enabled: bool,
    cursor_position: Option<Vec2>,
    last_click: Option<(Instant, Vec2)>,
    pub(crate) consume_left_release: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl OverlayTitleBarInteraction {
    const DOUBLE_CLICK_INTERVAL: std::time::Duration = std::time::Duration::from_millis(500);
    const DOUBLE_CLICK_DISTANCE: f32 = 5.0;

    pub(crate) fn new(style: WindowTitleBarStyle) -> Self {
        Self {
            enabled: style == WindowTitleBarStyle::Overlay,
            cursor_position: None,
            last_click: None,
            consume_left_release: false,
        }
    }

    pub(crate) fn register_click(
        &mut self,
        position: Vec2,
        now: Instant,
        drag_region: bool,
    ) -> Option<OverlayTitleBarAction> {
        if !self.enabled || !drag_region {
            self.last_click = None;
            self.consume_left_release = false;
            return None;
        }
        self.consume_left_release = true;
        let is_double_click = self
            .last_click
            .is_some_and(|(previous_time, previous_position)| {
                now.saturating_duration_since(previous_time) <= Self::DOUBLE_CLICK_INTERVAL
                    && (position - previous_position).length_squared()
                        <= Self::DOUBLE_CLICK_DISTANCE * Self::DOUBLE_CLICK_DISTANCE
            });
        if is_double_click {
            self.last_click = None;
            Some(OverlayTitleBarAction::ToggleMaximize)
        } else {
            self.last_click = Some((now, position));
            Some(OverlayTitleBarAction::BeginDrag)
        }
    }
}

#[derive(Debug)]
pub(crate) enum HostRenderError {
    Surface(CurrentSurfaceTexture),
    SurfaceRepaint,
    Font,
    Resources(render::core::resource_budget::ResourceBudgetError),
}

/// Drops before the host's render resources, including when an auxiliary host returns its app.
/// Ordinary window closure is not device loss: a timeout must keep the conservative frame pins.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct GpuCompletionGuard(Arc<render::DeviceResources>);

#[cfg(not(target_arch = "wasm32"))]
impl Drop for GpuCompletionGuard {
    fn drop(&mut self) {
        if !self.0.has_pending_frames() {
            return;
        }
        if let Err(error) = self.0.device().poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(5)),
        }) {
            log::error!(
                "GPU completion drain on host close failed: {error}; submitted pins remain retained"
            );
        } else if self.0.has_pending_frames() {
            log::warn!(
                "GPU submissions remain after host completion drain; submitted pins remain retained"
            );
        }
    }
}

/// Desired screen-uniform update retained independently from CPU UI mesh
/// preparation. A successful mesh upload cannot erase a failed viewport update.
#[derive(Default)]
pub(crate) struct HostViewportPreparation {
    pub(crate) target: Option<Vec2>,
    pub(crate) retry: ui_preparation_retry::UiPreparationRetry,
}

impl HostViewportPreparation {
    pub(crate) fn request(&mut self, target: Vec2) {
        self.target = Some(target);
        self.retry.prepared();
    }

    pub(crate) fn prepare(
        &mut self,
        context: &render::core::context::RenderContext<'_>,
        renderer: &mut UiMeshRenderer,
    ) -> Result<(), render::core::resource_budget::ResourceBudgetError> {
        let Some(target) = self.target else {
            return Ok(());
        };
        let had_pending_frames = context.device_resources().has_pending_frames();
        if renderer.update_viewport_translated(context, target, Vec2::ZERO) {
            self.target = None;
            self.retry.prepared();
            return Ok(());
        }
        let error = renderer.resource_error().unwrap_or(
            render::core::resource_budget::ResourceBudgetError::LimitExceeded(
                "invalid host logical viewport",
            ),
        );
        self.retry.rejected(error, had_pending_frames);
        Err(error)
    }

    pub(crate) fn take_ready(
        &mut self,
        drawing_allowed: bool,
        budget_valid: bool,
        frames_pending: bool,
    ) -> bool {
        self.retry
            .take_ready(drawing_allowed, budget_valid, frames_pending)
    }

    #[cfg(any(test, target_arch = "wasm32"))]
    pub(crate) fn pending(&self) -> bool {
        self.retry.pending()
    }
}

pub(crate) fn surface_resize_requires_configuration(
    current: PhysicalSize<u32>,
    target: PhysicalSize<u32>,
    force: bool,
) -> bool {
    target.width != 0 && target.height != 0 && (force || current != target)
}

/// Web canvas configuration is destructive, so retain the latest requested
/// extent until the complete new UI, viewport and frame admission are ready.
#[cfg(any(target_arch = "wasm32", test))]
#[derive(Default)]
pub(crate) struct DeferredSurfaceConfiguration {
    pub(crate) target: Option<PhysicalSize<u32>>,
    force: bool,
    frame_pending: bool,
}
#[cfg(any(target_arch = "wasm32", test))]
impl DeferredSurfaceConfiguration {
    pub(crate) fn request(&mut self, current: PhysicalSize<u32>, target: PhysicalSize<u32>, force: bool) {
        if target.width == 0 || target.height == 0 {
            self.target = None;
            self.force = false;
            self.frame_pending = false;
            return;
        }
        self.frame_pending = true;
        let force = force || self.force;
        self.target =
            surface_resize_requires_configuration(current, target, force).then_some(target);
        self.force = self.target.is_some() && force;
    }
    pub(crate) fn pending(&self) -> bool {
        self.target.is_some()
    }
    #[cfg(test)]
    pub(crate) fn needs_complete_frame(&self) -> bool {
        self.frame_pending
    }
    pub(crate) fn take_ready(
        &mut self,
        mesh_ready: bool,
        viewport_ready: bool,
        admitted: bool,
    ) -> Option<PhysicalSize<u32>> {
        if !mesh_ready || !viewport_ready || !admitted {
            return None;
        }
        self.force = false;
        self.frame_pending = false;
        self.target.take()
    }
}

pub(crate) fn host_viewport_target(logical_size: Vec2) -> Vec2 {
    // Preserve the prior update_viewport width/height rounding and minimum1.
    Vec2::new(
        (logical_size.x.round() as u32).max(1) as f32,
        (logical_size.y.round() as u32).max(1) as f32,
    )
}

pub(crate) struct HostState<'a, U: EuiApplication> {
    input_trace: input_trace::InputTrace,
    mesh_provenance: input_trace::MeshProvenance,
    #[cfg(not(target_arch = "wasm32"))]
    startup_visibility: startup_visibility::StartupVisibility,
    #[cfg(not(target_arch = "wasm32"))]
    _gpu_completion: GpuCompletionGuard,
    pub(crate) window: Arc<Window>,
    pub(crate) bootstrap: RenderBootstrap<'a>,
    renderer: UiMeshRenderer,
    retained_layer_override: Option<bool>,
    surface_cache: render::ui::surface_cache::UiSurfaceCache,
    surface_settling: surface_settling::SurfaceSettling,
    pub(crate) app: U,
    physical_size: PhysicalSize<u32>,
    logical_size: Vec2,
    cursor_icon: Option<CursorIcon>,
    #[cfg(target_os = "macos")]
    pub(crate) scrub_cursor: Option<winit::window::CustomCursor>,
    input: InputManager,
    clear_color: Color,
    #[cfg(target_os = "macos")]
    drawable_recovery: macos_drawable_recovery::DrawableRecovery,
    last_frame_seconds: f64,
    current_frame_interval_ms: f64,
    has_uploaded_mesh: bool,
    pub(crate) animations_active: bool,
    gpu_submission_deferred: bool,
    ui_preparation_retry: ui_preparation_retry::UiPreparationRetry,
    ui_font_preparation: ui_font_preparation::UiFontPreparation,
    ui_font_previous_title: Option<String>,
    #[cfg(target_os = "macos")]
    ui_font_native_title: macos_font_fault_title::FontFaultTitle,
    viewport_preparation: HostViewportPreparation,
    #[cfg(target_arch = "wasm32")]
    deferred_surface_configuration: DeferredSurfaceConfiguration,
    uploads: Arc<UploadScheduler>,
    resource_ready_pending: bool,
    resource_upload_waiting_for_slot: bool,
    upload_completion_generation: u64,
    readback_generation: Option<u64>,
    readback_was_pending: bool,
    submitted_readbacks: Vec<std::sync::Weak<GpuReadbackSignal>>,
    #[cfg(target_arch = "wasm32")]
    resource_completion_wake_armed: Arc<AtomicBool>,
    #[cfg(not(target_arch = "wasm32"))]
    overlay_title_bar: OverlayTitleBarInteraction,
    #[cfg(target_os = "macos")]
    title_bar_zoom_guard: Option<macos_titlebar_zoom::Registration>,
    clipboard: clipboard::HostClipboard,
    pub(crate) accessibility: accessibility::HostAccessibility,
}

impl<'a, U: EuiApplication> HostState<'a, U> {
    pub(crate) async fn new(
        window: Arc<Window>,
        clear_color: Color,
        title_bar_style: WindowTitleBarStyle,
    ) -> anyhow::Result<Self> {
        Self::new_with_app(window, clear_color, title_bar_style, U::init())
            .await
            .map_err(|(error, _app)| error)
    }

    pub(crate) async fn new_with_app(
        window: Arc<Window>,
        clear_color: Color,
        title_bar_style: WindowTitleBarStyle,
        mut app: U,
    ) -> Result<Self, (anyhow::Error, U)> {
        #[cfg(not(target_arch = "wasm32"))]
        app.attach_host_window(Arc::downgrade(&window));
        #[cfg(target_arch = "wasm32")]
        let _ = title_bar_style;
        #[cfg(target_os = "macos")]
        let title_bar_zoom_guard = if title_bar_style == WindowTitleBarStyle::Overlay {
            match macos_titlebar_zoom::register(&window) {
                Ok(registration) => Some(registration),
                Err(error) => return Err((error, app)),
            }
        } else {
            None
        };
        let bootstrap = match initialize_with_optional_features(
            Arc::clone(&window),
            U::gpu_requirements(),
            U::optional_gpu_features(),
        )
        .await
        {
            Ok(bootstrap) => bootstrap,
            Err(error) => return Err((error.into(), app)),
        };
        if bootstrap
            .context
            .device_resources()
            .budget()
            .limits()
            .max_inflight_frames
            < 2
        {
            return Err((
                anyhow::anyhow!(
                    "EUI host requires at least two in-flight GPU frame slots (upload and presentation)"
                ),
                app,
            ));
        }
        #[cfg(not(target_arch = "wasm32"))]
        let gpu_completion = GpuCompletionGuard(bootstrap.context.device_resources().clone());
        let scale = window.scale_factor() as f32;
        let logical_size = Vec2::new(
            bootstrap.config.width as f32 / scale,
            bootstrap.config.height as f32 / scale,
        );
        let physical_size = PhysicalSize::new(bootstrap.config.width, bootstrap.config.height);
        #[cfg(target_arch = "wasm32")]
        let validation = bootstrap
            .context
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let mut renderer = match UiMeshRenderer::try_new_with_format(
            &bootstrap.context,
            bootstrap.config.format,
        ) {
            Ok(renderer) => renderer,
            Err(error) => return Err((error.into(), app)),
        };
        renderer.update_viewport(
            &bootstrap.context,
            logical_size.x.round() as u32,
            logical_size.y.round() as u32,
        );

        #[cfg(target_arch = "wasm32")]
        if let Some(error) = validation.pop().await {
            return Err((
                anyhow::anyhow!("UI GPU initialization failed: {error}"),
                app,
            ));
        }

        // Keep CPU atlas growth within the actual device limit before any upload.
        let font_limits = {
            let shared = app.runtime().font_atlas();
            let mut font = shared.borrow_mut();
            let mut limits = font.limits();
            limits.max_dimension = limits
                .max_dimension
                .min(bootstrap.context.caps().max_texture_dimension_2d);
            font.set_limits(limits)
        };
        if let Err(error) = font_limits {
            return Err((error.into(), app));
        }
        let image_limits = {
            let images = app.runtime().image_atlas();
            let mut images = images.borrow_mut();
            let mut limits = images.limits();
            limits.max_dimension = limits
                .max_dimension
                .min(bootstrap.context.caps().max_texture_dimension_2d);
            images.set_limits(limits)
        };
        if let Err(error) = image_limits {
            return Err((error.into(), app));
        }
        let initial_font_error = {
            let atlas = app.runtime().font_atlas();
            let error = atlas.borrow_mut().take_error();
            error
        };
        if let Some(error) = initial_font_error {
            return Err((error.into(), app));
        }
        app.runtime_mut().scene_mut().invalidate_surface_residency();
        app.invalidate_detached_ui_surface_residency();
        app.runtime_mut().set_scale_factor(scale);
        if let Err(error) = renderer
            .try_update_font_atlas(&bootstrap.context, &app.runtime().font_atlas())
            .and_then(|()| {
                renderer.try_update_image_atlas(&bootstrap.context, &app.runtime().image_atlas())
            })
        {
            return Err((error.into(), app));
        }

        let mut input = InputManager::new();
        let config = U::input_config_source()
            .map(InputConfig::from_ron_str)
            .transpose()
            .map(|config| config.unwrap_or_else(U::input_config));
        if let Err(error) = config.and_then(|config| input.apply_config(config)) {
            return Err((error.into(), app));
        }
        input.set_pointer_scale_factor(scale);
        app.runtime_mut().scene_mut().reset_clipboard_session();
        let clipboard = clipboard::HostClipboard::new(&window);
        let accessibility =
            accessibility::HostAccessibility::new(&window, U::native_accessibility_enabled());
        let uploads = match UploadScheduler::shared(bootstrap.context.device_resources()) {
            Ok(uploads) => uploads,
            Err(error) => return Err((error.into(), app)),
        };
        #[cfg(not(target_arch = "wasm32"))]
        let retained_layer_override = match std::env::var("CELL_UI_RETAINED_LAYER").ok().as_deref()
        {
            Some("0") => Some(false),
            Some("1") => Some(true),
            _ => None,
        };
        #[cfg(target_arch = "wasm32")]
        let retained_layer_override = None;
        let mut state = Self {
            input_trace: Default::default(),
            mesh_provenance: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            startup_visibility: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            _gpu_completion: gpu_completion,
            window,
            bootstrap,
            renderer,
            retained_layer_override,
            surface_cache: Default::default(),
            surface_settling: Default::default(),
            app,
            physical_size,
            logical_size,
            cursor_icon: None,
            #[cfg(target_os = "macos")]
            scrub_cursor: None,
            input,
            clear_color,
            #[cfg(target_os = "macos")]
            drawable_recovery: Default::default(),
            last_frame_seconds: frame_time_seconds(),
            current_frame_interval_ms: 0.0,
            has_uploaded_mesh: false,
            animations_active: false,
            gpu_submission_deferred: false,
            ui_preparation_retry: Default::default(),
            ui_font_preparation: Default::default(),
            ui_font_previous_title: None,
            #[cfg(target_os = "macos")]
            ui_font_native_title: Default::default(),
            viewport_preparation: HostViewportPreparation {
                target: Some(host_viewport_target(logical_size)),
                ..Default::default()
            },
            #[cfg(target_arch = "wasm32")]
            deferred_surface_configuration: Default::default(),
            upload_completion_generation: uploads.completion_generation(),
            readback_generation: None,
            readback_was_pending: false,
            submitted_readbacks: Vec::new(),
            uploads,
            resource_ready_pending: false,
            resource_upload_waiting_for_slot: false,
            #[cfg(target_arch = "wasm32")]
            resource_completion_wake_armed: Arc::new(AtomicBool::new(false)),
            #[cfg(not(target_arch = "wasm32"))]
            overlay_title_bar: OverlayTitleBarInteraction::new(title_bar_style),
            #[cfg(target_os = "macos")]
            title_bar_zoom_guard,
            clipboard,
            accessibility,
        };
        state.update_ui(&InputFrame::default());
        Ok(state)
    }

    /// Called only inside the installed desktop event handler, after AX and the
    /// host waker attach. Repeated Resumed events never reactivate the window.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn publish_startup_visibility(&mut self) -> Option<bool> {
        let window = &self.window;
        let focused = self.startup_visibility.publish(
            || {
                #[cfg(target_os = "macos")]
                window.set_visible(true);
            },
            || window.has_focus(),
            &mut self.input,
        );
        if let Some(focused) = focused {
            log::debug!(target: "cell_host_trace", "window={:?} startup handler_ready=true visible={:?} actual_focus={} input_focus={:?} mono_ms={:.3}", window.id(), window.is_visible(), focused, self.input.observed_window_focus(), frame_time_seconds() * 1000.0);
            window.request_redraw();
        }
        focused
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn into_app(self) -> U {
        self.app
    }

    pub(crate) fn collect_input(&mut self, event: &WindowEvent) {
        let before = self.input.pending_ui_event_count();
        self.route_pending_accessibility();
        self.clipboard.collect_commands(&mut self.input);
        self.clipboard.observe_input(event);
        self.accessibility.observe_input(event);
        #[cfg(not(target_arch = "wasm32"))]
        if self.handle_overlay_title_bar_event(event) {
            return;
        }
        self.input.handle_window_event(event);
        if input_trace::InputTrace::enabled()
            && let Some(kind) = input_trace::kind(event)
        {
            self.input_trace.received(
                kind,
                frame_time_seconds() * 1000.0,
                before,
                self.input.pending_ui_event_count(),
                self.window.has_focus(),
            );
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn handle_overlay_title_bar_event(&mut self, event: &WindowEvent) -> bool {
        if !self.overlay_title_bar.enabled {
            return false;
        }
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let scale = self.window.scale_factor() as f32;
                self.overlay_title_bar.cursor_position = Some(Vec2::new(
                    position.x as f32 / scale,
                    position.y as f32 / scale,
                ));
                false
            }
            WindowEvent::CursorLeft { .. } => {
                self.overlay_title_bar.cursor_position = None;
                false
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                let Some(position) = self.overlay_title_bar.cursor_position else {
                    return false;
                };
                let hit = self.app.window_chrome_hit_test(position, self.logical_size);
                let drag_region = hit == WindowChromeHitTest::DragRegion;
                match self
                    .overlay_title_bar
                    .register_click(position, Instant::now(), drag_region)
                {
                    Some(OverlayTitleBarAction::BeginDrag) => {
                        if let Err(error) = self.window.drag_window() {
                            log::warn!("failed to begin native window drag: {error}");
                        }
                        true
                    }
                    Some(OverlayTitleBarAction::ToggleMaximize) => {
                        #[cfg(target_os = "macos")]
                        let _explicit_zoom = self
                            .title_bar_zoom_guard
                            .as_ref()
                            .map(macos_titlebar_zoom::Registration::allow_explicit_zoom);
                        self.window.set_maximized(!self.window.is_maximized());
                        true
                    }
                    None => false,
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } if self.overlay_title_bar.consume_left_release => {
                self.overlay_title_bar.consume_left_release = false;
                true
            }
            _ => false,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn request_native_input_redraw(&mut self, event: &WindowEvent) {
        if !window_event_needs_ui_frame(event) {
            return;
        }
        #[cfg(target_os = "macos")]
        {
            if matches!(event, WindowEvent::CursorMoved { .. })
                && self.drawable_recovery.defer_cursor_move(Instant::now())
            {
                return;
            }
            self.drawable_recovery.reset();
        }
        self.window.request_redraw();
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn begin_native_redraw(&mut self) {
        #[cfg(target_os = "macos")]
        self.drawable_recovery.reset();
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn service_native_cursor_redraw(&mut self, _active: bool) -> ControlFlow {
        #[cfg(target_os = "macos")]
        match self.drawable_recovery.service(_active, Instant::now()) {
            macos_drawable_recovery::CursorWake::WaitUntil(deadline) => {
                return ControlFlow::WaitUntil(deadline);
            }
            macos_drawable_recovery::CursorWake::Redraw => self.window.request_redraw(),
            macos_drawable_recovery::CursorWake::Idle => {}
        }
        ControlFlow::Wait
    }

    pub(crate) fn reset_frame_clock(&mut self) {
        self.last_frame_seconds = frame_time_seconds();
    }

    pub(crate) fn advance_frame(&mut self) {
        log::debug!(target: "cell_host_trace", "window={:?} advance_frame pending_input={}", self.window.id(), self.input.pending_ui_event_count());
        let now = frame_time_seconds();
        let delta = (now - self.last_frame_seconds).max(0.0) as f32;
        self.last_frame_seconds = now;
        self.current_frame_interval_ms = f64::from(delta) * 1_000.0;
        self.route_pending_accessibility();
        self.clipboard.collect_commands(&mut self.input);
        let mut input = self.input.next_frame_with_delta(delta);
        self.input_trace.begin(input.ui_mut());
        let _trace_scope = eui::input_diagnostics::scoped_batch(input.ui().diagnostic_batch());
        self.input_trace.log_received(
            self.window.id(),
            input.ui().events().len(),
            frame_time_seconds() * 1000.0,
        );
        self.update_ui(&input);
    }

    fn route_pending_accessibility(&mut self) {
        if self.ui_font_preparation.error().is_some() {
            drop(self.accessibility.take_actions());
            return;
        }
        let requests = self.accessibility.take_actions();
        let position = self.input.pending_ui_event_count();
        for request in requests.iter().take(if input_trace::InputTrace::enabled() {
            64
        } else {
            0
        }) {
            self.input_trace.received(
                "accessibility",
                frame_time_seconds() * 1000.0,
                position,
                position,
                self.window.has_focus(),
            );
            log::debug!(target: "cell_host_trace", "window={:?} AX received target={:?} kind={:?} at_input={} actual_focus={} mono_ms={:.3}", self.window.id(), request.target, request.action.kind(), position, self.window.has_focus(), frame_time_seconds() * 1000.0);
        }
        route_accessibility_actions(&mut self.app, requests, position);
    }

    fn update_ui(&mut self, input: &InputFrame) {
        if self.ui_font_preparation.error().is_some() {
            ui_font_preparation::forward_actual_focus(
                &mut self.app,
                Some(input.ui()),
                self.input.observed_window_focus(),
            );
            self.input.retire_content_input();
            for completion in self.clipboard.take_completions() {
                self.app.complete_clipboard(completion);
            }
            self.try_font_recovery();
            return;
        }
        if let Some(error) = self.take_font_error(Some(input)) {
            self.reject_font_candidate(error);
            return;
        }
        for completion in self.clipboard.take_completions() {
            self.app.complete_clipboard(completion);
        }
        self.app.process_input(input, self.logical_size);
        if let Some(text) = self.app.take_clipboard_text() {
            let request = self
                .app
                .runtime_mut()
                .scene_mut()
                .request_clipboard_copy(text);
            self.clipboard.execute(request, &self.window);
        }

        let ui_started = log::log_enabled!(target: "cell_host_trace", log::Level::Debug)
            .then(frame_time_seconds);
        if self.app.ui_debug_mode() != UiDebugMode::Normal {
            self.app
                .runtime_mut()
                .scene_mut()
                .invalidate_surface_residency();
        }
        let frame = self.app.update(input.ui(), self.logical_size);
        if let Some(error) = self.take_font_error(Some(input)) {
            self.reject_font_candidate(error);
            return;
        }
        if input_trace::InputTrace::enabled()
            && (!input.ui().events().is_empty() || !frame.actions.is_empty())
        {
            eui::input_diagnostics::emit(
                "app_result",
                format_args!(
                    "window={:?} mono_ms={:.3} actual_focus={} input_focus={:?} actions={} ui_events={} mesh_changed={}",
                    self.window.id(),
                    frame_time_seconds() * 1000.0,
                    self.window.has_focus(),
                    self.input.observed_window_focus(),
                    frame.actions.len(),
                    frame.ui_events.len(),
                    frame.mesh_changed
                ),
            );
            for action in frame.actions.iter().take(64) {
                eui::input_diagnostics::emit(
                    "ui_action",
                    format_args!(
                        "window={:?} source={:?} kind={:?} sensitive={}",
                        self.window.id(),
                        action.source,
                        action.kind,
                        action.sensitive
                    ),
                );
            }
        }
        let ui_timings = frame.timings;
        for report in &frame.clipboard_reports {
            if matches!(
                report.status,
                eui::ClipboardStatus::Failed(_) | eui::ClipboardStatus::Rejected(_)
            ) {
                log::warn!(
                    "clipboard {:?} {:?}: {:?}",
                    report.id,
                    report.operation,
                    report.status
                );
            }
        }
        let cursor = frame.cursor_icon;
        let ime = frame.ime_position;
        let requests = frame.clipboard_requests.clone();
        let animations_active = frame.animations_active;
        let output = self.app.process_frame(frame, self.logical_size);
        if let Some(error) = self.take_font_error(Some(input)) {
            self.reject_font_candidate(error);
            return;
        }
        // Requests already accepted by this coherent CPU frame retain their
        // one-shot completion path even if subsequent GPU admission is Busy.
        for request in requests {
            self.clipboard.execute(request, &self.window);
        }
        #[cfg(target_os = "macos")]
        if let Some(guard) = &self.title_bar_zoom_guard {
            guard.update_regions(
                self.app
                    .window_chrome_interactive_regions(self.logical_size),
            );
        }
        log::debug!(target: "cell_host_trace", "window={:?} update_ui input_events={} mesh_changed={} vertices={} indices={} glyphs={} ui_ms={:.3} layout_passes={} base_mesh_reused={} layout_ms={:.3} interaction_ms={:.3} mesh_ms={:.3}",
            self.window.id(), input.ui().events().len(), output.mesh_changed,
            output.mesh.vertices.len(), output.mesh.indices.len(), output.mesh.glyphs.len(),
            ui_started.map_or(0., |start| (frame_time_seconds() - start).max(0.) * 1000.),
            ui_timings.layout_passes, ui_timings.base_mesh_reused,
            ui_timings.layout.as_secs_f64() * 1000., ui_timings.interaction.as_secs_f64() * 1000.,
            ui_timings.mesh.as_secs_f64() * 1000.);

        // `process_frame` may mutate widgets after `frame.animations_active`
        // was sampled (for example, a command opening a Drawer). Re-read the
        // retained scene before putting a dirty-only host to sleep.
        self.animations_active = animations_active
            || self.clipboard.has_completions()
            || self.accessibility.needs_frame()
            || self.app.runtime().needs_frame()
            || self.app.needs_continuous_redraw();
        self.renderer.begin_frame();

        self.mesh_provenance
            .observe_cpu(output.mesh_changed, self.input_trace.batch);
        let mesh = (output.mesh_changed || !self.has_uploaded_mesh).then_some(output.mesh.as_ref());
        let had_pending_frames = self
            .bootstrap
            .context
            .device_resources()
            .has_pending_frames();
        match self.renderer.prepare_frame(
            &self.bootstrap.context,
            &self.app.runtime().font_atlas(),
            &self.app.runtime().image_atlas(),
            mesh,
        ) {
            Ok(()) => {
                self.has_uploaded_mesh = true;
                if mesh.is_some() {
                    // Retries preserve the batch that actually produced this CPU mesh.
                    self.mesh_provenance.preparation_succeeded();
                }
                self.ui_preparation_retry.prepared();
                if let Some(cursor) = cursor {
                    self.apply_cursor(cursor);
                }
                self.clipboard.publish(self.app.clipboard_context());
                let app = &self.app;
                self.accessibility.publish(
                    accessibility_changed(app.accessibility_update_hint(), output.mesh_changed),
                    || app.accessibility_tree(),
                );
                self.apply_ime(ime);
            }
            Err(error) => {
                // Retain the previous coherent atlas/mesh frame. The next UI evaluation retries
                // even if its author-independent paint mesh has not changed again.
                self.has_uploaded_mesh = false;
                self.ui_preparation_retry
                    .rejected(error, had_pending_frames);
                if cfg!(target_arch = "wasm32")
                    && matches!(
                        error,
                        render::core::resource_budget::ResourceBudgetError::LimitExceeded(
                            "submitted frame count exceeded"
                        )
                    )
                {
                    log::debug!("UI GPU preparation deferred: {error}");
                } else {
                    log::warn!("UI GPU preparation deferred: {error}");
                }
            }
        }
        log::debug!(target: "cell_host_trace", "window={:?} uploaded mesh_bytes={} atlas_bytes={}", self.window.id(), self.renderer.current_frame_stats(false).mesh_upload_bytes, self.renderer.current_frame_stats(false).atlas_upload_bytes);
    }

    fn take_font_error(&mut self, input: Option<&InputFrame>) -> Option<eui::FontLoadError> {
        ui_font_preparation::take_font_error(
            &mut self.app,
            input.map(InputFrame::ui),
            self.input.observed_window_focus(),
        )
    }

    fn reject_font_candidate(&mut self, error: eui::FontLoadError) {
        let first = self.ui_font_preparation.reject(error);
        self.input.retire_content_input();
        self.app.runtime_mut().retire_display_input();
        self.clipboard.publish(None);
        self.accessibility.publish(true, || None);
        drop(self.accessibility.take_actions());
        self.apply_ime(None);
        self.animations_active = false;
        self.ui_preparation_retry.prepared();
        if first {
            self.ui_font_previous_title = Some(self.window.title());
            self.window.set_title(&format!("UI 字体准备失败：{error}"));
            #[cfg(target_os = "macos")]
            if let Err(chrome_error) = self.ui_font_native_title.reveal(&self.window) {
                log::error!("font failure native title could not be revealed: {chrome_error}");
            }
            log::error!("UI candidate rejected; content input suspended: {error}");
            #[cfg(target_arch = "wasm32")]
            web::set_startup_status(&format!("UI 字体准备失败：{error}"));
            self.app.ui_preparation_failed(error);
            // One possible explicit application cleanup frame. No unchanged-content retry.
            self.window.request_redraw();
        }
    }

    fn try_font_recovery(&mut self) {
        if !self.ui_font_preparation.begin_recovery() {
            return;
        }
        let Some(output) = self.app.ui_preparation_recovery_frame(self.logical_size) else {
            return;
        };
        if let Some(error) = self.take_font_error(None) {
            self.reject_font_candidate(error);
            return;
        }
        self.renderer.begin_frame();
        match self.renderer.prepare_frame(
            &self.bootstrap.context,
            &self.app.runtime().font_atlas(),
            &self.app.runtime().image_atlas(),
            Some(output.mesh.as_ref()),
        ) {
            Ok(()) => {
                self.has_uploaded_mesh = true;
                self.mesh_provenance.observe_cpu(true, None);
                self.mesh_provenance.preparation_succeeded();
                self.ui_font_preparation.replacement_prepared();
            }
            Err(error) => {
                // This is not an ordinary content retry: input remains suspended.
                log::error!("UI failure status frame could not be prepared: {error}");
            }
        }
    }

    fn complete_font_recovery(&mut self) {
        if self.ui_font_preparation.error().is_none() {
            return;
        }
        if !self.ui_font_preparation.recovered() {
            return;
        }
        self.input.retire_content_input();
        self.clipboard.publish(self.app.clipboard_context());
        if let Some(title) = self.ui_font_previous_title.take() {
            self.window.set_title(&title);
        }
        #[cfg(target_os = "macos")]
        if let Err(error) = self
            .ui_font_native_title
            .restore_after_recovery(&self.window)
        {
            log::error!("recovered UI native title chrome could not be restored: {error}");
        }
        let app = &self.app;
        self.accessibility
            .publish(true, || app.accessibility_tree());
        #[cfg(target_arch = "wasm32")]
        web::clear_startup_status();
    }

    fn apply_cursor(&mut self, cursor: CursorIcon) {
        if self.cursor_icon == Some(cursor) {
            return;
        }
        self.cursor_icon = Some(cursor);
        self.window.set_cursor_visible(cursor != CursorIcon::Hidden);
        #[cfg(target_os = "macos")]
        if cursor == CursorIcon::HorizontalScrub
            && let Some(custom) = &self.scrub_cursor
        {
            self.window.set_cursor(custom.clone());
            return;
        }
        self.window.set_cursor(map_cursor(cursor));
    }

    fn apply_ime(&self, position: Option<Vec2>) {
        if let Some(position) = position {
            self.window.set_ime_allowed(true);
            self.window.set_ime_cursor_area(
                LogicalPosition::new(position.x as f64, position.y as f64),
                LogicalSize::new(1.0, 24.0),
            );
        } else {
            self.window.set_ime_allowed(false);
        }
    }

    pub(crate) fn resize(&mut self, size: PhysicalSize<u32>) {
        self.resize_with_configuration(size, false);
    }

    fn resize_with_configuration(&mut self, size: PhysicalSize<u32>, force: bool) {
        if size.width == 0 || size.height == 0 {
            #[cfg(target_arch = "wasm32")]
            self.deferred_surface_configuration
                .request(self.physical_size, size, false);
            self.app.gpu_surface_unavailable();
            return;
        }
        let current = PhysicalSize::new(self.bootstrap.config.width, self.bootstrap.config.height);
        // WebGPU resets the canvas drawing buffer even for equal width/height
        // assignments. Duplicate Resize notifications need logical/DPR sync,
        // but must not clear a surface that already has the requested extent.
        #[cfg(not(target_arch = "wasm32"))]
        if surface_resize_requires_configuration(current, size, force) {
            resize_surface(&mut self.bootstrap, size);
        }
        #[cfg(target_arch = "wasm32")]
        self.deferred_surface_configuration
            .request(current, size, force);
        self.physical_size = size;
        let scale = self.window.scale_factor() as f32;
        self.logical_size = Vec2::new(size.width as f32 / scale, size.height as f32 / scale);
        self.input.set_pointer_scale_factor(scale);
        self.app.runtime_mut().set_scale_factor(scale);
        self.viewport_preparation
            .request(host_viewport_target(self.logical_size));
        if let Err(error) = self
            .viewport_preparation
            .prepare(&self.bootstrap.context, &mut self.renderer)
        {
            log::debug!(target: "cell_host_trace", "window={:?} viewport preparation deferred: {error}", self.window.id());
        }
        #[cfg(target_arch = "wasm32")]
        self.arm_resource_completion_wake();
    }

    pub(crate) fn reconfigure_surface(&mut self) {
        // Lost/Outdated surfaces require real reconfiguration even at the same extent.
        self.resize_with_configuration(self.physical_size, true);
    }

    /// Polls outside DeviceResources' allocation gate. In particular, a paused/occluded host
    /// must retire upload submissions without encoding another frame to do so.
    #[cfg(not(target_arch = "wasm32"))]
    fn poll_gpu_completions(&mut self, drawing_allowed: bool) -> bool {
        let resources = self.bootstrap.context.device_resources();
        if (resources.has_pending_frames() || self.submitted_readback_pending())
            && let Err(error) = resources.device().poll(wgpu::PollType::Poll)
        {
            log::error!("GPU completion poll failed: {error}");
        }
        self.collect_resource_completions(drawing_allowed);
        self.retry_deferred_gpu_frame(drawing_allowed);
        self.bootstrap
            .context
            .device_resources()
            .has_pending_frames()
            || self.submitted_readback_pending()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn poll_and_schedule_native_frame(&mut self, scheduler: &mut FrameScheduler) -> ControlFlow {
        let pending = self.poll_gpu_completions(scheduler.is_active());
        // 等待在途提交回收时，让完成轮询唤醒窗口，避免 Max 模式空转重绘。
        if !self.gpu_submission_deferred {
            scheduler.request_redraw_if_due(&self.window);
        }
        native_frame_control_flow(
            scheduler,
            self.gpu_submission_deferred,
            pending,
            Instant::now(),
        )
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn log_native_gpu_submission_error(
        &self,
        error: render::core::resource_budget::ResourceBudgetError,
    ) {
        if self.gpu_submission_deferred {
            log::debug!("GPU frame submission deferred: {error}");
        } else {
            log::error!("GPU frame submission rejected: {error}");
        }
    }

    fn submitted_readback_pending(&self) -> bool {
        if !self
            .bootstrap
            .context
            .device_resources()
            .budget()
            .is_valid()
        {
            return false;
        }
        let demand = self.app.gpu_frame_demand();
        self.submitted_readbacks
            .iter()
            .filter_map(std::sync::Weak::upgrade)
            .any(|signal| !signal.is_complete())
            || readback_generation_submitted(self.readback_generation, demand)
    }

    fn drain_retired_images(&mut self) {
        // Completion polling also reaches this method without rendering. Leave
        // the application's retirement queue intact while its replacement UI
        // is unprepared: the old presented mesh can still reference these IDs.
        // A terminal font failure suspends composition and permits cleanup.
        if !self.has_uploaded_mesh && self.ui_font_preparation.can_render() {
            return;
        }
        let before = log::log_enabled!(target: "cell_load_metrics", log::Level::Debug)
            .then(|| self.renderer.external_images().stats());
        drain_external_image_retirements(&mut self.app, self.renderer.external_images_mut());
        if let Some(before) = before
            && log::log_enabled!(target: "cell_load_metrics", log::Level::Debug)
        {
            let after = self.renderer.external_images().stats();
            if before != after {
                let usage = self
                    .bootstrap
                    .context
                    .device_resources()
                    .budget()
                    .usage_summary();
                log::debug!(target: "cell_load_metrics",
                    "event=external_retired window={:?} registered_images_before={} registered_bytes_before={} registered_images_after={} registered_bytes_after={} device_physical_declared_bytes={} submitted_frames={} inflight_physical_bytes=unrecorded scope=registry_and_device_ledger_not_rss",
                    self.window.id(), before.images, before.bytes, after.images, after.bytes, usage.physical_bytes, usage.submitted_frames);
            }
        }
    }

    fn collect_resource_completions(&mut self, drawing_allowed: bool) {
        self.drain_retired_images();
        let receipts_changed = self.app.retire_gpu_receipts();
        let completed = self
            .uploads
            .collect_completed()
            .saturating_add(self.uploads.collect_unused());
        let readback_pending = self.submitted_readback_pending();
        let readback_finished = self.readback_was_pending && !readback_pending;
        self.readback_was_pending = readback_pending;
        self.submitted_readbacks
            .retain(|signal| signal.upgrade().is_some_and(|signal| !signal.is_complete()));
        let generation = self.uploads.completion_generation();
        let completion_changed = generation != self.upload_completion_generation;
        self.upload_completion_generation = generation;
        let domain = self.bootstrap.context.device_resources();
        let queued = self.uploads.work_status().queued_jobs > 0;
        let admission_ready = self.resource_upload_waiting_for_slot
            && queued
            && host_has_upload_and_present_slots(
                domain.budget().stats().submitted_frames,
                domain.budget().limits().max_inflight_frames,
            )
            && self
                .uploads
                .can_pump(self.app.gpu_frame_resource_limits().upload_bytes);
        if !queued || !domain.budget().is_valid() || (admission_ready && drawing_allowed) {
            self.resource_upload_waiting_for_slot = false;
        }
        if resource_completion_redraw(
            drawing_allowed,
            completed > 0
                || completion_changed
                || admission_ready
                || readback_finished
                || receipts_changed,
            &mut self.resource_ready_pending,
        ) {
            self.window.request_redraw();
        }
        // A second batch may have been submitted while the first callback was armed. Keep
        // retirement waking even when an occluded window does not encode another frame.
        #[cfg(target_arch = "wasm32")]
        self.arm_resource_completion_wake();
    }

    #[cfg(target_arch = "wasm32")]
    fn arm_resource_completion_wake(&self) {
        if !self
            .bootstrap
            .context
            .device_resources()
            .budget()
            .is_valid()
        {
            return;
        }
        let needs_completion = self.uploads.work_status().inflight_batches > 0
            || ((self.ui_preparation_retry.pending() || self.viewport_preparation.pending())
                && self
                    .bootstrap
                    .context
                    .device_resources()
                    .has_pending_frames())
            || ((self.resource_upload_waiting_for_slot || self.gpu_submission_deferred)
                && self
                    .bootstrap
                    .context
                    .device_resources()
                    .has_pending_frames());
        if !needs_completion
            || self
                .resource_completion_wake_armed
                .swap(true, Ordering::AcqRel)
        {
            return;
        }
        let armed = self.resource_completion_wake_armed.clone();
        let window = Arc::downgrade(&self.window);
        // Only portable tokens and a weak window cross the callback. UploadScheduler retains
        // local WebGPU objects until collect_completed runs again on the host thread.
        self.bootstrap
            .context
            .queue()
            .on_submitted_work_done(move || {
                armed.store(false, Ordering::Release);
                if let Some(window) = window.upgrade() {
                    window.request_redraw();
                }
            });
    }

    fn retry_deferred_gpu_frame(&mut self, drawing_allowed: bool) {
        let resources = self.bootstrap.context.device_resources();
        let budget_valid = resources.budget().is_valid();
        let frames_pending = resources.has_pending_frames();
        let ui_ready =
            self.ui_preparation_retry
                .take_ready(drawing_allowed, budget_valid, frames_pending);
        let viewport_ready =
            self.viewport_preparation
                .take_ready(drawing_allowed, budget_valid, frames_pending);
        if !budget_valid {
            self.gpu_submission_deferred = false;
        } else if drawing_allowed
            && !frames_pending
            && (self.gpu_submission_deferred || ui_ready || viewport_ready)
        {
            // This is the one frame that was rejected, not a redraw for every pending fence.
            self.gpu_submission_deferred = false;
            self.window.request_redraw();
        }
    }

    fn defer_gpu_submission(&mut self, error: render::core::resource_budget::ResourceBudgetError) {
        let domain = self.bootstrap.context.device_resources();
        self.gpu_submission_deferred =
            host_submission_backpressure(error, domain.has_pending_frames());
        if self.gpu_submission_deferred {
            self.surface_cache.record_submission_deferred();
        }
        #[cfg(target_arch = "wasm32")]
        self.arm_resource_completion_wake();
    }

    pub(crate) fn render(&mut self) -> Result<HostFrameStats, HostRenderError> {
        let result = self.encode_and_present();
        if result.is_err() {
            // No-op if a Web frame submitted its offscreen work before reporting surface loss.
            self.surface_cache.finish_frame(&mut self.renderer, false);
            self.renderer.finish_retained_layer_frame(false);
        }
        result
    }

    fn encode_and_present(&mut self) -> Result<HostFrameStats, HostRenderError> {
        let timing = cfg!(not(target_arch = "wasm32"))
            && log::log_enabled!(target: "cell_host_gpu_timing", log::Level::Debug);
        let timestamp = || if timing { frame_time_seconds() } else { 0.0 };
        let started = timestamp();

        if !self.ui_font_preparation.can_render() {
            // Font failure suspends composition entirely, so retired application
            // images no longer need to be retained for another old-UI frame.
            self.drain_retired_images();
            return Err(HostRenderError::Font);
        }
        self.gpu_submission_deferred = false;
        self.resource_ready_pending = false;
        if let Err(error) =
            host_ui_frame_admission(self.has_uploaded_mesh, self.renderer.resource_error())
        {
            // CPU paint can switch a Blueprint from a baked GPU layer to CPU
            // nodes during a drag. If that outer mesh was not prepared, running
            // its producers would rewrite the old mesh's external images with
            // the new layer plan (missing or double-painted nodes). Keep the
            // last presented surface and its registry unchanged until the
            // existing preparation retry admits a complete replacement.
            self.defer_gpu_submission(error);
            return Err(HostRenderError::Resources(error));
        }
        // Consume view retirements only with their matching prepared UI mesh.
        self.drain_retired_images();
        if let Some(error) = host_submission_admission(self.bootstrap.context.device_resources()) {
            // Do not enter producers (including newly opened offscreen UI views) while the
            // domain is already full. Keep the rejected frame and retry after real retirement.
            self.defer_gpu_submission(error);
            return Err(HostRenderError::Resources(error));
        }
        let producer_completion_generation = self.uploads.completion_generation();
        let mut resource_budget = FrameResourceBudget::new(self.app.gpu_frame_resource_limits());
        let queued_at_frame_start = self.uploads.work_status().queued_jobs > 0;
        if queued_at_frame_start && resource_budget.limits().upload_bytes >= 4 {
            resource_budget
                .protect_scheduler_upload((resource_budget.limits().upload_bytes / 2).max(4))
                .expect("host scheduler share never exceeds the configured allowance");
        }
        // Retry the retained screen uniform before producers or UI composition.
        // This may itself submit one upload; the subsequent capacity preflight
        // still protects producers from constructing an unsubmitable batch.
        if let Err(error) = self
            .viewport_preparation
            .prepare(&self.bootstrap.context, &mut self.renderer)
        {
            self.defer_gpu_submission(error);
            return Err(HostRenderError::Resources(error));
        }
        {
            let context = &self.bootstrap.context;
            // UI preparation can fill the tracked slots before this render call.
            // A producer's encoded completion guard is terminally abandoned if the
            // Host later discards that encoder. Defer before invoking any producer;
            // new_frame() only creates pins and does not admit a submission slot.
            if let Err(error) = host_surface_frame_admission(context.device_resources().budget()) {
                self.defer_gpu_submission(error);
                log::debug!(target: "cell_host_trace", "window={:?} producer frame deferred before encode: {error}", self.window.id());
                return Err(HostRenderError::Resources(error));
            }
        }
        // Debug GPU representation is created only at a real admitted render demand. The
        // viewport above is coherent; a failure never encodes the requested mode as success.
        // Creation uses mapped initial uniforms and adds no submission of its own.
        if let Err(error) = self.renderer.try_set_debug_mode(self.app.ui_debug_mode()) {
            self.defer_gpu_submission(error);
            log::debug!(target: "cell_host_trace", "window={:?} UI debug preparation rejected: {error}", self.window.id());
            return Err(HostRenderError::Resources(error));
        }
        #[cfg(target_os = "macos")]
        let metal_acquire_start =
            (self.bootstrap.adapter_info.backend == wgpu::Backend::Metal).then(Instant::now);
        let before_acquire = timestamp();
        let context = &self.bootstrap.context;
        #[cfg(not(target_arch = "wasm32"))]
        let output = match context
            .surface()
            .expect("EUI host requires a surface")
            .get_current_texture()
        {
            CurrentSurfaceTexture::Success(texture)
            | CurrentSurfaceTexture::Suboptimal(texture) => texture,
            error => {
                self.app.gpu_surface_unavailable();
                return Err(HostRenderError::Surface(error));
            }
        };
        let after_acquire = timestamp();
        #[cfg(target_os = "macos")]
        let metal_acquire_duration = metal_acquire_start.map(|start| start.elapsed());
        let mut encoder =
            context
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("eui.host.frame.encoder"),
                });
        let mut pins = context
            .device_resources()
            .new_frame()
            .map_err(HostRenderError::Resources)?;
        self.app.encode_gpu_frame(&mut UiGpuFrame {
            context,
            encoder: &mut encoder,
            pins: &mut pins,
            images: self.renderer.external_images_mut(),
            resources: &mut resource_budget,
            logical_size: self.logical_size,
            physical_size: (self.physical_size.width, self.physical_size.height),
            scale_factor: self.window.scale_factor() as f32,
        });
        // The current main mesh uses direct paint until an earlier submission has
        // produced the matching pixels. Failure here can therefore keep drawing it.
        let scene = self.app.runtime().scene();
        if log::log_enabled!(target: "cell_ui_surface", log::Level::Debug) {
            for fallback in scene.surface_fallbacks() {
                log::debug!(target: "cell_ui_surface", "direct owner={:?} reason={:?}", fallback.owner, fallback.reason);
            }
        }
        let mut plans = scene.surface_plans().to_vec();
        self.app.gpu_ui_surface_plans(&mut plans);
        let graph = surface_graph::SurfaceGraph::build(&plans);
        let visible = graph
            .order
            .iter()
            .map(|index| plans[*index].image)
            .collect::<std::collections::HashSet<_>>();
        self.surface_cache
            .retain_surfaces(&mut self.renderer, |id| visible.contains(&id));
        self.surface_settling.retain(|id| visible.contains(&id));
        if !plans.is_empty() {
            // Optional surfaces cannot consume pin slots needed by the window itself.
            self.renderer
                .pin_frame(&mut pins)
                .map_err(HostRenderError::Resources)?;
        }
        let mut surface_receipts = Vec::new();
        let mut lost_sampled_surface = false;
        for index in graph.rejected {
            let plan = &plans[index];
            log::debug!(target: "cell_ui_surface",
                "direct owner={:?} generation={} reason=invalid_dependency_graph", plan.owner, plan.generation);
            self.surface_cache.record_graph_rejection();
            if plan.sampled {
                let changed = self.app.runtime_mut().scene_mut().set_surface_ready(
                    plan.image,
                    plan.generation,
                    false,
                );
                let detached_changed =
                    self.app
                        .gpu_ui_surface_ready(plan.image, plan.generation, false);
                self.animations_active |= changed || detached_changed;
                lost_sampled_surface |= changed;
            }
        }
        let mut encoded_surface = false;
        let mut frame_pixel_deferred = false;
        for index in graph.order {
            let plan = &plans[index];
            log::debug!(target: "cell_ui_surface",
                "plan owner={:?} sampled={} generation={} dependencies={}", plan.owner, plan.sampled,
                plan.generation, plan.dependencies.len());
            if self.surface_settling.changing(plan.image, plan.generation)
                && !plan.sampled
                && !graph.required.contains(&plan.image)
            {
                self.animations_active = true;
                continue;
            }
            use render::ui::surface_cache::{UiSurfaceError, UiSurfaceOutcome};
            match self.surface_cache.prepare_surface(
                context,
                &mut self.renderer,
                &mut encoder,
                &mut pins,
                &mut resource_budget,
                plan.into(),
            ) {
                Ok(outcome) => {
                    encoded_surface |= outcome == UiSurfaceOutcome::Encoded;
                    if outcome == UiSurfaceOutcome::Reused {
                        log::debug!(target: "cell_ui_surface",
                            "reused owner={:?} generation={}", plan.owner, plan.generation);
                    }
                    if outcome == UiSurfaceOutcome::Encoded || !plan.sampled {
                        surface_receipts.push((index, outcome));
                    }
                }
                Err(error) => {
                    frame_pixel_deferred |= matches!(error, UiSurfaceError::FramePixels);
                    log::debug!(target: "cell_ui_surface",
                        "direct owner={:?} generation={} reason={error:?}", plan.owner, plan.generation);
                    if plan.sampled
                        && self
                            .surface_cache
                            .frame_output(
                                self.renderer.surface_targets(),
                                plan.image,
                                plan.generation,
                            )
                            .is_none()
                    {
                        // Keep the previous presented window until its CPU mesh can
                        // fall back to direct paint against this device.
                        let changed = self.app.runtime_mut().scene_mut().set_surface_ready(
                            plan.image,
                            plan.generation,
                            false,
                        );
                        let detached_changed =
                            self.app
                                .gpu_ui_surface_ready(plan.image, plan.generation, false);
                        self.animations_active |= changed || detached_changed;
                        lost_sampled_surface |= changed;
                    }
                }
            }
        }
        self.animations_active |= frame_pixel_deferred && encoded_surface;
        if lost_sampled_surface {
            self.window.request_redraw();
            return Err(HostRenderError::SurfaceRepaint);
        }
        let (external_images, surface_targets) =
            self.renderer.external_images_and_surface_targets();
        self.app
            .encode_gpu_frame_after_ui_surfaces(&mut UiSurfaceGpuFrame {
                frame: UiGpuFrame {
                    context,
                    encoder: &mut encoder,
                    pins: &mut pins,
                    images: external_images,
                    resources: &mut resource_budget,
                    logical_size: self.logical_size,
                    physical_size: (self.physical_size.width, self.physical_size.height),
                    scale_factor: self.window.scale_factor() as f32,
                },
                surfaces: &self.surface_cache,
                surface_targets,
            });
        if let render::core::frame_resources::RendererPreparationOutcome::Deferred(error) =
            resource_budget.renderer_preparation_outcome()
        {
            // The producer captured real pending submissions at rejection. Do not
            // resample here: their callbacks may already have retired those frames.
            // A successful old UI submission must not consume this recovery demand.
            self.ui_preparation_retry.rejected(error, true);
        }
        // Exactly one device scheduler pump after all visible producers consumed their shared
        // CPU allowance and reserved private uploads. Ready resources publish on a later encode.
        // Preserve readiness even if the subsequent pump itself is refused admission.
        let completed_before_pump = self.uploads.collect_completed();
        let available_cap = resource_budget.begin_upload_pump().map_err(|_| {
            HostRenderError::Resources(
                render::core::resource_budget::ResourceBudgetError::LimitExceeded(
                    "host upload pump already consumed",
                ),
            )
        })?;
        let queued_before_pump = self.uploads.work_status().queued_jobs > 0;
        self.resource_upload_waiting_for_slot = queued_before_pump
            && available_cap >= 4
            && !host_has_upload_and_present_slots(
                context.device_resources().budget().stats().submitted_frames,
                context
                    .device_resources()
                    .budget()
                    .limits()
                    .max_inflight_frames,
            );
        let cap = if self.resource_upload_waiting_for_slot {
            0
        } else {
            available_cap
        };
        let report = match self.uploads.pump(cap) {
            Ok(report) => report,
            Err(error) => {
                log::warn!("shared GPU uploads deferred: {error}");
                render::core::upload_scheduler::UploadPumpReport {
                    blocked: Some(error),
                    ..Default::default()
                }
            }
        };
        resource_budget
            .finish_upload_pump(
                report.staging_bytes,
                report.payload_bytes,
                report.blocked.is_some() || (queued_before_pump && cap == 0),
            )
            .map_err(|_| {
                HostRenderError::Resources(
                    render::core::resource_budget::ResourceBudgetError::LimitExceeded(
                        "invalid shared upload accounting",
                    ),
                )
            })?;
        let queued_after_pump = self.uploads.work_status().queued_jobs > 0;
        let queued_can_advance = queued_after_pump
            && host_has_upload_and_present_slots(
                context.device_resources().budget().stats().submitted_frames,
                context
                    .device_resources()
                    .budget()
                    .limits()
                    .max_inflight_frames,
            )
            && self.uploads.can_pump(resource_budget.limits().upload_bytes);
        let demand = self.app.gpu_frame_demand();
        let fairness_retry = host_resource_fairness_retry(
            queued_at_frame_start,
            queued_after_pump,
            resource_budget.limits().upload_bytes,
            available_cap,
            resource_budget.protected_scheduler_upload(),
            demand.budget_deferred,
        );
        log::debug!(target:"cell_host_trace", "window={:?} resources={:?} upload_pending={}", self.window.id(), resource_budget.stats(), report.pending_jobs);
        let completed_generation = self.uploads.completion_generation();
        self.animations_active |= resource_completion_epoch_progress(
            self.upload_completion_generation,
            producer_completion_generation,
            completed_generation,
        ) || completed_before_pump > 0
            || report.completed_batches > 0
            || fairness_retry
            || resource_budget.should_continue(demand, queued_can_advance);
        // A producer can discover a new error/status while encoding. Schedule its UI update
        // even when the pre-encode UI frame had no animation or pending host work.
        self.animations_active |= self.app.needs_continuous_redraw();
        self.renderer
            .pin_frame(&mut pins)
            .map_err(HostRenderError::Resources)?;
        // Producers and the shared upload pump can consume submission slots.
        // Check again before acquiring a Web swapchain texture: WebGPU presents
        // acquired textures automatically, even if we later abandon the frame.
        // An early acquire followed by backpressure can flash a cleared canvas.
        if let Err(error) = host_surface_frame_admission(context.device_resources().budget()) {
            self.defer_gpu_submission(error);
            return Err(HostRenderError::Resources(error));
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(size) = self.deferred_surface_configuration.take_ready(
            self.has_uploaded_mesh,
            self.viewport_preparation.target.is_none(),
            true,
        ) {
            // ResizeObserver/ScaleChanged callbacks only record a request. Clear
            // the Web bitmap within this admitted render, immediately before acquire.
            resize_surface(&mut self.bootstrap, size);
        }
        let context = &self.bootstrap.context;
        #[cfg(target_arch = "wasm32")]
        let (output, surface_error) = match context
            .surface()
            .expect("EUI host requires a surface")
            .get_current_texture()
        {
            CurrentSurfaceTexture::Success(texture)
            | CurrentSurfaceTexture::Suboptimal(texture) => (Some(texture), None),
            error => (None, Some(error)),
        };
        #[cfg(not(target_arch = "wasm32"))]
        let output = Some(output);
        if let Some(output) = &output {
            let retained_enabled = self
                .retained_layer_override
                .unwrap_or_else(|| self.app.ui_retained_layer_enabled());
            self.renderer.set_retained_layer_enabled(retained_enabled);
            let physical_size = (self.physical_size.width, self.physical_size.height);
            if let Err(error) = self.renderer.prepare_retained_layer(
                context,
                &mut encoder,
                &mut pins,
                physical_size,
                self.clear_color,
            ) {
                log::debug!(
                    target: "cell_ui_surface",
                    "retained UI layer deferred to direct paint: {error}"
                );
            }
            let view = output
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            self.renderer
                .encode_to_view_with_grid(&mut encoder, &view, self.clear_color, None);
        }
        // Web surface acquisition can fail after producers encoded real work.
        // Submit the admitted offscreen commands even without a drawable, then
        // install their usual retirement signals below. Dropping that encoder
        // would mark valid Pathtrace batches abandoned on a transient surface loss.
        let before_submit = timestamp();
        if let Err(error) = context
            .device_resources()
            .submit_tracked(encoder.finish(), pins)
        {
            self.defer_gpu_submission(error);
            return Err(HostRenderError::Resources(error));
        }
        self.renderer.finish_retained_layer_frame(true);
        self.surface_cache
            .mark_submitted(&mut self.renderer, context);
        for (index, outcome) in surface_receipts {
            let plan = &plans[index];
            let changed = self.app.runtime_mut().scene_mut().set_surface_ready(
                plan.image,
                plan.generation,
                true,
            );
            let detached_changed = self
                .app
                .gpu_ui_surface_ready(plan.image, plan.generation, true);
            self.animations_active |= changed || detached_changed;
            if outcome == render::ui::surface_cache::UiSurfaceOutcome::Encoded {
                let [width, height] = plan.physical_size;
                log::debug!(target: "cell_ui_surface",
                    "submitted owner={:?} generation={} pixels={width}x{height}", plan.owner, plan.generation);
            }
        }
        let surface_stats = self.surface_cache.stats();
        if !plans.is_empty() {
            log::debug!(target: "cell_ui_surface", "cache_totals {surface_stats:?}");
        }
        self.app.observe_ui_surface_stats(surface_stats);
        let after_submit = timestamp();
        // Include the coherent UI submission itself in the retirement boundary.
        // Registering before submit can wake while that old UI frame is still
        // in flight, making an idle preparation retry observe its own pressure.
        #[cfg(target_arch = "wasm32")]
        self.arm_resource_completion_wake();
        // Bind notifications only to maps belonging to this successfully submitted encoder.
        // A completed-before-subscribe map still wakes once. Callbacks own no GPU handles.
        for signal in resource_budget.take_readback_signals() {
            let window = Arc::downgrade(&self.window);
            signal.on_complete(move || {
                if let Some(window) = window.upgrade() {
                    window.request_redraw();
                }
            });
            self.submitted_readbacks.push(Arc::downgrade(&signal));
        }
        if arm_readback_generation(&mut self.readback_generation, demand) {
            let window = Arc::downgrade(&self.window);
            context.queue().on_submitted_work_done(move || {
                if let Some(window) = window.upgrade() {
                    window.request_redraw();
                }
            });
        }
        self.readback_was_pending |= self.submitted_readback_pending();
        let before_present = timestamp();
        if let Some(output) = output {
            context.queue().present(output);
            self.app.gpu_frame_presented();
        }
        let after_present = timestamp();
        #[cfg(target_os = "macos")]
        if let Some(acquired_in) = metal_acquire_duration
            && macos_drawable_recovery::DrawableRecovery::needs_refresh_rate(acquired_in)
            && let Some(refresh) = self
                .window
                .current_monitor()
                .and_then(|monitor| monitor.refresh_rate_millihertz())
        {
            self.drawable_recovery
                .presented(acquired_in, Instant::now(), refresh);
        }
        if timing {
            let ms = |end, start| (end - start) * 1000.0;
            log::debug!(target: "cell_host_gpu_timing",
                "window={:?} pre_ms={:.3} acquire_ms={:.3} encode_ms={:.3} submit_ms={:.3} present_prep_ms={:.3} present_ms={:.3}",
                self.window.id(), ms(before_acquire, started), ms(after_acquire, before_acquire),
                ms(before_submit, after_acquire), ms(after_submit, before_submit),
                ms(before_present, after_submit), ms(after_present, before_present));
        }
        self.upload_completion_generation = completed_generation;
        #[cfg(target_arch = "wasm32")]
        if let Some(error) = surface_error {
            self.app.gpu_surface_unavailable();
            return Err(HostRenderError::Surface(error));
        }
        self.complete_font_recovery();
        if input_trace::InputTrace::enabled() {
            log::debug!(target: "cell_input_trace", "stage=frame_submitted window={:?} cpu_batch={:?} actual_ui_mesh_batch={:?} frame={} latest_input_hint={:?} ui_preparation_complete={} retained_old_ui_possible={} mono_ms={:.3} input_to_visible=unproven claim=queue_present_not_display_scanout", self.window.id(), self.input_trace.batch, self.mesh_provenance.prepared_batch(), self.input_trace.frame, self.input_trace.last_input_batch, self.has_uploaded_mesh, !self.has_uploaded_mesh, frame_time_seconds() * 1000.0);
        }
        log::debug!(target: "cell_host_trace", "window={:?} present result=Ok", self.window.id());
        let stats = HostFrameStats {
            frame_interval_ms: self.current_frame_interval_ms,
            cpu_frame_ms: (frame_time_seconds() - self.last_frame_seconds).max(0.0) * 1_000.0,
            ui: self.renderer.current_frame_stats(false),
            resources: resource_budget.stats(),
        };
        if log::log_enabled!(target: "cell_ui_surface", log::Level::Debug) {
            log::debug!(target: "cell_ui_surface",
                "present mono_ms={:.3} interval_ms={:.3} cpu_ms={:.3} mesh_upload={} atlas_upload={}",
                frame_time_seconds() * 1000.0, stats.frame_interval_ms, stats.cpu_frame_ms,
                stats.ui.mesh_upload_bytes, stats.ui.atlas_upload_bytes);
        }
        self.app.observe_host_frame(stats);
        Ok(stats)
    }
}
