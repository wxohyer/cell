//! Disposable trace presentation for the Material viewport.
use eui_winit::{FrameDemand, UiGpuFrame};
use render::{
    core::device_resources::DeviceResources,
    pathtrace::{
        TraceAbi, TracePipelinePreparation,
        input::{TraceCamera, TraceProjection},
        interactive_scene::ProjectedTraceScene,
        job::RenderJob,
        prepare::{InstanceRefitCandidate, PreparedScene},
        tracer::{PathTracer, TraceResolveTarget, TraceSettings},
    },
    three_d::OrbitCamera,
    ui::external_image::ExternalImageTarget,
};
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc,
};

const REFIT_BYTES: usize = 32 * 1024 * 1024;

pub(crate) struct TraceViewport<K> {
    device: Option<Arc<DeviceResources>>,
    origin: Option<[f64; 3]>,
    active: Option<Active<K>>,
    pipeline: Option<Pipeline<K>>,
    #[cfg(not(target_arch = "wasm32"))]
    worker: Option<Worker<K>>,
    error: Option<(K, String)>,
    tag: u64,
    budget_deferred: bool,
}
struct Active<K> {
    key: K,
    input: Arc<ProjectedTraceScene>,
    base: Arc<PreparedScene>,
    job: RenderJob,
    readback_generation: Option<u64>,
}
struct Pipeline<K> {
    key: K,
    input: Arc<ProjectedTraceScene>,
    base: Arc<PreparedScene>,
    token: TracePipelinePreparation,
    arena_retries: u32,
}
type TraceBuild = Result<(Arc<ProjectedTraceScene>, Build), String>;
enum Build {
    Base(Arc<PreparedScene>),
    Refit(Arc<InstanceRefitCandidate>),
}
#[cfg(not(target_arch = "wasm32"))]
struct Worker<K> {
    key: K,
    cancel: Arc<AtomicBool>,
    receiver: mpsc::Receiver<TraceBuild>,
}
#[cfg(not(target_arch = "wasm32"))]
impl<K> Drop for Worker<K> {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl<K> Default for TraceViewport<K> {
    fn default() -> Self {
        Self {
            device: None,
            origin: None,
            active: None,
            pipeline: None,
            #[cfg(not(target_arch = "wasm32"))]
            worker: None,
            error: None,
            tag: 0,
            budget_deferred: false,
        }
    }
}

impl<K: Clone + PartialEq> TraceViewport<K> {
    pub fn pending(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if self.worker.is_some() {
            return true;
        }
        self.budget_deferred
            || self.pipeline.is_some()
            || self
                .active
                .as_ref()
                .is_some_and(|active| active.job.pending() || active.job.active())
    }

    pub fn frame_demand(&self) -> FrameDemand {
        let readback = self
            .active
            .as_ref()
            .filter(|active| active.job.pending())
            .and_then(|active| active.readback_generation);
        FrameDemand {
            cpu_preparation_pending: self.pending(),
            budget_deferred: self.budget_deferred,
            gpu_readback_pending: readback.is_some(),
            gpu_readback_generation: readback.unwrap_or(0),
        }
    }

