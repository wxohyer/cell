//! Optional Native semantic-navigation observations. This controller never changes
//! the view, sampling policy, navigation deadline, GPU scheduling, or author data.
use super::*;
use crate::{
    cpu_budget::{CpuOwned, host_cpu_budget},
    navigation_diagnostics::{
        NavigationDiagnostics, NavigationKind, NavigationPhase, NavigationRenderMode,
        NavigationRequest, NavigationToken, NavigationView, RegistrationObservation,
        StageObservation,
    },
};
use render::{core::device_resources::DeviceResources, pathtrace::tracer::PresentedView};
use std::{mem::size_of, sync::Weak};

pub(super) struct NavigationController {
    report: NavigationDiagnostics,
    state: CpuOwned<ControllerState>,
}
struct ControllerState {
    scene: OwnerIdentity<PreparedScene>,
    device: OwnerIdentity<DeviceResources>,
    job: u64,
    registration: u64,
    exhausted: bool,
    active: Option<ActiveNavigation>,
}
struct OwnerIdentity<T> {
    owner: Weak<T>,
    sequence: u64,
    present: bool,
}
impl<T> Default for OwnerIdentity<T> {
    fn default() -> Self {
        Self {
            owner: Weak::new(),
            sequence: 0,
            present: false,
        }
    }
}
impl<T> OwnerIdentity<T> {
    fn observe(&mut self, current: Option<&Arc<T>>) -> Option<u64> {
        let Some(current) = current else {
            self.present = false;
            self.owner = Weak::new();
            return Some(0);
        };
        let owner = Arc::downgrade(current);
        if !self.present || !Weak::ptr_eq(&self.owner, &owner) {
            self.sequence = self.sequence.checked_add(1)?;
            self.owner = owner;
            self.present = true;
        }
        Some(self.sequence)
    }
}
#[derive(Clone, Copy)]
struct ActiveNavigation {
    token: NavigationToken,
    request: NavigationRequest,
    publications: [Option<StageObservation>; 3],
    registered: [bool; 3],
}
#[derive(Clone, Copy)]
pub(super) struct NavigationStart {
    at: Instant,
    before: TraceCamera,
    kind: NavigationKind,
}
#[derive(Clone, Copy)]
pub(super) struct NavigationFrame {
    token: NavigationToken,
    observation: StageObservation,
}

