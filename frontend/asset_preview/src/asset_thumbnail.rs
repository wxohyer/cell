//! 可丢弃的模型/材质缩略图，仅由 Host 共享 GPU 帧推进。
//! 启动只排队已授权不可变输入，上传推进和提交仅由 Host 执行。
//! 启用 `pathtrace` 特性时调用现有 `render::pathtrace` 与 `model_lighting` 棚拍预设渲染透明背景缩略图，
//! 失败或未启用时自动回退至透明背景光栅渲染。

pub(crate) mod sphere;
#[cfg(test)]
mod tests;

use crate::image_decode::ImageRaster;
use cell_3d::{asset::*, projection::*};
use cell_graphics::paint_image::ExternalImageId;
use db::{AssetId, AssetKind, AssetRevisionId, ProjectId};
use render::{
    RenderContext,
    core::{
        device_resources::DeviceResources,
        frame_resources::{FrameDemand, FrameResourceError, GpuReadbackSignal},
        gpu_work::{GpuWorkClient, GpuWorkPermit, GpuWorkPriority, GpuWorkScheduler},
        resource_budget::{PhysicalKey, ResourceClass, ResourceInfo, ResourceLease},
    },
    three_d::*,
    ui::external_image::{ExternalImageLimits, ExternalImageRegistry, ExternalImageTarget},
};
use scene_editor::AssetResourceSnapshot;
use std::sync::{
    Arc, Mutex, Weak,
    atomic::{AtomicU64, Ordering},
};

pub const THUMBNAIL_EDGE: u32 = 192;
/// 缩略图渲染配置版本；v2 切换为透明背景棚拍路径追踪渲染，自动淘汰旧版暗色缓存。
pub const THUMBNAIL_PROFILE: u32 = 2;
const READBACK_BYTES: u64 = (THUMBNAIL_EDGE * THUMBNAIL_EDGE * 4) as u64;
const MAX_DRAWS: usize = 1024;
const BACKGROUND: [f64; 4] = [0.0, 0.0, 0.0, 0.0];

