//! Window-independent bounded job pump. Presentation only advances at whole-image boundaries.
use super::{
    TraceAbi,
    input::TraceCamera,
    prepare::PreparedScene,
    tracer::{PathTracer, ReadbackTicket, TraceImage, TraceSettings, TraceTile},
};
use crate::core::{
    device_resources::DeviceResources,
    frame_resources::{FixedNoWakeFrameQualification, FrameResourceBudget, FrameResourceLimits},
    resource_budget::FramePins,
};
use std::sync::{
    Arc, Weak,
    atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
};

pub use super::job_work::{EncodedJobWork, EncodedReadbackWork};

type DecodedImage<G> = (TraceImage, G, Option<super::tracer::VerifiedSweepProof>);

#[cfg(all(test, not(target_arch = "wasm32")))]
mod validation_tests;

pub type Wake = Arc<dyn Fn() + Send + Sync>;

const ENCODED: u8 = 1;
const SUBMITTED: u8 = 2;
const COMPLETED: u8 = 3;
const ABANDONED: u8 = 4;
/// Host receipt for one encoded batch. An abandoned encoder releases the pending state.
/// Move into `into_completion()` only after a successful tracked submission.
pub struct EncodedJobBatch {
    ready: Arc<AtomicBool>,
    outcome: Arc<AtomicU8>,
    wake: Option<Wake>,
    work: super::job_work::EncodedJobWork,
}
impl EncodedJobBatch {
    /// The actual frozen tile, only when this encoder contains a sample dispatch.
    /// None may still contain uploads, readback, publication or other work; Some
    /// does not imply GPU completion and a sampling batch can also publish a frame.
    pub fn sampling_tile(&self) -> Option<TraceTile> {
        self.work.sampling_tile
    }
    /// Fixed actual encoder facts; submission/completion must be observed separately.
    pub fn work_summary(&self) -> super::job_work::EncodedJobWork {
        self.work
    }
    pub fn into_completion(self) -> impl FnOnce() + Send + 'static {
        self.outcome.store(SUBMITTED, Ordering::Release);
        batch_completion(self)
    }
}
pub(crate) fn batch_completion(batch: EncodedJobBatch) -> impl FnOnce() + Send + 'static {
    move || {
        batch.outcome.store(COMPLETED, Ordering::Release);
        batch.ready.store(true, Ordering::Release);
        if let Some(wake) = &batch.wake {
            wake();
        }
    }
}
impl Drop for EncodedJobBatch {
    fn drop(&mut self) {
        if self.outcome.load(Ordering::Acquire) != COMPLETED {
            self.outcome.store(ABANDONED, Ordering::Release);
            self.ready.store(true, Ordering::Release);
            if let Some(wake) = &self.wake {
                wake();
            }
        }
    }
}

#[cfg(test)]
mod static_callback_tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    #[test]
    fn completion_factory_preserves_submitted_complete_abandon_and_capture_lifetime() {
        for complete in [false, true] {
            let ready = Arc::new(AtomicBool::new(false));
            let outcome = Arc::new(AtomicU8::new(ENCODED));
            let wake_count = Arc::new(AtomicUsize::new(0));
            let captured = wake_count.clone();
            let batch = EncodedJobBatch {
                ready: ready.clone(),
                outcome: outcome.clone(),
                wake: Some(Arc::new(move || {
                    captured.fetch_add(1, Ordering::Relaxed);
                })),
                work: EncodedJobWork {
                    sampling_tile: Some(TraceTile { start: 0, count: 1 }),
                    publication_copy_bytes: 80,
                    ..Default::default()
                },
            };
            assert_eq!(batch.sampling_tile(), batch.work_summary().sampling_tile);
            assert_eq!(batch.work_summary().publication_copy_bytes, 80);
            let callback = batch.into_completion();
            assert_eq!(
                RenderJob::static_known_cpu_metadata(TraceAbi::Compact4)
                    .unwrap()
                    .batch_completion_callback_box_bytes,
                std::mem::size_of_val(&callback) as u64
            );
            assert_eq!(
                RenderJob::static_known_cpu_metadata(TraceAbi::Extended8)
                    .unwrap()
                    .batch_completion_callback_box_bytes,
                std::mem::size_of_val(&callback) as u64
            );
            assert_eq!(outcome.load(Ordering::Acquire), SUBMITTED);
            assert_eq!(Arc::strong_count(&ready), 2);
            assert_eq!(Arc::strong_count(&outcome), 2);
            if complete {
                callback();
            } else {
                drop(callback);
            }
            assert_eq!(
                outcome.load(Ordering::Acquire),
                if complete { COMPLETED } else { ABANDONED }
            );
            assert!(ready.load(Ordering::Acquire));
            assert_eq!(wake_count.load(Ordering::Relaxed), 1);
            assert_eq!(Arc::strong_count(&ready), 1);
            assert_eq!(Arc::strong_count(&outcome), 1);
            assert_eq!(Arc::strong_count(&wake_count), 1);
        }
    }
}
struct BatchCommit {
    next_pixel: u32,
    completes_sweep: bool,
}

/// A Host can freeze this before asynchronous CPU preparation. It is tied to
/// this exact job instance and consumed by one accepted synchronous apply.
#[derive(Clone, Debug)]
pub struct InstanceRefitRequest {
    owner: Weak<()>,
    generation: u64,
}

