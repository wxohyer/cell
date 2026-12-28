//! Per-window GPU/UI host state, surface lifecycle, and frame rendering pipeline.

#[cfg(not(target_arch = "wasm32"))]
mod completion;
mod font_recovery;
mod interaction;
mod render_loop;
mod types;

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) use types::DeferredSurfaceConfiguration;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use types::{GpuCompletionGuard, OverlayTitleBarAction, OverlayTitleBarInteraction};
pub(crate) use types::{HostRenderError, HostViewportPreparation, host_viewport_target};
#[cfg(any(not(target_arch = "wasm32"), test))]
pub(crate) use types::surface_resize_requires_configuration;

use std::sync::Arc;
#[cfg(target_arch = "wasm32")]
use std::sync::atomic::AtomicBool;

use eui::CursorIcon;
use input::{InputConfig, InputFrame, InputManager};
use math::Vec2;
use render::core::frame_resources::GpuReadbackSignal;
use render::core::upload_scheduler::UploadScheduler;
use render::{
    UiMeshRenderer,
    core::bootstrap::{RenderBootstrap, initialize_with_optional_features},
    frame_time_seconds,
};
use wgpu::Color;
use winit::{dpi::PhysicalSize, window::Window};

use crate::app::{EuiApplication, WindowTitleBarStyle};
use crate::{
    accessibility, clipboard, input_trace, surface_settling, ui_font_preparation,
    ui_preparation_retry,
};
#[cfg(target_os = "macos")]
use crate::{macos_drawable_recovery, macos_font_fault_title, macos_titlebar_zoom};
#[cfg(not(target_arch = "wasm32"))]
use crate::startup_visibility;