#[cfg(feature = "pathtrace")]
const THUMBNAIL_SPP: u32 = 16;
#[cfg(feature = "pathtrace")]
const THUMBNAIL_TILE_PIXELS: u32 = 65_536;
#[cfg(feature = "pathtrace")]
const THUMBNAIL_EXPOSURE: f32 = 1.0;
#[cfg(feature = "pathtrace")]
const THUMBNAIL_SHARPNESS: f32 = 0.15;
#[cfg(feature = "pathtrace")]
const SOFTBOX_PRESET_INDEX: usize = 0;
#[cfg(feature = "pathtrace")]
const STUDIO_PANORAMA_INDEX: usize = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
/// 绑定项目、资产精确版本、代际与显示 profile 的缩略图请求身份。
pub struct ThumbnailRequestKey {
    pub project: ProjectId,
    pub asset: AssetId,
    pub revision: AssetRevisionId,
    pub project_revision: cell_project::ProjectRevision,
    pub generation: u64,
    pub profile: u32,
}
/// 携带原请求键的缩略图像素或错误，供 Host 过滤迟到结果。
pub struct ThumbnailResult {
    pub key: ThumbnailRequestKey,
    pub result: Result<ImageRaster, String>,
}
/// 单个缩略图任务的冻结来源、相机、映射及待消费完成结果。
struct PendingThumbnail {
    key: ThumbnailRequestKey,
    snapshot: Arc<AssetResourceSnapshot>,
    camera: Option<StaticCamera>,
    #[cfg(feature = "pathtrace")]
    pathtrace: Option<ThumbnailPathTrace>,
    #[cfg(feature = "pathtrace")]
    use_raster_fallback: bool,
    readback_premultiplied: bool,
    mapping: Option<MapSignal>,
    cancelled: Option<String>,
    completed: Option<Result<ImageRaster, String>>,
}
#[derive(Default)]
/// 在 Host 共享帧中推进单个低优先级缩略图任务，不自行上传或提交队列。
pub struct AssetThumbnailHost {
    state: Option<GpuState>,
    pending: Option<PendingThumbnail>,
    resources: Option<Arc<DeviceResources>>,
    demand: FrameDemand,
    admission: Option<GpuWorkClient>,
    wake: Option<eui_winit::HostWaker>,
}
impl AssetThumbnailHost {
    pub fn set_host_waker(&mut self, wake: eui_winit::HostWaker) {
        self.wake = Some(wake.clone());
        if let Some(admission) = &self.admission {
            admission.set_waker(Some(wake.clone()));
        }
        #[cfg(feature = "pathtrace")]
        if let Some(pt) = self
            .pending
            .as_mut()
            .and_then(|pending| pending.pathtrace.as_mut())
        {
            pt.set_host_waker(Some(wake));
        }
    }
    /// 保留已排队缩略图；UI 策略挂起期间让出准入轮次。
    pub fn suspend_background_work(&mut self) {
        if let Some(admission) = &self.admission {
            admission.withdraw();
        }
        self.demand.budget_deferred = false;
    }
    pub fn set_device_resources(&mut self, resources: Arc<DeviceResources>) {
        if self
            .resources
            .as_ref()
            .is_none_or(|old| !Arc::ptr_eq(old, &resources))
        {
            self.cancel_with_reason("缩略图设备已更换".into());
            // 已提交映射保留原 device/buffer，直到其回调被消费。
            if self.pending.as_ref().is_none_or(|p| p.mapping.is_none()) {
                self.state = None;
            }
            self.admission = Some(
                resources
                    .shared(GpuWorkScheduler::default)
                    .register(GpuWorkPriority::Thumbnail),
            );
            if let Some(admission) = &self.admission {
                admission.set_waker(self.wake.clone());
            }
            self.resources = Some(resources);
        }
    }
    pub fn allows_background_work(&self) -> bool {
        !self.is_pending()
            && self
                .resources
                .as_ref()
                .is_some_and(|r| r.has_submission_capacity())
    }
    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }
    pub fn frame_demand(&self) -> FrameDemand {
        FrameDemand {
            gpu_readback_generation: self.readback_ticket().unwrap_or(0),
            gpu_readback_pending: self
                .pending
                .as_ref()
                .and_then(|p| p.mapping.as_ref())
                .is_some_and(|signal| signal.0.lock().unwrap_or_else(|e| e.into_inner()).is_none()),
            ..self.demand
        }
    }
    /// Host/项目/设备变化和放弃 encoder 后重试均使用唯一身份。
    /// 保留到 poll 消费映射，避免快速完成隐藏其唤醒票据。
    pub fn readback_ticket(&self) -> Option<u64> {
        self.pending
            .as_ref()?
            .mapping
            .as_ref()
            .map(|signal| signal.1)
    }
    pub fn start(
        &mut self,
        key: ThumbnailRequestKey,
        snapshot: Arc<AssetResourceSnapshot>,
    ) -> Result<(), String> {
        if self.is_pending() {
            return Err("缩略图任务仍在处理".into());
        }
        validate_request(&key, &snapshot)?;
        let resources = self.resources.as_ref().ok_or("主窗口 GPU 尚未就绪")?;
        if !resources.budget().is_valid() {
            return Err("缩略图设备已失效".into());
        }
        self.pending = Some(PendingThumbnail {
            key,
            snapshot,
            camera: None,
            #[cfg(feature = "pathtrace")]
            pathtrace: None,
            #[cfg(feature = "pathtrace")]
            use_raster_fallback: false,
            readback_premultiplied: false,
            mapping: None,
            cancelled: None,
            completed: None,
        });
        self.demand = FrameDemand {
            cpu_preparation_pending: true,
            ..Default::default()
        };
        Ok(())
    }
    pub fn cancel_pending(&mut self) -> bool {
        self.cancel_with_reason("缩略图任务已取消".into())
    }
    fn cancel_with_reason(&mut self, reason: String) -> bool {
        let Some(pending) = self.pending.as_mut() else {
            return false;
        };
        #[cfg(feature = "pathtrace")]
        {
            pending.pathtrace = None;
        }
        if let Some(state) = self.state.as_mut() {
            state.renderer.cancel_streamed_update();
        }
        if let Some(admission) = &self.admission {
            admission.withdraw();
        }
        pending.cancelled = Some(reason.clone());
        if pending.mapping.is_none() {
            pending.completed = Some(Err(reason));
        }
        self.demand = Default::default();
        true
    }
    /// 低优先级生产者，不调用 UploadScheduler::pump 或 Queue::submit。
    pub fn encode_pending(&mut self, frame: &mut eui_winit::UiGpuFrame<'_>) -> Result<(), String> {
        self.demand = Default::default();
        if self
            .pending
            .as_ref()
            .is_none_or(|p| p.cancelled.is_some() || p.completed.is_some() || p.mapping.is_some())
        {
            return Ok(());
        }
        if self
            .resources
            .as_ref()
            .is_none_or(|r| !Arc::ptr_eq(r, frame.context.device_resources()))
        {
            self.cancel_with_reason("缩略图帧与请求设备不一致".into());
            return Ok(());
        }
        let result = self.encode_inner(frame);
        if let Err(error) = &result {
            if let Some(state) = self.state.as_mut() {
                state.renderer.cancel_streamed_update();
            }
            if let Some(pending) = self.pending.as_mut() {
                #[cfg(feature = "pathtrace")]
                {
                    pending.pathtrace = None;
                }
                pending.completed = Some(Err(error.clone()));
            }
            self.demand = Default::default();
        }
        result
    }
    fn encode_inner(&mut self, frame: &mut eui_winit::UiGpuFrame<'_>) -> Result<(), String> {
        if self.state.is_none() {
            let Some(state) =
                GpuState::new(frame.context.device_resources().clone(), frame.resources)?
            else {
                self.demand.budget_deferred = true;
                return Ok(());
            };
            self.state = Some(state);
        }

        #[cfg(feature = "pathtrace")]
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| !pending.use_raster_fallback)
        {
            let device = frame.context.device_resources().clone();
            let wake = self.wake.clone();
            let pending = self.pending.as_mut().unwrap();
            let state = self.state.as_mut().unwrap();
            if pending.pathtrace.is_none() {
                let (projection, bounds, orbit) =
                    project_thumbnail_scene(&pending.snapshot, &state.sphere)?;
                let source = SnapshotSource {
                    snapshot: &pending.snapshot,
                    sphere: Some(&state.sphere),
                };
                match ThumbnailPathTrace::start(
                    &projection,
                    bounds,
                    orbit,
                    &source,
                    device.clone(),
                    wake.clone(),
                ) {
                    Ok(pt) => {
                        pending.pathtrace = Some(pt);
                        state.source = Arc::downgrade(&pending.snapshot);
                    }
                    Err(_) => {
                        pending.use_raster_fallback = true;
                    }
                }
            }
            if let Some(pt) = pending.pathtrace.as_mut() {
                match pt.step(frame, &device, wake) {
                    Ok(PathTraceStep::Pending) => {
                        self.demand.cpu_preparation_pending = true;
                        return Ok(());
                    }
                    Ok(PathTraceStep::BudgetDeferred) => {
                        self.demand.budget_deferred = true;
                        return Ok(());
                    }
                    Ok(PathTraceStep::ReadyToResolve) => {
                        let Some(permit) =
                            self.admission.as_ref().and_then(GpuWorkClient::try_acquire)
                        else {
                            self.demand.budget_deferred = true;
                            return Ok(());
                        };
                        match pt.encode_resolve(frame, &state.target) {
                            Ok(true) => {
                                let signal = schedule_readback(
                                    frame,
                                    &state.target,
                                    &state.readback,
                                    &state.readback_lease,
                                    permit,
                                )?;
                                pending.readback_premultiplied = true;
                                pending.mapping = Some(signal);
                                return Ok(());
                            }
                            Ok(false) => {
                                drop(permit);
                                self.demand.budget_deferred = true;
                                return Ok(());
                            }
                            Err(_) => {
                                drop(permit);
                                pending.pathtrace = None;
                                pending.use_raster_fallback = true;
                            }
                        }
                    }
                    Err(_) => {
                        pending.pathtrace = None;
                        pending.use_raster_fallback = true;
                    }
                }
            }
        }

        let pending = self.pending.as_mut().unwrap();
        let state = self.state.as_mut().unwrap();
        if pending.camera.is_none() {
            pending.camera = Some(state.begin(&pending.snapshot)?);
        }
        if state.renderer.streamed_status().pending {
            let minimum = StaticSceneRenderer::minimum_cpu_prepare_bytes();
            let cap = frame.resources.cpu_prepare_remaining();
            let cap = if cap >= minimum { cap } else { 0 };
            if frame.resources.limits().cpu_prepare_bytes > 0
                && frame.resources.limits().cpu_prepare_bytes < minimum
            {
                return Err("缩略图 CPU 帧额度不足以准备一个顶点".into());
            }
            let report = state
                .renderer
                .prepare_streamed_uploads(cap)
                .map_err(|e| e.to_string())?;
            frame
                .resources
                .report_cpu_prepared(report.cpu_packed_bytes)
                .map_err(|e| e.to_string())?;
            match state
                .renderer
                .finish_streamed_uploads_with_budget(frame.resources)
            {
                Ok(_) => {}
                Err(StreamedResourceError::Frame(FrameResourceError::UploadBudgetExceeded)) => {
                    self.demand.budget_deferred = true;
                    return Ok(());
                }
                Err(error) => return Err(error.to_string()),
            }
            let status = state.renderer.streamed_status();
            self.demand.cpu_preparation_pending = status.cpu_preparation_pending;
            self.demand.budget_deferred |= status.cpu_preparation_pending
                && cap == 0
                && frame.resources.limits().cpu_prepare_bytes >= minimum;
            if status.pending {
                return Ok(());
            }
        }
        let upload = state
            .renderer
            .estimated_dynamic_upload_bytes(&state.view, None, None)
            .map_err(|e| e.to_string())?;
        if upload > frame.resources.limits().upload_bytes {
            return Err(format!("缩略图绘制需要 {upload} 字节，超过整帧上传额度"));
        }
        if upload > frame.resources.upload_remaining() {
            self.demand.budget_deferred = true;
            return Ok(());
        }
        let Some(permit) = self.admission.as_ref().and_then(GpuWorkClient::try_acquire) else {
            self.demand.budget_deferred = true;
            return Ok(());
        };
        frame
            .resources
            .reserve_dynamic_upload(upload)
            .map_err(|e| e.to_string())?;
        let raster_target = state.raster_target()?;
        raster_target
            .pin_frame(frame.pins)
            .map_err(|e| e.to_string())?;
        state
            .renderer
            .pin_frame(frame.pins)
            .map_err(|e| e.to_string())?;
        state
            .renderer
            .encode(
                &mut state.view,
                frame.encoder,
                &raster_target,
                pending.camera.unwrap(),
                BACKGROUND,
            )
            .map_err(|e| e.to_string())?;
        state
            .renderer
            .pin_frame(frame.pins)
            .map_err(|e| e.to_string())?;
        state
            .view
            .pin_frame(frame.pins)
            .map_err(|e| e.to_string())?;
        let signal = schedule_readback(
            frame,
            &raster_target,
            &state.readback,
            &state.readback_lease,
            permit,
        )?;
        pending.readback_premultiplied = false;
        pending.mapping = Some(signal);
        Ok(())
    }
    pub fn poll(&mut self) -> Option<ThumbnailResult> {
        if self
            .state
            .as_ref()
            .is_some_and(|state| !state.context.device_resources().budget().is_valid())
        {
            // 终止失效不能依赖 map 成功回调才释放任务门禁。
            // 迟到回调仅持有其可移植信号，不持有替代后的状态。
            self.state = None;
            if let Some(pending) = self.pending.as_mut() {
                #[cfg(feature = "pathtrace")]
                {
                    pending.pathtrace = None;
                }
                pending.mapping = None;
                pending.completed = Some(Err(pending
                    .cancelled
                    .clone()
                    .unwrap_or_else(|| "缩略图设备已失效".into())));
            }
            self.demand = Default::default();
        }
        if let Some(pending) = self.pending.as_mut() {
            if let Some(signal) = pending.mapping.as_ref() {
                // 被替换设备已不属于活动 Host 轮询循环，应非阻塞排空；
                // 正常映射仍由共享 Host 轮询。
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(state) = self.state.as_ref().filter(|s| {
                    self.resources
                        .as_ref()
                        .is_none_or(|r| !Arc::ptr_eq(r, s.context.device_resources()))
                }) {
                    let _ = state.context.device().poll(wgpu::PollType::Poll);
                }
                let outcome = signal.0.lock().unwrap_or_else(|e| e.into_inner()).take();
                if let Some(outcome) = outcome {
                    pending.mapping = None;
                    match outcome {
                        MapOutcome::Abandoned if pending.cancelled.is_none() => {
                            self.demand.budget_deferred = true;
                        }
                        MapOutcome::Abandoned => {
                            pending.completed = Some(Err(pending.cancelled.clone().unwrap()))
                        }
                        MapOutcome::Finished(result) => {
                            let state = self.state.as_mut().unwrap();
                            #[cfg(feature = "pathtrace")]
                            {
                                pending.pathtrace = None;
                            }
                            pending.completed = Some(match (&pending.cancelled, result) {
                                (Some(reason), _) => {
                                    state.readback.unmap();
                                    Err(reason.clone())
                                }
                                (None, Err(error)) => {
                                    state.readback.unmap();
                                    Err(error)
                                }
                                (None, Ok(())) => state.read_pixels(pending.readback_premultiplied),
                            });
                        }
                    }
                }
            }
            if pending.completed.is_some() {
                let mut pending = self.pending.take().unwrap();
                let result = pending.completed.take().unwrap();
                self.demand = Default::default();
                if self.state.as_ref().is_some_and(|s| {
                    self.resources
                        .as_ref()
                        .is_none_or(|r| !Arc::ptr_eq(r, s.context.device_resources()))
                }) {
                    self.state = None;
                }
                return Some(ThumbnailResult {
                    key: pending.key,
                    result,
                });
            }
        } else if self
            .state
            .as_ref()
            .is_some_and(|s| s.source.upgrade().is_none())
        {
            self.state = None;
        }
        None
    }
}