fn camera_bits(camera: TraceCamera) -> [u32; 17] {
    let TraceCamera {
        position,
        target,
        up,
        fov_y,
        projection,
        aspect_ratio,
        near,
        far,
    } = camera;
    let (projection, height) = match projection {
        crate::input::TraceProjection::Perspective => (0, 0),
        crate::input::TraceProjection::Orthographic { half_height } => (1, half_height.to_bits()),
    };
    [
        position[0].to_bits(),
        position[1].to_bits(),
        position[2].to_bits(),
        target[0].to_bits(),
        target[1].to_bits(),
        target[2].to_bits(),
        up[0].to_bits(),
        up[1].to_bits(),
        up[2].to_bits(),
        fov_y.to_bits(),
        projection,
        height,
        u32::from(aspect_ratio.is_some()),
        aspect_ratio.unwrap_or(0.).to_bits(),
        near.to_bits(),
        u32::from(far.is_some()),
        far.unwrap_or(0.).to_bits(),
    ]
}
fn settings_bits(settings: TraceSettings) -> [u32; 20] {
    use cell_3d::render_recipe::{RecipeMaskFilter, RecipeNormalFilter, RecipeSampling};
    // Exhaustive destructuring makes a future sampling field a compile-time identity review.
    let TraceSettings {
        mask_filter,
        normal_filter,
        sampling,
        shadow_catcher,
        grounded_background,
        seed,
        max_bounces,
        diffuse_bounces,
        glossy_bounces,
        roulette_start,
        environment_rotation,
        environment_intensity,
        debug_mode,
        background_mode,
    } = settings;
    let dome = grounded_background.unwrap_or_default();
    [
        match mask_filter {
            RecipeMaskFilter::MipThreshold => 0,
            RecipeMaskFilter::PrimaryBase => 1,
        },
        match normal_filter {
            RecipeNormalFilter::Renormalize => 0,
            RecipeNormalFilter::UnitMeanVmfGgx => 1,
        },
        match sampling {
            RecipeSampling::CounterHash => 0,
            RecipeSampling::Sobol4 => 1,
        },
        u32::from(shadow_catcher.is_some()),
        shadow_catcher.map_or(0., |v| v.ground_height).to_bits(),
        u32::from(grounded_background.is_some()),
        dome.capture_height.to_bits(),
        dome.radius.to_bits(),
        dome.ground_height.to_bits(),
        dome.center[0].to_bits(),
        dome.center[1].to_bits(),
        seed,
        max_bounces,
        diffuse_bounces,
        glossy_bounces,
        roulette_start,
        environment_rotation.to_bits(),
        environment_intensity.to_bits(),
        debug_mode,
        background_mode,
    ]
}
fn view(camera: TraceCamera, settings: TraceSettings, size: (u32, u32)) -> NavigationView {
    NavigationView {
        camera_bits: camera_bits(camera),
        settings_bits: settings_bits(settings),
        size: [size.0, size.1],
    }
}
fn mode(mode: raster_controls::RenderMode) -> NavigationRenderMode {
    match mode {
        raster_controls::RenderMode::Trace => NavigationRenderMode::Trace,
        raster_controls::RenderMode::Raster => NavigationRenderMode::Raster,
        raster_controls::RenderMode::Split => NavigationRenderMode::Split,
    }
}
fn phase_index(phase: NavigationPhase) -> usize {
    match phase {
        NavigationPhase::Preview => 0,
        NavigationPhase::Full => 1,
        NavigationPhase::Equivalent => 2,
    }
}
fn match_publication(request: NavigationRequest, front: PresentedView) -> Option<StageObservation> {
    // A -> B -> A must wait for a newly applied epoch. Never label an already
    // completed A front with the new A intent's timestamp.
    if front.epoch <= request.epoch_fence || front.host_view_tag != request.material_tag {
        return None;
    }
    let actual = view(front.camera, front.settings, front.size);
    let phase = if request.preview == request.full && actual == request.full {
        NavigationPhase::Equivalent
    } else if actual == request.preview {
        NavigationPhase::Preview
    } else if actual == request.full {
        NavigationPhase::Full
    } else {
        return None;
    };
    Some(StageObservation {
        phase,
        epoch: front.epoch,
        view: actual,
    })
}

