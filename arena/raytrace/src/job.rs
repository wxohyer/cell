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
    #[cfg(not(target_arch = "wasm32"))]
    diagnostics: Option<crate::batch_diagnostics::BatchDiagnostics>,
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
        job::RenderJob::new_with_abi(domain, scene, camera, width, height, target_spp, abi).map(
            |core| Self {
                core,
                admission,
                #[cfg(not(target_arch = "wasm32"))]
                diagnostics: None,
            },
        )
    }
    /// Optional fixed-layout Host observations. Never enables GPU timestamp features.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn enable_batch_diagnostics(&mut self) -> Result<(), String> {
        if self.diagnostics.is_none() {
            self.diagnostics = Some(crate::batch_diagnostics::BatchDiagnostics::new()?);
        }
        Ok(())
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn batch_diagnostics(&self) -> Option<crate::batch_diagnostics::BatchDiagnosticsSnapshot> {
        self.diagnostics.as_ref().map(|diagnostics| {
            diagnostics.observe_now();
            diagnostics.snapshot()
        })
    }
    pub fn set_waker(&mut self, wake: Option<job::Wake>) {
        self.admission.set_waker(wake.clone());
        self.core.set_waker(wake);
    }
    /// The same pump is called from service_host_work and CLI; no surface acquisition is needed.
    pub fn advance(&mut self) -> Result<bool, String> {
        self.advance_inner(false).map(|(changed, _)| changed)
    }
    /// Native diagnostic stopping at the next confirmed full sweep. The original
    /// target and configuration remain intact; the caller drains the returned
    /// snapshot serial with subsequent pumps rather than treating pause as completion.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn advance_for_comparison(
        &mut self,
        stop_requested: bool,
    ) -> Result<(bool, Option<u64>), String> {
        self.advance_inner(stop_requested)
    }
    fn advance_inner(&mut self, stop_requested: bool) -> Result<(bool, Option<u64>), String> {
        #[cfg(not(target_arch = "wasm32"))]
        let comparison_before = stop_requested.then(|| self.core.completed_spp());
        #[cfg(target_arch = "wasm32")]
        let _ = stop_requested;
        self.core
            .domain
            .device()
            .poll(wgpu::PollType::Poll)
            .map_err(|e| e.to_string())?;
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(diagnostics) = &self.diagnostics {
            // Observe before potentially allocating/decoding the completed CPU image.
            diagnostics.observe_now();
        }
        #[cfg(not(target_arch = "wasm32"))]
        let prior_snapshot = self.diagnostics.as_ref().map(|_| self.core.snapshot_serial);
        let changed = self.core.retire_completed_with_owned_image_admission(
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
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(diagnostics) = &self.diagnostics {
            let now = std::time::Instant::now();
            let (completed, total) = self.core.tracer.preparation_progress();
            diagnostics.on_preparation_progress(completed, total, now);
            if prior_snapshot.is_some_and(|serial| serial != self.core.snapshot_serial) {
                if let Some(image) = &self.core.image {
                    diagnostics.on_image_accepted(self.core.snapshot_serial, image, now);
                }
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        let stop_snapshot = comparison_before.and_then(|before| {
            if !self.core.paused
                && !self.core.cancelled
                && crate::comparison::should_stop_after_sweep(
                    before,
                    self.core.completed_spp(),
                    self.core.target_spp,
                )
            {
                self.core.paused = true;
                Some(self.core.snapshot())
            } else {
                None
            }
        });
        #[cfg(target_arch = "wasm32")]
        let stop_snapshot = None;
        let changed = changed || stop_snapshot.is_some();
        if !self.core.needs_encode() {
            self.admission.withdraw();
            return Ok((changed, stop_snapshot));
        }
        if !self.core.domain.has_submission_capacity() {
            return Ok((changed, stop_snapshot));
        }
        let Some(permit) = self.admission.try_acquire() else {
            return Ok((changed, stop_snapshot));
        };
        let requested_tile = self.core.tile_pixels;
        self.core.tile_pixels = requested_tile.min(self.admission.priority().pixel_quantum());
        #[cfg(not(target_arch = "wasm32"))]
        let diagnostics = self.diagnostics.clone();
        #[cfg(not(target_arch = "wasm32"))]
        let encode_started = diagnostics.as_ref().map(|_| std::time::Instant::now());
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
            return Ok((changed, stop_snapshot));
        };
        #[cfg(not(target_arch = "wasm32"))]
        let work = batch.work_summary();
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(diagnostics) = &diagnostics {
            let (completed, total) = self.core.tracer.preparation_progress();
            diagnostics.on_preparation_progress(completed, total, std::time::Instant::now());
        }
        let command = encoder.finish();
        #[cfg(not(target_arch = "wasm32"))]
        let encode_duration = encode_started.map(|started| started.elapsed());
        #[cfg(not(target_arch = "wasm32"))]
        let submit_started = diagnostics.as_ref().map(|_| std::time::Instant::now());
        let submitted = self.core.domain.submit_tracked(command, pins);
        #[cfg(not(target_arch = "wasm32"))]
        let submit_duration = submit_started.map(|started| started.elapsed());
        if let Err(e) = submitted {
            self.core.submission_failed();
            return Err(e.to_string());
        }
        #[cfg(not(target_arch = "wasm32"))]
        let diagnostic_sequence = diagnostics.as_ref().map(|diagnostics| {
            diagnostics.on_submitted_work_at(
                work,
                encode_duration.expect("enabled encode clock"),
                submit_duration.expect("enabled submit clock"),
                submit_started.expect("enabled submit clock"),
                std::time::Instant::now(),
            )
        });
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
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(diagnostics) = diagnostics {
                // Stamp before Core ready/wake, so reentrant Host observations can
                // never see ready without the matching diagnostic completion.
                diagnostics.on_completed(
                    diagnostic_sequence.expect("enabled diagnostic sequence"),
                    std::time::Instant::now(),
                );
            }
            complete();
            drop(permit);
        });
        Ok((changed, stop_snapshot))
    }
}