#[cfg(feature = "pathtrace")]
enum PathTraceStep {
    Pending,
    BudgetDeferred,
    ReadyToResolve,
}

#[cfg(feature = "pathtrace")]
struct ThumbnailPathTrace {
    orbit: OrbitCamera,
    origin: [f64; 3],
    phase: PathTracePhase,
}

#[cfg(feature = "pathtrace")]
enum PathTracePhase {
    #[cfg(not(target_arch = "wasm32"))]
    Preparing {
        cancel: Arc<std::sync::atomic::AtomicBool>,
        receiver: std::sync::mpsc::Receiver<Result<Arc<render::pathtrace::prepare::PreparedScene>, String>>,
    },
    Pipeline {
        base: Arc<render::pathtrace::prepare::PreparedScene>,
        token: render::pathtrace::TracePipelinePreparation,
        arena_retries: u32,
    },
    Tracing {
        job: render::pathtrace::job::RenderJob,
    },
}

#[cfg(feature = "pathtrace")]
impl Drop for ThumbnailPathTrace {
    fn drop(&mut self) {
        match &mut self.phase {
            #[cfg(not(target_arch = "wasm32"))]
            PathTracePhase::Preparing { cancel, .. } => {
                cancel.store(true, Ordering::Release);
            }
            PathTracePhase::Pipeline { .. } => {}
            PathTracePhase::Tracing { job } => {
                job.cancel();
            }
        }
    }
}

