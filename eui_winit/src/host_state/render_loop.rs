//! Surface resizing, GPU completion polling, resource scheduling, and frame encoding/present.

use std::sync::Arc;
#[cfg(target_arch = "wasm32")]
use std::sync::atomic::Ordering;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use math::Vec2;
use render::core::frame_resources::FrameResourceBudget;
#[cfg(not(target_arch = "wasm32"))]
use render::FrameScheduler;
use render::{core::bootstrap::resize_surface, frame_time_seconds};
use wgpu::CurrentSurfaceTexture;
use winit::dpi::PhysicalSize;
#[cfg(not(target_arch = "wasm32"))]
use winit::event_loop::ControlFlow;

use crate::app::{
    EuiApplication, HostFrameStats, UiGpuFrame, UiSurfaceGpuFrame,
    drain_external_image_retirements,
};
use crate::frame_admission::{
    arm_readback_generation, host_has_upload_and_present_slots, host_resource_fairness_retry,
    host_submission_admission, host_submission_backpressure, host_surface_frame_admission, host_ui_frame_admission,
    readback_generation_submitted, resource_completion_epoch_progress, resource_completion_redraw,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::native_loop::native_frame_control_flow;
use crate::{input_trace, surface_graph};
#[cfg(target_os = "macos")]
use crate::macos_drawable_recovery;

#[cfg(not(target_arch = "wasm32"))]
use super::surface_resize_requires_configuration;
use super::{HostRenderError, HostState, host_viewport_target};

// UI preparation can submit an upload before the surface frame. Never wait
// for two slots on an empty queue, including on single-slot devices.
#[cfg(not(target_arch = "wasm32"))]
fn submission_slots_busy(budget: &render::core::resource_budget::DeviceBudget) -> bool {
    let submitted = budget.submitted_frame_count();
    submitted != 0
        && !host_has_upload_and_present_slots(submitted, budget.limits().max_inflight_frames)
}

impl<'a, U: EuiApplication> HostState<'a, U> {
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
    pub(super) fn poll_gpu_completions(&mut self, drawing_allowed: bool) -> bool {
        let resources = self.bootstrap.context.device_resources();
        if (resources.has_pending_frames() || self.submitted_readback_pending())
            && let Err(error) = resources.device().poll(wgpu::PollType::Poll)
        {
            log::error!("GPU completion poll failed: {error}");
        }
        self.collect_resource_completions(drawing_allowed);
        // Use the same snapshot for retry and wakeup. The fence worker may
        // retire the last frame between two separate reads of the ledger.
        self.retry_deferred_gpu_frame(drawing_allowed) || self.submitted_readback_pending()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn poll_and_schedule_native_frame(
        &mut self,
        scheduler: &mut FrameScheduler,
        proxy: &winit::event_loop::EventLoopProxy<crate::app::HostUserEvent>,
    ) -> ControlFlow {
        let pending = self.poll_gpu_completions(scheduler.is_active());
        // Pace Max before requesting work that would immediately be rejected.
        // Dirty/Fixed redraws still use their normal deadlines and final admission.
        let blocked = self.gpu_submission_deferred
            || (pending
                && scheduler.control_flow() == ControlFlow::Poll
                && submission_slots_busy(self.bootstrap.context.device_resources().budget()));
        if blocked
            && pending
            && scheduler.control_flow() == ControlFlow::Poll
            && self.completion.arm(self.bootstrap.context.device(), proxy)
        {
            // Bound recovery if the device is lost or a notification is delayed.
            return ControlFlow::WaitUntil(Instant::now() + std::time::Duration::from_millis(12));
        }
        self.completion.cancel();
        if !blocked {
            scheduler.request_redraw_if_due(&self.window);
        }
        native_frame_control_flow(scheduler, blocked, pending, Instant::now())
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

    pub(super) fn drain_retired_images(&mut self) {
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

    pub(crate) fn collect_resource_completions(&mut self, drawing_allowed: bool) {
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
    pub(super) fn arm_resource_completion_wake(&self) {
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

    pub(crate) fn retry_deferred_gpu_frame(&mut self, drawing_allowed: bool) -> bool {
        let resources = self.bootstrap.context.device_resources();
        let budget_valid = resources.budget().is_valid();
        let frames_pending = resources.has_pending_frames();
        let ui_ready =
            self.ui_preparation_retry
                .take_ready(drawing_allowed, budget_valid, frames_pending);
        let viewport_ready =
            self.viewport_preparation
                .take_ready(drawing_allowed, budget_valid, frames_pending);
        // Only a known slot rejection can recover on partial retirement. Busy,
        // UI/viewport preparation and Web callback recovery retain their own rules.
        #[cfg(not(target_arch = "wasm32"))]
        let slots_ready = self.gpu_submission_deferred
            && self.waiting_for_submission_slots
            && !submission_slots_busy(resources.budget());
        #[cfg(target_arch = "wasm32")]
        let slots_ready = false;
        if !budget_valid {
            self.gpu_submission_deferred = false;
        } else if drawing_allowed
            && (slots_ready
                || (!frames_pending && self.gpu_submission_deferred)
                || ui_ready
                || viewport_ready)
        {
            // This is the one frame that was rejected, not a redraw for every pending fence.
            self.gpu_submission_deferred = false;
            self.window.request_redraw();
        }
        frames_pending
    }

    fn defer_gpu_submission(&mut self, error: render::core::resource_budget::ResourceBudgetError) {
        let domain = self.bootstrap.context.device_resources();
        self.gpu_submission_deferred =
            host_submission_backpressure(error, domain.has_pending_frames());
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.waiting_for_submission_slots = matches!(
                error,
                render::core::resource_budget::ResourceBudgetError::LimitExceeded(
                    "submitted frame count exceeded"
                )
            );
        }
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
        let encode_start = timestamp();
        #[cfg(not(target_arch = "wasm32"))]
        let perf_enc_t0 = crate::perf_trace::enabled().then(Instant::now);
        let context = &self.bootstrap.context;
        #[cfg(not(any(target_arch = "wasm32", target_os = "macos")))]
        let perf_acq_t0 = crate::perf_trace::enabled().then(Instant::now);
        #[cfg(not(any(target_arch = "wasm32", target_os = "macos")))]
        let before_acquire = timestamp();
        #[cfg(not(any(target_arch = "wasm32", target_os = "macos")))]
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
        #[cfg(not(any(target_arch = "wasm32", target_os = "macos")))]
        let after_acquire = timestamp();
        #[cfg(not(any(target_arch = "wasm32", target_os = "macos")))]
        let perf_acq_ms = perf_acq_t0
            .map(|t| t.elapsed().as_secs_f64() * 1_000.0)
            .unwrap_or(0.0);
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
        self.renderer
            .pin_mesh(&mut pins)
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
        let resident_limit = self.surface_cache.max_resident_surfaces();
        let graph = surface_graph::SurfaceGraph::build(&plans, resident_limit);
        let visible = graph
            .order
            .iter()
            .map(|index| plans[*index].image)
            .collect::<std::collections::HashSet<_>>();
        // Optional residents must not permanently occupy a newly required
        // spatial producer's slot. Retire logical registrations only: in-flight
        // encoders continue holding their own pins. No physical limit is raised.
        let mut optional_slots = resident_limit.saturating_sub(graph.required.len());
        self.surface_cache
            .retain_surfaces(&mut self.renderer, |id| {
                if graph.required.contains(&id) {
                    true
                } else if optional_slots != 0 && visible.contains(&id) {
                    optional_slots -= 1;
                    true
                } else {
                    false
                }
            });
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
        let mut surface_bakes = 0usize;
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
                    surface_bakes += usize::from(outcome == UiSurfaceOutcome::Encoded);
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
        self.animations_active |= frame_pixel_deferred && surface_bakes > 0;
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
        // A Metal drawable is only needed for final composition. Encode the
        // model and detached views before waiting for the compositor.
        #[cfg(target_os = "macos")]
        let metal_acquire_start =
            (self.bootstrap.adapter_info.backend == wgpu::Backend::Metal).then(Instant::now);
        #[cfg(target_os = "macos")]
        let perf_acq_t0 = crate::perf_trace::enabled().then(Instant::now);
        #[cfg(any(target_arch = "wasm32", target_os = "macos"))]
        let before_acquire = timestamp();
        #[cfg(any(target_arch = "wasm32", target_os = "macos"))]
        let (output, surface_error) = match context
            .surface()
            .expect("EUI host requires a surface")
            .get_current_texture()
        {
            CurrentSurfaceTexture::Success(texture)
            | CurrentSurfaceTexture::Suboptimal(texture) => (Some(texture), None),
            error => (None, Some(error)),
        };
        #[cfg(any(target_arch = "wasm32", target_os = "macos"))]
        let after_acquire = timestamp();
        #[cfg(target_os = "macos")]
        let perf_acq_ms = perf_acq_t0
            .map(|t| t.elapsed().as_secs_f64() * 1_000.0)
            .unwrap_or(0.0);
        #[cfg(target_os = "macos")]
        let metal_acquire_duration = metal_acquire_start.map(|start| start.elapsed());
        #[cfg(not(any(target_arch = "wasm32", target_os = "macos")))]
        let output = Some(output);
        #[cfg(not(target_arch = "wasm32"))]
        let mut pending_screenshot = None;
        let mut window_work = None;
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
            self.renderer
                .set_animation_time(context.queue(), frame_time_seconds() as f32);
            if let Err(error) = self.renderer.prepare_effects_frame(
                context,
                &mut pins,
                physical_size,
            ) {
                log::debug!(
                    target: "cell_ui_surface",
                    "UI segmented effects deferred to direct paint: {error}"
                );
            }
            if let Err(error) = self.renderer.prepare_post_process(
                context,
                &mut pins,
                physical_size,
            ) {
                log::debug!(
                    target: "cell_ui_surface",
                    "UI post-process deferred to direct paint: {error}"
                );
            }
            let view = output
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            let damage_report = self.app.runtime().scene().last_damage_report();
            let damage_scissors = if !damage_report.full_repaint && !damage_report.rects.is_empty() {
                render::UiMeshRenderer::resolve_damage_scissor_rects(
                    &damage_report.rects,
                    self.logical_size,
                    physical_size,
                )
            } else {
                None
            };
            // Swapchain drawables rotate across multi-buffered frames, so previous-frame
            // pixels are not guaranteed to match N-1 on the acquired texture.
            let backbuffer_preserved = false;
            window_work = self.renderer.encode_to_view_with_damage(
                &mut encoder,
                &view,
                self.clear_color,
                None,
                damage_scissors.as_deref(),
                backbuffer_preserved,
            );
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(req) = self.app.take_screenshot_request() {
                pending_screenshot =
                    self.encode_screenshot_capture(req, &mut encoder, physical_size);
            }
        }
        // Web/Metal surface acquisition can fail after producers encoded real work.
        // Submit the admitted offscreen commands even without a drawable, then
        // install their usual retirement signals below. Dropping that encoder
        // would mark valid Pathtrace batches abandoned on a transient surface loss.
        let before_submit = timestamp();
        let submission = self
            .bootstrap
            .context
            .device_resources()
            .submit_tracked(encoder.finish(), pins);
        if let Err(error) = submission {
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(pending) = pending_screenshot {
                (pending.req.on_complete)(Err(format!("GPU frame submission deferred: {error}")));
            }
            self.defer_gpu_submission(error);
            return Err(HostRenderError::Resources(error));
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.app.frame_policy() == render::FramePolicy::Max
            && let Ok(index) = submission
        {
            self.completion
                .record(self.bootstrap.context.queue(), index);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(pending) = pending_screenshot {
            self.arm_screenshot_readback(pending);
        }
        let context = &self.bootstrap.context;
        // Latch UI frame stats & Early-Z bypass reason BEFORE finish_retained_layer_frame(true)
        // clears retained_layer.active_frame.
        let ui_frame_stats = self.renderer.current_frame_stats(false);
        #[cfg(not(target_arch = "wasm32"))]
        let perf_early_z_bypass = if crate::perf_trace::enabled() {
            self.renderer.early_z_bypass_reason(false)
        } else {
            ""
        };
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
        #[cfg(not(target_arch = "wasm32"))]
        let perf_enc_submit_ms = perf_enc_t0
            .map(|t| (t.elapsed().as_secs_f64() * 1_000.0 - perf_acq_ms).max(0.0))
            .unwrap_or_else(|| {
                ((after_submit - encode_start).max(0.0) * 1_000.0 - perf_acq_ms).max(0.0)
            });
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
        let window_presented = if let Some(output) = output {
            context.queue().present(output);
            self.app.gpu_frame_presented();
            true
        } else {
            false
        };
        let after_present = timestamp();
        #[cfg(target_os = "macos")]
        if window_presented
            && let Some(acquired_in) = metal_acquire_duration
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
                self.window.id(), ms(encode_start, started), ms(after_acquire, before_acquire),
                ms(before_acquire, encode_start) + ms(before_submit, after_acquire), ms(after_submit, before_submit),
                ms(before_present, after_submit), ms(after_present, before_present));
        }
        self.upload_completion_generation = completed_generation;
        #[cfg(any(target_arch = "wasm32", target_os = "macos"))]
        if let Some(error) = surface_error {
            self.app.gpu_surface_unavailable();
            return Err(HostRenderError::Surface(error));
        }
        if window_presented {
            self.complete_font_recovery();
        }
        if window_presented && input_trace::InputTrace::enabled() {
            log::debug!(target: "cell_input_trace", "stage=frame_submitted window={:?} cpu_batch={:?} actual_ui_mesh_batch={:?} frame={} latest_input_hint={:?} ui_preparation_complete={} retained_old_ui_possible={} mono_ms={:.3} input_to_visible=unproven claim=queue_present_not_display_scanout", self.window.id(), self.input_trace.batch, self.mesh_provenance.prepared_batch(), self.input_trace.frame, self.input_trace.last_input_batch, self.has_uploaded_mesh, !self.has_uploaded_mesh, frame_time_seconds() * 1000.0);
        }
        if window_presented {
            log::debug!(target: "cell_host_trace", "window={:?} present result=Ok", self.window.id());
        }
        let stats = HostFrameStats {
            frame_interval_ms: self.current_frame_interval_ms,
            cpu_frame_ms: (frame_time_seconds() - self.last_frame_seconds).max(0.0) * 1_000.0,
            ui: ui_frame_stats,
            resources: resource_budget.stats(),
        };
        #[cfg(not(target_arch = "wasm32"))]
        if crate::perf_trace::enabled() {
            if window_presented {
                let cpu_work_ms = (stats.cpu_frame_ms - perf_acq_ms).max(0.0);
                crate::perf_trace::record_presented_frame(
                    stats.frame_interval_ms,
                    cpu_work_ms,
                    perf_acq_ms,
                    perf_enc_submit_ms,
                    perf_early_z_bypass,
                    &stats,
                );
            } else {
                crate::perf_trace::record_skipped_frame("no_drawable_presented");
            }
        }
        if window_presented && log::log_enabled!(target: "cell_ui_surface", log::Level::Debug) {
            log::debug!(target: "cell_ui_surface",
                "present mono_ms={:.3} interval_ms={:.3} cpu_ms={:.3} mesh_upload={} atlas_upload={}",
                frame_time_seconds() * 1000.0, stats.frame_interval_ms, stats.cpu_frame_ms,
                stats.ui.mesh_upload_bytes, stats.ui.atlas_upload_bytes);
            if let Some(work) = window_work {
                log::debug!(target: "cell_ui_surface",
                    "present_ui_work repaints={} composites={} live_draws={} surface_bakes={} window={:?}",
                    work.repaints, work.composites, work.live_draws, surface_bakes, self.window.id());
            }
        }
        if stats.ui.early_z.border_beam_count > 0 {
            self.animations_active = true;
            self.window.request_redraw();
        }
        self.app.observe_host_frame(stats);
        Ok(stats)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn encode_screenshot_capture(
        &mut self,
        req: crate::app::HostScreenshotRequest,
        encoder: &mut wgpu::CommandEncoder,
        physical_size: (u32, u32),
    ) -> Option<PendingScreenshotCapture> {
        let (width, height) = physical_size;
        if width == 0 || height == 0 {
            (req.on_complete)(Err("window physical size is zero".to_owned()));
            return None;
        }
        let context = &self.bootstrap.context;
        let format = self.bootstrap.config.format;
        let extent = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let capture_tex = context.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("eui.host.screenshot.texture"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let capture_view = capture_tex.create_view(&wgpu::TextureViewDescriptor::default());
        self.renderer
            .encode_to_view_with_grid(encoder, &capture_view, self.clear_color, None);
        let unpadded_bytes_per_row = width.saturating_mul(4);
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bytes_per_row = unpadded_bytes_per_row.div_ceil(align) * align;
        let buffer_size = u64::from(padded_bytes_per_row) * u64::from(height);
        let staging = Arc::new(context.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("eui.host.screenshot.staging"),
            size: buffer_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        }));
        encoder.copy_texture_to_buffer(
            capture_tex.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            extent,
        );
        Some(PendingScreenshotCapture {
            req,
            staging,
            width,
            height,
            padded_bytes_per_row,
            format,
            scale_factor: self.window.scale_factor() as f32,
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn arm_screenshot_readback(&mut self, pending: PendingScreenshotCapture) {
        let PendingScreenshotCapture {
            req,
            staging,
            width,
            height,
            padded_bytes_per_row,
            format,
            scale_factor,
        } = pending;
        let signal = render::core::frame_resources::GpuReadbackSignal::new();
        let window = Arc::downgrade(&self.window);
        signal.on_complete(move || {
            if let Some(window) = window.upgrade() {
                window.request_redraw();
            }
        });
        self.submitted_readbacks.push(Arc::downgrade(&signal));
        self.readback_was_pending = true;
        let staging_for_map = staging.clone();
        let signal_for_map = signal.clone();
        staging
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |res| {
                let outcome = match res {
                    Ok(()) => match staging_for_map.slice(..).get_mapped_range() {
                        Ok(mapped) => {
                            let row_bytes = (width as usize) * 4;
                            let stride = padded_bytes_per_row as usize;
                            let mut rgba8 = Vec::with_capacity(row_bytes * (height as usize));
                            let swap_rb = matches!(
                                format,
                                wgpu::TextureFormat::Bgra8Unorm
                                    | wgpu::TextureFormat::Bgra8UnormSrgb
                            );
                            for y in 0..(height as usize) {
                                let row = &mapped[y * stride..y * stride + row_bytes];
                                if swap_rb {
                                    for px in row.chunks_exact(4) {
                                        rgba8.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                                    }
                                } else {
                                    rgba8.extend_from_slice(row);
                                }
                            }
                            drop(mapped);
                            staging_for_map.unmap();
                            Ok(crate::app::HostScreenshotPixels {
                                width,
                                height,
                                scale_factor,
                                rgba8,
                            })
                        }
                        Err(err) => {
                            staging_for_map.unmap();
                            Err(format!("failed to read mapped screenshot buffer: {err}"))
                        }
                    },
                    Err(err) => Err(format!("GPU screenshot readback failed: {err}")),
                };
                (req.on_complete)(outcome);
                signal_for_map.complete();
            });
    }

    /// Renders a one-shot screenshot directly into an offscreen texture without acquiring
    /// a swapchain drawable. Used when the window is occluded or paused so automation
    /// screenshots never time out waiting for OS-driven redraws.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn render_screenshot_offscreen(&mut self) {
        let Some(req) = self.app.take_screenshot_request() else {
            return;
        };
        if !self.has_uploaded_mesh {
            self.advance_frame();
        }
        if !self.ui_font_preparation.can_render() {
            (req.on_complete)(Err("UI font preparation unavailable".to_owned()));
            return;
        }
        if let Err(error) =
            host_ui_frame_admission(self.has_uploaded_mesh, self.renderer.resource_error())
        {
            (req.on_complete)(Err(format!("UI frame not ready for screenshot: {error}")));
            return;
        }
        if let Err(error) = self
            .viewport_preparation
            .prepare(&self.bootstrap.context, &mut self.renderer)
        {
            (req.on_complete)(Err(format!("viewport preparation deferred: {error}")));
            return;
        }
        let physical_size = (self.physical_size.width, self.physical_size.height);
        let mut resource_budget = FrameResourceBudget::new(self.app.gpu_frame_resource_limits());
        let context = &self.bootstrap.context;
        if let Err(error) = host_surface_frame_admission(context.device_resources().budget()) {
            (req.on_complete)(Err(format!("GPU frame admission deferred: {error}")));
            return;
        }
        let mut encoder =
            context
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("eui.host.screenshot.offscreen.encoder"),
                });
        let mut pins = match context.device_resources().new_frame() {
            Ok(pins) => pins,
            Err(error) => {
                (req.on_complete)(Err(format!("GPU frame pin failed: {error}")));
                return;
            }
        };
        self.app.encode_gpu_frame(&mut UiGpuFrame {
            context,
            encoder: &mut encoder,
            pins: &mut pins,
            images: self.renderer.external_images_mut(),
            resources: &mut resource_budget,
            logical_size: self.logical_size,
            physical_size,
            scale_factor: self.window.scale_factor() as f32,
        });
        if let Err(error) = self.renderer.pin_frame(&mut pins) {
            (req.on_complete)(Err(format!("UI renderer pin failed: {error}")));
            return;
        }
        let retained_enabled = self
            .retained_layer_override
            .unwrap_or_else(|| self.app.ui_retained_layer_enabled());
        self.renderer.set_retained_layer_enabled(retained_enabled);
        if let Err(error) = self.renderer.prepare_retained_layer(
            context,
            &mut encoder,
            &mut pins,
            physical_size,
            self.clear_color,
        ) {
            log::debug!(
                target: "cell_ui_surface",
                "offscreen screenshot retained UI layer deferred to direct paint: {error}"
            );
        }
        if let Err(error) = self.renderer.prepare_effects_frame(
            context,
            &mut pins,
            physical_size,
        ) {
            log::debug!(
                target: "cell_ui_surface",
                "offscreen screenshot UI segmented effects deferred to direct paint: {error}"
            );
        }
        if let Err(error) = self.renderer.prepare_post_process(
            context,
            &mut pins,
            physical_size,
        ) {
            log::debug!(
                target: "cell_ui_surface",
                "offscreen screenshot UI post-process deferred to direct paint: {error}"
            );
        }
        let Some(pending) = self.encode_screenshot_capture(req, &mut encoder, physical_size) else {
            return;
        };
        let context = &self.bootstrap.context;
        if let Err(error) = context
            .device_resources()
            .submit_tracked(encoder.finish(), pins)
        {
            self.renderer.finish_retained_layer_frame(false);
            (pending.req.on_complete)(Err(format!(
                "offscreen screenshot GPU submission failed: {error}"
            )));
            return;
        }
        self.renderer.finish_retained_layer_frame(true);
        self.arm_screenshot_readback(pending);
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct PendingScreenshotCapture {
    req: crate::app::HostScreenshotRequest,
    staging: Arc<wgpu::Buffer>,
    width: u32,
    height: u32,
    padded_bytes_per_row: u32,
    format: wgpu::TextureFormat,
    scale_factor: f32,
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn submission_pacing_recovers_after_partial_retirement() {
    use render::core::resource_budget::{DeviceBudget, DeviceBudgetLimits, FramePins};
    for limit in [1, 2, 8] {
        let budget = DeviceBudget::new(
            1,
            DeviceBudgetLimits {
                max_inflight_frames: limit,
                ..Default::default()
            },
        );
        assert!(!submission_slots_busy(&budget));
        let mut submitted: Vec<_> = (0..limit)
            .map(|_| FramePins::new(&budget).unwrap().submit().unwrap())
            .collect();
        assert!(submission_slots_busy(&budget));
        assert!(submitted.pop().unwrap().complete());
        assert_eq!(submission_slots_busy(&budget), limit > 1);
        if limit > 1 {
            assert!(submitted.pop().unwrap().complete());
            assert!(!submission_slots_busy(&budget));
        }
        assert_eq!(budget.submitted_frame_count(), limit.saturating_sub(2));
        for receipt in submitted {
            assert!(receipt.complete());
        }
    }
}
