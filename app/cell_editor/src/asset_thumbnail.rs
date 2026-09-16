//! Disposable Model/Material thumbnails. This narrow GPU host has no Session or storage access.
//! One task moves the reusable GPU state to the existing serial worker and returns it with pixels.

mod sphere;
#[cfg(test)]
mod tests;

use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex, Weak},
    task::{Context, Poll, Waker},
};

use cell_3d::{asset::*, projection::*};
use cell_graphics::paint_image::ExternalImageId;
use cell_project::task_host::{ProjectTaskDispatch, ProjectTaskHost};
use db::{AssetId, AssetKind, AssetRevisionId, ProjectId};
use render::{
    RenderContext,
    core::device_resources::DeviceResources,
    three_d::*,
    ui::external_image::{ExternalImageLimits, ExternalImageRegistry, ExternalImageTarget},
};
use scene_editor::AssetResourceSnapshot;

use crate::image_decode::ImageRaster;

pub const THUMBNAIL_EDGE: u32 = 192;
pub const THUMBNAIL_PROFILE: u32 = 1;
const READBACK_BYTES: u64 = (THUMBNAIL_EDGE * THUMBNAIL_EDGE * 4) as u64;
const MAX_DRAWS: usize = 1024;
// Opaque linear studio background. Display transform/sRGB encoding is performed by the renderer.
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

struct Completed {
    state: Option<GpuState>,
    result: Result<ImageRaster, String>,
}

#[derive(Default)]
pub struct AssetThumbnailHost {
    tasks: ProjectTaskHost<Completed>,
    state: Option<GpuState>,
    pending: Option<ThumbnailRequestKey>,
    resources: Option<Arc<DeviceResources>>,
}

impl AssetThumbnailHost {
    /// The host owns the device. Thumbnails may never request a second adapter/device.
    pub fn set_device_resources(&mut self, resources: Arc<DeviceResources>) {
        if self
            .resources
            .as_ref()
            .is_none_or(|old| !Arc::ptr_eq(old, &resources))
        {
            self.state = None;
            self.resources = Some(resources);
        }
    }

    pub fn allows_background_work(&self) -> bool {
        !self.is_pending()
            && self.resources.as_ref().is_some_and(|resources| {
                resources.budget().is_valid() && !resources.has_pending_frames()
            })
    }

    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn start(
        &mut self,
        key: ThumbnailRequestKey,
        snapshot: Arc<AssetResourceSnapshot>,
    ) -> Result<(), String> {
        if self.is_pending() || self.tasks.is_pending() {
            return Err("缩略图任务仍在处理".into());
        }
        validate_request(&key, &snapshot)?;
        let resources = self.resources.clone().ok_or("主窗口 GPU 尚未就绪")?;
        let state = self.state.take();
        match self.tasks.dispatch(move || async move {
            let mut state = match state {
                Some(state) => state,
                None => match GpuState::new(resources).await {
                    Ok(state) => state,
                    Err(error) => {
                        return Completed {
                            state: None,
                            result: Err(error),
                        };
                    }
                },
            };
            state.release_expired_source();
            let result = state.render(&snapshot).await;
            Completed {
                state: Some(state),
                result,
            }
        }) {
            Ok(ProjectTaskDispatch::Pending) => {
                self.pending = Some(key);
                Ok(())
            }
            Ok(ProjectTaskDispatch::Busy) => Err("缩略图任务仍在处理".into()),
            Err(error) => Err(format!("缩略图任务启动失败：{error}")),
        }
    }

    pub fn poll(&mut self) -> Option<ThumbnailResult> {
        if let Some(state) = self.state.as_mut() {
            state.release_expired_source();
        }
        let completed = self.tasks.poll()?;
        let key = self.pending.take()?;
        let result = match completed {
            Ok(completed) => {
                self.state = completed.state.filter(|state| {
                    self.resources.as_ref().is_some_and(|resources| {
                        Arc::ptr_eq(resources, state.context.device_resources())
                    })
                });
                if let Some(state) = self.state.as_mut() {
                    state.release_expired_source();
                }
                completed.result
            }
            Err(error) => Err(format!("缩略图任务失败：{error}")),
        };
        Some(ThumbnailResult { key, result })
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
    sphere: sphere::PreviewSphere,
    source: Weak<AssetResourceSnapshot>,
}

impl GpuState {
    async fn new(resources: Arc<DeviceResources>) -> Result<Self, String> {
        let context = RenderContext::from_device_resources(resources, None, None);
        let scope = context
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let allocation = context
            .device()
            .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let consumer = context
            .device_resources()
            .budget()
            .register_consumer(
                render::core::resource_budget::ConsumerKind::Thumbnail,
                Default::default(),
            )
            .map_err(|e| e.to_string())?;
        let renderer = StaticSceneRenderer::with_consumer(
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
        )
        .map_err(|e| e.to_string())?;
        let mut view = StaticSceneView::new(
            &renderer,
            StaticViewLimits {
                max_instance_bytes: 1024 * 1024,
                max_depth_bytes: READBACK_BYTES,
                max_hdr_bytes: READBACK_BYTES * 2,
                max_dimension: THUMBNAIL_EDGE,
            },
        );
        view.set_shading(ShadingSettings {
            mode: ShadingMode::MaterialPreview,
            ..Default::default()
        });
        let target = make_target(&context, renderer.consumer().clone())?;
        let readback = context.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("cell.asset-thumbnail.readback"),
            size: READBACK_BYTES,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let allocation_error = allocation.pop().await;
        let validation_error = scope.pop().await;
        if let Some(error) = allocation_error.or(validation_error) {
            return Err(format!("缩略图 GPU 初始化失败：{error}"));
        }
        Ok(Self {
            context,
            renderer,
            view,
            target,
            readback,
            sphere: sphere::PreviewSphere::new(),
            source: Weak::new(),
        })
    }