#[cfg(feature = "pathtrace")]
impl ThumbnailPathTrace {
    fn start(
        projection: &ModelProjection,
        bounds: WorldBounds,
        orbit: OrbitCamera,
        source: &dyn SceneRenderSource,
        device: Arc<DeviceResources>,
        wake: Option<eui_winit::HostWaker>,
    ) -> Result<Self, String> {
        use render::pathtrace::interactive_scene::{InteractiveDraw, ProjectedTraceScene};
        let origin = std::array::from_fn(|i| (bounds.min[i] + bounds.max[i]) * 0.5);
        let lights = thumbnail_studio_lights(bounds)?;
        let environment = thumbnail_studio_environment()?;
        let draws = projection.draws.iter().map(|draw| InteractiveDraw {
            geometry: draw.geometry.clone().into(),
            world: draw.world,
            material: draw.material,
        });
        let input = Arc::new(ProjectedTraceScene::from_draws(
            draws,
            source,
            origin,
            lights,
            environment,
        )?);
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (sender, receiver) = std::sync::mpsc::sync_channel(1);
            let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let cancelled = cancel.clone();
            std::thread::Builder::new()
                .name("cell-thumb-pathtrace".into())
                .spawn(move || {
                    let result = input
                        .prepare(&device, &|| cancelled.load(Ordering::Acquire))
                        .map(Arc::new);
                    let _ = sender.send(result);
                    if let Some(wake) = wake {
                        wake();
                    }
                })
                .map_err(|error| format!("无法启动缩略图光追准备线程：{error}"))?;
            Ok(Self {
                orbit,
                origin,
                phase: PathTracePhase::Preparing { cancel, receiver },
            })
        }
        #[cfg(target_arch = "wasm32")]
        {
            use render::pathtrace::{TraceAbi, tracer::PathTracer};
            let _ = wake;
            input.validate_browser_preparation()?;
            let base = Arc::new(input.prepare(&device, &|| false)?);
            let token = PathTracer::prepare_pipeline(device, &base, TraceAbi::Compact4)?;
            Ok(Self {
                orbit,
                origin,
                phase: PathTracePhase::Pipeline {
                    base,
                    token,
                    arena_retries: 0,
                },
            })
        }
    }

    fn set_host_waker(&mut self, wake: Option<eui_winit::HostWaker>) {
        if let PathTracePhase::Tracing { job } = &mut self.phase {
            job.set_waker(wake);
        }
    }

    fn step(
        &mut self,
        frame: &mut eui_winit::UiGpuFrame<'_>,
        device: &Arc<DeviceResources>,
        wake: Option<eui_winit::HostWaker>,
    ) -> Result<PathTraceStep, String> {
        use render::pathtrace::{TraceAbi, job::RenderJob, tracer::PathTracer};
        #[cfg(not(target_arch = "wasm32"))]
        if let PathTracePhase::Preparing { receiver, .. } = &self.phase {
            let prepared = match receiver.try_recv() {
                Ok(result) => result?,
                Err(std::sync::mpsc::TryRecvError::Empty) => return Ok(PathTraceStep::Pending),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    return Err("缩略图光追准备线程已断开".into());
                }
            };
            let token = PathTracer::prepare_pipeline(device.clone(), &prepared, TraceAbi::Compact4)?;
            self.phase = PathTracePhase::Pipeline {
                base: prepared,
                token,
                arena_retries: 0,
            };
        }

        if let PathTracePhase::Pipeline {
            base,
            token,
            arena_retries,
        } = &mut self.phase
        {
            if !token.poll()? {
                return Ok(PathTraceStep::Pending);
            }
            let size = (THUMBNAIL_EDGE, THUMBNAIL_EDGE);
            let camera = crate::trace_viewport::trace_camera(self.orbit, self.origin, base, size)?;
            let mut job = match RenderJob::new_viewport(
                device.clone(),
                base.clone(),
                camera,
                size,
                THUMBNAIL_SPP,
            ) {
                Ok(job) => job,
                Err(error)
                    if PathTracer::interactive_geometry_busy(&error) && *arena_retries < 120 =>
                {
                    *arena_retries += 1;
                    return Ok(PathTraceStep::Pending);
                }
                Err(error) => return Err(error),
            };
            job.tile_pixels = THUMBNAIL_TILE_PIXELS;
            job.set_waker(wake);
            job.set_view(camera, thumbnail_trace_settings(), size);
            self.phase = PathTracePhase::Tracing { job };
        }

        if let PathTracePhase::Tracing { job } = &mut self.phase {
            job.retire_completed()?;
            if job.is_complete() {
                return Ok(PathTraceStep::ReadyToResolve);
            }
            if job.needs_encode() {
                match job.encode_next(frame.encoder, frame.pins, frame.resources) {
                    Ok(Some(batch)) => {
                        frame
                            .encoder
                            .on_submitted_work_done(batch.into_completion());
                    }
                    Ok(None) => {}
                    Err(error) if is_frame_budget_exhausted(&error) => {
                        return Ok(PathTraceStep::BudgetDeferred);
                    }
                    Err(error) => return Err(error),
                }
            }
            return Ok(PathTraceStep::Pending);
        }

        Ok(PathTraceStep::Pending)
    }

    fn encode_resolve(
        &mut self,
        frame: &mut eui_winit::UiGpuFrame<'_>,
        target: &ExternalImageTarget,
    ) -> Result<bool, String> {
        use render::pathtrace::tracer::{
            GpuDenoiseMode, TraceDisplayProfile, TraceResolveFilters, TraceResolveTarget,
        };
        let PathTracePhase::Tracing { job } = &mut self.phase else {
            return Err("缩略图光追尚未完成，无法解析输出".into());
        };
        target.pin_frame(frame.pins).map_err(|e| e.to_string())?;
        match job.tracer.encode_resolve_filtered(
            frame.encoder,
            frame.pins,
            frame.resources,
            TraceResolveTarget {
                view: target.view(),
                format: target.format(),
                size: target.size(),
            },
            THUMBNAIL_EXPOSURE,
            TraceDisplayProfile::Filmic,
            TraceResolveFilters {
                denoise: GpuDenoiseMode::Standard,
                sharpness: THUMBNAIL_SHARPNESS,
                ..Default::default()
            },
        ) {
            Ok(()) => Ok(true),
            Err(error) if is_frame_budget_exhausted(&error) => Ok(false),
            Err(error) => Err(error),
        }
    }
}