    pub fn status(&self) -> &str {
        if let Some((_, message)) = &self.error {
            message
        } else if self.pending() {
            "光追准备或采样中"
        } else if self.active.is_some() {
            "交互光追"
        } else {
            ""
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Produce the exact current view into the existing raster target when its
    /// first sweep is ready. The caller encodes its normal fallback until then.
    pub fn encode(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        key: K,
        origin_hint: [f64; 3],
        orbit: OrbitCamera,
        exposure: f32,
        transparent_backdrop: bool,
        target: &ExternalImageTarget,
        capture: impl FnOnce([f64; 3]) -> Result<ProjectedTraceScene, String>,
    ) -> bool {
        let domain = frame.context.device_resources().clone();
        if self
            .device
            .as_ref()
            .is_none_or(|previous| !Arc::ptr_eq(previous, &domain))
        {
            self.reset();
            self.device = Some(domain.clone());
        }
        if self
            .error
            .as_ref()
            .is_some_and(|(failed, _)| failed == &key)
        {
            return false;
        }
        self.error = None;
        self.budget_deferred = false;
        let origin = *self.origin.get_or_insert(origin_hint);
        match self.encode_current(
            frame,
            &domain,
            &key,
            origin,
            orbit,
            exposure,
            transparent_backdrop,
            target,
            capture,
        ) {
            Ok(resolved) => resolved,
            Err(error) if is_frame_exhausted(&error) => {
                self.budget_deferred = true;
                false
            }
            Err(error) => {
                self.active = None;
                self.pipeline = None;
                self.error = Some((key, error));
                false
            }
        }
    }

    fn encode_current(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        device: &Arc<DeviceResources>,
        key: &K,
        origin: [f64; 3],
        orbit: OrbitCamera,
        exposure: f32,
        transparent_backdrop: bool,
        target: &ExternalImageTarget,
        capture: impl FnOnce([f64; 3]) -> Result<ProjectedTraceScene, String>,
    ) -> Result<bool, String> {
        let settings = TraceSettings {
            max_bounces: 4,
            diffuse_bounces: 3,
            glossy_bounces: 3,
            background_mode: if transparent_backdrop { 4 } else { 0 },
            ..Default::default()
        };
        let dimensions = render_extent(target.size());
        if self
            .pipeline
            .as_ref()
            .is_some_and(|pending| &pending.key != key)
        {
            self.pipeline = None;
        }
        if let Some(pending) = &mut self.pipeline {
            if !pending.token.poll()? {
                return Ok(false);
            }
            let pending = self.pipeline.as_mut().expect("pipeline was ready");
            let camera = trace_camera(orbit, origin, &pending.base, target.size())?;
            // The preceding frame and its encoded commands retain their own ranges
            // through the queue receipt even when this view replaces its job.
            self.active = None;
            let mut job = match RenderJob::new_viewport(
                device.clone(),
                pending.base.clone(),
                camera,
                dimensions,
                16,
            ) {
                Ok(job) => job,
                Err(error)
                    if PathTracer::interactive_geometry_busy(&error)
                        && pending.arena_retries < 120 =>
                {
                    pending.arena_retries += 1;
                    return Ok(false);
                }
                Err(error) => return Err(error),
            };
            let pending = self.pipeline.take().expect("installed pipeline");
            job.tile_pixels = 65_536;
            job.tracer.set_host_view_tag(self.tag);
            self.active = Some(Active {
                key: pending.key,
                input: pending.input,
                base: pending.base,
                job,
                readback_generation: None,
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(worker) = &self.worker {
            let current = &worker.key == key;
            if !current {
                worker.cancel.store(true, Ordering::Release);
            }
            let completed = match worker.receiver.try_recv() {
                Ok(value) => Some(value),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => Some(Err("光追准备任务已断开".into())),
            };
            let Some(completed) = completed else {
                return Ok(false);
            };
            self.worker = None;
            if current {
                self.install(device, key, completed?)?;
            }
        }
        if self.pipeline.is_some() {
            return Ok(false);
        }
        if self.active.as_ref().is_none_or(|active| &active.key != key) {
            let input = Arc::new(capture(origin)?);
            let refit_base = self
                .active
                .as_ref()
                .filter(|active| input.can_refit(&active.input))
                .map(|active| active.base.clone());
            #[cfg(not(target_arch = "wasm32"))]
            {
                let (sender, receiver) = mpsc::sync_channel(1);
                let cancel = Arc::new(AtomicBool::new(false));
                let cancelled = cancel.clone();
                let device = device.clone();
                std::thread::Builder::new()
                    .name("cell-trace-viewport".into())
                    .spawn(move || {
                        let completed = build(input, &device, refit_base, &|| {
                            cancelled.load(Ordering::Acquire)
                        });
                        let _ = sender.send(completed);
                    })
                    .map_err(|error| format!("无法启动光追准备任务 {error}"))?;
                self.worker = Some(Worker {
                    key: key.clone(),
                    cancel,
                    receiver,
                });
                return Ok(false);
            }
            #[cfg(target_arch = "wasm32")]
            {
                input.validate_browser_preparation()?;
                self.install(device, key, build(input, device, refit_base, &|| false)?)?;
                return Ok(false);
            }
        }
        let active = self.active.as_mut().expect("current trace job");
        let camera = trace_camera(orbit, origin, &active.base, target.size())?;
        if active.job.camera != camera
            || active.job.settings != settings
            || (active.job.width, active.job.height) != dimensions
        {
            self.tag = self.tag.wrapping_add(1);
            active.job.tracer.set_host_view_tag(self.tag);
            active.job.set_view(camera, settings, dimensions);
        }
        active.job.retire_completed()?;
        if !active.job.pending() && active.job.pending_snapshot_cpu_bytes() == 0 {
            active.readback_generation = None;
        }
        if active.job.needs_encode()
            && let Some(batch) =
                active
                    .job
                    .encode_next(frame.encoder, frame.pins, frame.resources)?
        {
            let readback = batch.work_summary().readback.is_some();
            frame
                .encoder
                .on_submitted_work_done(batch.into_completion());
            if readback {
                active.readback_generation = Some(
                    FrameDemand::allocate_readback_generation()
                        .map_err(|error| error.to_string())?,
                );
            }
        }
        if !active
            .job
            .tracer
            .presented_view()
            .is_some_and(|view| view.host_view_tag == self.tag && view.camera == camera)
        {
            return Ok(false);
        }
        target.pin_frame(frame.pins).map_err(|e| e.to_string())?;
        active.job.tracer.encode_resolve(
            frame.encoder,
            frame.pins,
            frame.resources,
            TraceResolveTarget {
                view: target.view(),
                format: target.format(),
                size: target.size(),
            },
            exposure,
        )?;
        Ok(true)
    }

    fn install(
        &mut self,
        device: &Arc<DeviceResources>,
        key: &K,
        (input, prepared): (Arc<ProjectedTraceScene>, Build),
    ) -> Result<(), String> {
        match prepared {
            Build::Base(base) => {
                let token =
                    PathTracer::prepare_pipeline(device.clone(), &base, TraceAbi::Compact4)?;
                self.pipeline = Some(Pipeline {
                    key: key.clone(),
                    input,
                    base,
                    token,
                    arena_retries: 0,
                });
            }
            Build::Refit(candidate) => {
                let active = self.active.as_mut().ok_or("光追实例更新缺少原场景")?;
                let tag = self.tag.wrapping_add(1);
                if active.job.set_instance_refit_tagged(candidate, tag)? {
                    self.tag = tag;
                }
                active.key = key.clone();
                active.input = input;
            }
        }
        Ok(())
    }
}

fn build(
    input: Arc<ProjectedTraceScene>,
    device: &DeviceResources,
    refit: Option<Arc<PreparedScene>>,
    cancelled: &dyn Fn() -> bool,
) -> TraceBuild {
    if let Some(base) = refit {
        let worlds: Vec<_> = input.worlds().collect();
        if let Ok(candidate) =
            PreparedScene::prepare_instance_refit(&base, &worlds, REFIT_BYTES, cancelled)
        {
            return Ok((input, Build::Refit(Arc::new(candidate))));
        }
    }
    let base = Arc::new(input.prepare(device, cancelled)?);
    Ok((input, Build::Base(base)))
}

fn is_frame_exhausted(message: &str) -> bool {
    use render::core::frame_resources::FrameResourceError;
    message == FrameResourceError::CpuBudgetExceeded.to_string()
        || message == FrameResourceError::UploadBudgetExceeded.to_string()
}
fn render_extent((width, height): (u32, u32)) -> (u32, u32) {
    let scale = (384. / width.max(height) as f32).min(1.);
    (
        (width as f32 * scale).ceil() as u32,
        (height as f32 * scale).ceil() as u32,
    )
}

pub(crate) fn trace_camera(
    orbit: OrbitCamera,
    source_origin: [f64; 3],
    prepared: &PreparedScene,
    (width, height): (u32, u32),
) -> Result<TraceCamera, String> {
    let basis = orbit.basis();
    let focus = orbit.focus();
    let (near, far) = orbit.clip_range(0.);
    let prepared_origin = prepared.origin();
    let target: [f64; 3] =
        std::array::from_fn(|i| (focus[i] - source_origin[i]) - prepared_origin[i]);
    Ok(TraceCamera {
        position: std::array::from_fn(|i| (target[i] + basis.back[i] * orbit.distance()) as f32),
        target: target.map(|value| value as f32),
        up: basis.up.map(|value| value as f32),
        fov_y: orbit.field_of_view().to_degrees() as f32,
        projection: match orbit.projection() {
            render::three_d::CameraProjection::Perspective => TraceProjection::Perspective,
            render::three_d::CameraProjection::Orthographic => TraceProjection::Orthographic {
                half_height: (orbit.visible_height() * 0.5) as f32,
            },
        },
        near: near as f32,
        far: Some(far as f32),
        aspect_ratio: Some(width as f32 / height as f32),
    })
}