pub(crate) struct HostState<'a, U: EuiApplication> {
    pub(super) input_trace: input_trace::InputTrace,
    pub(super) mesh_provenance: input_trace::MeshProvenance,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) startup_visibility: startup_visibility::StartupVisibility,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) _gpu_completion: GpuCompletionGuard,
    pub(crate) window: Arc<Window>,
    pub(crate) bootstrap: RenderBootstrap<'a>,
    pub(super) renderer: UiMeshRenderer,
    pub(super) retained_layer_override: Option<bool>,
    pub(super) surface_cache: render::ui::surface_cache::UiSurfaceCache,
    pub(super) surface_settling: surface_settling::SurfaceSettling,
    pub(crate) app: U,
    pub(super) physical_size: PhysicalSize<u32>,
    pub(super) logical_size: Vec2,
    pub(super) cursor_icon: Option<CursorIcon>,
    #[cfg(target_os = "macos")]
    pub(crate) scrub_cursor: Option<winit::window::CustomCursor>,
    pub(super) input: InputManager,
    pub(super) clear_color: Color,
    #[cfg(target_os = "macos")]
    pub(super) drawable_recovery: macos_drawable_recovery::DrawableRecovery,
    pub(super) last_frame_seconds: f64,
    pub(super) current_frame_interval_ms: f64,
    pub(super) has_uploaded_mesh: bool,
    pub(crate) animations_active: bool,
    #[cfg(not(target_arch = "wasm32"))]
    completion: completion::Completion,
    pub(super) gpu_submission_deferred: bool,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) waiting_for_submission_slots: bool,
    pub(super) ui_preparation_retry: ui_preparation_retry::UiPreparationRetry,
    pub(super) ui_font_preparation: ui_font_preparation::UiFontPreparation,
    pub(super) ui_font_previous_title: Option<String>,
    #[cfg(target_os = "macos")]
    pub(super) ui_font_native_title: macos_font_fault_title::FontFaultTitle,
    pub(super) viewport_preparation: HostViewportPreparation,
    #[cfg(target_arch = "wasm32")]
    pub(super) deferred_surface_configuration: DeferredSurfaceConfiguration,
    pub(super) uploads: Arc<UploadScheduler>,
    pub(super) resource_ready_pending: bool,
    pub(super) resource_upload_waiting_for_slot: bool,
    pub(super) upload_completion_generation: u64,
    pub(super) readback_generation: Option<u64>,
    pub(super) readback_was_pending: bool,
    pub(super) submitted_readbacks: Vec<std::sync::Weak<GpuReadbackSignal>>,
    #[cfg(target_arch = "wasm32")]
    pub(super) resource_completion_wake_armed: Arc<AtomicBool>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) overlay_title_bar: OverlayTitleBarInteraction,
    #[cfg(target_os = "macos")]
    pub(super) title_bar_zoom_guard: Option<macos_titlebar_zoom::Registration>,
    pub(super) clipboard: clipboard::HostClipboard,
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
        let optional = U::optional_gpu_features();
        #[cfg(not(target_arch = "wasm32"))]
        let optional = if std::env::var_os("CELL_GPU_TIMING").is_some()
            || crate::perf_trace::enabled()
        {
            optional | wgpu::Features::TIMESTAMP_QUERY
        } else {
            optional
        };
        let bootstrap = match initialize_with_optional_features(
            Arc::clone(&window),
            U::gpu_requirements(),
            optional,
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
        #[cfg(not(target_arch = "wasm32"))]
        let pso_init_start = crate::perf_trace::enabled().then(std::time::Instant::now);
        let mut renderer = match UiMeshRenderer::try_new_with_format(
            &bootstrap.context,
            bootstrap.config.format,
        ) {
            Ok(renderer) => renderer,
            Err(error) => return Err((error.into(), app)),
        };
        #[cfg(not(target_arch = "wasm32"))]
        let pso_init_ms = pso_init_start
            .map(|s| s.elapsed().as_secs_f64() * 1000.0)
            .unwrap_or(0.0);
        #[cfg(not(target_arch = "wasm32"))]
        if crate::perf_trace::enabled() {
            let info = &bootstrap.adapter_info;
            let (pipeline_cache_status, pipeline_cache_hit) = bootstrap
                .context
                .persistent_pipeline_cache()
                .map(|c| {
                    let st = c.load_status();
                    (
                        format!("{st:?}"),
                        matches!(st, render::core::pipeline_cache::CacheLoadStatus::Hit),
                    )
                })
                .unwrap_or_else(|| ("Unavailable".to_owned(), false));
            let gpu_ts_supported = bootstrap
                .context
                .device()
                .features()
                .contains(wgpu::Features::TIMESTAMP_QUERY);
            let refresh_rate_hz = window
                .current_monitor()
                .and_then(|m| m.refresh_rate_millihertz())
                .map(|mh| f64::from(mh) / 1000.0);
            crate::perf_trace::record_env(crate::perf_trace::PerfEnvInfo {
                adapter_name: info.name.clone(),
                backend: format!("{:?}", info.backend),
                driver: info.driver.clone(),
                driver_info: info.driver_info.clone(),
                logical_size: [logical_size.x, logical_size.y],
                physical_size: [physical_size.width, physical_size.height],
                scale_factor: scale,
                refresh_rate_hz,
                cold_start_ms: 0.0,
                pso_init_ms,
                pipeline_cache_status,
                pipeline_cache_hit,
                gpu_timestamps_feature_supported: gpu_ts_supported,
                gpu_timestamps: false,
            });
        }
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
        let accessibility = accessibility::HostAccessibility::new(
            &window,
            U::native_accessibility_enabled(),
            app.native_accessibility_active(),
        );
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
            #[cfg(not(target_arch = "wasm32"))]
            completion: completion::Completion::default(),
            gpu_submission_deferred: false,
            #[cfg(not(target_arch = "wasm32"))]
            waiting_for_submission_slots: false,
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
    pub(crate) fn publish_startup_visibility(
        &mut self,
        event_loop: &winit::event_loop::ActiveEventLoop,
    ) -> Option<bool> {
        let _ = event_loop;
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        self.accessibility.attach(event_loop);
        let window = &self.window;
        let focused = self.startup_visibility.publish(
            || {
                #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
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

}