#[cfg(feature = "pathtrace")]
fn thumbnail_trace_settings() -> render::pathtrace::tracer::TraceSettings {
    render::pathtrace::tracer::TraceSettings {
        sampling: cell_3d::render_recipe::RecipeSampling::Sobol4,
        max_bounces: 4,
        diffuse_bounces: 3,
        glossy_bounces: 3,
        roulette_start: 4,
        conservative_roulette: true,
        adaptive_background: true,
        environment_intensity: 0.45,
        // 相机背景设为透明（alpha = 0），金属/高光反射仍由内置棚拍 HDR 环境提供。
        background_mode: 4,
        // 隐藏柔光箱面光源本身，避免透明背景中出现白色灯板遮挡。
        hide_rect_lights_from_camera: true,
        filter_glossy: 0.5,
        clamp_indirect: 10.0,
        ..Default::default()
    }
}

#[cfg(feature = "pathtrace")]
fn thumbnail_studio_lights(
    bounds: WorldBounds,
) -> Result<Vec<render::pathtrace::input::TraceLight>, String> {
    let recipe = crate::model_lighting::studio_recipe(SOFTBOX_PRESET_INDEX, 0.0, 1.0)
        .ok_or("缺少内置棚拍灯光预设")?;
    let scale = (0..3)
        .map(|i| bounds.max[i] - bounds.min[i])
        .fold(0.01f64, f64::max);
    recipe
        .lights
        .iter()
        .map(|light| {
            render::pathtrace::recipe_lighting::studio_light(
                light,
                [0.0; 3],
                scale,
                recipe.intensity,
            )
        })
        .collect()
}