const STATIC_ACTIVE: u8 = 0;
const STATIC_DRAIN: u8 = 1;
const STATIC_VIOLATION: u8 = 2;
const STATIC_UNSUPPORTED: &str =
    "Unsupported operation or changed owner/configuration in static recipe profile";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct StaticRecipeConfig {
    pub abi: TraceAbi,
    pub size: (u32, u32),
    pub camera: TraceCamera,
    pub settings: TraceSettings,
    pub target_spp: u32,
    pub tile_pixels: u32,
    pub epoch: u32,
}
impl StaticRecipeConfig {
    fn matches(&self, current: Self, desired_size: (u32, u32)) -> bool {
        *self == current && self.size == desired_size
    }
    fn validate(&self) -> Result<(), String> {
        if !self.camera.fov_y.is_finite()
            || self.size.0 == 0
            || self.size.1 == 0
            || self.size.0 > 8192
            || self.size.1 > 8192
            || !(1..=65536).contains(&self.target_spp)
            || !(1..=1_048_576).contains(&self.tile_pixels)
        {
            return Err("Invalid static recipe dimensions or sampling budget".into());
        }
        super::tracer::validate_settings(self.settings)?;
        super::camera::frame(self.camera, self.size.0, self.size.1)?;
        Ok(())
    }
}
/// One shared runtime restriction record, never an authoring authority. The two
/// Arc handles alias existing owners; only this record introduces an allocation.
pub(super) struct StaticRecipeProfile {
    pub config: StaticRecipeConfig,
    pub domain: Arc<DeviceResources>,
    pub tracer_identity: Arc<AtomicU64>,
    frame_qualification: Option<Arc<FixedNoWakeFrameQualification>>,
    mode: StaticRecipeMode,
}
struct StaticRecipeMode(AtomicU8);
impl StaticRecipeMode {
    fn active(&self) -> bool {
        self.0.load(Ordering::Acquire) == STATIC_ACTIVE
    }
    fn drain(&self) {
        self.0.store(STATIC_DRAIN, Ordering::Release);
    }
    fn violate(&self) {
        let _ = self.0.compare_exchange(
            STATIC_ACTIVE,
            STATIC_VIOLATION,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }
    fn draining(&self) -> bool {
        self.0.load(Ordering::Acquire) == STATIC_DRAIN
    }
}
impl StaticRecipeProfile {
    pub(super) fn validate_frame(&self, frame: &FrameResourceBudget) -> Result<(), String> {
        self.check_active()?;
        if self
            .frame_qualification
            .as_ref()
            .is_some_and(|owner| !owner.matches_frame(frame))
        {
            return Err(self.reject());
        }
        Ok(())
    }
    pub fn active(&self) -> bool {
        self.mode.active()
    }
    pub fn drain(&self) {
        self.mode.drain();
    }
    pub fn violate(&self) {
        self.mode.violate();
    }
    pub fn reject(&self) -> String {
        self.drain();
        STATIC_UNSUPPORTED.into()
    }
    pub fn check_active(&self) -> Result<(), String> {
        if self.active() {
            Ok(())
        } else {
            Err(self.reject())
        }
    }
}
/// Stack-only view of actual job restrictions; normal progress/receipts do not
/// appear here, since they remain legal after the first pristine qualification.
#[derive(Clone, Copy, Default)]
struct StaticJobRestrictions {
    request_generation: u64,
    refit_deferred: bool,
    wake: bool,
    presentation: bool,
    raw_publish: bool,
    cancelled: bool,
    reset: bool,
}
impl StaticJobRestrictions {
    fn allows_work(self) -> bool {
        self.request_generation == 0
            && !self.refit_deferred
            && !self.wake
            && !self.presentation
            && !self.raw_publish
            && !self.cancelled
            && !self.reset
    }
}

pub struct RenderJob {
    refit_request_owner: Arc<()>,
    refit_request_generation: u64,
    refit_snapshot_deferred: bool,
    pub tracer: PathTracer,
    pub domain: Arc<DeviceResources>,
    pub camera: TraceCamera,
    pub settings: TraceSettings,
    pub target_spp: u32,
    pub paused: bool,
    pub cancelled: bool,
    pub image: Option<Arc<TraceImage>>,
    // A published image is normally read many times by frame-demand and completion
    // polling. Weak identity keeps the result valid even for public image replacement
    // and prevents in-place mutation of the cached Arc through Arc::get_mut.
    published_min_spp: Option<(Weak<TraceImage>, u32)>,
    pub width: u32,
    pub height: u32,
    /// Pixel budget, independent from UI redraw rate. A 512px image fits one batch.
    pub tile_pixels: u32,
    pub presentation_enabled: bool,
    raw_publish_requested: bool,
    first_publication_spp: u32,
    ready: Arc<AtomicBool>,
    batch_outcome: Option<Arc<AtomicU8>>,
    wake: Option<Wake>,
    tile_start: u32,
    completed_sweeps: u32,
    pending_commit: Option<BatchCommit>,
    desired_size: (u32, u32),
    readback: Option<ReadbackTicket>,
    reset_pending: bool,
    snapshot_requested: bool,
    viewport_presentation: bool,
    pub snapshot_serial: u64,
    diagnostic_failed: bool,
    submission_invalid: bool,
    // Last: keeps the original domain alive through receipt and tracer drops.
    static_profile: Option<Arc<StaticRecipeProfile>>,
}
impl RenderJob {
    pub fn new(
        domain: Arc<DeviceResources>,
        scene: Arc<PreparedScene>,
        camera: TraceCamera,
        width: u32,
        height: u32,
        target_spp: u32,
    ) -> Result<Self, String> {
        Self::new_with_abi(
            domain,
            scene,
            camera,
            width,
            height,
            target_spp,
            TraceAbi::Compact4,
        )
    }
    pub fn new_with_abi(
        domain: Arc<DeviceResources>,
        scene: Arc<PreparedScene>,
        camera: TraceCamera,
        width: u32,
        height: u32,
        target_spp: u32,
        abi: TraceAbi,
    ) -> Result<Self, String> {
        if !(1..=65536).contains(&target_spp) {
            return Err("目标 SPP 必须在 1–65536 之间".into());
        }
        let tracer = PathTracer::new_with_abi(domain.clone(), scene, width, height, abi)?;
        Ok(Self::from_fresh_tracer(
            domain, tracer, camera, width, height, target_spp,
        ))
    }
    /// Progressive GPU presentation for a disposable viewport with no image export.
    pub fn new_viewport(
        domain: Arc<DeviceResources>,
        scene: Arc<PreparedScene>,
        camera: TraceCamera,
        size: (u32, u32),
        target_spp: u32,
    ) -> Result<Self, String> {
        let mut job = Self::new(domain, scene, camera, size.0, size.1, target_spp)?;
        job.viewport_presentation = true;
        Ok(job)
    }