    fn release_expired_source(&mut self) {
        if self.source.upgrade().is_none() && self.renderer.stats().draws != 0 {
            // An empty standalone projection drops resource caches without destroying the reusable
            // device, pipelines, view, target or readback. No synthetic Scene is constructed.
            let empty = ModelProjection {
                model: self.sphere.model.version,
                draws: Vec::new(),
                bounds: None,
                model_nodes: 0,
            };
            let _ = self.renderer.update_model(&empty, &EmptySource);
        }
    }

    async fn render(
        &mut self,
        snapshot: &Arc<AssetResourceSnapshot>,
    ) -> Result<ImageRaster, String> {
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
        .map_err(|error| format!("无法展开缩略图模型：{error}"))?;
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
            .map_err(|error| error.to_string())?;
        let camera = camera.camera(size).map_err(|error| error.to_string())?;
        let validation = self
            .context
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let allocation = self
            .context
            .device()
            .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let encoded: Result<(), String> = (|| {
            self.renderer
                .update_model(&projection, &source)
                .map_err(|error| format!("缩略图资源无法渲染：{error}"))?;
            self.source = Arc::downgrade(snapshot);
            if !self
                .renderer
                .diagnostics_for_shading(ShadingMode::MaterialPreview)
                .is_empty()
            {
                return Err("材质含当前预览不支持的特性".into());
            }
            let mut encoder =
                self.context
                    .device()
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("cell.asset-thumbnail.encode"),
                    });
            let mut pins = self
                .context
                .device_resources()
                .new_frame()
                .map_err(|e| e.to_string())?;
            self.target
                .pin_frame(&mut pins)
                .map_err(|e| e.to_string())?;
            self.renderer
                .pin_frame(&mut pins)
                .map_err(|e| e.to_string())?;
            self.renderer
                .encode(
                    &mut self.view,
                    &mut encoder,
                    &self.target,
                    camera,
                    BACKGROUND,
                )
                .map_err(|error| format!("缩略图绘制失败：{error}"))?;
            self.renderer
                .pin_frame(&mut pins)
                .map_err(|e| e.to_string())?;
            self.view.pin_frame(&mut pins).map_err(|e| e.to_string())?;
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: self.target.texture(),
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &self.readback,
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
            self.context
                .device_resources()
                .submit_tracked(encoder.finish(), pins)
                .map_err(|e| e.to_string())?;
            Ok(())
        })();
        let allocation_error = allocation.pop().await;
        let validation_error = validation.pop().await;
        if let Some(error) = allocation_error.or(validation_error) {
            return Err(format!("缩略图 GPU 绘制失败：{error}"));
        }
        encoded?;
        let mapped = MapCompletion::default();
        let callback = Arc::clone(&mapped.0);
        self.readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let mut state = callback
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                state.result = Some(result.map_err(|error| format!("缩略图像素读取失败：{error}")));
                if let Some(waker) = state.waker.take() {
                    waker.wake();
                }
            });
        // Only the native background worker waits for the GPU. Browser mapping completes through
        // its asynchronous callback; no blocking device poll or busy loop runs on its UI thread.
        #[cfg(not(target_arch = "wasm32"))]
        if let Err(error) = self.context.device().poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(10)),
        }) {
            self.readback.unmap();
            return Err(format!("缩略图 GPU 回读超时或设备失效：{error}"));
        }
        mapped.await?;
        let pixels: Arc<[u8]> = self.readback.slice(..).get_mapped_range().to_vec().into();
        self.readback.unmap();
        // The target has an opaque background, so stored RGBA is also valid straight RGBA.
        if !pixels.chunks_exact(4).all(|pixel| pixel[3] == 255) {
            return Err("缩略图 GPU 输出不满足不透明 RGBA 合同".into());
        }
        Ok(ImageRaster {
            pixels,
            width: THUMBNAIL_EDGE,
            height: THUMBNAIL_EDGE,
        })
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
    fn decoded_primitive(
        &self,
        key: &cell_3d::projection::PrimitiveKey,
    ) -> Option<Arc<VerifiedPrimitive>> {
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

struct EmptySource;
impl SceneRenderSource for EmptySource {
    fn resolve(&self, _: &AssetRef) -> Option<ResourceVersion> {
        None
    }
    fn model(&self, _: ResourceVersion) -> Option<&ModelAsset> {
        None
    }
    fn material(&self, _: ResourceVersion) -> Option<&MaterialAsset> {
        None
    }
    fn texture(&self, _: ResourceVersion) -> Option<&TextureAsset> {
        None
    }
    fn block(&self, _: &DataBlock) -> Option<&[u8]> {
        None
    }
}

#[derive(Default)]
struct MapState {
    result: Option<Result<(), String>>,
    waker: Option<Waker>,
}
#[derive(Default)]
struct MapCompletion(Arc<Mutex<MapState>>);
impl Future for MapCompletion {
    type Output = Result<(), String>;
    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        let mut state = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match state.result.take() {
            Some(result) => Poll::Ready(result),
            None => {
                state.waker = Some(context.waker().clone());
                Poll::Pending
            }
        }
    }
}