#[cfg(feature = "pathtrace")]
fn thumbnail_studio_environment() -> Result<render::pathtrace::input::TraceEnvironment, String> {
    static CACHED: std::sync::OnceLock<render::pathtrace::input::TraceEnvironment> =
        std::sync::OnceLock::new();
    if let Some(env) = CACHED.get() {
        return Ok(env.clone());
    }
    let built = crate::model_lighting::ModelEnvironment::procedural(
        STUDIO_PANORAMA_INDEX,
        &|| false,
    )?;
    let env = render::pathtrace::input::TraceEnvironment {
        width: built.width(),
        height: built.height(),
        pixels: built.pixels().to_vec(),
        intensity: 1.0,
        rotation: 0.0,
    };
    let _ = CACHED.set(env.clone());
    Ok(env)
}

#[cfg(feature = "pathtrace")]
fn is_frame_budget_exhausted(message: &str) -> bool {
    message == FrameResourceError::CpuBudgetExceeded.to_string()
        || message == FrameResourceError::UploadBudgetExceeded.to_string()
}

fn schedule_readback(
    frame: &mut eui_winit::UiGpuFrame<'_>,
    target: &ExternalImageTarget,
    readback: &wgpu::Buffer,
    readback_lease: &ResourceLease,
    permit: GpuWorkPermit,
) -> Result<MapSignal, String> {
    let signal = MapSignal::default();
    frame
        .resources
        .register_readback(signal.2.clone())
        .map_err(|e| e.to_string())?;
    let token = MapCallback {
        signal: signal.clone(),
        _admission: permit,
    };
    frame
        .pins
        .retain_resource(readback_lease)
        .map_err(|e| e.to_string())?;
    frame.encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: target.texture(),
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(THUMBNAIL_EDGE * 4),
                rows_per_image: Some(THUMBNAIL_EDGE),
            },
        },
        wgpu::Extent3d {
            width: THUMBNAIL_EDGE,
            height: THUMBNAIL_EDGE,
            depth_or_array_layers: 1,
        },
    );
    // Host 仍可能拒绝或丢弃 encoder。延后映射绑定真实提交；
    // 回调 guard 标记放弃的 encoder，使请求可重试。
    frame.encoder.map_buffer_on_submit(
        readback,
        wgpu::MapMode::Read,
        ..,
        move |result| {
            token.complete(result.map_err(|e| format!("缩略图像素读取失败：{e}")));
        },
    );
    Ok(signal)
}

fn project_thumbnail_scene(
    snapshot: &AssetResourceSnapshot,
    sphere: &sphere::PreviewSphere,
) -> Result<(ModelProjection, WorldBounds, OrbitCamera), String> {
    let limits = ProjectionLimits {
        max_model_nodes: 16_384,
        max_draws: MAX_DRAWS,
        max_depth: 256,
        max_name_bytes: 1024 * 1024,
        ..Default::default()
    };
    let (mut projection, view) = match snapshot.kind {
        AssetKind::Model => {
            let model = snapshot
                .models
                .get(&snapshot.root)
                .ok_or("模型快照缺少根版本")?;
            let projection = project_static_model(
                &Versioned {
                    version: snapshot.root,
                    document: model.as_ref().clone(),
                },
                limits,
                &|| false,
            )
            .map_err(|e| format!("无法展开缩略图模型：{e}"))?;
            (projection, model.thumbnail_view)
        }
        AssetKind::Material => {
            let projection = project_static_model(&sphere.model, limits, &|| false)
                .map_err(|e| format!("无法展开缩略图模型：{e}"))?;
            (projection, ModelThumbnailView::ThreeQuarter)
        }
        _ => return Err("该资源类型不支持三维缩略图".into()),
    };
    let Some(bounds) = projection.bounds else {
        return Err("模型没有可预览的几何".into());
    };
    if projection.draws.is_empty() {
        return Err("模型没有可预览的几何".into());
    }
    if snapshot.kind == AssetKind::Material {
        for draw in &mut projection.draws {
            draw.material = Some(AssetRef {
                asset: snapshot.root.asset,
                revision: Some(snapshot.root.revision),
            });
        }
    }
    let mut camera = OrbitCamera::default();
    apply_thumbnail_camera_view(&mut camera, view);
    let size = math::Vec2::splat(THUMBNAIL_EDGE as f32);
    camera
        .fit(Some(bounds), size)
        .map_err(|e| e.to_string())?;
    Ok((projection, bounds, camera))
}

pub(crate) fn apply_thumbnail_camera_view(camera: &mut OrbitCamera, view: ModelThumbnailView) {
    let standard = match view {
        ModelThumbnailView::ThreeQuarter => return,
        ModelThumbnailView::Front => StandardView::Front,
        ModelThumbnailView::Right => StandardView::Right,
        ModelThumbnailView::Left => StandardView::Left,
        ModelThumbnailView::Back => StandardView::Back,
        ModelThumbnailView::Top => StandardView::Top,
    };
    camera.set_standard_view(standard);
    camera.toggle_projection();
}

/// 将 `resolve.wgsl` 输出的预乘 sRGB RGBA8 像素还原为非预乘（straight）sRGB RGBA8。
pub(crate) fn unpremultiply_rgba8(pixels: &mut [u8]) {
    for px in pixels.chunks_exact_mut(4) {
        let a = px[3];
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else if a < 255 {
            let a_u16 = u16::from(a);
            let half = a_u16 / 2;
            for ch in &mut px[..3] {
                *ch = ((u16::from(*ch) * 255 + half) / a_u16).min(255) as u8;
            }
        }
    }
}

fn validate_request(
    key: &ThumbnailRequestKey,
    snapshot: &AssetResourceSnapshot,
) -> Result<(), String> {
    if key.project != snapshot.project
        || key.project_revision != snapshot.project_revision
        || key.asset != snapshot.root.asset
        || key.revision != snapshot.root.revision
        || key.profile != THUMBNAIL_PROFILE
    {
        return Err("缩略图请求与资源快照身份、版本或预览配置不一致".into());
    }
    match snapshot.kind {
        AssetKind::Material if snapshot.materials.contains_key(&snapshot.root) => Ok(()),
        AssetKind::Model if snapshot.models.contains_key(&snapshot.root) => Ok(()),
        _ => Err("缩略图快照缺少对应的材质或模型".into()),
    }
}

