//! Native experiment host pump for the window-independent render job.
use crate::{input::TraceCamera, prepare::PreparedScene};
use render::{
    core::{
        device_resources::DeviceResources,
        frame_resources::FrameResourceBudget,
        gpu_work::{GpuWorkClient, GpuWorkPriority, GpuWorkScheduler},
    },
    pathtrace::{TraceAbi, job},
};
use std::{
    ops::{Deref, DerefMut},
    sync::Arc,
};

pub struct RenderJob {
    core: job::RenderJob,
    admission: GpuWorkClient,
}
impl Deref for RenderJob {
    type Target = job::RenderJob;
    fn deref(&self) -> &Self::Target {
        &self.core
    }
}
impl DerefMut for RenderJob {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.core
    }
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
        Self::new_with_priority(
            domain,
            scene,
            camera,
            width,
            height,
            target_spp,
            GpuWorkPriority::Interactive,
        )
    }
    pub fn new_with_priority(
        domain: Arc<DeviceResources>,
        scene: Arc<PreparedScene>,
        camera: TraceCamera,
        width: u32,
        height: u32,
        target_spp: u32,
        priority: GpuWorkPriority,
    ) -> Result<Self, String> {
        Self::new_with_priority_and_abi(
            domain,
            scene,
            camera,
            width,
            height,
            target_spp,
            priority,
            TraceAbi::Compact4,
        )
    }
    pub fn new_with_priority_and_abi(
        domain: Arc<DeviceResources>,
        scene: Arc<PreparedScene>,
        camera: TraceCamera,
        width: u32,
        height: u32,
        target_spp: u32,
        priority: GpuWorkPriority,
        abi: TraceAbi,
    ) -> Result<Self, String> {
        let admission = domain.shared(GpuWorkScheduler::default).register(priority);
        job::RenderJob::new_with_abi(domain, scene, camera, width, height, target_spp, abi)
            .map(|core| Self { core, admission })
    }
    pub fn set_waker(&mut self, wake: Option<job::Wake>) {
        self.admission.set_waker(wake.clone());
        self.core.set_waker(wake);
    }
    /// The same pump is called from service_host_work and CLI; no surface acquisition is needed.
    pub fn advance(&mut self) -> Result<bool, String> {
        self.core
            .domain
            .device()
            .poll(wgpu::PollType::Poll)
            .map_err(|e| e.to_string())?;
        let changed = self.core.retire_completed_with_image_admission(
            |bytes| {
                crate::cpu_budget::host_cpu_budget()
                    .reserve(crate::cpu_resources::add(
                        bytes,
                        crate::cpu_resources::ARC_HEADER,
                    )?)
                    .map_err(|e| e.to_string())
            },
            |image, mut phase| crate::cpu_image::freeze(image, &mut phase),
        )?;
        if !self.core.needs_encode() {
            self.admission.withdraw();
            return Ok(changed);
        }
        if !self.core.domain.has_submission_capacity() {
            return Ok(changed);
        }
        let Some(permit) = self.admission.try_acquire() else {
            return Ok(changed);
        };
        let requested_tile = self.core.tile_pixels;
        self.core.tile_pixels = requested_tile.min(self.admission.priority().pixel_quantum());
        let mut encoder =
            self.core
                .domain
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("Raytrace host batch"),
                });
        let mut pins = self.core.domain.new_frame().map_err(|e| e.to_string())?;
        let mut budget = FrameResourceBudget::new(Default::default());
        let encoded = self.core.encode_next_with_image_admission(
            &mut encoder,
            &mut pins,
            &mut budget,
            |bytes| {
                crate::cpu_budget::host_cpu_budget()
                    .reserve(bytes)
                    .map_err(|e| e.to_string())
            },
        );
        self.core.tile_pixels = requested_tile;
        let Some(batch) = encoded? else {
            return Ok(changed);
        };
        if let Err(e) = self.core.domain.submit_tracked(encoder.finish(), pins) {
            self.core.submission_failed();
            return Err(e.to_string());
        }
        for signal in budget.take_readback_signals() {
            let wake = self.core.waker();
            signal.on_complete(move || {
                if let Some(w) = wake {
                    w();
                }
            });
        }
        let complete = batch.into_completion();
        self.core.domain.queue().on_submitted_work_done(move || {
            complete();
            drop(permit);
        });
        Ok(changed)
    }
}
