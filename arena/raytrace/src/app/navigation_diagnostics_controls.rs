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
        context_with_info().0
    }
    fn context_with_info() -> (RenderContext<'static>, wgpu::AdapterInfo) {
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
            let info = adapter.get_info();
            eprintln!("Native navigation GPU: {info:?}");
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
            (
                RenderContext::new(instance, device, queue, None, None),
                info,
            )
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

    const M45_BASELINE: &str = "27a6249f";
    const M45_EDGE: u32 = 256;
    const M45_SPP: u32 = 16;
    const M45_SEED: u32 = 81;
    const M45_TILE: u32 = 262_144;
    const M45_TRAJECTORY: [(NavigationKind, [f32; 2]); 6] = [
        (NavigationKind::Orbit, [12., -5.]),
        (NavigationKind::Pan, [7., -3.]),
        (NavigationKind::Zoom, [0., 20.]),
        (NavigationKind::Orbit, [-8., 4.]),
        (NavigationKind::Pan, [-5., 2.]),
        (NavigationKind::Zoom, [0., -12.]),
    ];

    fn m45_directory(name: &str) -> PathBuf {
        let base = PathBuf::from("/Volumes/App/codex/Cell-raytrace-qa/rt4l/runs");
        std::fs::create_dir_all(&base).unwrap();
        let directory = base.join(format!(
            "{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&directory).unwrap();
        eprintln!("M45_OUTPUT {}", directory.display());
        directory
    }
    fn m45_json(path: &std::path::Path, value: &Value) {
        crate::snapshot::write_artifact_new(path, |file| {
            serde_json::to_writer_pretty(file, value).map_err(|e| e.to_string())
        })
        .unwrap();
    }
    fn m45_hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }
    fn m45_sha(bytes: &[u8]) -> String {
        use sha2::Digest;
        m45_hex(&sha2::Sha256::digest(bytes))
    }
    fn m45_float_sha<const N: usize>(values: &[[f32; N]]) -> String {
        use sha2::Digest;
        let mut digest = sha2::Sha256::new();
        for row in values {
            for value in row {
                assert!(value.is_finite());
                digest.update(value.to_bits().to_le_bytes());
            }
        }
        m45_hex(&digest.finalize())
    }
    fn m45_checkpoint(app: &RaytraceApp) -> Value {
        use sha2::Digest;
        let job = app.job.as_ref().unwrap();
        assert!(job.is_complete());
        let image = job.image.as_ref().unwrap();
        assert_eq!((image.width, image.height), (M45_EDGE, M45_EDGE));
        assert_eq!(image.epoch, job.tracer.epoch());
        assert_eq!(image.invalid_samples, 0);
        assert_eq!(image.samples.len(), (M45_EDGE * M45_EDGE) as usize);
        assert!(image.samples.iter().all(|n| *n == M45_SPP));
        assert!(
            image
                .pixels
                .iter()
                .any(|pixel| pixel[..3].iter().any(|v| *v > 0.))
        );
        let albedo = image.albedo.as_ref().unwrap();
        let normals = image.normals.as_ref().unwrap();
        assert_eq!(albedo.len(), image.pixels.len());
        assert_eq!(normals.len(), image.pixels.len());
        let mut samples = sha2::Sha256::new();
        for value in &image.samples {
            samples.update(value.to_le_bytes());
        }
        serde_json::json!({
            "camera_bits": camera_bits(app.camera),
            "settings_bits": settings_bits(app.settings),
            "width": image.width, "height": image.height,
            "min_spp": image.min_spp(), "max_spp": M45_SPP,
            "seed": app.settings.seed, "epoch": image.epoch,
            "invalid_samples": image.invalid_samples,
            "byte_order": "little-endian f32 bits / u32 sample counts",
            "digests": {
                "raw_rgba_sha256": m45_float_sha(&image.pixels),
                "albedo_sha256": m45_float_sha(albedo),
                "normal_sha256": m45_float_sha(normals),
                "samples_sha256": m45_hex(&samples.finalize())
            }
        })
    }
    fn m45_intent(kind: NavigationKind, delta: [f32; 2]) -> ViewportIntent {
        let value = Vec2::new(delta[0], delta[1]);
        match kind {
            NavigationKind::Orbit => ViewportIntent::Orbit(value),
            NavigationKind::Pan => ViewportIntent::Pan(value),
            NavigationKind::Zoom => ViewportIntent::Zoom(value),
        }
    }
    fn m45_qualify(app: &mut RaytraceApp, abi: render::pathtrace::TraceAbi) {
        // loaded_app intentionally starts at 16px, orthographic and two bounces.
        // Replace every relevant quality field and reset through the real App.
        app.resolution = M45_EDGE;
        app.target_spp = M45_SPP;
        app.frame_budget = M45_TILE;
        app.camera = app.prepared.as_ref().unwrap().default_camera();
        assert_eq!(
            app.camera.projection,
            crate::input::TraceProjection::Perspective
        );
        app.settings.seed = M45_SEED;
        app.settings.max_bounces = 6;
        app.settings.diffuse_bounces = 6;
        app.settings.glossy_bounces = 6;
        app.last_navigation = None;
        app.reset_job();
        if abi != app.applied_buffer_abi {
            app.select_buffer_abi(crate::snapshot::buffer_abi_key(abi));
        }
        finish(app);
        assert_eq!(app.job.as_ref().unwrap().actual_abi(), abi);
        assert_eq!(
            (
                app.job.as_ref().unwrap().width,
                app.job.as_ref().unwrap().height
            ),
            (M45_EDGE, M45_EDGE)
        );
        assert_eq!(app.settings.max_bounces, 6);
        assert_eq!(app.settings.diffuse_bounces, 6);
        assert_eq!(app.settings.glossy_bounces, 6);
        assert_eq!(app.settings.seed, M45_SEED);
        let _ = m45_checkpoint(app);
    }
    fn m45_enable(app: &mut RaytraceApp, report: PathBuf) {
        assert!(app.navigation_diagnostics.is_none());
        app.navigation_diagnostics = Some(NavigationController::new(report).unwrap());
        // Existing qualified job gets an explicit diagnostic-only identity.
        app.navigation_job_replaced();
    }
    fn m45_warm_viewport(app: &mut RaytraceApp, ctx: &RenderContext<'_>, ui: &mut UiMeshRenderer) {
        // Measure navigation from an actually registered, GPU-resolved baseline;
        // initial resolve-pipeline construction is outside the request clock.
        assert!(app.navigation_diagnostics.is_none());
        let (encoder, pins) = gpu_frame(app, ctx, ui);
        assert!(
            ui.external_images()
                .get(app.trace_preview_image_id().unwrap())
                .is_some()
        );
        ctx.device_resources()
            .submit_tracked(encoder.finish(), pins)
            .unwrap();
        wait(ctx);
    }
    fn m45_record(
        app: &RaytraceApp,
        index: usize,
    ) -> crate::navigation_diagnostics::RecordSnapshot {
        app.navigation_diagnostics
            .as_ref()
            .unwrap()
            .report
            .snapshot_now()
            .records
            .iter()
            .nth(index)
            .copied()
            .unwrap()
    }
    fn m45_add_size(sizes: &mut Vec<[u32; 2]>, app: &RaytraceApp, forbid_preview: bool) {
        let job = app.job.as_ref().unwrap();
        let size = [job.width, job.height];
        if forbid_preview {
            assert_eq!(
                size,
                [M45_EDGE, M45_EDGE],
                "controlled expired request unexpectedly applied preview"
            );
        }
        if !sizes.contains(&size) {
            assert!(sizes.len() < 3, "unexpected unbounded size changes");
            sizes.push(size);
        }
    }
    fn m45_drive_full(
        app: &mut RaytraceApp,
        ctx: &RenderContext<'_>,
        ui: &mut UiMeshRenderer,
        index: usize,
        forbid_preview: bool,
    ) -> Value {
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut iterations = 0u32;
        let mut registry_changes = 0u32;
        let mut sizes = vec![];
        let mut separately_checked_registrations = [0u32; 2];
        loop {
            assert!(
                Instant::now() < deadline,
                "M45 request watchdog; not a speed threshold"
            );
            iterations += 1;
            // These are the actual App service and acquired-frame producer paths.
            // No synthetic input platform event or replacement Core pump is used.
            app.pump();
            assert!(!app.fatal);
            m45_add_size(&mut sizes, app, forbid_preview);
            let before = m45_record(app, index);
            let id = app.trace_preview_image_id().unwrap();
            let old = ui.external_images().get(id).cloned();
            let (encoder, pins) = gpu_frame(app, ctx, ui);
            m45_add_size(&mut sizes, app, forbid_preview);
            if ui
                .external_images()
                .get(id)
                .is_some_and(|new| old.as_ref().is_none_or(|old| !Arc::ptr_eq(old, new)))
            {
                registry_changes += 1;
            }
            let registered = m45_record(app, index);
            for (phase, (old, new)) in [
                (before.preview, registered.preview),
                (before.full, registered.full),
            ]
            .into_iter()
            .enumerate()
            {
                if old.registered_seconds.is_none() && new.registered_seconds.is_some() {
                    assert!(new.publication_observed_seconds.is_some());
                    assert!(
                        new.ui_encoder_done_seconds.is_none(),
                        "registration preceded this encoder submission"
                    );
                    separately_checked_registrations[phase] += 1;
                }
            }
            ctx.device_resources()
                .submit_tracked(encoder.finish(), pins)
                .unwrap();
            wait(ctx);
            let done = m45_record(app, index);
            for stage in [done.preview, done.full] {
                if let Some(end) = stage.ui_encoder_done_seconds {
                    let publication = stage.publication_observed_seconds.unwrap();
                    let registration = stage.registered_seconds.unwrap();
                    assert!(
                        publication >= 0. && publication <= registration && registration <= end
                    );
                    assert!(!stage.guard_pending && stage.abandoned_seconds.is_none());
                }
            }
            assert_eq!(app.resolution, M45_EDGE);
            assert_eq!(app.target_spp, M45_SPP);
            assert_eq!(app.frame_budget, M45_TILE);
            assert_eq!(app.settings.max_bounces, 6);
            let job = app.job.as_ref().unwrap();
            if done.full.ui_encoder_done_seconds.is_some()
                && job.is_complete()
                && (job.width, job.height) == (M45_EDGE, M45_EDGE)
            {
                assert_eq!(separately_checked_registrations[1], 1);
                return serde_json::json!({
                    "iterations": iterations, "actual_external_registry_changes": registry_changes,
                    "observed_working_sizes": sizes,
                    "independent_registration_before_submit_checks": {"preview": separately_checked_registrations[0], "full": separately_checked_registrations[1]},
                    "checkpoint": m45_checkpoint(app)
                });
            }
        }
    }
    fn m45_gpu(info: &wgpu::AdapterInfo, ctx: &RenderContext<'_>) -> Value {
        serde_json::json!({
            "adapter_name": info.name, "backend": format!("{:?}", info.backend),
            "device_type": format!("{:?}", info.device_type),
            "driver": info.driver, "driver_info": info.driver_info,
            "enabled_storage_buffers_per_shader_stage": ctx.device().limits().max_storage_buffers_per_shader_stage,
            "has_window_or_surface": ctx.surface().is_some()
        })
    }
    fn m45_source(prepared: &PreparedScene) -> Value {
        serde_json::json!({
            "name": prepared.name(), "kind": "compiled procedural Cornell fixture",
            "prepared_input_profile": crate::prepare::PREPARED_INPUT_PROFILE,
            "prepared_input_sha256": m45_hex(&prepared.render_input_digest()),
            "compiled_source_sha256": m45_sha(include_bytes!("../samples.rs")),
            "triangles": prepared.triangle_count(), "instances": prepared.instance_count(),
            "origin": prepared.origin(), "bounds": prepared.bounds()
        })
    }
    fn m45_percentiles(mut values: Vec<f64>) -> Value {
        if values.is_empty() {
            return serde_json::json!({"n":0,"p50_seconds":null,"p95_seconds":null,"p99_seconds":null});
        }
        assert!(values.iter().all(|value| value.is_finite() && *value >= 0.));
        values.sort_by(f64::total_cmp);
        let quantile = |percent: usize| values[(values.len() * percent).div_ceil(100) - 1];
        serde_json::json!({
            "n": values.len(), "min_seconds": values[0], "max_seconds": values[values.len()-1],
            "p50_seconds": quantile(50), "p95_seconds": quantile(95), "p99_seconds": quantile(99),
            "method":"exact nearest-rank, conditional on retained stage reach"
        })
    }
    fn m45_aggregate(reports: &[Value], abi: &str) -> Value {
        let rows = reports
            .iter()
            .flat_map(|report| records(report))
            .filter(|row| row["request"]["buffer_abi"] == abi)
            .collect::<Vec<_>>();
        let mut phases = serde_json::Map::new();
        for phase in ["preview", "full"] {
            let mut stages = serde_json::Map::new();
            for stage in [
                "publication_observed_seconds",
                "registered_seconds",
                "ui_encoder_done_seconds",
            ] {
                let values = rows
                    .iter()
                    .filter_map(|row| row[phase][stage].as_f64())
                    .collect::<Vec<_>>();
                stages.insert(
                    stage.into(),
                    serde_json::json!({
                        "eligible": rows.len(), "reached": values.len(),
                        "arrival_rate": values.len() as f64 / rows.len() as f64,
                        "conditional_latency": m45_percentiles(values)
                    }),
                );
            }
            phases.insert(phase.into(), Value::Object(stages));
        }
        serde_json::json!({"abi":abi,"requests":rows.len(),"phases":phases})
    }

    #[test]
    #[ignore = "M45 actual GPU fixed semantic trajectory; 6 fresh jobs, run serially, no Window"]
    fn native_navigation_m45_fixed_trajectory_four_and_eight_abi_three_repeats() {
        let _serial = GPU_SERIAL.lock().unwrap_or_else(|p| p.into_inner());
        let directory = m45_directory("fixed-trajectory");
        let (ctx, info) = context_with_info();
        assert_eq!(
            info.backend,
            wgpu::Backend::Metal,
            "this recorded Native acceptance is Metal-qualified"
        );
        assert!(ctx.surface().is_none());
        let errors = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let prepared = Arc::new(crate::prepare::prepare(&crate::samples::cornell_box()).unwrap());
        let source = m45_source(&prepared);
        let initial_camera = prepared.default_camera();
        let mut reference_checkpoints: Option<Vec<Value>> = None;
        let mut reports = vec![];
        let mut run_summaries = vec![];
        let intents = M45_TRAJECTORY
            .iter()
            .map(|(kind, delta)| serde_json::json!({"kind":kind,"semantic_delta":delta}))
            .collect::<Vec<_>>();
        m45_json(
            &directory.join("plan.json"),
            &serde_json::json!({
                "baseline_commit":M45_BASELINE,"compiled_controller_test_source_sha256":m45_sha(include_bytes!("navigation_diagnostics_controls.rs")),
                "source":source,"gpu":m45_gpu(&info,&ctx),"initial_camera_bits":camera_bits(initial_camera),
                "edge":M45_EDGE,"spp":M45_SPP,"seed":M45_SEED,"max_diffuse_glossy_bounces":6,"requested_tile":M45_TILE,
                "trajectory":intents,"repeats_per_abi":3,"ordering":"repeat outer, compact4 then extended8",
            "qualification":"loaded_app 16px orthographic baseline is replaced by Cornell perspective, 256px, 16SPP and six bounces; reset, completed and baseline viewport registered/GPU-resolved before recording",
                "scope":"no Window, no surface, no compositor or screen timestamps; actual App pump/encode_gpu_frame registry and resolve command-buffer callbacks",
                "driver":"serial blocking Device::poll Wait after acquired-frame producer submission; shared device/pipeline cache, fresh job and UI per run; not a natural window event-loop cadence",
                "policy":"unmodified 250ms navigation window; no artificial clock changes in this trajectory"
            }),
        );
        for repeat in 1..=3 {
            for abi in [
                render::pathtrace::TraceAbi::Compact4,
                render::pathtrace::TraceAbi::Extended8,
            ] {
                let key = crate::snapshot::buffer_abi_key(abi);
                let label = format!("{key}-repeat-{repeat:02}");
                let report_path = directory.join(format!("{label}.navigation.json"));
                let mut app = loaded_app(&ctx, prepared.clone(), None);
                m45_qualify(&mut app, abi);
                assert_eq!(camera_bits(app.camera), camera_bits(initial_camera));
                let mut ui =
                    UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
                m45_warm_viewport(&mut app, &ctx, &mut ui);
                m45_enable(&mut app, report_path.clone());
                let mut checkpoints = vec![];
                for (index, (kind, delta)) in M45_TRAJECTORY.into_iter().enumerate() {
                    let before = camera_bits(app.camera);
                    app.navigate(m45_intent(kind, delta));
                    assert_ne!(camera_bits(app.camera), before);
                    let evidence = m45_drive_full(&mut app, &ctx, &mut ui, index, false);
                    assert!(Arc::ptr_eq(app.prepared.as_ref().unwrap(), &prepared));
                    assert_eq!(m45_source(&prepared), source);
                    if let Some(reference) = &reference_checkpoints {
                        assert_eq!(
                            evidence["checkpoint"]["camera_bits"],
                            reference[index]["checkpoint"]["camera_bits"]
                        );
                        assert_eq!(
                            evidence["checkpoint"]["settings_bits"],
                            reference[index]["checkpoint"]["settings_bits"]
                        );
                        assert_eq!(
                            evidence["checkpoint"]["digests"],
                            reference[index]["checkpoint"]["digests"],
                            "same-seed full Raw/guides differ for {label} intent {index}"
                        );
                    }
                    eprintln!(
                        "M45_TRAJECTORY_CHECKPOINT {label} intent={} full16=valid",
                        index + 1
                    );
                    checkpoints.push(evidence);
                }
                if reference_checkpoints.is_none() {
                    reference_checkpoints = Some(checkpoints.clone());
                }
                app.navigation_close_report();
                let report: Value =
                    serde_json::from_slice(&std::fs::read(&report_path).unwrap()).unwrap();
                assert_eq!(report["valid"], true);
                assert_eq!(report["complete"], true);
                assert_eq!(records(&report).len(), M45_TRAJECTORY.len());
                assert_eq!(
                    report["summary"]["visible_successful"],
                    M45_TRAJECTORY.len()
                );
                let shader_sources = render::pathtrace::shader_sources_for_abi(abi);
                let run = serde_json::json!({
                    "label":label,"baseline_commit":M45_BASELINE,"repeat":repeat,"abi":key,
                    "renderer_profile":crate::snapshot::renderer_profile(abi, app.job.as_ref().unwrap().tracer.compiled_transport()),
                    "trace_shader_sha256":m45_sha(shader_sources[0].1.as_bytes()),
                    "resolve_shader_sha256":m45_sha(shader_sources[1].1.as_bytes()),
                    "source":source,"gpu":m45_gpu(&info,&ctx),"navigation_report":report_path,
                    "trajectory":intents,"checkpoints":checkpoints,"summary":report["summary"],
                    "raw_and_guides_check":"finite, no invalid samples, all pixels exactly 16SPP, same-seed full checkpoints match first-run byte SHA across repeats and ABIs"
                });
                m45_json(&directory.join(format!("{label}.evidence.json")), &run);
                run_summaries.push(run);
                reports.push(report);
            }
        }
        assert!(pollster::block_on(errors.pop()).is_none());
        m45_json(
            &directory.join("summary.json"),
            &serde_json::json!({
                "baseline_commit":M45_BASELINE,"source":source,"gpu":m45_gpu(&info,&ctx),
                "runs":run_summaries,"request_count":36,
                "compact4":m45_aggregate(&reports,"compact4"),"extended8":m45_aggregate(&reports,"extended8"),
                "validation_errors":0,
                "limitations":["3 repeats of one 6-intent trajectory per ABI; small paired repeated sample, no population confidence claim", "conditional pXX and arrival rates only; not screen latency or all-GUI input p95", "no Window/surface/compositor; actual Native controller/registry/GPU resolve encoder path", "blocking per-frame test driver and warm shared device differ from real-window scheduling", "same-seed byte hashes validate checkpoints, not physical truth or unbiased rendering"]
            }),
        );
        eprintln!("M45_TRAJECTORY_COMPLETE {}", directory.display());
    }

    #[test]
    #[ignore = "M45 actual GPU controlled Host retirement across 250ms; mechanism fixture, no Window"]
    fn native_navigation_m45_expired_request_skips_preview_and_completed_low_copy_can_publish() {
        let _serial = GPU_SERIAL.lock().unwrap_or_else(|p| p.into_inner());
        let directory = m45_directory("controlled-cross-window");
        let (ctx, info) = context_with_info();
        assert_eq!(info.backend, wgpu::Backend::Metal);
        let errors = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let prepared = Arc::new(crate::prepare::prepare(&crate::samples::cornell_box()).unwrap());
        let mut app = loaded_app(&ctx, prepared.clone(), None);
        m45_qualify(&mut app, render::pathtrace::TraceAbi::Compact4);
        let mut ui = UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
        m45_warm_viewport(&mut app, &ctx, &mut ui);
        let report_path = directory.join("mechanism.navigation.json");
        m45_enable(&mut app, report_path.clone());
        app.job
            .as_mut()
            .unwrap()
            .enable_batch_diagnostics()
            .unwrap();

        // Real old-view sample commands are submitted by production advance.
        // We leave its callback unobserved while accepting the navigation.
        app.reset_job();
        app.pump();
        let old = app.job.as_ref().unwrap();
        assert!(old.pending() && ctx.device_resources().has_pending_frames());
        let old_epoch = old.tracer.epoch();
        let old_batches = old.batch_diagnostics().unwrap();
        assert_eq!(old_batches.sampling.submitted, 1);
        assert_eq!(
            old_batches.sampling.sample_pixels,
            u64::from(M45_EDGE * M45_EDGE)
        );
        assert_eq!(old_batches.sampling.max_tile, M45_EDGE * M45_EDGE);
        let before_camera = app.camera;
        app.navigate(ViewportIntent::Orbit(Vec2::new(12., -4.)));
        assert_ne!(camera_bits(before_camera), camera_bits(app.camera));
        assert!(app.job.as_ref().unwrap().pending());
        let frozen_request = m45_record(&app, 0).request;
        assert_eq!(frozen_request.epoch_fence, old_epoch);
        // Explicitly expire the *Host navigation window*, without editing any
        // Core readiness, completion guard, sampler, callback, or GPU metadata.
        app.last_navigation = Some(
            Instant::now()
                .checked_sub(Duration::from_millis(251))
                .unwrap(),
        );
        let skipped = m45_drive_full(&mut app, &ctx, &mut ui, 0, true);
        let skipped_record = m45_record(&app, 0);
        assert!(
            skipped_record
                .preview
                .publication_observed_seconds
                .is_none()
        );
        assert!(skipped_record.preview.registered_seconds.is_none());
        assert!(skipped_record.preview.ui_encoder_done_seconds.is_none());
        assert!(skipped_record.full.ui_encoder_done_seconds.is_some());
        let after_skip_batches = app.job.as_ref().unwrap().batch_diagnostics().unwrap();
        assert!(after_skip_batches.valid);
        assert_eq!(
            after_skip_batches.sampling.sample_pixels,
            u64::from(M45_EDGE * M45_EDGE) * u64::from(after_skip_batches.sampling.submitted)
        );

        // Now actually encode an entire low-res sweep and its publication copy.
        // GPU work finishes while the App has not yet retired/swapped the front.
        app.navigate(ViewportIntent::Pan(Vec2::new(5., -2.)));
        app.pump();
        let low = app.job.as_ref().unwrap();
        assert_eq!((low.width, low.height), (128, 128));
        assert!(low.pending() && low.tracer.publication_pending());
        let low_epoch = low.tracer.epoch();
        let low_encoded_batches = low.batch_diagnostics().unwrap();
        assert_eq!(
            low_encoded_batches.sampling.submitted,
            after_skip_batches.sampling.submitted + 1
        );
        assert_eq!(
            low_encoded_batches.sampling.sample_pixels,
            after_skip_batches.sampling.sample_pixels + 128 * 128
        );
        wait(&ctx);
        assert!(app.job.as_ref().unwrap().tracer.publication_pending());
        assert_ne!(
            app.job
                .as_ref()
                .unwrap()
                .tracer
                .presented_view()
                .unwrap()
                .epoch,
            low_epoch
        );
        app.last_navigation = Some(
            Instant::now()
                .checked_sub(Duration::from_millis(251))
                .unwrap(),
        );
        app.pump();
        let restored = app.job.as_ref().unwrap();
        let front = restored.tracer.presented_view().unwrap();
        assert_eq!(
            front.epoch, low_epoch,
            "retirement polls completed publication before applying reset"
        );
        assert_eq!(front.size, (128, 128));
        assert_eq!(front.settings.max_bounces, 3);
        assert_eq!(front.settings.diffuse_bounces, 3);
        assert_eq!(front.settings.glossy_bounces, 3);
        assert_eq!((restored.width, restored.height), (M45_EDGE, M45_EDGE));
        assert!(restored.tracer.epoch() > low_epoch);
        assert!(
            m45_record(&app, 1)
                .preview
                .publication_observed_seconds
                .is_some()
        );
        let retired_evidence = serde_json::json!({
            "published_low_epoch":front.epoch,"published_low_size":[front.size.0,front.size.1],
            "published_low_settings_bits":settings_bits(front.settings),
            "current_working_epoch":restored.tracer.epoch(),"current_working_size":[restored.width,restored.height]
        });
        let completed_low = m45_drive_full(&mut app, &ctx, &mut ui, 1, false);
        let both = m45_record(&app, 1);
        assert!(
            both.preview.registered_seconds.is_some()
                && both.preview.ui_encoder_done_seconds.is_some()
        );
        assert!(both.full.ui_encoder_done_seconds.is_some());
        let final_batches = app.job.as_ref().unwrap().batch_diagnostics().unwrap();
        assert!(final_batches.valid);
        app.navigation_close_report();
        let report: Value = serde_json::from_slice(&std::fs::read(&report_path).unwrap()).unwrap();
        assert_eq!(report["valid"], true);
        assert_eq!(report["complete"], true);
        assert_eq!(records(&report).len(), 2);
        assert!(pollster::block_on(errors.pop()).is_none());
        m45_json(
            &directory.join("mechanism.evidence.json"),
            &serde_json::json!({
                "baseline_commit":M45_BASELINE,"compiled_controller_test_source_sha256":m45_sha(include_bytes!("navigation_diagnostics_controls.rs")),
                "gpu":m45_gpu(&info,&ctx),"source":m45_source(&prepared),"navigation_report":report_path,
                "synthetic_fixture":"last_navigation explicitly backdated 251ms; no claim that natural GPU execution took 250ms",
                "core_metadata_source":"actual EncodedJobBatch.sampling_tile, aggregated by production M43 Host batch diagnostics",
                "expired_before_first_retirement": {"old_epoch":old_epoch,"old_submitted_batch_metadata":old_batches,"frozen_request":frozen_request,"result":skipped,"batch_metadata_after":after_skip_batches},
                "low_copy_completed_before_restore_retirement": {"encoded_low_epoch":low_epoch,"batch_metadata_after_encoding":low_encoded_batches,"retirement_front_and_working":retired_evidence,"result":completed_low},
                "final_batch_metadata":final_batches,"validation_errors":0,
                "limitations":["mechanism regression using an explicit synthetic navigation age, not a natural-load performance sample", "no Window, compositor, screen timestamps or confirmed user-visible stall/flicker root cause", "first case intentionally performs no App pump inside the navigation window; the old GPU command was submitted and Core remained pending", "second case proves publication can precede restore reset when the actual low-copy receipt is ready"]
            }),
        );
        eprintln!("M45_CROSS_WINDOW_COMPLETE {}", directory.display());
    }
}