/// 缩略图渲染、目标和回读缓冲的设备相关状态，随原设备映射生命周期释放。
struct GpuState {
    context: RenderContext<'static>,
    renderer: StaticSceneRenderer,
    view: StaticSceneView,
    target: Arc<ExternalImageTarget>,
    #[cfg(feature = "pathtrace")]
    raster_target: Option<Arc<ExternalImageTarget>>,
    readback: wgpu::Buffer,
    // 先释放 buffer，再释放其物理资源记账。
    readback_lease: ResourceLease,
    sphere: sphere::PreviewSphere,
    source: Weak<AssetResourceSnapshot>,
}
impl GpuState {
    fn new(
        resources: Arc<DeviceResources>,
        budget: &mut render::core::frame_resources::FrameResourceBudget,
    ) -> Result<Option<Self>, String> {
        let context = RenderContext::from_device_resources(resources, None, None);
        let consumer = context
            .device_resources()
            .budget()
            .register_consumer(
                render::core::resource_budget::ConsumerKind::Thumbnail,
                Default::default(),
            )
            .map_err(|e| e.to_string())?;
        let Some(renderer) = StaticSceneRenderer::with_consumer_and_frame_budget(
            &context,
            StaticSceneLimits {
                max_draws: MAX_DRAWS,
                max_geometries: MAX_DRAWS,
                max_materials: 128,
                max_textures: 128,
                max_geometry_bytes: 16 * 1024 * 1024,
                max_texture_bytes: 32 * 1024 * 1024,
                max_decode_bytes: 64 * 1024 * 1024,
                max_skin_palette_bytes: 4 * 1024 * 1024,
            },
            consumer,
            budget,
        )
        .map_err(|e| e.to_string())?
        else {
            return Ok(None);
        };
        let mut view = StaticSceneView::try_new(
            &renderer,
            StaticViewLimits::for_preview(THUMBNAIL_EDGE, 1024 * 1024)
                .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        view.set_shading(ShadingSettings {
            mode: ShadingMode::MaterialPreview,
            ..Default::default()
        });
        #[cfg(feature = "pathtrace")]
        let primary_format = wgpu::TextureFormat::Rgba8Unorm;
        #[cfg(not(feature = "pathtrace"))]
        let primary_format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let target = make_target(&context, renderer.consumer().clone(), primary_format)?;
        static NEXT_READBACK: AtomicU64 = AtomicU64::new(1);
        let serial = NEXT_READBACK
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_add(1))
            .expect("thumbnail readback identity exhausted");
        let mut digest = [0; 32];
        digest[..8].copy_from_slice(&serial.to_le_bytes());
        let mut representation = [0; 32];
        let tag = b"cell.thumbnail.readback.v1";
        representation[..tag.len()].copy_from_slice(tag);
        let mut reservation = context
            .device_resources()
            .budget()
            .reserve(
                renderer.consumer(),
                PhysicalKey {
                    digest,
                    representation,
                },
                ResourceInfo {
                    class: ResourceClass::Readback,
                    bytes: READBACK_BYTES,
                },
            )
            .map_err(|e| e.to_string())?;
        let readback = context.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("cell.asset-thumbnail.readback"),
            size: READBACK_BYTES,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let readback_lease = match reservation.try_commit() {
            Ok(lease) => lease,
            Err(error) => {
                drop(readback);
                return Err(error.to_string());
            }
        };
        Ok(Some(Self {
            context,
            renderer,
            view,
            target,
            #[cfg(feature = "pathtrace")]
            raster_target: None,
            readback,
            readback_lease,
            sphere: sphere::PreviewSphere::new(),
            source: Weak::new(),
        }))
    }
    fn raster_target(&mut self) -> Result<Arc<ExternalImageTarget>, String> {
        #[cfg(feature = "pathtrace")]
        {
            if let Some(target) = &self.raster_target {
                return Ok(Arc::clone(target));
            }
            let target = make_target(
                &self.context,
                self.renderer.consumer().clone(),
                wgpu::TextureFormat::Rgba8UnormSrgb,
            )?;
            self.raster_target = Some(Arc::clone(&target));
            Ok(target)
        }
        #[cfg(not(feature = "pathtrace"))]
        {
            Ok(Arc::clone(&self.target))
        }
    }
    fn begin(&mut self, snapshot: &Arc<AssetResourceSnapshot>) -> Result<StaticCamera, String> {
        let source = SnapshotSource {
            snapshot,
            sphere: Some(&self.sphere),
        };
        let (projection, _, camera) = project_thumbnail_scene(snapshot, &self.sphere)?;
        let size = math::Vec2::splat(THUMBNAIL_EDGE as f32);
        let camera = camera.camera(size).map_err(|e| e.to_string())?;
        self.renderer
            .begin_streamed_models(&[projection], &source)
            .map_err(|e| format!("缩略图资源无法渲染：{e}"))?;
        self.source = Arc::downgrade(snapshot);
        Ok(camera)
    }
    fn read_pixels(&mut self, premultiplied: bool) -> Result<ImageRaster, String> {
        let mut pixels = match self.readback.slice(..).get_mapped_range() {
            Ok(mapped) => mapped.to_vec(),
            Err(error) => {
                self.readback.unmap();
                return Err(format!("无法访问缩略图 GPU 读回范围：{error}"));
            }
        };
        self.readback.unmap();
        if pixels.len() as u64 != READBACK_BYTES {
            return Err("缩略图 GPU 输出字节数不满足 RGBA 合同".into());
        }
        if premultiplied {
            unpremultiply_rgba8(&mut pixels);
        }
        Ok(ImageRaster {
            pixels: pixels.into(),
            width: THUMBNAIL_EDGE,
            height: THUMBNAIL_EDGE,
        })
    }
}
#[derive(Clone)]
/// 跨回调共享的缩略图映射结果及唯一唤醒身份。
struct MapSignal(Arc<Mutex<Option<MapOutcome>>>, u64, Arc<GpuReadbackSignal>);
impl Default for MapSignal {
    fn default() -> Self {
        let id = FrameDemand::allocate_readback_generation()
            .expect("thumbnail mapping identity exhausted");
        Self(Arc::new(Mutex::new(None)), id, GpuReadbackSignal::new())
    }
}
enum MapOutcome {
    Finished(Result<(), String>),
    Abandoned,
}
/// 持有映射信号与 GPU 准入 permit，完成或放弃时释放任务所有权。
struct MapCallback {
    signal: MapSignal,
    _admission: GpuWorkPermit,
}
impl MapCallback {
    fn complete(self, result: Result<(), String>) {
        *self.signal.0.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(MapOutcome::Finished(result));
        self.signal.2.complete();
    }
}
impl Drop for MapCallback {
    fn drop(&mut self) {
        {
            let mut state = self.signal.0.lock().unwrap_or_else(|e| e.into_inner());
            if state.is_none() {
                *state = Some(MapOutcome::Abandoned);
            }
        }
        self.signal.2.complete();
    }
}