impl NavigationController {
    fn new(path: PathBuf) -> Result<Self, String> {
        // Fixed optional controller state is admitted in addition to the
        // collector's own bounded records. Weak identities retain no GPU/Scene.
        let bytes = size_of::<Self>();
        let mut phase = host_cpu_budget()
            .reserve(bytes)
            .map_err(|e| e.to_string())?;
        let report = NavigationDiagnostics::new(path)?;
        let state = phase
            .own(
                ControllerState {
                    scene: Default::default(),
                    device: Default::default(),
                    job: 0,
                    registration: 0,
                    exhausted: false,
                    active: None,
                },
                bytes,
            )
            .map_err(|e| e.to_string())?;
        Ok(Self { report, state })
    }
    fn cancel(&mut self, reason: &'static str) {
        if let Some(active) = self.state.active.take() {
            self.report.cancel_now(active.token, reason);
        }
    }
    fn identities(&mut self, app: &RaytraceApp) -> Option<(u64, u64)> {
        if self.state.exhausted {
            return None;
        }
        let scene = self.state.scene.observe(app.prepared.as_ref());
        let device = self
            .state
            .device
            .observe(app.job.as_ref().map(|job| &job.domain));
        match (scene, device) {
            (Some(scene), Some(device)) => Some((scene, device)),
            _ => {
                self.state.exhausted = true;
                self.cancel("identity_counter_exhausted");
                None
            }
        }
    }
    fn job_replaced(&mut self) {
        self.cancel("job_replaced");
        match self.state.job.checked_add(1) {
            Some(next) => self.state.job = next,
            None => self.state.exhausted = true,
        }
    }
    fn accept(&mut self, app: &RaytraceApp, started: NavigationStart) {
        if camera_bits(started.before) == camera_bits(app.camera) {
            self.report.no_op_now();
            return;
        }
        // A diagnostic never repairs or mutates the actual view. Invalid
        // computed cameras remain renderer/controller errors, not responses.
        let size = app.camera.output_extent(app.resolution);
        let valid = app.prepared.as_ref().is_some_and(|prepared| {
            render::pathtrace::CameraSnapshot::new(
                app.camera,
                prepared.origin(),
                prepared.bounds(),
                size,
            )
            .is_ok()
        });
        if app.prepared.is_some() && !valid {
            self.cancel("invalid_camera");
            return;
        }
        let Some((scene, device)) = self.identities(app) else {
            return;
        };
        let mut preview = app.settings;
        preview.max_bounces = preview.max_bounces.min(3);
        preview.diffuse_bounces = preview.diffuse_bounces.min(3);
        preview.glossy_bounces = preview.glossy_bounces.min(3);
        let request = NavigationRequest {
            kind: started.kind,
            scene,
            job: if app.job.is_some() { self.state.job } else { 0 },
            device,
            material_tag: app.material_generation,
            epoch_fence: app.job.as_ref().map_or(0, |job| job.tracer.epoch()),
            buffer_abi: crate::snapshot::buffer_abi_key(
                app.job
                    .as_ref()
                    .map_or(app.applied_buffer_abi, |job| job.actual_abi()),
            ),
            render_mode: mode(app.render_mode),
            preview: view(
                app.camera,
                preview,
                app.camera.output_extent(app.resolution.min(128)),
            ),
            full: view(app.camera, app.settings, size),
            requested_tile: app.frame_budget,
            target_spp: app.target_spp,
        };
        if let Some(previous) = self.state.active.take() {
            self.report.supersede_now(previous.token);
        }
        let Some(token) = self.report.accept_at(started.at, request) else {
            return;
        };
        self.state.active = Some(ActiveNavigation {
            token,
            request,
            publications: [None; 3],
            registered: [false; 3],
        });
        if scene == 0 || device == 0 || request.job == 0 {
            self.cancel("missing_owner");
        }
    }
    fn validate(&mut self, app: &RaytraceApp) -> bool {
        let Some((scene, device)) = self.identities(app) else {
            return false;
        };
        let Some(active) = self.state.active else {
            return false;
        };
        let request = active.request;
        if scene != request.scene
            || device != request.device
            || app.job.is_none()
            || self.state.job != request.job
            || app.material_generation != request.material_tag
            || app.job.as_ref().is_some_and(|job| {
                crate::snapshot::buffer_abi_key(job.actual_abi()) != request.buffer_abi
            })
        {
            self.cancel("identity_changed");
            return false;
        }
        if mode(app.render_mode) != request.render_mode {
            self.cancel("render_mode_changed");
            return false;
        }
        if view(
            app.camera,
            app.settings,
            app.camera.output_extent(app.resolution),
        ) != request.full
            || app.frame_budget != request.requested_tile
            || app.target_spp != request.target_spp
        {
            self.cancel("configuration_changed");
            return false;
        }
        true
    }
    fn observe(&mut self, app: &RaytraceApp) {
        if !self.validate(app) {
            return;
        }
        if app.fatal || app.job.as_ref().is_some_and(|job| job.cancelled) {
            self.cancel(if app.fatal { "fatal" } else { "cancelled" });
            return;
        }
        let Some(front) = app.job.as_ref().and_then(|job| job.tracer.presented_view()) else {
            return;
        };
        let active = self.state.active.as_mut().unwrap();
        let Some(observation) = match_publication(active.request, front) else {
            return;
        };
        let index = phase_index(observation.phase);
        if active.publications[index].is_none()
            && self
                .report
                .publication_observed_now(active.token, observation)
        {
            active.publications[index] = Some(observation);
        }
    }
    fn frame(&self, app: &RaytraceApp) -> Option<NavigationFrame> {
        if app.render_mode == raster_controls::RenderMode::Raster {
            return None;
        }
        let active = self.state.active?;
        let front = app.job.as_ref()?.tracer.presented_view()?;
        let observation = match_publication(active.request, front)?;
        let index = phase_index(observation.phase);
        if active.registered[index] || active.publications[index] != Some(observation) {
            return None;
        }
        Some(NavigationFrame {
            token: active.token,
            observation,
        })
    }
    fn registered(
        &mut self,
        app: &RaytraceApp,
        frame: &mut UiGpuFrame<'_>,
        frozen: NavigationFrame,
    ) {
        if !self.validate(app)
            || self.frame(app).is_none_or(|now| {
                now.token != frozen.token || now.observation != frozen.observation
            })
        {
            return;
        }
        let Some(image) = app
            .trace_preview_image_id()
            .and_then(|id| frame.images.get(id))
        else {
            return;
        };
        let Some(sequence) = self.state.registration.checked_add(1) else {
            self.state.exhausted = true;
            self.cancel("registration_counter_exhausted");
            return;
        };
        self.state.registration = sequence;
        let size = image.size();
        let observation = RegistrationObservation {
            publication: frozen.observation,
            sequence,
            output_size: [size.0, size.1],
            render_mode: mode(app.render_mode),
            exposure_bits: app.exposure.to_bits(),
            display_profile: app.display_profile.key(),
        };
        if let Some(guard) = self.report.registered_now(frozen.token, observation) {
            self.state.active.as_mut().unwrap().registered[phase_index(frozen.observation.phase)] =
                true;
            // This exact encoder is submitted by EUI after app/UI composition.
            // Dropping it before submission abandons the guard; no GPU handle,
            // App, Scene or Domain is retained by this completion callback.
            frame
                .encoder
                .on_submitted_work_done(move || guard.complete_now());
        }
    }
}