    fn from_fresh_tracer(
        domain: Arc<DeviceResources>,
        tracer: PathTracer,
        camera: TraceCamera,
        width: u32,
        height: u32,
        target_spp: u32,
    ) -> Self {
        Self {
            refit_request_owner: Arc::new(()),
            refit_request_generation: 0,
            refit_snapshot_deferred: false,
            tracer,
            domain,
            camera,
            settings: TraceSettings::default(),
            target_spp,
            paused: false,
            cancelled: false,
            image: None,
            published_min_spp: None,
            width,
            height,
            tile_pixels: 262144,
            presentation_enabled: true,
            raw_publish_requested: false,
            first_publication_spp: 1,
            ready: Arc::new(AtomicBool::new(true)),
            batch_outcome: None,
            wake: None,
            tile_start: 0,
            completed_sweeps: 0,
            pending_commit: None,
            desired_size: (width, height),
            readback: None,
            reset_pending: false,
            snapshot_requested: false,
            viewport_presentation: false,
            snapshot_serial: 0,
            diagnostic_failed: false,
            submission_invalid: false,
            static_profile: None,
        }
    }
    /// Controlled first rough Recipe. The request carries no capability flag;
    /// source and actual configuration derive the private owner before GPU work.
    pub fn new_controlled_normalview_r1(
        domain: Arc<DeviceResources>,
        source: &super::input::TraceScene,
        camera: TraceCamera,
        settings: TraceSettings,
        size: (u32, u32),
        target_spp: u32,
        abi: TraceAbi,
        frame_limits: Option<FrameResourceLimits>,
    ) -> Result<Self, String> {
        let owner = super::controlled_rough::R1SourceQualification::check(
            source, camera, settings, size, target_spp, abi,
        )?;
        let scene = Arc::new(super::prepare::prepare_with_qualification(
            owner.scene(),
            &|| false,
            Some(&owner),
        )?);
        Self::from_controlled_plan(
            domain,
            scene,
            camera,
            settings,
            size,
            target_spp,
            abi,
            frame_limits,
        )
    }
    pub(in crate::pathtrace) fn from_controlled_plan(
        domain: Arc<DeviceResources>,
        scene: Arc<PreparedScene>,
        camera: TraceCamera,
        settings: TraceSettings,
        size: (u32, u32),
        target_spp: u32,
        abi: TraceAbi,
        frame_limits: Option<FrameResourceLimits>,
    ) -> Result<Self, String> {
        let owner = scene
            .controlled_r1
            .ok_or("Controlled Recipe plan has no private source qualification")?;
        if owner.camera != camera
            || owner.settings != settings
            || owner.size != size
            || owner.spp != target_spp
        {
            return Err(
                "Controlled Recipe plan configuration differs from its prepared owner".into(),
            );
        }
        let tracer = PathTracer::new_owned_profile(domain.clone(), scene, size.0, size.1, abi)?;
        let mut job = Self::from_fresh_tracer(domain, tracer, camera, size.0, size.1, target_spp);
        job.settings = settings;
        job.tile_pixels = 4096;
        job.presentation_enabled = false;
        job.qualify_static_recipe_profile_with_frame_policy(frame_limits)?;
        Ok(job)
    }
    fn static_recipe_config(&self) -> StaticRecipeConfig {
        StaticRecipeConfig {
            abi: self.actual_abi(),
            size: (self.width, self.height),
            camera: self.camera,
            settings: self.settings,
            target_spp: self.target_spp,
            tile_pixels: self.tile_pixels,
            epoch: self.tracer.epoch(),
        }
    }
    fn static_restrictions(&self) -> StaticJobRestrictions {
        StaticJobRestrictions {
            request_generation: self.refit_request_generation,
            refit_deferred: self.refit_snapshot_deferred,
            wake: self.wake.is_some(),
            presentation: self.presentation_enabled,
            raw_publish: self.raw_publish_requested,
            cancelled: self.cancelled,
            reset: self.reset_pending,
        }
    }
    /// Freeze the actual fresh job after applying all saved recipe settings.
    /// Requalification cannot replace the original record or clear its latch.
    pub fn qualify_static_recipe_profile(&mut self) -> Result<(), String> {
        self.qualify_static_recipe_profile_with_frame_policy(None)
    }
    /// Freeze this actual fresh Job with a private fixed-capacity, no-wake frame
    /// factory. Public callers receive frames, never a forgeable qualifier.
    pub fn qualify_static_recipe_profile_with_no_wake_frames(
        &mut self,
        limits: FrameResourceLimits,
    ) -> Result<(), String> {
        self.qualify_static_recipe_profile_with_frame_policy(Some(limits))
    }
    fn qualify_static_recipe_profile_with_frame_policy(
        &mut self,
        limits: Option<FrameResourceLimits>,
    ) -> Result<(), String> {
        if let Some(profile) = &self.static_profile {
            if profile
                .frame_qualification
                .as_ref()
                .map(|owner| owner.limits())
                != limits
            {
                return Err(profile.reject());
            }
            return self.validate_static_recipe_for_new_work();
        }
        let config = self.static_recipe_config();
        config.validate()?;
        if self.diagnostic_failed
            || !self.static_restrictions().allows_work()
            || self.image.is_some()
            || self.batch_outcome.is_some()
            || !self.ready.load(Ordering::Acquire)
            || self.pending_commit.is_some()
            || self.readback.is_some()
            || self.reset_pending
            || self.snapshot_requested
            || self.snapshot_serial != 0
            || self.tile_start != 0
            || self.completed_sweeps != 0
            || self.desired_size != config.size
            || !Arc::ptr_eq(&self.domain, self.tracer.device_resources())
        {
            return Err(STATIC_UNSUPPORTED.into());
        }
        self.tracer.validate_static_recipe_pristine(&config)?;
        let profile = Arc::new(StaticRecipeProfile {
            config,
            domain: self.domain.clone(),
            tracer_identity: self.tracer.static_recipe_identity(),
            frame_qualification: limits.map(FixedNoWakeFrameQualification::new),
            mode: StaticRecipeMode(AtomicU8::new(STATIC_ACTIVE)),
        });
        self.tracer.attach_static_recipe_profile(profile.clone());
        self.static_profile = Some(profile);
        Ok(())
    }
    /// Create a frame only from this Job's original strict profile. Limits and
    /// identity come from the qualifier, not from the caller at each encode.
    pub fn new_static_recipe_frame(&mut self) -> Result<FrameResourceBudget, String> {
        self.validate_static_recipe_for_new_work()?;
        let profile = self
            .static_profile
            .as_ref()
            .ok_or("Static recipe profile is not qualified")?;
        let owner = profile
            .frame_qualification
            .as_ref()
            .ok_or("Static recipe profile has no fixed no-wake frame qualification")?;
        owner.create_frame().map_err(|error| error.to_string())
    }
    pub(super) fn fixed_no_wake_frame_limits(&self) -> Option<FrameResourceLimits> {
        self.static_profile
            .as_ref()?
            .frame_qualification
            .as_ref()
            .map(|owner| owner.limits())
    }
    /// Checks identity/configuration, including during normal pending/complete
    /// states. The first mismatch latches drain-only before any new allocation.
    pub fn validate_static_recipe_for_new_work(&mut self) -> Result<(), String> {
        let Some(profile) = &self.static_profile else {
            return Ok(());
        };
        profile.check_active()?;
        let c = profile.config;
        if !c.matches(self.static_recipe_config(), self.desired_size)
            || !self.static_restrictions().allows_work()
            || !Arc::ptr_eq(&self.domain, &profile.domain)
            || !self.tracer.matches_static_recipe_profile(profile)
        {
            return Err(profile.reject());
        }
        Ok(())
    }
    pub fn validate_static_recipe_for_export(&mut self) -> Result<(), String> {
        if self.static_profile.is_none() {
            return Err("Static recipe profile is not qualified".into());
        }
        self.validate_static_recipe_for_new_work()
    }
    pub fn cleanup_device_resources(&self) -> &Arc<DeviceResources> {
        self.static_profile
            .as_ref()
            .map_or(&self.domain, |p| &p.domain)
    }
    fn reject_static_operation(&self) -> Result<(), String> {
        match &self.static_profile {
            Some(p) => Err(p.reject()),
            None => Ok(()),
        }
    }
    fn static_draining(&self) -> bool {
        self.static_profile.as_ref().is_some_and(|p| !p.active())
    }
    fn fail_diagnostics(&mut self) {
        self.diagnostic_failed = true;
        self.cancelled = true;
        self.snapshot_requested = false;
        self.raw_publish_requested = false;
        self.clear_image();
        self.tracer.fail_verified_sweep();
        if let Some(profile) = &self.static_profile {
            profile.drain();
        }
    }
    fn retire_static_drain(&mut self) -> Result<bool, String> {
        // Do not use a possibly replaced public tracer/domain or decode arrays.
        if !self.ready.load(Ordering::Acquire) {
            return Ok(false);
        }
        let mut changed = self.pending_commit.take().is_some();
        self.batch_outcome = None;
        if let Some(ticket) = &mut self.readback {
            let Some(result) = ticket.retire_without_decode() else {
                return Ok(changed);
            };
            self.readback = None;
            result?;
            changed = true;
        }
        Ok(changed)
    }
    pub fn actual_abi(&self) -> TraceAbi {
        self.tracer.actual_abi()
    }
    pub fn set_waker(&mut self, wake: Option<Wake>) {
        if let Some(p) = &self.static_profile {
            p.violate();
            return;
        }
        self.wake = wake;
    }
    /// Coalesces interaction changes. Existing scene buffers and pipelines remain resident.
    pub fn set_view(&mut self, camera: TraceCamera, settings: TraceSettings, size: (u32, u32)) {
        if let Some(p) = &self.static_profile {
            p.violate();
            return;
        }
        if self.camera != camera || self.settings != settings || self.desired_size != size {
            self.desired_size = size;
            self.reset(camera, settings);
        }
    }
    /// Queue a CPU-admitted derived snapshot. Existing batch/readback receipts
    /// retire through the usual deferred reset; this does not edit an author scene.
    pub fn set_instance_refit(
        &mut self,
        candidate: Arc<super::prepare::InstanceRefitCandidate>,
    ) -> Result<bool, String> {
        self.reject_static_operation()?;
        let next = self
            .refit_request_generation
            .checked_add(1)
            .ok_or("Instance refit request generation exhausted")?;
        let changed = self.tracer.queue_instance_refit(candidate)?;
        self.refit_request_generation = next;
        if changed {
            self.refit_snapshot_deferred = true;
            self.reset(self.camera, self.settings);
        }
        Ok(changed)
    }
    pub fn begin_instance_refit_request(&mut self) -> Result<InstanceRefitRequest, String> {
        self.reject_static_operation()?;
        self.refit_request_generation = self
            .refit_request_generation
            .checked_add(1)
            .ok_or("Instance refit request generation exhausted")?;
        Ok(InstanceRefitRequest {
            owner: Arc::downgrade(&self.refit_request_owner),
            generation: self.refit_request_generation,
        })
    }
    pub fn apply_instance_refit_request(
        &mut self,
        request: &InstanceRefitRequest,
        candidate: Arc<super::prepare::InstanceRefitCandidate>,
        tag: u64,
    ) -> Result<bool, String> {
        self.reject_static_operation()?;
        if request.generation != self.refit_request_generation
            || !request
                .owner
                .upgrade()
                .is_some_and(|owner| Arc::ptr_eq(&owner, &self.refit_request_owner))
        {
            return Err("Instance refit request is stale or belongs to another job".into());
        }
        self.set_instance_refit_tagged(candidate, tag)
    }
    pub fn set_instance_refit_tagged(
        &mut self,
        candidate: Arc<super::prepare::InstanceRefitCandidate>,
        tag: u64,
    ) -> Result<bool, String> {
        let changed = self.set_instance_refit(candidate)?;
        if changed {
            self.tracer.set_host_view_tag(tag);
        }
        Ok(changed)
    }
    pub fn set_material_factors(&mut self, patches: &[(usize, f32, f32)]) -> Result<(), String> {
        self.reject_static_operation()?;
        self.tracer.queue_material_factors(patches)?;
        self.reset(self.camera, self.settings);
        Ok(())
    }
    /// The tag belongs to the accepted temporary material state. It is captured
    /// by each publication, so a Host can retain its matching comparison source.
    pub fn set_material_factors_tagged(
        &mut self,
        patches: &[(usize, f32, f32)],
        tag: u64,
    ) -> Result<(), String> {
        self.set_material_factors(patches)?;
        self.tracer.set_host_view_tag(tag);
        Ok(())
    }
    pub fn reset(&mut self, camera: TraceCamera, settings: TraceSettings) {
        if let Some(p) = &self.static_profile {
            p.drain();
            self.cancelled = true;
            return;
        }
        self.diagnostic_failed = false;
        self.submission_invalid = false;
        self.tracer.invalidate_verified_sweep();
        self.refit_request_generation = self
            .refit_request_generation
            .checked_add(1)
            .expect("Instance refit request generation exhausted");
        self.camera = camera;
        self.settings = settings;
        self.reset_pending = true;
        self.cancelled = false;
        self.clear_image();
    }
    pub fn restore_raw_presentation(&mut self) {
        if let Some(p) = &self.static_profile {
            p.violate();
            return;
        }
        if self.tracer.requires_verified_sweeps()
            && self
                .tracer
                .verified_sweep_complete(self.completed_sweeps, true)
        {
            self.raw_publish_requested = false;
            return;
        }
        self.raw_publish_requested = true;
        self.tracer.discard_pending_publication();
    }
    /// A fresh accepted derived result supersedes an outstanding raw restore.
    /// Cancelled GPU copies still retire before the new upload reuses the back buffer.
    pub fn present_denoised(&mut self, image: Arc<TraceImage>) -> Result<(), String> {
        self.reject_static_operation()?;
        self.tracer.queue_denoised_image(image)?;
        self.raw_publish_requested = false;
        Ok(())
    }
    pub fn cancel(&mut self) {
        if let Some(p) = &self.static_profile {
            p.drain();
            self.cancelled = true;
            return;
        }
        if self.tracer.requires_verified_sweeps() {
            self.fail_diagnostics();
            return;
        }
        self.refit_request_generation = self
            .refit_request_generation
            .checked_add(1)
            .expect("Instance refit request generation exhausted");
        self.cancelled = true;
        self.snapshot_requested = true;
    }
    pub fn snapshot(&mut self) -> u64 {
        if self.static_draining() {
            return self.snapshot_serial;
        }
        self.snapshot_requested = true;
        self.snapshot_serial
            + 1
            + u64::from(
                self.readback
                    .as_ref()
                    .is_some_and(|t| !t.is_validation_summary()),
            )
    }
    /// Progress is confirmed by the completion of a full-image GPU batch sequence.
    pub fn completed_spp(&self) -> u32 {
        if self.reset_pending {
            0
        } else {
            self.completed_sweeps
        }
    }
    fn clear_image(&mut self) {
        self.published_min_spp = None;
        self.image = None;
    }
    fn publish_image(&mut self, image: Arc<TraceImage>) {
        self.published_min_spp = Some((Arc::downgrade(&image), image.min_spp()));
        self.image = Some(image);
    }
    fn published_min_spp(&self, image: &Arc<TraceImage>) -> u32 {
        self.published_min_spp
            .as_ref()
            .filter(|(known, _)| std::ptr::eq(known.as_ptr(), Arc::as_ptr(image)))
            .map_or_else(|| image.min_spp(), |(_, spp)| *spp)
    }
    pub fn is_complete(&self) -> bool {
        !self.static_draining()
            && !self.diagnostic_failed
            && !self.submission_invalid
            && (!self.tracer.requires_verified_sweeps()
                || self
                    .tracer
                    .verified_sweep_complete(self.target_spp, self.presentation_enabled))
            && self.domain.budget().is_valid()
            && !self.reset_pending
            && self.completed_sweeps >= self.target_spp
            && if self.viewport_presentation {
                self.tracer
                    .presented_view()
                    .is_some_and(|view| view.epoch == self.tracer.epoch())
                    && !self.tracer.publication_pending()
            } else {
                self.image
                    .as_ref()
                    .is_some_and(|image| self.published_min_spp(image) >= self.target_spp)
            }
    }
    pub fn pending(&self) -> bool {
        !self.ready.load(Ordering::Acquire)
            || self.readback.as_ref().is_some_and(|ticket| {
                self.reset_pending
                    || self.diagnostic_failed
                    || self.submission_invalid
                    || self.static_draining()
                    || !ticket.needs_snapshot_chunk()
            })
    }
    pub fn active(&self) -> bool {
        !self.static_draining()
            && !self.diagnostic_failed
            && !self.submission_invalid
            && !self.cancelled
            && !self.paused
            && !self.is_complete()
    }
    /// Retire completed receipts and apply coalesced view changes. Host polls the device first.
    pub fn retire_completed(&mut self) -> Result<bool, String> {
        self.retire_completed_with_owned_image_admission(
            |_| Ok(()),
            |image, ()| Ok(Arc::new(image)),
        )
    }
    /// 跨帧私有图像的已准入上界，供不使用 RAII 预算的 Host 纳入其存量统计。
    pub fn pending_snapshot_cpu_bytes(&self) -> u64 {
        self.readback
            .as_ref()
            .map_or(0, ReadbackTicket::retained_snapshot_bytes)
    }
    /// 单次小图的兼容入口，G 可借用调用者。超过 8 MiB 的分块快照须使用 owned 入口。
    /// CPU 准入先于数组分配；freeze/register 成功前不替换当前图像。
    pub fn retire_completed_with_image_admission<G>(
        &mut self,
        mut admit: impl FnMut(usize) -> Result<G, String>,
        freeze: impl FnMut(TraceImage, G) -> Result<Arc<TraceImage>, String>,
    ) -> Result<bool, String> {
        self.retire_completed_with_decoder(
            |ticket, spp| {
                if ticket.requires_verified_sweep() {
                    ticket
                        .poll_verified_with_admission(spp, &mut admit)
                        .map(|result| {
                            result.map(|(image, guard, proof)| (image, guard, Some(proof)))
                        })
                } else {
                    ticket
                        .poll_with_admission(&mut admit)
                        .map(|result| result.map(|(image, guard)| (image, guard, None)))
                }
            },
            freeze,
        )
    }
    /// 大图的准入凭据与私有解码数组跨帧共存，完整后才交给原 freeze 消费。
    /// G 的类型在一次快照中保持不变；闭包仍可借用当前 Host 状态。
    pub fn retire_completed_with_owned_image_admission<G: Send + Sync + 'static>(
        &mut self,
        mut admit: impl FnMut(usize) -> Result<G, String>,
        freeze: impl FnMut(TraceImage, G) -> Result<Arc<TraceImage>, String>,
    ) -> Result<bool, String> {
        self.retire_completed_with_decoder(
            |ticket, spp| {
                if ticket.requires_verified_sweep() {
                    ticket
                        .poll_verified_owned_with_admission(spp, &mut admit)
                        .map(|result| {
                            result.map(|(image, guard, proof)| (image, guard, Some(proof)))
                        })
                } else {
                    ticket
                        .poll_owned_with_admission(&mut admit)
                        .map(|result| result.map(|(image, guard)| (image, guard, None)))
                }
            },
            freeze,
        )
    }
    fn retire_completed_with_decoder<G>(
        &mut self,
        mut decode: impl FnMut(&mut ReadbackTicket, u32) -> Option<Result<DecodedImage<G>, String>>,
        mut freeze: impl FnMut(TraceImage, G) -> Result<Arc<TraceImage>, String>,
    ) -> Result<bool, String> {
        if self
            .static_profile
            .as_ref()
            .is_some_and(|p| !p.mode.draining())
        {
            self.validate_static_recipe_for_new_work()?;
        }
        if !self.cleanup_device_resources().budget().is_valid() {
            self.submission_failed();
            self.clear_image();
            self.readback = None;
            self.snapshot_requested = false;
            self.raw_publish_requested = false;
            return Err(
                "Tracing device was lost; rebuild the job on the host replacement device".into(),
            );
        }
        if self.static_draining() {
            return self.retire_static_drain();
        }
        if self.diagnostic_failed || self.submission_invalid {
            // Dynamic cancellation must also retire the publication copy. The
            // static branch above deliberately never accesses a replaceable tracer.
            let publication_retired = self.tracer.retire_cancelled_publication();
            return self
                .retire_static_drain()
                .map(|changed| changed || publication_retired);
        }
        if self
            .batch_outcome
            .as_ref()
            .is_some_and(|outcome| outcome.load(Ordering::Acquire) == ABANDONED)
        {
            self.batch_outcome = None;
            self.submission_failed();
            self.readback = None;
            return Err(
                "Encoded tracing batch was abandoned; the host must reset or rebuild the job"
                    .into(),
            );
        }
        let mut changed = self.tracer.poll_publication();
        if !self.ready.load(Ordering::Acquire) {
            return Ok(changed);
        }
        if let Some(commit) = self.pending_commit.take() {
            self.tile_start = commit.next_pixel;
            if commit.completes_sweep {
                self.completed_sweeps += 1;
                if !self.reset_pending {
                    self.refit_snapshot_deferred = false;
                }
                log::debug!(target: "render_pathtrace_job", "epoch={} completed_spp={} size={}x{}", self.tracer.epoch(), self.completed_sweeps, self.width, self.height);
                changed = true;
            }
        }
        if let Some(ticket) = &mut self.readback {
            if !self.reset_pending {
                if let Err(error) = self.tracer.validate_readback_origin(
                    ticket,
                    self.camera,
                    self.settings,
                    (self.width, self.height),
                ) {
                    self.fail_diagnostics();
                    return Err(error);
                }
            }
            let result = if self.reset_pending {
                ticket.retire_without_decode().map(|_| None)
            } else if ticket.is_validation_summary() {
                ticket
                    .poll_validation_summary(self.completed_sweeps)
                    .map(|result| Some(result.map(|proof| (None, Some(proof)))))
            } else {
                decode(ticket, self.completed_sweeps).map(|result| {
                    Some(result.map(|(image, guard, proof)| (Some((image, guard)), proof)))
                })
            };
            let Some(result) = result else {
                return Ok(changed || ticket.needs_snapshot_chunk());
            };
            self.readback = None;
            if !self.reset_pending {
                let accepted = (|| {
                    let (image, proof) = result.expect("current-view readback")?;
                    // The low-level opaque Job keeps its diagnostic-image API.
                    // Formal Hosts and tone mapping validate every image; only
                    // a Thin ticket grants the stronger publication proof here.
                    let frozen = if let Some((image, guard)) = image {
                        Some(freeze(image, guard)?)
                    } else {
                        None
                    };
                    if let Some(proof) = proof {
                        self.tracer.accept_verified_sweep(proof)?;
                        if !self.presentation_enabled {
                            self.tracer.finish_verified_without_presentation();
                        }
                    }
                    Ok::<_, String>(frozen)
                })();
                let image = match accepted {
                    Ok(image) => image,
                    Err(error) => {
                        if self.tracer.requires_verified_sweeps() {
                            self.fail_diagnostics();
                        }
                        return Err(error);
                    }
                };
                // 摘要只授予本轮发布资格，不创建假快照或消耗图像的 CPU 额度。
                if let Some(image) = image {
                    self.publish_image(image);
                    self.snapshot_serial += 1;
                }
                changed = true;
            }
        }
        if self.reset_pending {
            self.first_publication_spp = if self
                .tracer
                .presentation_size()
                .is_some_and(|(w, h)| self.desired_size.0 > w || self.desired_size.1 > h)
            {
                4
            } else {
                1
            };
            if (self.width, self.height) != self.desired_size {
                self.tracer
                    .resize(self.desired_size.0, self.desired_size.1)?;
                (self.width, self.height) = self.desired_size;
            } else {
                self.tracer.reset();
            }
            self.tile_start = 0;
            self.completed_sweeps = 0;
            self.clear_image();
            self.snapshot_requested = false;
            self.raw_publish_requested = false;
            self.reset_pending = false;
            changed = true;
        }
        if !self.viewport_presentation
            && !self.cancelled
            && self.completed_sweeps >= self.target_spp
            && !self.is_complete()
            && (!self.tracer.requires_verified_sweeps() || self.tracer.thin_sampling_ready())
        {
            self.snapshot_requested = true;
        }
        Ok(changed)
    }