fn make_target(
    context: &RenderContext<'_>,
    consumer: render::core::resource_budget::ConsumerLease,
    format: wgpu::TextureFormat,
) -> Result<Arc<ExternalImageTarget>, String> {
    let layout = context
        .device()
        .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cell.asset-thumbnail.target-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
    let sampler = context
        .device()
        .create_sampler(&wgpu::SamplerDescriptor::default());
    ExternalImageRegistry::with_consumer(
        context.device_resources().clone(),
        consumer,
        &layout,
        &sampler,
        ExternalImageLimits {
            max_images: 1,
            max_bytes: READBACK_BYTES,
            max_dimension: THUMBNAIL_EDGE,
        },
    )
    .map_err(|error| error.to_string())?
    .create_target(
        ExternalImageId::new(),
        THUMBNAIL_EDGE,
        THUMBNAIL_EDGE,
        format,
    )
    .map_err(|error| format!("缩略图目标创建失败：{error}"))
}

/// 借用已授权快照和私有球体的缩略图渲染资源适配器。
pub(crate) struct SnapshotSource<'a> {
    snapshot: &'a AssetResourceSnapshot,
    sphere: Option<&'a sphere::PreviewSphere>,
}
impl<'a> SnapshotSource<'a> {
    pub(crate) fn scene(snapshot: &'a AssetResourceSnapshot) -> Self {
        Self {
            snapshot,
            sphere: None,
        }
    }
}
impl SceneRenderSource for SnapshotSource<'_> {
    fn model_owner(&self, version: ResourceVersion) -> Option<SourceModelOwner> {
        self.snapshot
            .models
            .get(&version)
            .cloned()
            .map(SourceModelOwner::Plain)
    }
    fn decoded_primitive(
        &self,
        key: &cell_3d::projection::PrimitiveKey,
    ) -> Option<Arc<VerifiedPrimitive>> {
        if self.snapshot.kind == AssetKind::Material
            && let Some(sphere) = self.sphere
            && key.model == sphere.model.version
            && key.primitive == sphere.model.document.meshes[0].primitives[0].id
        {
            return Some(sphere.verified.clone());
        }
        self.snapshot
            .prepared
            .primitive(key, self.model(key.model)?)
    }
    fn decoded_mips(&self, version: ResourceVersion) -> Option<Arc<VerifiedTextureMips>> {
        self.snapshot.prepared.mips(version, self.texture(version)?)
    }

    fn resolve(&self, reference: &AssetRef) -> Option<ResourceVersion> {
        let version = match reference.revision {
            Some(revision) => ResourceVersion {
                asset: reference.asset,
                revision,
            },
            None => *self.snapshot.current_versions.get(&reference.asset)?,
        };
        (self.snapshot.materials.contains_key(&version)
            || self.snapshot.textures.contains_key(&version)
            || self.snapshot.models.contains_key(&version))
        .then_some(version)
    }
    fn model(&self, version: ResourceVersion) -> Option<&ModelAsset> {
        if self.snapshot.kind == AssetKind::Material
            && let Some(sphere) = self.sphere
            && version == sphere.model.version
        {
            Some(&sphere.model.document)
        } else {
            self.snapshot.models.get(&version).map(AsRef::as_ref)
        }
    }
    fn material(&self, version: ResourceVersion) -> Option<&MaterialAsset> {
        self.snapshot.materials.get(&version).map(AsRef::as_ref)
    }
    fn texture(&self, version: ResourceVersion) -> Option<&TextureAsset> {
        self.snapshot.textures.get(&version).map(AsRef::as_ref)
    }
    fn block(&self, block: &DataBlock) -> Option<&[u8]> {
        if self.snapshot.kind == AssetKind::Material
            && let Some(sphere) = self.sphere
            && block == &sphere.model.document.blocks[0]
        {
            Some(&sphere.bytes)
        } else {
            self.snapshot
                .blocks
                .get(&block.blob)
                .filter(|bytes| bytes.len() as u64 == block.len)
                .map(AsRef::as_ref)
        }
    }
}
