//! Same bounded job pump for GUI and CLI. It never needs a window or Widget.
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
    pub tile_pixels: u32,
    ready: Arc<AtomicBool>,
    wake: Option<Wake>,
    tile_start: u32,
    completed_sweeps: u32,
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
            tile_pixels: 16384,
            ready: Arc::new(AtomicBool::new(true)),
            wake: None,
            tile_start: 0,
            completed_sweeps: 0,
            readback: None,
            reset_pending: false,
            snapshot_requested: false,
            snapshot_serial: 0,
        })
    }
    pub fn set_waker(&mut self, wake: Option<Wake>) {
        self.wake = wake;
    }
    pub fn reset(&mut self, camera: TraceCamera, settings: TraceSettings) {
        self.camera = camera;
        self.settings = settings;
        self.reset_pending = true;
        self.cancelled = false;
        self.image = None;
    }
    pub fn cancel(&mut self) {
        self.cancelled = true;
        self.snapshot_requested = true;
    }
    pub fn snapshot(&mut self) -> u64 {
        self.snapshot_requested = true;
        self.snapshot_serial + 1 + u64::from(self.readback.is_some())
    }
    pub fn is_complete(&self) -> bool {
        !self.reset_pending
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
    /// Returns true only when a new CPU-visible result or reset is consumed.
    pub fn advance(&mut self) -> Result<bool, String> {
        self.domain
            .device()
            .poll(wgpu::PollType::Poll)
            .map_err(|e| e.to_string())?;
        if !self.ready.load(Ordering::Acquire) {
            return Ok(false);
        }
        let mut changed = false;
        if let Some(ticket) = &mut self.readback {
            match ticket.poll() {
                None => return Ok(false),
                Some(result) => {
                    self.readback = None;
                    self.image = Some(result?);
                    self.snapshot_serial += 1;
                    changed = true;
                }
            }
        }
        if self.reset_pending {
            self.tracer.reset();
            self.tile_start = 0;
            self.completed_sweeps = 0;
            self.image = None;
            self.snapshot_requested = false;
            self.reset_pending = false;
            changed = true;
        }
        let running = !self.paused && !self.cancelled && self.completed_sweeps < self.target_spp;
        if !running && !self.snapshot_requested {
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
        if self.snapshot_requested {
            self.readback = Some(self.tracer.encode_readback(
                &mut encoder,
                &mut pins,
                &mut budget,
            )?);
            self.snapshot_requested = false;
        } else {
            let count = self
                .tile_pixels
                .max(1)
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
                self.tile_start += count;
                if self.tile_start == self.width * self.height {
                    self.tile_start = 0;
                    self.completed_sweeps += 1;
                    if self.completed_sweeps.is_multiple_of(8)
                        || self.completed_sweeps == 1
                        || self.completed_sweeps >= self.target_spp
                    {
                        self.snapshot_requested = true;
                    }
                }
            }
        }
        // Only queue completion unlocks the next batch. No progress is published on encode alone.
        self.ready.store(false, Ordering::Release);
        if let Err(e) = self.domain.submit_tracked(encoder.finish(), pins) {
            self.ready.store(true, Ordering::Release);
            self.cancelled = true;
            return Err(e.to_string());
        }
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