    pub fn needs_encode(&self) -> bool {
        if self.diagnostic_failed || self.submission_invalid || self.static_draining() {
            return false;
        }
        if let Some(ticket) = &self.readback {
            return self.domain.budget().is_valid()
                && self.ready.load(Ordering::Acquire)
                && !self.reset_pending
                && ticket.needs_snapshot_chunk();
        }
        if self.tracer.requires_verified_sweeps() {
            if self.pending() || self.reset_pending || self.cancelled {
                return false;
            }
            if self.tracer.expected_validation_spp().is_some() {
                return self.tracer.can_encode_validation_readback();
            }
            if self.presentation_enabled && self.tracer.verified_publication_ready() {
                return true;
            }
            if !self.tracer.thin_sampling_ready() && !self.tracer.instance_refit_pending() {
                return false;
            }
            if self.snapshot_requested
                && self.tile_start == 0
                && self.completed_sweeps > 0
                && self.tracer.thin_sampling_ready()
            {
                return true;
            }
            if self.paused {
                return false;
            }
        }
        if self.static_draining() {
            return false;
        }
        if self.tracer.instance_refit_pending() {
            return self.domain.budget().is_valid()
                && !self.pending()
                && !self.reset_pending
                && !self.paused
                && !self.cancelled;
        }
        self.domain.budget().is_valid()
            && !self.pending()
            && !self.reset_pending
            && ((!self.paused && !self.cancelled && self.completed_sweeps < self.target_spp)
                || self.raw_publish_requested
                || (self.snapshot_requested && !self.refit_snapshot_deferred)
                || self.tracer.has_pending_denoise())
    }
    /// Encode at most one finite batch. The host owns encoder, budget, submission and polling.
    /// Returns None if paused, waiting for a receipt or no work is needed.
    pub fn encode_next(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
    ) -> Result<Option<EncodedJobBatch>, String> {
        self.encode_next_with_image_admission(encoder, pins, budget, |_| Ok(()))
    }
    pub fn encode_next_with_image_admission<G>(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
        admit: impl FnOnce(usize) -> Result<G, String>,
    ) -> Result<Option<EncodedJobBatch>, String> {
        if self.diagnostic_failed || self.submission_invalid {
            return Ok(None);
        }
        if self
            .static_profile
            .as_ref()
            .is_some_and(|p| p.mode.draining())
        {
            return Ok(None);
        }
        self.validate_static_recipe_for_new_work()?;
        if let Some(profile) = &self.static_profile {
            profile.validate_frame(budget)?;
        }
        self.tracer.validate_requested_settings(self.settings)?;
        if !self.ready.load(Ordering::Acquire) || self.reset_pending {
            return Ok(None);
        }
        if let Some(ticket) = &mut self.readback {
            if !ticket.needs_snapshot_chunk() {
                return Ok(None);
            }
            self.tracer
                .encode_snapshot_chunk(ticket, encoder, pins, budget)?;
            let work = EncodedJobWork {
                readback: Some(ticket.encoded_identity()),
                ..Default::default()
            };
            return Ok(Some(self.record_batch(None, work)));
        }
        let thin = self.tracer.requires_verified_sweeps();
        if thin && self.cancelled {
            return Ok(None);
        }
        if thin
            && self.snapshot_requested
            && self.tile_start == 0
            && self.completed_sweeps > 0
            && self.tracer.expected_validation_spp().is_none()
            && self.tracer.thin_sampling_ready()
        {
            self.tracer
                .request_sweep_validation(self.completed_sweeps)?;
        }
        let thin_readback = thin && self.tracer.expected_validation_spp().is_some();
        if thin_readback && !self.tracer.can_encode_validation_readback() {
            return Ok(None);
        }
        let running = (!self.paused && !self.cancelled && self.completed_sweeps < self.target_spp)
            || (!thin && self.raw_publish_requested && self.tile_start > 0);
        let can_publish_raw = if thin {
            self.presentation_enabled && self.tracer.verified_publication_ready()
        } else {
            self.raw_publish_requested && self.tile_start == 0 && self.completed_sweeps > 0
        };
        if thin
            && !thin_readback
            && !can_publish_raw
            && !self.tracer.thin_sampling_ready()
            && !self.tracer.instance_refit_pending()
        {
            return Ok(None);
        }
        if !running && !can_publish_raw {
            self.raw_publish_requested = false;
        }
        if !running
            && !thin_readback
            && !can_publish_raw
            && !(!thin && self.snapshot_requested && !self.refit_snapshot_deferred)
            && !self.raw_publish_requested
            && !self.tracer.has_pending_denoise()
        {
            return Ok(None);
        }
        let mut commit = None;
        let mut work = super::job_work::EncodedJobWork::default();
        if self.tracer.instance_refit_pending() {
            if self.paused || self.cancelled {
                return Ok(None);
            }
            self.tracer
                .encode_instance_refit_preparation(encoder, pins, budget, &mut work)?;
        } else if can_publish_raw {
            if self.tracer.encode_publish(encoder, pins)? {
                work.publication_copy_bytes = self.tracer.accumulation_copy_bytes();
                self.raw_publish_requested = false;
            }
        } else if self.tracer.has_pending_denoise() {
            work.unclassified_work_path = true;
            self.tracer
                .encode_denoised_image_with_admission(encoder, pins, budget, admit)?;
        } else if thin_readback
            || (!thin && self.snapshot_requested && !self.refit_snapshot_deferred)
        {
            let ticket = if thin_readback && !self.snapshot_requested {
                self.tracer
                    .encode_validation_summary(encoder, pins, budget)?
            } else {
                self.tracer.encode_job_readback(encoder, pins, budget)?
            };
            work.readback = Some(ticket.encoded_identity());
            self.readback = Some(ticket);
            self.snapshot_requested = false;
        } else {
            let count = self
                .tile_pixels
                .clamp(1, 1_048_576)
                .min(self.width * self.height - self.tile_start);
            let tile = TraceTile {
                start: self.tile_start,
                count,
            };
            if self.tracer.encode_batch_with_work(
                encoder,
                pins,
                budget,
                self.camera,
                self.settings,
                tile,
                &mut work,
            )? {
                work.sampling_tile = Some(tile);
                let next = self.tile_start + count;
                let complete = next == self.width * self.height;
                if complete {
                    if !thin
                        && self.presentation_enabled
                        && (self.completed_sweeps + 1 >= self.first_publication_spp
                            || self.completed_sweeps + 1 >= self.target_spp)
                    {
                        if self.tracer.encode_publish(encoder, pins)? {
                            work.publication_copy_bytes = self.tracer.accumulation_copy_bytes();
                        }
                    }
                    if thin {
                        self.tracer
                            .request_sweep_validation(self.completed_sweeps + 1)?;
                    }
                    // Read back for initial diagnostics and export/final output, not every eight SPP.
                    if !self.viewport_presentation
                        && (self.completed_sweeps == 0
                            || (self.completed_sweeps + 1).is_multiple_of(64)
                            || self.completed_sweeps + 1 >= self.target_spp)
                    {
                        self.snapshot_requested = true;
                    }
                }
                commit = Some(BatchCommit {
                    next_pixel: if complete { 0 } else { next },
                    completes_sweep: complete,
                });
            }
        }
        Ok(Some(self.record_batch(commit, work)))
    }
    fn record_batch(
        &mut self,
        commit: Option<BatchCommit>,
        work: EncodedJobWork,
    ) -> EncodedJobBatch {
        self.ready.store(false, Ordering::Release);
        self.pending_commit = commit;
        let outcome = Arc::new(AtomicU8::new(ENCODED));
        self.batch_outcome = Some(outcome.clone());
        EncodedJobBatch {
            ready: self.ready.clone(),
            outcome,
            wake: self.wake.clone(),
            work,
        }
    }

