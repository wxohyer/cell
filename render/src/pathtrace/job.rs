//! Window-independent bounded progressive job pump (`RenderJob`).
//! Supports both zero-readback interactive GPU viewport rendering and verified static CLI exports.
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

pub type Wake = Arc<dyn Fn() + Send + Sync>;

const ENCODED: u8 = 1;
const SUBMITTED: u8 = 2;
const COMPLETED: u8 = 3;
const ABANDONED: u8 = 4;

pub struct EncodedJobBatch {
    ready: Arc<AtomicBool>,
    outcome: Arc<AtomicU8>,
    wake: Option<Wake>,
    work: EncodedJobWork,
}

impl EncodedJobBatch {
    pub fn sampling_tile(&self) -> Option<TraceTile> {
        self.work.sampling_tile
    }

    pub fn work_summary(&self) -> EncodedJobWork {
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

struct BatchCommit {
    next_pixel: u32,
    completes_sweep: bool,
}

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

pub(super) struct StaticRecipeProfile {
    pub config: StaticRecipeConfig,
    pub domain: Arc<DeviceResources>,
    pub tracer_identity: Arc<AtomicU64>,
    frame_qualification: Option<Arc<FixedNoWakeFrameQualification>>,
    mode: StaticRecipeMode,
}

pub(super) struct StaticRecipeMode(AtomicU8);

impl StaticRecipeMode {
    pub fn active(&self) -> bool {
        self.0.load(Ordering::Acquire) == STATIC_ACTIVE
    }
    pub fn drain(&self) {
        self.0.store(STATIC_DRAIN, Ordering::Release);
    }
    pub fn violate(&self) {
        let _ = self.0.compare_exchange(
            STATIC_ACTIVE,
            STATIC_VIOLATION,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }
    pub fn draining(&self) -> bool {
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
    published_min_spp: Option<(Weak<TraceImage>, u32)>,
    pub width: u32,
    pub height: u32,
    pub tile_pixels: u32,
    pub presentation_enabled: bool,
    raw_publish_requested: bool,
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
        Ok(Self {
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
            tile_pixels: 262_144,
            presentation_enabled: true,
            raw_publish_requested: false,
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
        })
    }

    /// Progressive GPU presentation for an interactive / preview viewport without automatic CPU readback.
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

    /// Enable zero-CPU-readback progressive viewport mode on an existing job (e.g. GUI Recipe preview).
    pub fn set_viewport_presentation(&mut self, enabled: bool) {
        self.viewport_presentation = enabled;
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

    fn static_allows_work(&self) -> bool {
        self.refit_request_generation == 0
            && !self.refit_snapshot_deferred
            && self.wake.is_none()
            && !self.presentation_enabled
            && !self.raw_publish_requested
            && !self.cancelled
            && !self.reset_pending
    }

    pub fn qualify_static_recipe_profile(&mut self) -> Result<(), String> {
        self.qualify_static_recipe_profile_with_frame_policy(None)
    }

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
            || !self.static_allows_work()
            || self.image.is_some()
            || self.batch_outcome.is_some()
            || !self.ready.load(Ordering::Acquire)
            || self.pending_commit.is_some()
            || self.readback.is_some()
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
        owner.create_frame().map_err(|e| e.to_string())
    }

    pub fn validate_static_recipe_for_new_work(&mut self) -> Result<(), String> {
        let Some(profile) = &self.static_profile else {
            return Ok(());
        };
        profile.check_active()?;
        let c = profile.config;
        if !c.matches(self.static_recipe_config(), self.desired_size)
            || !self.static_allows_work()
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

    pub fn submission_failed(&mut self) {
        self.tracer.discard_denoised_image();
        self.submission_invalid = true;
        self.cancelled = true;
        if let Some(p) = &self.static_profile {
            p.drain();
        }
    }

    fn retire_static_drain(&mut self) -> Result<bool, String> {
        if !self.ready.load(Ordering::Acquire) {
            return Ok(false);
        }
        let mut changed = self.pending_commit.take().is_some();
        self.batch_outcome = None;
        if let Some(ticket) = &mut self.readback {
            let Some(res) = ticket.retire_without_decode() else {
                return Ok(changed);
            };
            self.readback = None;
            res?;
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
        self.tracer.discard_denoised_image();
        if let Some(p) = &self.static_profile {
            p.drain();
            self.cancelled = true;
            return;
        }
        self.diagnostic_failed = false;
        self.submission_invalid = false;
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
        self.tracer.discard_denoised_image();
        self.raw_publish_requested = false;
    }

    pub fn present_denoised(&mut self, image: Arc<TraceImage>) -> Result<(), String> {
        self.reject_static_operation()?;
        self.tracer.queue_denoised_image(image)?;
        self.raw_publish_requested = false;
        Ok(())
    }

    pub fn cancel(&mut self) {
        self.tracer.discard_denoised_image();
        if let Some(p) = &self.static_profile {
            p.drain();
            self.cancelled = true;
            return;
        }
        self.refit_request_generation = self
            .refit_request_generation
            .checked_add(1)
            .expect("Instance refit request generation exhausted");
        self.cancelled = true;
        if !self.viewport_presentation {
            self.snapshot_requested = true;
        }
    }

    pub fn snapshot(&mut self) -> u64 {
        if self.static_draining() {
            return self.snapshot_serial;
        }
        self.snapshot_requested = true;
        self.snapshot_serial + 1 + u64::from(self.readback.is_some())
    }

    /// Drop optional viewport snapshots between batches, never an in-flight
    /// map or an export job's required readback. Sampling and serials survive.
    pub fn discard_viewport_snapshot(&mut self) {
        if self.viewport_presentation && self.static_profile.is_none() && !self.pending() {
            self.readback = None;
            self.snapshot_requested = false;
            self.clear_image();
        }
    }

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

    pub fn pending_snapshot_cpu_bytes(&self) -> u64 {
        self.readback
            .as_ref()
            .map_or(0, ReadbackTicket::retained_snapshot_bytes)
    }

    /// Full CPU image retained for upload, including the preview's Arc allowance.
    /// A host retaining another reference to this same image should charge it once.
    pub fn pending_denoised_cpu_bytes(&self) -> u64 {
        self.tracer.pending_denoised_cpu_bytes()
    }

    pub fn retire_completed(&mut self) -> Result<bool, String> {
        self.retire_completed_with_owned_image_admission(
            |_| Ok(()),
            |image, ()| Ok(Arc::new(image)),
        )
    }

    pub fn retire_completed_with_image_admission<G>(
        &mut self,
        mut admit: impl FnMut(usize) -> Result<G, String>,
        freeze: impl FnMut(TraceImage, G) -> Result<Arc<TraceImage>, String>,
    ) -> Result<bool, String> {
        self.retire_completed_with_decoder(|ticket| ticket.poll_borrowed(&mut admit), freeze)
    }

    pub fn retire_completed_with_owned_image_admission<G: Send + Sync + 'static>(
        &mut self,
        mut admit: impl FnMut(usize) -> Result<G, String>,
        freeze: impl FnMut(TraceImage, G) -> Result<Arc<TraceImage>, String>,
    ) -> Result<bool, String> {
        self.retire_completed_with_decoder(|ticket| ticket.poll_owned_any(&mut admit), freeze)
    }

    fn retire_completed_with_decoder<G>(
        &mut self,
        mut decode: impl FnMut(&mut ReadbackTicket) -> Option<Result<(TraceImage, G), String>>,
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
            let pub_retired = self.tracer.retire_cancelled_publication();
            return self
                .retire_static_drain()
                .map(|changed| changed || pub_retired);
        }
        if self
            .batch_outcome
            .as_ref()
            .is_some_and(|o| o.load(Ordering::Acquire) == ABANDONED)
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
        if self
            .batch_outcome
            .as_ref()
            .is_some_and(|o| o.load(Ordering::Acquire) == COMPLETED)
        {
            changed |= self.tracer.retire_denoised_image();
        }
        if let Some(commit) = self.pending_commit.take() {
            self.tile_start = commit.next_pixel;
            if commit.completes_sweep {
                self.completed_sweeps += 1;
                if !self.reset_pending {
                    self.refit_snapshot_deferred = false;
                }
                changed = true;
            }
        }
        if let Some(ticket) = &mut self.readback {
            if !self.reset_pending {
                self.tracer.validate_readback_origin(
                    ticket,
                    self.camera,
                    self.settings,
                    (self.width, self.height),
                )?;
            }
            let res = if self.reset_pending {
                ticket.retire_without_decode().map(|r| r.map(|()| None))
            } else {
                decode(ticket).map(|r| r.map(Some))
            };
            let Some(res) = res else {
                return Ok(changed || ticket.needs_snapshot_chunk());
            };
            self.readback = None;
            if !self.reset_pending
                && let Some((image, guard)) = res?
            {
                let frozen = freeze(image, guard)?;
                self.publish_image(frozen);
                self.snapshot_serial += 1;
                changed = true;
            }
        }
        if self.reset_pending {
            if (self.width, self.height) != self.desired_size {
                self.tracer
                    .resize(self.desired_size.0, self.desired_size.1, self.settings)?;
                (self.width, self.height) = self.desired_size;
            } else {
                self.tracer.reset(self.settings)?;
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
                || (self.snapshot_requested && !self.refit_snapshot_deferred)
                || self.tracer.has_pending_denoise())
    }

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
        let _ = admit;
        if self.diagnostic_failed
            || self.submission_invalid
            || self.static_draining()
            || !self.ready.load(Ordering::Acquire)
            || self.reset_pending
        {
            return Ok(None);
        }
        self.validate_static_recipe_for_new_work()?;
        if let Some(profile) = &self.static_profile {
            profile.validate_frame(budget)?;
        }
        self.tracer.validate_requested_settings(self.settings)?;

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

        let mut commit = None;
        let mut work = EncodedJobWork::default();

        if self.tracer.instance_refit_pending() {
            if self.paused || self.cancelled {
                return Ok(None);
            }
            self.tracer
                .encode_instance_refit_preparation(encoder, pins, budget, &mut work)?;
        } else if self.tracer.has_pending_denoise() {
            if !self.tracer.encode_denoised_image(encoder, pins, budget)? {
                return Ok(None);
            }
            work.unclassified_work_path = true;
        } else if !self.paused && !self.cancelled && self.completed_sweeps < self.target_spp {
            let total_pixels = self.width.saturating_mul(self.height);
            if total_pixels == 0 {
                return Err("Trace job dimensions are empty".into());
            }
            let count = self.tile_pixels.max(1).min(total_pixels - self.tile_start);
            let tile = TraceTile {
                start: self.tile_start,
                count,
            };
            let next_pixel = self.tile_start + count;
            let completes_sweep = next_pixel >= total_pixels;
            let write_guides = self.settings.debug_mode == 0 && self.tracer.has_guide_layers();
            // Export and static recipe jobs require uniform sample counts.
            // Probe every eighth sweep, using one flag for every tile in that sweep.
            let adaptive = self.viewport_presentation
                && self.static_profile.is_none()
                && self.settings.adaptive_background
                && self.settings.debug_mode == 0
                && self.settings.shadow_catcher.is_none();
            self.tracer.encode_tile(
                encoder,
                pins,
                budget,
                self.camera,
                self.settings,
                tile,
                adaptive.then_some(self.completed_sweeps),
                write_guides,
                completes_sweep && self.presentation_enabled,
                &mut work,
            )?;
            commit = Some(BatchCommit {
                next_pixel: if completes_sweep { 0 } else { next_pixel },
                completes_sweep,
            });
            self.snapshot_requested = false;
        } else if self.snapshot_requested
            && !self.refit_snapshot_deferred
            && self.completed_sweeps > 0
        {
            let mut ticket = self.tracer.begin_snapshot_readback(
                self.camera,
                self.settings,
                (self.width, self.height),
            )?;
            self.tracer
                .encode_snapshot_chunk(&mut ticket, encoder, pins, budget)?;
            work.readback = Some(ticket.encoded_identity());
            self.readback = Some(ticket);
            self.snapshot_requested = false;
        } else {
            return Ok(None);
        }

        Ok(Some(self.record_batch(commit, work)))
    }

    fn record_batch(
        &mut self,
        commit: Option<BatchCommit>,
        work: EncodedJobWork,
    ) -> EncodedJobBatch {
        self.ready.store(false, Ordering::Release);
        let outcome = Arc::new(AtomicU8::new(ENCODED));
        self.batch_outcome = Some(outcome.clone());
        self.pending_commit = commit;
        EncodedJobBatch {
            ready: self.ready.clone(),
            outcome,
            wake: self.wake.clone(),
            work,
        }
    }
}