impl RaytraceApp {
    pub(super) fn navigation_diagnostics_from_env(&mut self) {
        let Some(path) = std::env::var_os("RAYTRACE_NAVIGATION_REPORT") else {
            return;
        };
        match NavigationController::new(PathBuf::from(path)) {
            Ok(controller) => {
                self.navigation_diagnostics = Some(controller);
                if self.job.is_some() {
                    self.navigation_job_replaced();
                }
            }
            Err(error) => eprintln!("Navigation diagnostics disabled: {error}"),
        }
    }
    pub(super) fn navigation_started(&self, intent: ViewportIntent) -> Option<NavigationStart> {
        self.navigation_diagnostics.as_ref()?;
        let kind = match intent {
            ViewportIntent::Orbit(_) => NavigationKind::Orbit,
            ViewportIntent::Pan(_) => NavigationKind::Pan,
            ViewportIntent::Zoom(_) => NavigationKind::Zoom,
            _ => return None,
        };
        Some(NavigationStart {
            at: Instant::now(),
            before: self.camera,
            kind,
        })
    }
    pub(super) fn navigation_accepted(&mut self, started: Option<NavigationStart>) {
        let Some(started) = started else { return };
        if let Some(mut diagnostics) = self.navigation_diagnostics.take() {
            diagnostics.accept(self, started);
            self.navigation_diagnostics = Some(diagnostics);
        }
    }
    pub(super) fn navigation_job_replaced(&mut self) {
        if let Some(diagnostics) = &mut self.navigation_diagnostics {
            diagnostics.job_replaced();
        }
    }
    pub(super) fn navigation_invalidate(&mut self, reason: &'static str) {
        if let Some(diagnostics) = &mut self.navigation_diagnostics {
            diagnostics.cancel(reason);
        }
    }
    pub(super) fn navigation_validate_configuration(&mut self) {
        if let Some(mut diagnostics) = self.navigation_diagnostics.take() {
            diagnostics.validate(self);
            self.navigation_diagnostics = Some(diagnostics);
        }
    }
    pub(super) fn navigation_observe_publication(&mut self) {
        if let Some(mut diagnostics) = self.navigation_diagnostics.take() {
            diagnostics.observe(self);
            self.navigation_diagnostics = Some(diagnostics);
        }
    }
    pub(super) fn navigation_frame_snapshot(&self) -> Option<NavigationFrame> {
        self.navigation_diagnostics.as_ref()?.frame(self)
    }
    pub(super) fn navigation_registered(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        frozen: Option<NavigationFrame>,
    ) {
        let Some(frozen) = frozen else { return };
        if let Some(mut diagnostics) = self.navigation_diagnostics.take() {
            diagnostics.registered(self, frame, frozen);
            self.navigation_diagnostics = Some(diagnostics);
        }
    }
    pub(super) fn navigation_close_report(&mut self) {
        if let Some(diagnostics) = self.navigation_diagnostics.take() {
            if let Err(error) = diagnostics.report.close_and_export_now() {
                eprintln!("Navigation diagnostics report failed: {error}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use render::{
        RenderContext, UiMeshRenderer,
        core::{
            device_profile::{self, GpuRequirements},
            frame_resources::FrameResourceBudget,
            resource_budget::FramePins,
        },
    };
    use serde_json::Value;
    use std::{sync::Mutex, time::Duration};

    static GPU_SERIAL: Mutex<()> = Mutex::new(());
    fn path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "raytrace-navigation-{name}-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }
    fn empty_app() -> RaytraceApp {
        RaytraceApp::with_catalog(
            AssetCatalog {
                root: PathBuf::new(),
                models: vec![],
                environments: vec![],
                unavailable_models: vec![],
                counts: Default::default(),
                diagnostics: vec![],
            },
            false,
        )
    }
    fn context() -> RenderContext<'static> {
        pollster::block_on(async {
            let instance = Arc::new(wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle(),
            ));
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    apply_limit_buckets: false,
                    ..Default::default()
                })
                .await
                .unwrap();
            eprintln!("Native navigation GPU: {:?}", adapter.get_info());
            let mut profile = device_profile::for_adapter(
                &adapter,
                GpuRequirements {
                    required_compute_storage_buffers: 8,
                    preferred_compute_storage_buffers: 8,
                },
            )
            .unwrap();
            profile.limits.max_storage_buffers_per_shader_stage = 8;
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    required_limits: profile.limits,
                    ..Default::default()
                })
                .await
                .unwrap();
            RenderContext::new(instance, device, queue, None, None)
        })
    }
    fn loaded_app(
        ctx: &RenderContext<'_>,
        prepared: Arc<PreparedScene>,
        report: Option<PathBuf>,
    ) -> RaytraceApp {
        let mut app = empty_app();
        if let Some(report) = report {
            app.navigation_diagnostics = Some(NavigationController::new(report).unwrap());
        }
        app.resolution = 16;
        app.target_spp = 2;
        app.frame_budget = 64;
        app.settings = TraceSettings {
            seed: 81,
            max_bounces: 2,
            diffuse_bounces: 2,
            glossy_bounces: 2,
            background_mode: 4,
            ..Default::default()
        };
        app.camera = TraceCamera {
            position: [0., 1., 5.],
            target: [0., 1., 0.],
            projection: crate::input::TraceProjection::Orthographic { half_height: 2. },
            ..Default::default()
        };
        app.prepared = Some(prepared);
        app.domain = Some(ctx.device_resources().clone());
        // Production pump creates the HostJob and executes its identity hook.
        finish(&mut app);
        let _ = app.runtime_mut().render(Vec2::new(1280., 840.));
        app
    }
    fn wait(ctx: &RenderContext<'_>) {
        ctx.device()
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(20)),
            })
            .unwrap();
    }
    fn finish(app: &mut RaytraceApp) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            assert!(Instant::now() < deadline, "navigation fixture stalled");
            app.pump();
            assert!(!app.fatal, "actual Host pump failed");
            if app.job.as_ref().is_some_and(|job| job.is_complete()) {
                break;
            }
            app.domain
                .as_ref()
                .unwrap()
                .device()
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(Duration::from_secs(20)),
                })
                .unwrap();
        }
    }
    fn gpu_frame(
        app: &mut RaytraceApp,
        ctx: &RenderContext<'_>,
        ui: &mut UiMeshRenderer,
    ) -> (wgpu::CommandEncoder, FramePins) {
        let mut encoder = ctx.device().create_command_encoder(&Default::default());
        let mut pins = ctx.device_resources().new_frame().unwrap();
        let mut resources = FrameResourceBudget::new(Default::default());
        app.encode_gpu_frame(&mut UiGpuFrame {
            context: ctx,
            encoder: &mut encoder,
            pins: &mut pins,
            images: ui.external_images_mut(),
            resources: &mut resources,
            logical_size: Vec2::new(1280., 840.),
            physical_size: (1280, 840),
            scale_factor: 1.,
        });
        (encoder, pins)
    }
    fn snapshot(app: &RaytraceApp) -> Value {
        serde_json::to_value(
            app.navigation_diagnostics
                .as_ref()
                .unwrap()
                .report
                .snapshot_now(),
        )
        .unwrap()
    }
    fn records(value: &Value) -> &[Value] {
        value["records"].as_array().unwrap()
    }
    fn same_bits<const N: usize>(left: &[[f32; N]], right: &[[f32; N]]) {
        assert_eq!(left.len(), right.len());
        for (left, right) in left.iter().zip(right) {
            for (left, right) in left.iter().zip(right) {
                assert_eq!(left.to_bits(), right.to_bits());
            }
        }
    }

    #[test]
    fn metadata_matching_rejects_old_epoch_and_distinguishes_effective_settings() {
        let camera = TraceCamera::default();
        let full = TraceSettings::default();
        let mut preview = full;
        preview.max_bounces = 3;
        preview.diffuse_bounces = 3;
        preview.glossy_bounces = 3;
        let request = NavigationRequest {
            kind: NavigationKind::Orbit,
            scene: 1,
            job: 1,
            device: 1,
            material_tag: 7,
            epoch_fence: 9,
            buffer_abi: "compact4",
            render_mode: NavigationRenderMode::Trace,
            preview: view(camera, preview, (128, 128)),
            full: view(camera, full, (512, 512)),
            requested_tile: 262144,
            target_spp: 64,
        };
        let mut front = PresentedView {
            size: (128, 128),
            epoch: 9,
            camera,
            settings: preview,
            host_view_tag: 7,
        };
        assert!(match_publication(request, front).is_none());
        front.epoch = 10;
        assert_eq!(
            match_publication(request, front).unwrap().phase,
            NavigationPhase::Preview
        );
        front.settings = full;
        assert!(
            match_publication(request, front).is_none(),
            "full settings at low size are not declared preview"
        );
        front.size = (512, 512);
        assert_eq!(
            match_publication(request, front).unwrap().phase,
            NavigationPhase::Full
        );
        front.host_view_tag = 8;
        assert!(match_publication(request, front).is_none());
        front.host_view_tag = 7;
        front.camera.near = 0.1;
        assert!(
            match_publication(request, front).is_none(),
            "camera clipping is identity"
        );
        let equal = NavigationRequest {
            preview: request.full,
            ..request
        };
        front.camera = camera;
        assert_eq!(
            match_publication(equal, front).unwrap().phase,
            NavigationPhase::Equivalent
        );
    }

    #[test]
    fn weak_owner_ids_do_not_reuse_addresses_or_retain_owners() {
        let mut identities = OwnerIdentity::default();
        let first = Arc::new(3u32);
        assert_eq!(identities.observe(Some(&first)), Some(1));
        assert_eq!(identities.observe(Some(&first)), Some(1));
        assert_eq!(Arc::strong_count(&first), 1);
        let second = Arc::new(3u32);
        assert_eq!(identities.observe(Some(&second)), Some(2));
        drop(first);
        assert_eq!(identities.observe(None), Some(0));
        assert_eq!(identities.observe(Some(&second)), Some(3));
    }

    #[test]
    #[ignore = "actual Native controller/GPU/registry path; run serially, no Window"]
    fn native_navigation_publication_registration_completion_and_output_equivalence() {
        let _serial = GPU_SERIAL.lock().unwrap_or_else(|p| p.into_inner());
        let ctx = context();
        let errors = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let prepared = Arc::new(crate::prepare::prepare(&crate::samples::cornell_box()).unwrap());
        let report_path = path("equivalence");
        let mut off = loaded_app(&ctx, prepared.clone(), None);
        let mut on = loaded_app(&ctx, prepared, Some(report_path.clone()));
        let mut ui = UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
        // Initial registration has no navigation identity. It must preserve the
        // optional controller without creating a phantom successful request.
        let (encoder, pins) = gpu_frame(&mut on, &ctx, &mut ui);
        assert!(on.navigation_diagnostics.is_some());
        assert!(records(&snapshot(&on)).is_empty());
        ctx.device_resources()
            .submit_tracked(encoder.finish(), pins)
            .unwrap();
        wait(&ctx);
        let intent = ViewportIntent::Zoom(Vec2::new(0., 16.));
        off.navigate(intent);
        on.navigate(intent);
        finish(&mut off);
        finish(&mut on);
        let a = off.job.as_ref().unwrap().image.as_ref().unwrap();
        let b = on.job.as_ref().unwrap().image.as_ref().unwrap();
        same_bits(&a.pixels, &b.pixels);
        same_bits(a.albedo.as_ref().unwrap(), b.albedo.as_ref().unwrap());
        same_bits(a.normals.as_ref().unwrap(), b.normals.as_ref().unwrap());
        assert_eq!(a.samples, b.samples);
        assert_eq!(on.frame_budget, 64);
        assert_eq!(on.resolution, 16);
        assert_eq!(on.settings.max_bounces, 2);
        let published = snapshot(&on);
        let stage = &records(&published)[0]["equivalent"];
        assert!(stage["publication_observed_seconds"].is_number());
        assert!(stage["registered_seconds"].is_null());
        assert!(stage["ui_encoder_done_seconds"].is_null());
        let (encoder, pins) = gpu_frame(&mut on, &ctx, &mut ui);
        let registered = snapshot(&on);
        assert!(
            on.navigation_diagnostics.is_some(),
            "a frame without a new observation must not drop the controller"
        );
        let stage = &records(&registered)[0]["equivalent"];
        assert!(stage["registered_seconds"].is_number());
        assert!(
            stage["ui_encoder_done_seconds"].is_null(),
            "registration is before submit"
        );
        ctx.device_resources()
            .submit_tracked(encoder.finish(), pins)
            .unwrap();
        wait(&ctx);
        let completed = snapshot(&on);
        assert!(records(&completed)[0]["equivalent"]["ui_encoder_done_seconds"].is_number());
        // A repeated external target flip resolving the same front is no new response.
        let (encoder, pins) = gpu_frame(&mut on, &ctx, &mut ui);
        ctx.device_resources()
            .submit_tracked(encoder.finish(), pins)
            .unwrap();
        wait(&ctx);
        assert_eq!(records(&snapshot(&on)), records(&completed));
        on.navigate(ViewportIntent::Zoom(Vec2::ZERO));
        let no_op = snapshot(&on);
        assert_eq!(records(&no_op).len(), 1);
        assert_eq!(no_op["summary"]["no_op_count"], 1);
        on.navigation_close_report();
        let saved: Value = serde_json::from_slice(&std::fs::read(&report_path).unwrap()).unwrap();
        assert_eq!(records(&saved).len(), 1);
        assert!(saved["closed"].as_bool().unwrap());
        assert!(pollster::block_on(errors.pop()).is_none());
        eprintln!("NATIVE_NAVIGATION_REPORT {}", report_path.display());
    }

    #[test]
    #[ignore = "actual Native controller epoch and ABI transaction; run serially, no Window"]
    fn native_navigation_return_to_camera_and_owner_changes_do_not_accept_old_front() {
        let _serial = GPU_SERIAL.lock().unwrap_or_else(|p| p.into_inner());
        let ctx = context();
        let errors = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let prepared = Arc::new(crate::prepare::prepare(&crate::samples::cornell_box()).unwrap());
        let mut app = loaded_app(&ctx, prepared, Some(path("identity")));
        let original = app.camera;
        let old_epoch = app
            .job
            .as_ref()
            .unwrap()
            .tracer
            .presented_view()
            .unwrap()
            .epoch;
        app.navigate(ViewportIntent::Pan(Vec2::new(16., 0.)));
        app.navigate(ViewportIntent::Pan(Vec2::new(-16., 0.)));
        assert_eq!(camera_bits(app.camera), camera_bits(original));
        app.navigation_observe_publication();
        assert_eq!(
            app.job
                .as_ref()
                .unwrap()
                .tracer
                .presented_view()
                .unwrap()
                .epoch,
            old_epoch
        );
        assert!(app.navigation_frame_snapshot().is_none());
        assert!(
            app.navigation_diagnostics
                .as_ref()
                .unwrap()
                .state
                .active
                .unwrap()
                .publications
                .iter()
                .all(Option::is_none)
        );
        let before = snapshot(&app);
        assert_eq!(records(&before).len(), 2);
        assert_eq!(records(&before)[0]["status"], "superseded");
        finish(&mut app);
        let after = snapshot(&app);
        assert!(records(&after)[1]["equivalent"]["publication_observed_seconds"].is_number());
        assert!(
            app.job
                .as_ref()
                .unwrap()
                .tracer
                .presented_view()
                .unwrap()
                .epoch
                > old_epoch
        );
        app.navigate(ViewportIntent::Zoom(Vec2::new(0., 8.)));
        app.material_generation += 1;
        app.navigation_observe_publication();
        assert_eq!(records(&snapshot(&app))[2]["reason"], "identity_changed");
        app.job
            .as_mut()
            .unwrap()
            .tracer
            .set_host_view_tag(app.material_generation);
        app.navigate(ViewportIntent::Zoom(Vec2::new(0., 8.)));
        let old_job = app.navigation_diagnostics.as_ref().unwrap().state.job;
        app.select_buffer_abi("extended8");
        assert_eq!(
            app.applied_buffer_abi,
            render::pathtrace::TraceAbi::Extended8
        );
        assert!(app.navigation_diagnostics.as_ref().unwrap().state.job > old_job);
        assert_eq!(records(&snapshot(&app))[3]["reason"], "job_replaced");
        app.navigate(ViewportIntent::Zoom(Vec2::new(0., 8.)));
        app.frame_budget = 32;
        app.navigation_observe_publication();
        assert_eq!(
            records(&snapshot(&app))[4]["reason"],
            "configuration_changed"
        );
        app.frame_budget = 64;
        app.navigate(ViewportIntent::Zoom(Vec2::new(0., 8.)));
        app.target_spp = 3;
        app.navigation_observe_publication();
        assert_eq!(
            records(&snapshot(&app))[5]["reason"],
            "configuration_changed"
        );
        assert!(pollster::block_on(errors.pop()).is_none());
    }

    #[test]
    #[ignore = "actual registered resolve encoder abandonment; run serially, no Window"]
    fn native_navigation_abandoned_encoder_and_raster_registration_are_not_successes() {
        let _serial = GPU_SERIAL.lock().unwrap_or_else(|p| p.into_inner());
        let ctx = context();
        let errors = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let prepared = Arc::new(crate::prepare::prepare(&crate::samples::cornell_box()).unwrap());
        let mut app = loaded_app(&ctx, prepared, Some(path("abandoned")));
        app.navigate(ViewportIntent::Zoom(Vec2::new(0., 8.)));
        finish(&mut app);
        let mut ui = UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
        let (encoder, pins) = gpu_frame(&mut app, &ctx, &mut ui);
        let registered = snapshot(&app);
        assert!(records(&registered)[0]["equivalent"]["registered_seconds"].is_number());
        drop(encoder);
        drop(pins);
        let abandoned = snapshot(&app);
        assert!(records(&abandoned)[0]["equivalent"]["abandoned_seconds"].is_number());
        assert!(records(&abandoned)[0]["equivalent"]["ui_encoder_done_seconds"].is_null());
        app.set_render_mode("raster");
        app.navigate(ViewportIntent::Zoom(Vec2::new(0., 8.)));
        finish(&mut app);
        let raster = snapshot(&app);
        let stage = &records(&raster)[1]["equivalent"];
        assert!(stage["publication_observed_seconds"].is_number());
        assert_eq!(stage["registration_applicable"], false);
        assert!(stage["registered_seconds"].is_null());
        assert!(app.navigation_frame_snapshot().is_none());
        assert!(pollster::block_on(errors.pop()).is_none());
    }
}
