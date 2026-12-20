//! 可丢弃的模型视图光追状态；任务、预算与 GPU 调度复用配方生产者。
use super::*;
use crate::trace_recipe_preview::ModelViewport;
use crate::{
    model_controls::TraceField, model_data::ModelTracePose, render_recipe_document::RecipeTraceView,
};
use cell_3d::render_recipe::*;
use render::pathtrace::GpuDenoiseMode;
use web_time::{Duration, Instant};

const SETTLE_DELAY: Duration = Duration::from_millis(180);

// Use the same motion window for sampling and filtering. Never enable a
// filter the user explicitly switched off, or change the stored selection.
fn viewport_denoise(selected: GpuDenoiseMode, moving: bool) -> GpuDenoiseMode {
    match selected {
        GpuDenoiseMode::Standard | GpuDenoiseMode::Strong if moving => GpuDenoiseMode::Light,
        _ => selected,
    }
}

/// 模型视图的临时光追开关、姿态与相机候选，复用配方任务和预算路径。
pub(super) struct ModelTrace {
    pub view: RecipeTraceView,
    pub(super) preference_enabled: bool,
    follow_preference: bool,
    resume_after_playback: bool,
    authorized: bool,
    generation: u64,
    parameters: Option<RenderRecipeParameters>,
    pose: Option<ModelTracePose>,
    environment_digest: Option<[u8; 32]>,
    discard_image: bool,
    pub(super) showing_trace: bool,
    view_size: Option<Vec2>,
    last_motion: Option<Instant>,
    issue: Option<String>,
    gpu_failed: bool,
    pub resync_after_fit: bool,
    qualification_pending: bool,
    budget_resync_pending: bool,
}
impl ModelTrace {
    pub fn new() -> Self {
        Self {
            view: RecipeTraceView::new(),
            preference_enabled: false,
            follow_preference: false,
            resume_after_playback: false,
            authorized: false,
            generation: 0,
            parameters: None,
            pose: None,
            environment_digest: None,
            discard_image: false,
            showing_trace: false,
            view_size: None,
            last_motion: None,
            issue: None,
            gpu_failed: false,
            resync_after_fit: false,
            qualification_pending: false,
            budget_resync_pending: false,
        }
    }
    fn moving_at(&mut self, now: Instant) -> bool {
        if self.view.paused
            || self
                .last_motion
                .is_some_and(|t| now.saturating_duration_since(t) >= SETTLE_DELAY)
        {
            self.last_motion = None;
        }
        self.last_motion.is_some()
    }

    pub fn select_mode_explicitly(&mut self) {
        self.follow_preference = false;
        self.resume_after_playback = false;
    }

    pub fn invalidate_view(&mut self) {
        self.discard_image |= self.view.enabled;
        self.parameters = None;
        self.last_motion = None;
        self.issue = None;
        self.gpu_failed = false;
        self.view.invalidate("模型视图已变化，等待当前相机重新采样");
    }
    fn fail(&mut self, reason: String) {
        if self.view.qualified || self.issue.as_ref() != Some(&reason) {
            self.discard_image = true;
            self.view.invalidate(reason.clone());
            self.issue = Some(reason);
        }
    }

    pub fn source_changed(&mut self) {
        self.invalidate_view();
    }
}
pub(super) struct TraceFeedback {
    pub progress: (u32, u32),
    pub size: Option<[u32; 2]>,
    pub status: String,
}

impl ModelDocument {
    pub(super) fn model_trace_status(&self) -> String {
        self.trace_feedback().status
    }

