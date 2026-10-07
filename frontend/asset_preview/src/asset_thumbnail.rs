//! Disposable Model/Material thumbnails advanced only by the host's shared GPU frame.
//! Start queues authorized immutable input; the host alone pumps and submits GPU uploads.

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
pub const THUMBNAIL_PROFILE: u32 = 1;
const READBACK_BYTES: u64 = (THUMBNAIL_EDGE * THUMBNAIL_EDGE * 4) as u64;
const MAX_DRAWS: usize = 1024;
const BACKGROUND: [f64; 4] = [0.023, 0.027, 0.034, 1.];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThumbnailRequestKey {
    pub project: ProjectId,
    pub asset: AssetId,
    pub revision: AssetRevisionId,
    pub project_revision: cell_project::ProjectRevision,
    pub generation: u64,
    pub profile: u32,
}
pub struct ThumbnailResult {
    pub key: ThumbnailRequestKey,
    pub result: Result<ImageRaster, String>,
}
struct PendingThumbnail {
    key: ThumbnailRequestKey,
    snapshot: Arc<AssetResourceSnapshot>,
    camera: Option<StaticCamera>,
    mapping: Option<MapSignal>,
    cancelled: Option<String>,
    completed: Option<Result<ImageRaster, String>>,
}
#[derive(Default)]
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
            admission.set_waker(Some(wake));
        }
    }
    /// Keep the queued thumbnail, but relinquish an admission turn while UI policy suspends it.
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
            // A submitted mapping keeps its old device/buffer until its callback is drained.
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
    /// Unique across host/project/device changes, including a retried abandoned encoder.
    /// Kept until poll consumes the mapping, so a fast completion cannot hide its wake ticket.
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
    /// Low-priority producer. Never calls UploadScheduler::pump or Queue::submit.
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
        let signal = MapSignal::default();
        frame
            .resources
            .register_readback(signal.2.clone())
            .map_err(|e| e.to_string())?;
        let token = MapCallback {
            signal: signal.clone(),
            _admission: permit,
        };
        state
            .target
            .pin_frame(frame.pins)
            .map_err(|e| e.to_string())?;
        state
            .renderer
            .pin_frame(frame.pins)
            .map_err(|e| e.to_string())?;
        frame
            .pins
            .retain_resource(&state.readback_lease)
            .map_err(|e| e.to_string())?;
        state
            .renderer
            .encode(
                &mut state.view,
                frame.encoder,
                &state.target,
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
        frame.encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: state.target.texture(),
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &state.readback,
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
        // The host may still reject/drop this encoder. Deferred mapping is tied to its actual
        // submission; the callback guard marks an abandoned encoder so the request can retry.
        frame.encoder.map_buffer_on_submit(
            &state.readback,
            wgpu::MapMode::Read,
            ..,
            move |result| {
                token.complete(result.map_err(|e| format!("缩略图像素读取失败：{e}")));
            },
        );
        pending.mapping = Some(signal);
        Ok(())
    }
    pub fn poll(&mut self) -> Option<ThumbnailResult> {
        if self
            .state
            .as_ref()
            .is_some_and(|state| !state.context.device_resources().budget().is_valid())
        {
            // Terminal loss cannot require a successful map callback to release the task gate.
            // Any late callback owns only its portable signal, never this replacement state.
            self.state = None;
            if let Some(pending) = self.pending.as_mut() {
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
                // A replaced device no longer belongs to the active Host polling loop. Drain it
                // without a blocking wait; all normal mappings are polled by the shared Host.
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
                            pending.completed = Some(match (&pending.cancelled, result) {
                                (Some(reason), _) => {
                                    state.readback.unmap();
                                    Err(reason.clone())
                                }
                                (None, Err(error)) => {
                                    state.readback.unmap();
                                    Err(error)
                                }
                                (None, Ok(())) => state.read_pixels(),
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

struct GpuState {
    context: RenderContext<'static>,
    renderer: StaticSceneRenderer,
    view: StaticSceneView,
    target: Arc<ExternalImageTarget>,
    readback: wgpu::Buffer,
    // Drop the buffer before its physical accounting.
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
            StaticViewLimits {
                max_instance_bytes: 1024 * 1024,
                max_depth_bytes: READBACK_BYTES,
                max_hdr_bytes: READBACK_BYTES * 2,
                max_dimension: THUMBNAIL_EDGE,
            },
        )
        .map_err(|e| e.to_string())?;
        view.set_shading(ShadingSettings {
            mode: ShadingMode::MaterialPreview,
            ..Default::default()
        });
        let target = make_target(&context, renderer.consumer().clone())?;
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
            readback,
            readback_lease,
            sphere: sphere::PreviewSphere::new(),
            source: Weak::new(),
        }))
    }
    fn begin(&mut self, snapshot: &Arc<AssetResourceSnapshot>) -> Result<StaticCamera, String> {
        let source = SnapshotSource {
            snapshot,
            sphere: &self.sphere,
        };
        let limits = ProjectionLimits {
            max_model_nodes: 16_384,
            max_draws: MAX_DRAWS,
            max_depth: 256,
            max_name_bytes: 1024 * 1024,
            ..Default::default()
        };
        let mut projection = match snapshot.kind {
            AssetKind::Model => {
                let model = snapshot
                    .models
                    .get(&snapshot.root)
                    .ok_or("模型快照缺少根版本")?;
                project_static_model(
                    &Versioned {
                        version: snapshot.root,
                        document: model.as_ref().clone(),
                    },
                    limits,
                    &|| false,
                )
            }
            AssetKind::Material => project_static_model(&self.sphere.model, limits, &|| false),
            _ => return Err("该资源类型不支持三维缩略图".into()),
        }
        .map_err(|e| format!("无法展开缩略图模型：{e}"))?;
        if projection.draws.is_empty() || projection.bounds.is_none() {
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
        let size = math::Vec2::splat(THUMBNAIL_EDGE as f32);
        camera
            .fit(projection.bounds, size)
            .map_err(|e| e.to_string())?;
        let camera = camera.camera(size).map_err(|e| e.to_string())?;
        self.renderer
            .begin_streamed_models(&[projection], &source)
            .map_err(|e| format!("缩略图资源无法渲染：{e}"))?;
        self.source = Arc::downgrade(snapshot);
        Ok(camera)
    }
    fn read_pixels(&mut self) -> Result<ImageRaster, String> {
        let pixels: Arc<[u8]> = match self.readback.slice(..).get_mapped_range() {
            Ok(mapped) => mapped.to_vec().into(),
            Err(error) => {
                self.readback.unmap();
                return Err(format!("无法访问缩略图 GPU 读回范围：{error}"));
            }
        };
        self.readback.unmap();
        if pixels.len() as u64 != READBACK_BYTES
            || !pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 255)
        {
            return Err("缩略图 GPU 输出不满足不透明 RGBA 合同".into());
        }
        Ok(ImageRaster {
            pixels,
            width: THUMBNAIL_EDGE,
            height: THUMBNAIL_EDGE,
        })
    }
}
#[derive(Clone)]
struct MapSignal(Arc<Mutex<Option<MapOutcome>>>, u64, Arc<GpuReadbackSignal>);
impl Default for MapSignal {
    fn default() -> Self {
        static NEXT_MAPPING: AtomicU64 = AtomicU64::new(1);
        let id = NEXT_MAPPING
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_add(1))
            .expect("thumbnail mapping identity exhausted");
        Self(Arc::new(Mutex::new(None)), id, GpuReadbackSignal::new())
    }
}
enum MapOutcome {
    Finished(Result<(), String>),
    Abandoned,
}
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
        wgpu::TextureFormat::Rgba8UnormSrgb,
    )
    .map_err(|error| format!("缩略图目标创建失败：{error}"))
}

struct SnapshotSource<'a> {
    snapshot: &'a AssetResourceSnapshot,
    sphere: &'a sphere::PreviewSphere,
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
            && key.model == self.sphere.model.version
            && key.primitive == self.sphere.model.document.meshes[0].primitives[0].id
        {
            return Some(self.sphere.verified.clone());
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
        if self.snapshot.kind == AssetKind::Material && version == self.sphere.model.version {
            Some(&self.sphere.model.document)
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
            && block == &self.sphere.model.document.blocks[0]
        {
            Some(&self.sphere.bytes)
        } else {
            self.snapshot
                .blocks
                .get(&block.blob)
                .filter(|bytes| bytes.len() as u64 == block.len)
                .map(AsRef::as_ref)
        }
    }
}
