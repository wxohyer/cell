//! Window-independent bounded job pump. Presentation only advances at whole-image boundaries.
use crate::{
    input::TraceCamera,
    prepare::PreparedScene,
    tracer::{PathTracer, ReadbackTicket, TraceImage, TraceSettings, TraceTile},
};
use render::core::{device_resources::DeviceResources, frame_resources::FrameResourceBudget};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

type Wake = Arc<dyn Fn() + Send + Sync>;
struct BatchCommit {
    next_pixel: u32,
    completes_sweep: bool,
}

pub struct RenderJob {
    pub tracer: PathTracer,
    pub domain: Arc<DeviceResources>,
    pub camera: TraceCamera,
    pub settings: TraceSettings,
    pub target_spp: u32,
    pub paused: bool,
    pub cancelled: bool,
    pub image: Option<TraceImage>,
    pub width: u32,
    pub height: u32,
    /// Pixel budget, independent from UI redraw rate. A 512px image fits one batch.
    pub tile_pixels: u32,
    pub presentation_enabled: bool,
    raw_publish_requested: bool,
    first_publication_spp: u32,
    ready: Arc<AtomicBool>,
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
        if !(1..=65536).contains(&target_spp) {
            return Err("目标 SPP 必须在 1–65536 之间".into());
        }
        let tracer = PathTracer::new(domain.clone(), scene, width, height)?;
        Ok(Self {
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
    pub fn set_material_factors(&mut self, patches: &[(usize, f32, f32)]) -> Result<(), String> {
        self.tracer.queue_material_factors(patches)?;
        self.reset(self.camera, self.settings);
        Ok(())
    }
    pub fn reset(&mut self, camera: TraceCamera, settings: TraceSettings) {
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
    pub fn cancel(&mut self) {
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
        !self.reset_pending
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
    pub fn advance(&mut self) -> Result<bool, String> {
        self.domain
            .device()
            .poll(wgpu::PollType::Poll)
            .map_err(|e| e.to_string())?;
        let mut changed = self.tracer.poll_publication();
        if !self.ready.load(Ordering::Acquire) {
            return Ok(changed);
        }
        if let Some(commit) = self.pending_commit.take() {
            self.tile_start = commit.next_pixel;
            if commit.completes_sweep {
                self.completed_sweeps += 1;
                changed = true;
            }
        }
        if let Some(ticket) = &mut self.readback {
            let Some(result) = ticket.poll() else {
                return Ok(changed);
            };
            self.readback = None;
            // A reset retires an old-view readback rather than publishing it to the new view.
            if !self.reset_pending {
                self.image = Some(result?);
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
        let running = (!self.paused && !self.cancelled && self.completed_sweeps < self.target_spp)
            || (self.raw_publish_requested && self.tile_start > 0);
        let can_publish_raw =
            self.raw_publish_requested && self.tile_start == 0 && self.completed_sweeps > 0;
        if !running && !can_publish_raw {
            self.raw_publish_requested = false;
        }
        if !running
            && !self.snapshot_requested
            && !self.raw_publish_requested
            && !self.tracer.has_pending_denoise()
        {
            return Ok(changed);
        }
        let mut encoder =
            self.domain
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("Raytrace job batch"),
                });
        let mut pins = self.domain.new_frame().map_err(|e| e.to_string())?;
        let mut budget = FrameResourceBudget::new(Default::default());
        let mut commit = None;
        if can_publish_raw {
            if self.tracer.encode_publish(&mut encoder, &mut pins)? {
                self.raw_publish_requested = false;
            }
        } else if self.tracer.has_pending_denoise() {
            self.tracer
                .encode_denoised_image(&mut encoder, &mut pins, &mut budget)?;
        } else if self.snapshot_requested {
            self.readback = Some(self.tracer.encode_readback(
                &mut encoder,
                &mut pins,
                &mut budget,
            )?);
            self.snapshot_requested = false;
        } else {
            let count = self
                .tile_pixels
                .clamp(1, 1_048_576)
                .min(self.width * self.height - self.tile_start);
            if self.tracer.encode_batch(
                &mut encoder,
                &mut pins,
                &mut budget,
                self.camera,
                self.settings,
                TraceTile {
                    start: self.tile_start,
                    count,
                },
            )? {
                let next = self.tile_start + count;
                let complete = next == self.width * self.height;
                if complete {
                    if self.presentation_enabled
                        && (self.completed_sweeps + 1 >= self.first_publication_spp
                            || self.completed_sweeps + 1 >= self.target_spp)
                    {
                        self.tracer.encode_publish(&mut encoder, &mut pins)?;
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
        if let Err(e) = self.domain.submit_tracked(encoder.finish(), pins) {
            self.ready.store(true, Ordering::Release);
            self.cancelled = true;
            return Err(e.to_string());
        }
        self.pending_commit = commit;
        for signal in budget.take_readback_signals() {
            let wake = self.wake.clone();
            signal.on_complete(move || {
                if let Some(w) = wake {
                    w();
                }
            });
        }
        let ready = self.ready.clone();
        let wake = self.wake.clone();
        self.domain.queue().on_submitted_work_done(move || {
            ready.store(true, Ordering::Release);
            if let Some(w) = wake {
                w();
            }
        });
        Ok(changed)
    }
}