    pub(super) fn trace_feedback(&self) -> TraceFeedback {
        use crate::trace_recipe_preview::TraceRecipeState as State;
        let mut progress = (0, self.controls.trace_samples());
        let mut size = None;
        let status = if self.all_meshes_hidden {
            "模型网格均已隐藏".into()
        } else if self.trace.view.cancelled {
            "已取消".into()
        } else if let Some(error) = &self.trace.issue {
            format!("光追不可用：{error}")
        } else if self.trace.view.enabled && self.trace.view.qualified {
            let state = self.trace.view.producer.status();
            progress = (state.completed_spp, state.target_spp);
            size = self.trace.view.producer.model_sample_size();
            if self.trace.view.paused {
                "已暂停".into()
            } else if let Some(error) = state.error {
                format!("光追不可用：{error}")
            } else {
                match state.state {
                    #[cfg(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32")))]
                    State::Complete => self.trace.view.producer.final_status(),
                    #[cfg(not(all(
                        feature = "pathtrace-denoise-oidn",
                        not(target_arch = "wasm32")
                    )))]
                    State::Complete => "采样完成",
                    State::Failed => "光追不可用",
                    State::Paused => "已暂停",
                    State::Cancelled => "已取消",
                    State::Running | State::Partial => "采样中",
                    State::WaitingAdmission if state.completed_spp > 0 => "采样中",
                    State::WaitingAdmission => "等待 GPU 调度…",
                    State::Empty | State::Preparing => "正在准备模型光追…",
                }
                .into()
            }
        } else if self.trace.view.paused {
            "已暂停".into()
        } else {
            "正在准备模型光追…".into()
        };
        TraceFeedback {
            progress,
            size,
            status,
        }
    }

    pub fn set_host_waker(&mut self, wake: eui_winit::HostWaker) {
        self.trace.view.set_host_waker(wake);
    }
    pub fn trace_external_cpu_upper_bytes(&self) -> u64 {
        self.trace.view.external_cpu_upper_bytes()
    }
    pub fn model_trace_retained_inputs(
        &self,
    ) -> Vec<Arc<crate::trace_recipe_data::TraceRecipePreviewData>> {
        self.trace
            .view
            .producer
            .retained_inputs()
            .into_iter()
            .cloned()
            .collect()
    }
    pub fn request_trace_budget_sync(&mut self) {
        if self.active && self.trace.view.enabled && !self.trace.view.qualified {
            self.trace.budget_resync_pending = true;
        }
    }
    /// 完成光栅适配交接；GPU 编码在真实适配后调用，
    /// Host 在 UI 轮次消费一次待处理同步。
    pub fn notify_raster_fit_completed(&mut self) {
        self.preview.fit_requested = false;
        if self.active && self.trace.view.enabled {
            let first = !self.trace.resync_after_fit;
            self.trace.resync_after_fit = true;
            if first {
                if let Some(wake) = &self.trace.view.wake {
                    wake();
                }
            }
        }
    }
    pub fn trace_host_sync_pending(&self) -> bool {
        self.active
            && (self.trace.resync_after_fit
                || self.trace.budget_resync_pending
                || self.trace_resume_pending())
    }
    pub(super) fn trace_resume_pending(&self) -> bool {
        self.trace.resume_after_playback && self.trace.authorized && !self.playback.playing
    }

    pub fn service_trace_view(
        &mut self,
        ui: &mut DeclarativeUi,
        port: &mut impl PreviewProjectPort,
        asset: AssetId,
    ) -> bool {
        if !self.active || (!self.trace.view.enabled && !self.trace_resume_pending()) {
            self.trace.resync_after_fit = false;
            self.trace.budget_resync_pending = false;
            self.trace.qualification_pending = false;
            return false;
        }
        if !self.trace.resync_after_fit
            && !self.trace.budget_resync_pending
            && !self.trace.qualification_pending
            && !self.trace_resume_pending()
        {
            return false;
        }
        self.trace.resync_after_fit = false;
        self.trace.budget_resync_pending = false;
        self.sync_model_trace(ui, port, asset);
        true
    }
    pub fn set_trace_other_document_cpu_upper_bytes(&mut self, bytes: u64) {
        self.trace.view.other_document_cpu = bytes;
    }
    pub fn retire_trace_after_host_poll(&mut self) -> Result<bool, String> {
        let result = self.trace.view.retire_after_host_poll();
        match &result {
            Ok(true) => self.feedback_pending = true,
            Err(error) if self.trace.view.enabled => {
                self.trace.gpu_failed = true;
                self.trace.fail(error.clone());
                self.feedback_pending = true;
            }
            _ => {}
        }
        result
    }
    fn trace_parameters(&self, size: Vec2) -> Result<RenderRecipeParameters, String> {
        let orbit = &self.preview.orbit;
        let mut p = ProjectRecipeSettings::default().parameters();
        let basis = orbit.basis();
        p.camera.origin = orbit.focus();
        p.camera.position = basis.back.map(|v| (v * orbit.distance()) as f32);
        p.camera.target = [0.; 3];
        p.camera.up = basis.up.map(|v| v as f32);
        p.camera.projection = match orbit.projection() {
            render::three_d::CameraProjection::Perspective => RecipeProjection::Perspective,
            render::three_d::CameraProjection::Orthographic => RecipeProjection::Orthographic {
                half_height: (orbit.visible_height() * 0.5) as f32,
            },
        };
        p.camera.fov_y_degrees = orbit.field_of_view().to_degrees() as f32;
        p.camera.aspect_ratio = Some((size.x / size.y).clamp(0.01, 100.));
        let (near, far) = orbit.clip_range(self.preview.minimum_far());
        p.camera.near = near as f32;
        p.camera.far = Some(far as f32);
        // The authorized scene input uses a bounded logical size for Host
        // qualification only. DPR and motion belong to the live GPU viewport.
        let choice = |field| self.controls.trace_choice(field);
        let scale = (1024. / size.x.max(size.y)).min(1.) * self.controls.trace_scale();
        p.output.size = [
            (size.x * scale).round().max(1.) as u32,
            (size.y * scale).round().max(1.) as u32,
        ];
        // 视口策略须符合现有受控材质域资格；
        // 这些只是临时采样控制，不是作者值。
        p.trace.max_bounces = u32::from(self.controls.trace_bounces);
        p.trace.diffuse_bounces = p.trace.max_bounces;
        p.trace.glossy_bounces = p.trace.max_bounces;
        p.trace.roulette_start = p.trace.max_bounces;
        p.output.samples_per_pixel = self.controls.trace_samples();
        p.output.batch_pixels = self.controls.trace_batch_pixels();
        let studio = crate::model_lighting::studio_profile(self.controls.light).is_some();
        let effective_backdrop = self.controls.backdrop.effective_mode(studio);
        let uses_env_backdrop = self.active_light_environment().is_some()
            && self.controls.backdrop.uses_environment_backdrop(studio);
        let ground_shadow_active = self.controls.backdrop.ground_shadow && !uses_env_backdrop;
        // When the shadow-catcher plane is active, suppress the solid stage mesh
        // so the virtual catcher sits cleanly under the model.
        p.stage = if ground_shadow_active {
            RecipeStage::None
        } else {
            RecipeStage::Parts {
                recipe: self
                    .controls
                    .stage_surface()
                    .recipe(self.preview.rest_bounds()),
            }
        };
        p.lighting = crate::model_lighting::studio_recipe_with_fill(
            self.controls.light,
            self.environment_rotation,
            self.environment_intensity,
            self.controls.studio_fill,
        )
        .map_or(RecipeLighting::None, |recipe| RecipeLighting::Lights {
            recipe,
        });
        p.trace.sampling = RecipeSampling::ALL[choice(TraceField::Sampling)];
        p.trace.normal_filter = RecipeNormalFilter::ALL[choice(TraceField::Normal)];
        p.trace.mask_filter = RecipeMaskFilter::ALL[choice(TraceField::Mask)];
        p.trace.diagnostic = [
            RecipeDiagnostic::Beauty,
            RecipeDiagnostic::Normals,
            RecipeDiagnostic::Depth,
        ][choice(TraceField::Diagnostic)];
        p.trace.environment_intensity = self.environment_intensity;
        if let Some(profile) = crate::model_lighting::studio_profile(self.controls.light) {
            let neutral =
                cell_3d::render_recipe::RecipeBuiltinEnvironment::NeutralStudio.constant_radiance();
            p.trace.environment_intensity *= profile.ambient / neutral[0];
        }
        // Raster samples its cube with R(-angle); the trace shader's world-to-environment
        // lookup uses R(+angle). Preserve the same highlight and horizon direction.
        p.trace.environment_rotation_radians = -self.environment_rotation;
        p.trace.background = [
            RecipeBackground::Black,
            RecipeBackground::Environment,
            RecipeBackground::White,
            RecipeBackground::Gray,
            RecipeBackground::Transparent,
            // Non-environment backdrops (Studio / Color / Transparent) trace with
            // transparent coverage and composite at resolve time so switching them
            // never resets accumulated SPP.
            if uses_env_backdrop {
                RecipeBackground::Environment
            } else {
                RecipeBackground::Transparent
            },
        ][choice(TraceField::Background)];
        if p.trace.background == RecipeBackground::Environment
            && self.active_light_environment().is_some()
            && effective_backdrop == crate::model_controls::BackdropMode::Grounded
        {
            p.trace.grounded_background = self
                .controls
                .backdrop
                .dome(self.preview.backdrop_anchor(), [0.; 3]);
        }
        if ground_shadow_active && p.trace.background != RecipeBackground::Environment {
            let ground_height = self
                .controls
                .backdrop
                .ground_height_relative(self.preview.backdrop_anchor(), [0.; 3]);
            p.trace.shadow_catcher = Some(ShadowCatcher { ground_height });
        }
        p.validate().map_err(str::to_owned)?;
        Ok(p)
    }
    pub(super) fn disable_model_trace(&mut self, ui: &mut DeclarativeUi) {
        // An already-enabled preference makes Trace available on open. Only
        // observing it disabled first lets a later live enable select Trace.
        self.trace.follow_preference = true;
        if !self.trace.preference_enabled {
            return;
        }
        self.trace.preference_enabled = false;
        self.trace.authorized = false;
        self.trace.resume_after_playback = false;
        self.trace.resync_after_fit = false;
        self.trace.qualification_pending = false;
        self.trace.budget_resync_pending = false;
        self.trace.invalidate_view();
        self.trace.view.enabled = false;
        self.trace.view.paused = false;
        self.trace.view.cancelled = false;
        self.update_mode_availability(ui);
    }
    pub(super) fn control_trace_sampling(
        &mut self,
        ui: &mut DeclarativeUi,
        port: &mut impl PreviewProjectPort,
        asset: AssetId,
        cancel_or_restart: bool,
    ) -> bool {
        let view = &mut self.trace.view;
        if !view.enabled || !matches!(port.model_trace_enabled(), Ok(Some(true))) {
            return false;
        }
        if cancel_or_restart {
            view.cancelled = !view.cancelled;
            view.paused = false;
            if view.cancelled {
                view.producer.cancel();
                self.trace.invalidate_view();
                port.clear_model_trace_preview(asset);
            }
            self.sync_model_trace(ui, port, asset);
        } else if !view.cancelled {
            view.paused = !view.paused;
            view.producer.set_paused(view.paused || !view.qualified);
            if view.paused {
                view.withdraw();
            }
            self.set_message(ui, self.model_trace_status());
        } else {
            return false;
        }
        true
    }
    pub(super) fn sync_model_trace(
        &mut self,
        ui: &mut DeclarativeUi,
        port: &mut impl PreviewProjectPort,
        asset: AssetId,
    ) {
        self.trace.resync_after_fit = false;
        self.trace.qualification_pending = false;
        let mesh = matches!(self.data.as_deref(), Some(ModelPreviewData::Mesh { .. }));
        let setting = port.model_trace_enabled();
        match &setting {
            Ok(Some(true)) if !self.trace.preference_enabled => {
                self.trace.preference_enabled = true;
                self.update_mode_availability(ui);
            }
            Ok(Some(false)) => {
                let retire = self.trace.preference_enabled || self.mode == DisplayMode::Trace;
                self.disable_model_trace(ui);
                if retire {
                    port.clear_model_trace_preview(asset);
                }
                return;
            }
            _ => {}
        }
        self.trace.authorized = matches!(setting, Ok(Some(true)));
        if mesh {
            if self.playback.playing {
                self.trace.resume_after_playback |= self.mode == DisplayMode::Trace
                    || (self.trace.follow_preference && self.trace.authorized);
                if self.mode == DisplayMode::Trace {
                    self.set_display_mode(ui, DisplayMode::Material);
                }
            } else if self.trace.authorized
                && (self.trace.follow_preference || self.trace.resume_after_playback)
            {
                self.trace.resume_after_playback = false;
                if self.mode != DisplayMode::Trace {
                    self.set_display_mode(ui, DisplayMode::Trace);
                }
            }
        }
        if !mesh || self.mode != DisplayMode::Trace {
            if self.trace.view.enabled {
                self.trace.invalidate_view();
                self.trace.view.enabled = false;
                port.clear_model_trace_preview(asset);
            }
            return;
        }
        self.trace.view.enabled = true;
        if !self.trace.authorized {
            self.trace.discard_image |= self.trace.view.qualified;
            self.trace.view.hold_for_qualification();
            match setting {
                Err(error) => self.trace.fail(error),
                _ => self.trace.qualification_pending = true,
            }
            self.set_message(ui, self.model_trace_status());
            return;
        }
        if self.trace.view.cancelled {
            self.set_message(ui, self.model_trace_status());
            return;
        }
        if self.preview.fit_requested {
            self.trace.view.hold_for_qualification();
            return;
        }
        let size = ui
            .runtime()
            .scene()
            .with_widget(self.viewport, |w| w.bounds().size())
            .unwrap_or(Vec2::ZERO);
        if size.x < 1. || size.y < 1. {
            self.trace.view.hold_for_qualification();
            return;
        }
        self.trace.view_size = Some(size);
        let current = match self.trace_parameters(size) {
            Ok(parameters) => parameters,
            Err(error) => {
                self.trace.fail(error);
                return;
            }
        };
        if self.all_meshes_hidden {
            self.trace.invalidate_view();
            port.clear_model_trace_preview(asset);
            return;
        }
        let pose = ModelTracePose {
            hidden_nodes: Arc::clone(&self.preview.hidden_nodes),
            clip: self.selected_clip,
            time: if self.selected_clip.is_some() {
                self.playback.time
            } else {
                0.
            },
        };
        let environment = self.active_light_environment().cloned();
        let environment_digest = environment.as_ref().map(|e| e.prepared().digest());
        let phase_changed = self.trace.environment_digest != environment_digest
            || self.trace.pose.as_ref() != Some(&pose)
            || self.trace.parameters.as_ref().is_none_or(|submitted| {
                submitted.stage != current.stage
                    || submitted.lighting != current.lighting
                    || submitted.material_overrides != current.material_overrides
            });
        if phase_changed {
            self.trace.invalidate_view();
        }
        port.set_model_trace_cpu_residency(
            self.trace_external_cpu_upper_bytes()
                .saturating_add(self.trace.view.other_document_cpu),
            &self.model_trace_retained_inputs(),
        );
        let mut ready = port.model_trace_preview_data(asset);
        let mut parameters = current.clone();
        if !phase_changed && let Some(submitted) = &self.trace.parameters {
            // Keep the exact request while the model producer applies camera and
            // bounce edits. This also covers edits before the first reply arrives.
            parameters.camera.clone_from(&submitted.camera);
            parameters.trace.max_bounces = submitted.trace.max_bounces;
            parameters.trace.diffuse_bounces = submitted.trace.diffuse_bounces;
            parameters.trace.glossy_bounces = submitted.trace.glossy_bounces;
            parameters.trace.roulette_start = submitted.trace.roulette_start;
            // A size or SPP edit belongs to the live viewport. Keep the
            // original qualification even while its first reply is pending.
            let output = parameters.output.clone();
            parameters.output.size = submitted.output.size;
            parameters.output.samples_per_pixel = submitted.output.samples_per_pixel;
            if &parameters != submitted {
                parameters.output = output;
            }
        }
        if self.trace.parameters.as_ref() != Some(&parameters) {
            self.trace.generation = self
                .trace
                .generation
                .checked_add(1)
                .expect("model trace generation exhausted");
            self.trace.discard_image |= self.trace.view.qualified;
            self.trace.view.hold_for_qualification();
            self.trace.issue = None;
            self.trace.gpu_failed = false;
            self.trace.parameters = Some(parameters.clone());
            self.trace.pose = Some(pose.clone());
            self.trace.environment_digest = environment_digest;
        }
        let matches_request = |data: &crate::trace_recipe_data::TraceRecipePreviewData| {
            data.key().candidate_generation == self.trace.generation
                && data.definition().settings.parameters() == parameters
        };
        if ready.as_deref().is_none_or(|data| !matches_request(data)) {
            port.request_model_trace_preview(
                asset,
                &parameters,
                &pose,
                self.trace.generation,
                environment.as_ref(),
            );
            ready = port.model_trace_preview_data(asset);
        }
        if let Some(error) = port.model_trace_preview_error(asset) {
            self.trace.fail(error.into());
        } else if let Some(data) = ready.filter(|data| matches_request(data)) {
            if !self.trace.gpu_failed {
                let camera = match render::pathtrace::recipe_input::camera_at(
                    &current,
                    data.source_origin(),
                    data.prepared_origin(),
                ) {
                    Ok(camera) => camera,
                    Err(error) => {
                        self.trace.discard_image |= self.trace.showing_trace;
                        self.trace.view.hold_for_qualification();
                        self.trace.issue = Some(error);
                        self.set_message(ui, self.model_trace_status());
                        return;
                    }
                };
                let installed = self.trace.view.producer.set_data(Some(data));
                match installed {
                    Ok(()) => {
                        if self.trace.view.producer.set_model_camera(camera)
                            && !self.trace.view.paused
                        {
                            self.trace.last_motion = Some(Instant::now());
                        }
                        self.trace
                            .view
                            .producer
                            .set_model_denoise(self.controls.trace_denoise_mode());
                        self.trace.view.producer.set_model_sampling(&self.controls);
                        self.trace
                            .view
                            .producer
                            .set_model_target(current.output.samples_per_pixel);
                        self.trace.issue = None;
                        self.trace.view.qualified = true;
                        self.trace.view.producer.set_paused(self.trace.view.paused);
                    }
                    Err(error) => {
                        self.trace.gpu_failed = true;
                        self.trace.fail(error);
                    }
                }
            }
        } else {
            self.trace.discard_image |= self.trace.view.qualified;
            self.trace.view.hold_for_qualification();
        }
        self.set_message(ui, self.model_trace_status());
    }
    pub(super) fn trace_owns_viewport(&self) -> bool {
        self.active
            && self.trace.view.enabled
            && self.trace.authorized
            && !self.trace.view.cancelled
            && !self.all_meshes_hidden
            && self.trace.issue.is_none()
    }

    pub(super) fn encode_model_trace(
        &mut self,
        ui: &DeclarativeUi,
        frame: &mut eui_winit::UiGpuFrame<'_>,
    ) -> bool {
        if std::mem::take(&mut self.trace.discard_image) {
            frame.images.unregister(self.image);
            self.trace.showing_trace = false;
        }
        if !self.trace_owns_viewport() {
            self.trace.showing_trace = false;
            return false;
        }
        // The external image ID is shared with raster. Only a confirmed Trace
        // resolve can be retained while waiting for another camera.
        if !self.trace.showing_trace {
            frame.images.unregister(self.image);
        }
        if self.preview.fit_requested {
            return false;
        }
        let bounds = ui
            .runtime()
            .scene()
            .with_widget(self.viewport, |w| w.bounds())
            .unwrap_or(Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
        if self.trace.view_size != Some(bounds.size()) {
            let first = !self.trace.resync_after_fit;
            self.trace.resync_after_fit = true;
            self.trace.view.hold_for_qualification();
            if first && let Some(wake) = &self.trace.view.wake {
                wake();
            }
        }
        if !self.trace.view.qualified {
            return true;
        }
        let moving = self.trace.moving_at(Instant::now());
        let Some(viewport) = ModelViewport::new(
            bounds.size(),
            frame.scale_factor,
            frame.context.device().limits().max_texture_dimension_2d,
            self.controls.trace_scale(),
            moving.then(|| self.controls.trace_batch_pixels()),
        ) else {
            return true;
        };
        // Keep Host feedback active until the settle deadline even if the
        // reduced job completes early, without waiting for another input event.
        if moving || self.trace.view.producer.model_sample_size() != Some(viewport.sample) {
            self.feedback_pending = true;
        }
        self.trace.view.producer.set_model_viewport(viewport);
        self.trace.view.producer.set_model_exposure(self.exposure);
        self.trace
            .view
            .producer
            .set_model_display_profile(Some(self.controls.trace_display_profile()));
        self.trace
            .view
            .producer
            .set_model_denoise(viewport_denoise(self.controls.trace_denoise_mode(), moving));
        self.trace.view.producer.set_model_sampling(&self.controls);
        let resolve_background = if self.controls.trace_choice(TraceField::Background)
            == crate::model_controls::AUTO_TRACE_BACKGROUND
        {
            let studio = crate::model_lighting::studio_profile(self.controls.light).is_some();
            let dark_theme = scene_view::viewport_palette(&ui.runtime().scene().theme()).studio.r() < 128;
            match self.controls.backdrop.effective_mode(studio) {
                crate::model_controls::BackdropMode::Studio => {
                    let (top, bottom, vignette) =
                        crate::model_backdrop::BackdropSettings::studio_gradient_linear(dark_theme);
                    render::pathtrace::tracer::TraceResolveBackground::StudioGradient {
                        top,
                        bottom,
                        vignette,
                    }
                }
                crate::model_controls::BackdropMode::Color => {
                    render::pathtrace::tracer::TraceResolveBackground::Solid(
                        self.controls.backdrop.solid_color_linear(),
                    )
                }
                crate::model_controls::BackdropMode::Transparent => {
                    render::pathtrace::tracer::TraceResolveBackground::Transparent
                }
                crate::model_controls::BackdropMode::Infinite
                | crate::model_controls::BackdropMode::Grounded => {
                    if self.active_light_environment().is_some() {
                        render::pathtrace::tracer::TraceResolveBackground::Default
                    } else {
                        let (top, bottom, vignette) =
                            crate::model_backdrop::BackdropSettings::studio_gradient_linear(
                                dark_theme,
                            );
                        render::pathtrace::tracer::TraceResolveBackground::StudioGradient {
                            top,
                            bottom,
                            vignette,
                        }
                    }
                }
            }
        } else {
            render::pathtrace::tracer::TraceResolveBackground::Default
        };
        self.trace
            .view
            .producer
            .set_model_resolve_background(resolve_background);
        self.trace
            .view
            .producer
            .set_model_shadow_opacity(self.controls.backdrop.ground_shadow_opacity);
        #[cfg(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32")))]
        let previous = {
            let previous = self.trace.view.producer.final_status();
            self.trace.view.producer.set_final_denoise(
                self.controls.trace_choice(TraceField::FinalDenoise) == 1
                    && self.controls.trace_denoise_mode() != GpuDenoiseMode::Off,
                moving,
            );
            previous
        };
        match self.trace.view.encode(frame, self.image, bounds, true) {
            Ok(resolved) => {
                #[cfg(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32")))]
                if previous != self.trace.view.producer.final_status() {
                    self.feedback_pending = true;
                }
                self.trace.showing_trace = (resolved || self.trace.showing_trace)
                    && frame.images.get(self.image).is_some();
                true
            }
            Err(error) => {
                self.trace.showing_trace = false;
                self.trace.gpu_failed = true;
                self.trace.fail(error);
                self.feedback_pending = true;
                false
            }
        }
    }
}

#[cfg(test)]
#[path = "model_document_trace_tests.rs"]
mod tests;
