//! Window-independent bounded job pump. Presentation only advances at whole-image boundaries.
use super::{
    TraceAbi,
    input::TraceCamera,
    prepare::PreparedScene,
    tracer::{PathTracer, ReadbackTicket, TraceImage, TraceSettings, TraceTile},
};
use crate::core::{
    device_resources::DeviceResources, frame_resources::FrameResourceBudget,
    resource_budget::FramePins,
};
use std::sync::{
    Arc, Weak,
    atomic::{AtomicBool, AtomicU8, Ordering},
};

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
    sampling_tile: Option<TraceTile>,
}
impl EncodedJobBatch {
    /// The actual frozen tile, only when this encoder contains a sample dispatch.
    /// None may still contain uploads, readback, publication or other work; Some
    /// does not imply GPU completion and a sampling batch can also publish a frame.
    pub fn sampling_tile(&self) -> Option<TraceTile> {
        self.sampling_tile
    }
    pub fn into_completion(self) -> impl FnOnce() + Send + 'static {
        self.outcome.store(SUBMITTED, Ordering::Release);
        move || {
            self.outcome.store(COMPLETED, Ordering::Release);
            self.ready.store(true, Ordering::Release);
            if let Some(wake) = &self.wake {
                wake();
            }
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

/// A Host can freeze this before asynchronous CPU preparation. It is tied to
/// this exact job instance and consumed by one accepted synchronous apply.
#[derive(Clone, Debug)]
pub struct InstanceRefitRequest {
    owner: Weak<()>,
    generation: u64,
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
    pub snapshot_serial: u64,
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
            snapshot_serial: 0,
        })
    }
    pub fn actual_abi(&self) -> TraceAbi {
        self.tracer.actual_abi()
    }
    pub fn set_waker(&mut self, wake: Option<Wake>) {
        self.wake = wake;
    }
    /// Coalesces interaction changes. Existing scene buffers and pipelines remain resident.
    pub fn set_view(&mut self, camera: TraceCamera, settings: TraceSettings, size: (u32, u32)) {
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
        self.refit_request_generation = self
            .refit_request_generation
            .checked_add(1)
            .expect("Instance refit request generation exhausted");
        self.camera = camera;
        self.settings = settings;
        self.reset_pending = true;
        self.cancelled = false;
        self.image = None;
    }
    pub fn restore_raw_presentation(&mut self) {
        self.raw_publish_requested = true;
        self.tracer.discard_pending_publication();
    }
    /// A fresh accepted derived result supersedes an outstanding raw restore.
    /// Cancelled GPU copies still retire before the new upload reuses the back buffer.
    pub fn present_denoised(&mut self, image: Arc<TraceImage>) -> Result<(), String> {
        self.tracer.queue_denoised_image(image)?;
        self.raw_publish_requested = false;
        Ok(())
    }
    pub fn cancel(&mut self) {
        self.refit_request_generation = self
            .refit_request_generation
            .checked_add(1)
            .expect("Instance refit request generation exhausted");
        self.cancelled = true;
        self.snapshot_requested = true;
    }
    pub fn snapshot(&mut self) -> u64 {
        self.snapshot_requested = true;
        self.snapshot_serial + 1 + u64::from(self.readback.is_some())
    }
    /// Progress is confirmed by the completion of a full-image GPU batch sequence.
    pub fn completed_spp(&self) -> u32 {
        if self.reset_pending {
            0
        } else {
            self.completed_sweeps
        }
    }
    pub fn is_complete(&self) -> bool {
        self.domain.budget().is_valid()
            && !self.reset_pending
            && self.completed_sweeps >= self.target_spp
            && self
                .image
                .as_ref()
                .is_some_and(|i| i.min_spp() >= self.target_spp)
    }
    pub fn pending(&self) -> bool {
        !self.ready.load(Ordering::Acquire) || self.readback.is_some()
    }
    pub fn active(&self) -> bool {
        !self.cancelled && !self.paused && !self.is_complete()
    }
    /// Retire completed receipts and apply coalesced view changes. Host polls the device first.
    pub fn retire_completed(&mut self) -> Result<bool, String> {
        self.retire_completed_with_image_admission(|_| Ok(()), |image, ()| Ok(Arc::new(image)))
    }
    /// CPU admission precedes arrays; freeze/register succeeds before replacing
    /// the current image. Failed admission/registration preserves the old owner.
    pub fn retire_completed_with_image_admission<G>(
        &mut self,
        mut admit: impl FnMut(usize) -> Result<G, String>,
        mut freeze: impl FnMut(TraceImage, G) -> Result<Arc<TraceImage>, String>,
    ) -> Result<bool, String> {
        if !self.domain.budget().is_valid() {
            self.submission_failed();
            self.image = None;
            self.readback = None;
            self.snapshot_requested = false;
            self.raw_publish_requested = false;
            return Err(
                "Tracing device was lost; rebuild the job on the host replacement device".into(),
            );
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
            let result = if self.reset_pending {
                // Preserve the previous policy of ignoring a retired old-view
                // readback error; no arrays or registration are needed for it.
                ticket.retire_without_decode().map(|_| None)
            } else {
                ticket.poll_with_admission(&mut admit).map(Some)
            };
            let Some(result) = result else {
                return Ok(changed);
            };
            self.readback = None;
            // A reset retires an old-view readback rather than publishing it to the new view.
            if !self.reset_pending {
                let (image, guard) = result.expect("current-view readback")?;
                self.image = Some(freeze(image, guard)?);
                self.snapshot_serial += 1;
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
            self.image = None;
            self.snapshot_requested = false;
            self.raw_publish_requested = false;
            self.reset_pending = false;
            changed = true;
        }
        if !self.cancelled && self.completed_sweeps >= self.target_spp && !self.is_complete() {
            self.snapshot_requested = true;
        }
        Ok(changed)
    }

    pub fn needs_encode(&self) -> bool {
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
        if !self.ready.load(Ordering::Acquire) || self.readback.is_some() || self.reset_pending {
            return Ok(None);
        }
        let running = (!self.paused && !self.cancelled && self.completed_sweeps < self.target_spp)
            || (self.raw_publish_requested && self.tile_start > 0);
        let can_publish_raw =
            self.raw_publish_requested && self.tile_start == 0 && self.completed_sweeps > 0;
        if !running && !can_publish_raw {
            self.raw_publish_requested = false;
        }
        if !running
            && !(self.snapshot_requested && !self.refit_snapshot_deferred)
            && !self.raw_publish_requested
            && !self.tracer.has_pending_denoise()
        {
            return Ok(None);
        }
        let mut commit = None;
        let mut sampling_tile = None;
        if self.tracer.instance_refit_pending() {
            if self.paused || self.cancelled {
                return Ok(None);
            }
            self.tracer
                .encode_instance_refit_preparation(encoder, pins, budget)?;
        } else if can_publish_raw {
            if self.tracer.encode_publish(encoder, pins)? {
                self.raw_publish_requested = false;
            }
        } else if self.tracer.has_pending_denoise() {
            self.tracer
                .encode_denoised_image_with_admission(encoder, pins, budget, admit)?;
        } else if self.snapshot_requested && !self.refit_snapshot_deferred {
            self.readback = Some(self.tracer.encode_readback(encoder, pins, budget)?);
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
            if self
                .tracer
                .encode_batch(encoder, pins, budget, self.camera, self.settings, tile)?
            {
                sampling_tile = Some(tile);
                let next = self.tile_start + count;
                let complete = next == self.width * self.height;
                if complete {
                    if self.presentation_enabled
                        && (self.completed_sweeps + 1 >= self.first_publication_spp
                            || self.completed_sweeps + 1 >= self.target_spp)
                    {
                        self.tracer.encode_publish(encoder, pins)?;
                    }
                    // Read back for initial diagnostics and export/final output, not every eight SPP.
                    if self.completed_sweeps == 0
                        || (self.completed_sweeps + 1).is_multiple_of(64)
                        || self.completed_sweeps + 1 >= self.target_spp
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
        self.ready.store(false, Ordering::Release);
        self.pending_commit = commit;
        let outcome = Arc::new(AtomicU8::new(ENCODED));
        self.batch_outcome = Some(outcome.clone());
        Ok(Some(EncodedJobBatch {
            ready: self.ready.clone(),
            outcome,
            wake: self.wake.clone(),
            sampling_tile,
        }))
    }

    pub fn waker(&self) -> Option<Wake> {
        self.wake.clone()
    }
    /// An unsuccessful/unknown submission must not be retried as a fresh sample batch.
    pub fn submission_failed(&mut self) {
        self.ready.store(true, Ordering::Release);
        self.pending_commit = None;
        self.cancelled = true;
    }
}