    pub fn waker(&self) -> Option<Wake> {
        self.wake.clone()
    }
    /// An unsuccessful/unknown submission must not be retried as a fresh sample batch.
    pub fn submission_failed(&mut self) {
        self.submission_invalid = true;
        if let Some(p) = &self.static_profile {
            p.drain();
        } else {
            self.tracer.discard_pending_publication();
        }
        if self.tracer.requires_verified_sweeps() {
            self.fail_diagnostics();
        }
        self.ready.store(true, Ordering::Release);
        self.pending_commit = None;
        self.cancelled = true;
    }
}

#[cfg(test)]
mod static_profile_tests {
    use super::*;
    fn config() -> StaticRecipeConfig {
        StaticRecipeConfig {
            abi: TraceAbi::Compact4,
            size: (32, 24),
            camera: TraceCamera::default(),
            settings: TraceSettings::default(),
            target_spp: 4,
            tile_pixels: 128,
            epoch: 1,
        }
    }
    #[test]
    fn frozen_config_rejects_each_field_and_desired_size_drift() {
        let frozen = config();
        frozen.validate().unwrap();
        assert!(frozen.matches(frozen, frozen.size));
        let mutations: [fn(&mut StaticRecipeConfig); 9] = [
            |c| c.abi = TraceAbi::Extended8,
            |c| c.size.0 += 1,
            |c| c.size.1 += 1,
            |c| c.camera.position[0] += 1.,
            |c| c.settings.seed += 1,
            |c| c.target_spp += 1,
            |c| c.tile_pixels += 1,
            |c| c.epoch += 1,
            |c| c.settings.environment_rotation += 1.,
        ];
        for mutation in mutations {
            let mut next = frozen;
            mutation(&mut next);
            assert!(!frozen.matches(next, frozen.size));
        }
        assert!(!frozen.matches(frozen, (33, 24)));
        assert!(!frozen.matches(frozen, (32, 25)));
    }
    #[test]
    fn invalid_or_nonfinite_recipe_cannot_be_qualified() {
        let mutations: [fn(&mut StaticRecipeConfig); 13] = [
            |c| c.size.0 = 0,
            |c| c.size.1 = 8193,
            |c| c.target_spp = 0,
            |c| c.target_spp = 65537,
            |c| c.tile_pixels = 0,
            |c| c.tile_pixels = 1_048_577,
            |c| c.camera.position[0] = f32::NAN,
            |c| c.camera.fov_y = f32::INFINITY,
            |c| c.settings.environment_intensity = f32::NAN,
            |c| c.settings.environment_rotation = f32::INFINITY,
            |c| c.settings.max_bounces = 0,
            |c| c.settings.background_mode = 5,
            |c| c.settings.environment_intensity = -1.,
        ];
        for mutation in mutations {
            let mut next = config();
            mutation(&mut next);
            assert!(next.validate().is_err());
        }
    }
    #[test]
    fn job_restrictions_reject_wake_refit_history_and_every_forbidden_state() {
        let clean = StaticJobRestrictions::default();
        assert!(clean.allows_work());
        let mutations: [fn(&mut StaticJobRestrictions); 7] = [
            |s| s.request_generation = 1,
            |s| s.refit_deferred = true,
            |s| s.wake = true,
            |s| s.presentation = true,
            |s| s.raw_publish = true,
            |s| s.cancelled = true,
            |s| s.reset = true,
        ];
        for mutation in mutations {
            let mut next = clean;
            mutation(&mut next);
            assert!(!next.allows_work());
        }
        // Pending upload, batch/readback and completed image progress never alter
        // these restrictions. Only the initial qualification demands no receipts.
        assert!(clean.allows_work());
    }
    #[test]
    fn violation_and_cancel_are_irreversible_and_late_retirement_stays_draining() {
        let mode = StaticRecipeMode(AtomicU8::new(STATIC_ACTIVE));
        assert!(mode.active());
        mode.violate();
        assert!(!mode.active());
        assert!(!mode.draining()); // first validator must still report the void violation
        mode.drain(); // reporting the mismatch consumes it into normal cleanup
        assert!(mode.draining());
        for _ in 0..3 {
            mode.violate();
            mode.drain();
            assert!(mode.draining());
            assert!(!mode.active());
        }
        let cancelled = StaticRecipeMode(AtomicU8::new(STATIC_ACTIVE));
        cancelled.drain(); // reset/cancel do not create a fresh snapshot or violation
        cancelled.violate();
        assert!(cancelled.draining());
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod encoded_work_gpu_tests {
    use super::*;
    use crate::core::{device_profile, frame_resources::FrameResourceLimits};
    use crate::pathtrace::{gpu_requirements, input::*, prepare};
    use cell_3d::asset::DecodedPrimitive;
    use std::time::{Duration, Instant};

    #[test]
    #[ignore = "V03b actual GPU encoder work, both ABIs and publication modes"]
    fn actual_work_tracks_chunk_copies_sample_publication_and_ticket_acceptance() {
        let domain = pollster::block_on(async {
            let instance = Arc::new(wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle(),
            ));
            let adapter = instance.request_adapter(&Default::default()).await.unwrap();
            let profile = device_profile::for_adapter(&adapter, gpu_requirements(true)).unwrap();
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    required_limits: profile.limits,
                    ..Default::default()
                })
                .await
                .unwrap();
            eprintln!("V03b actual encoder adapter: {:?}", adapter.get_info());
            DeviceResources::new(instance, device, queue, Default::default())
        });
        let source = TraceScene {
            meshes: vec![TraceMesh {
                name: "encoded work triangle".into(),
                geometry: DecodedPrimitive {
                    positions: vec![[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]],
                    indices: vec![0, 1, 2],
                    normals: None,
                    tangents: None,
                    texcoords: vec![],
                    colors: None,
                    joints: None,
                    weights: None,
                },
            }],
            instances: vec![TraceInstance {
                mesh: 0,
                material: 0,
                world: IDENTITY,
            }],
            materials: vec![TraceMaterial::default()],
            ..Default::default()
        };
        let prepared = Arc::new(prepare::prepare(&source).unwrap());
        for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
            for presentation in [false, true] {
                let scope = domain
                    .device()
                    .push_error_scope(wgpu::ErrorFilter::Validation);
                let mut job = RenderJob::new_with_abi(
                    domain.clone(),
                    prepared.clone(),
                    prepared.default_camera(),
                    16,
                    16,
                    2,
                    abi,
                )
                .unwrap();
                job.presentation_enabled = presentation;
                job.tile_pixels = 128;
                let expected_upload = job.tracer.preparation_progress().1;
                let mut copied = 0;
                let mut upload_batches = 0;
                let mut sample_pixels = 0;
                let mut publication_batches = 0;
                let mut readbacks = 0;
                let mut pending_ticket = None;
                let deadline = Instant::now() + Duration::from_secs(30);
                while !job.is_complete() {
                    assert!(Instant::now() < deadline, "actual encoder test timed out");
                    domain.device().poll(wgpu::PollType::Poll).unwrap();
                    let serial = job.snapshot_serial;
                    job.retire_completed().unwrap();
                    if job.snapshot_serial != serial {
                        assert_eq!(job.snapshot_serial, serial + 1);
                        let ticket: EncodedReadbackWork = pending_ticket.take().unwrap();
                        let image = job.image.as_ref().unwrap();
                        assert_eq!(
                            (ticket.epoch, ticket.width, ticket.height),
                            (image.epoch, image.width, image.height)
                        );
                        assert!(image.min_spp() > 0);
                    }
                    if !job.needs_encode() || !domain.has_submission_capacity() {
                        std::thread::yield_now();
                        continue;
                    }
                    let mut encoder = domain.device().create_command_encoder(&Default::default());
                    let mut pins = domain.new_frame().unwrap();
                    // A real bounded frame allowance exercises several actual
                    // upload chunks; it does not delay or replace any GPU receipt.
                    let mut budget = FrameResourceBudget::new(FrameResourceLimits {
                        cpu_prepare_bytes: 1024,
                        upload_bytes: 1024,
                    });
                    if let Some(batch) = job
                        .encode_next(&mut encoder, &mut pins, &mut budget)
                        .unwrap()
                    {
                        let work = batch.work_summary();
                        assert_eq!(batch.sampling_tile(), work.sampling_tile);
                        assert!(!work.unclassified_work_path);
                        copied += work.scene_upload_bytes;
                        if work.scene_upload_bytes > 0 {
                            upload_batches += 1;
                            assert!(work.sampling_tile.is_none());
                            assert!(work.scene_upload_bytes <= 1024);
                        }
                        if let Some(tile) = work.sampling_tile {
                            sample_pixels += tile.count;
                        }
                        if work.publication_copy_bytes > 0 {
                            assert!(presentation);
                            assert!(work.sampling_tile.is_some());
                            assert_eq!(
                                work.publication_copy_bytes,
                                16 * 16 * crate::pathtrace::tracer::PRESENTATION_PIXEL_BYTES as u64
                            );
                            publication_batches += 1;
                        }
                        if let Some(ticket) = work.readback {
                            assert!(pending_ticket.is_none());
                            assert!(work.sampling_tile.is_none());
                            assert_eq!(ticket.epoch, job.tracer.epoch());
                            assert_eq!(
                                (ticket.width, ticket.height, ticket.raw_bytes),
                                (
                                    16,
                                    16,
                                    16 * 16
                                        * crate::pathtrace::tracer::ACCUMULATION_PIXEL_BYTES as u64
                                )
                            );
                            assert!(!ticket.requires_verified_sweep);
                            assert!(ticket.ticket_generation > 0);
                            pending_ticket = Some(ticket);
                            readbacks += 1;
                        }
                        domain.submit_tracked(encoder.finish(), pins).unwrap();
                        domain
                            .queue()
                            .on_submitted_work_done(batch.into_completion());
                    }
                }
                assert_eq!(copied, expected_upload);
                assert!(upload_batches > 1);
                assert_eq!(sample_pixels, 16 * 16 * 2);
                assert_eq!(readbacks, 2);
                assert!(pending_ticket.is_none());
                assert_eq!(publication_batches > 0, presentation);
                assert_eq!(
                    job.tracer.preparation_progress(),
                    (expected_upload, expected_upload)
                );
                assert!(pollster::block_on(scope.pop()).is_none());
                eprintln!(
                    "V03b abi={abi:?} presentation={presentation} upload_bytes={copied} chunks={upload_batches} sample_pixels={sample_pixels} readbacks={readbacks} publication_batches={publication_batches}"
                );
            }
        }
    }
}
