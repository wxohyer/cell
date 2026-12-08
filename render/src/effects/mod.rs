//! 特效渲染模块门面：定义特效渲染输入/限额/错误与 EffectRenderer 核心状态，并拆分传统模式、托管模式、CPU 帧规划与几何管线子模块。

//! Frozen analytical effect frames rendered into the scene's linear HDR overlay.
//!
//! No clock, simulation, asset lookup or file IO lives here. All positions are canonical world
//! coordinates. Texture bytes are decoded, top-left, straight-alpha sRGB RGBA8. Host snapshots
//! validate Model node/primitive ownership before supplying the corresponding decoded primitive.

mod auxiliary;
mod streamed;
mod volume;
pub use auxiliary::EffectAuxiliaryStats;
pub use streamed::EffectResourceWarning;
pub use volume::PreparedVolumeDepth;

use crate::core::{
    device_resources::DeviceResources,
    gpu_texture::{TextureAllocation, TexturePool, upload_texture},
    resource_budget::{
        ConsumerLease, DeviceBudget, FramePins, PhysicalKey, Reservation, ResourceBudgetError,
        ResourceClass, ResourceInfo, ResourceLease,
    },
    shared_gpu_pool::{SharedGpuPool, SharedGpuPoolStats, SharedGpuResource},
    upload_scheduler::{PreparedUpload, UploadError},
};
use crate::three_d::StaticCamera;
use cell_3d::{
    asset::{DecodedPrimitive, DecodedTextureMip, LocalId, VerifiedPrimitive, VerifiedTextureMips},
    effects::{
        AtlasFrame, BlendMode, CylinderPivot, EffectFrame, EvaluatedOutput, ParticleId,
        SurfaceGeometry, UvAddress,
    },
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use wgpu::util::DeviceExt;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct EffectPrimitiveKey {
    pub model: LocalId,
    pub node: LocalId,
    pub primitive: LocalId,
}
/// One authorized and immutable resource namespace. Reuse the same Arcs across frames.
#[derive(Clone, Debug, Default)]
pub struct EffectRenderResources {
    pub textures: BTreeMap<LocalId, Arc<DecodedTextureMip>>,
    pub primitives: BTreeMap<EffectPrimitiveKey, Arc<DecodedPrimitive>>,
    /// Optional canonical proofs. Each plain Arc must be the corresponding verified child Arc.
    pub verified_textures: BTreeMap<LocalId, Arc<VerifiedTextureMips>>,
    pub verified_primitives: BTreeMap<EffectPrimitiveKey, Arc<VerifiedPrimitive>>,
}
#[derive(Clone, Copy)]
pub struct EffectRenderInput<'a> {
    /// Stable runtime instance identity used only to break equal-depth sorting ties.
    pub instance_id: u64,
    pub frame: &'a EffectFrame,
    pub resources: &'a EffectRenderResources,
}
#[derive(Clone, Copy, Debug)]
pub struct EffectCamera {
    pub scene: StaticCamera,
    /// Unit, orthogonal world-space camera basis, including camera roll.
    pub right: [f64; 3],
    pub up: [f64; 3],
}
/// Logical resident allocations, including resources retained by older PreparedEffects.
/// Driver staging and in-flight destruction are not included. Each prepared frame additionally
/// owns bounded upload buffers; hosts normally retain the previous and next frame during replacement.
#[derive(Clone, Copy, Debug)]
pub struct EffectRenderLimits {
    pub max_instances: usize,
    pub max_particles: usize,
    pub max_surfaces: usize,
    pub max_volumes: usize,
    /// Sum of frozen ray step counts across all volumes in one scene sample.
    pub max_volume_ray_steps: u32,
    pub max_textures: usize,
    pub max_texture_dimension: u32,
    pub max_texture_bytes: u64,
    pub max_geometry_bytes: u64,
    pub max_frame_bytes: u64,
}
impl Default for EffectRenderLimits {
    fn default() -> Self {
        Self {
            max_instances: 8,
            max_particles: 16_384,
            max_surfaces: 32,
            max_volumes: 8,
            max_volume_ray_steps: 512,
            max_textures: 256,
            max_texture_dimension: 2048,
            max_texture_bytes: 128 * 1024 * 1024,
            max_geometry_bytes: 8 * 1024 * 1024,
            max_frame_bytes: 4 * 1024 * 1024,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EffectRenderStats {
    pub particles: usize,
    pub surfaces: usize,
    pub volumes: usize,
    pub draw_calls: usize,
    pub texture_bytes: u64,
    pub geometry_bytes: u64,
    pub texture_upload_bytes: u64,
    pub geometry_upload_bytes: u64,
    pub frame_upload_bytes: u64,
}
#[derive(Debug, thiserror::Error)]
pub enum EffectRenderError {
    #[error(transparent)]
    Upload(#[from] UploadError),
    #[error(transparent)]
    FrameBudget(#[from] crate::core::frame_resources::FrameResourceError),
    #[error("effect resource admission failed: {0}")]
    ResourceBudget(#[from] ResourceBudgetError),
    #[error("effect rendering budget exceeded: {0}")]
    Budget(&'static str),
    #[error("missing effect snapshot resource: {0}")]
    Missing(String),
    #[error("unsupported effect texture: {0}")]
    UnsupportedTexture(String),
    #[error("invalid frozen effect frame, camera or resource: {0}")]
    Invalid(&'static str),
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    position: [f32; 3],
    uv: [f32; 2],
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Instance {
    transform: [[f32; 4]; 4],
    color: [f32; 4],
    scale_offset: [f32; 4],
    rotation_address: [f32; 4],
    atlas: [f32; 4],
}
struct Texture {
    // Retaining the Arc makes pointer-identity cache keys safe against address reuse.
    source: Arc<DecodedTextureMip>,
    _texture: wgpu::Texture,
    binding: wgpu::BindGroup,
    bytes: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum GeometryKey {
    Quad,
    Cylinder(u64, u64, u32, u8),
    Model(usize),
}
struct Geometry {
    _source: Option<Arc<DecodedPrimitive>>,
    vertices: wgpu::Buffer,
    vertex_range: std::ops::Range<u64>,
    indices: wgpu::Buffer,
    index_range: std::ops::Range<u64>,
    count: u32,
    center: [f64; 3],
    bytes: u64,
}
struct Draw {
    texture: Arc<Texture>,
    geometry: Arc<Geometry>,
    blend: BlendMode,
    range: std::ops::Range<u32>,
}
/// GPU resources for a complete, immutable sample. A failed prepare leaves earlier frames usable.
/// Drop it when the view closes or a newer sample is committed.
pub struct PreparedEffects {
    camera: wgpu::BindGroup,
    _camera_buffer: wgpu::Buffer,
    instances: wgpu::Buffer,
    draws: Vec<Draw>,
    stats: EffectRenderStats,
    managed: Option<ManagedFrame>,
}
impl PreparedEffects {
    pub fn stats(&self) -> EffectRenderStats {
        self.stats
    }
    pub fn pin_frame(&self, pins: &mut FramePins) -> Result<(), EffectRenderError> {
        let managed = self.managed.as_ref().ok_or(EffectRenderError::Invalid(
            "legacy effect frames are not device-budget tracked",
        ))?;
        if !pins.belongs_to(&managed.budget) {
            return Err(ResourceBudgetError::WrongDomain.into());
        }
        for lease in &managed.leases {
            pins.retain_resource(lease)?;
        }
        Ok(())
    }
}

struct LegacyPipelines {
    alpha: wgpu::RenderPipeline,
    additive: wgpu::RenderPipeline,
    support: auxiliary::Support,
}

pub struct EffectRenderer {
    device: Arc<wgpu::Device>,
    limits: EffectRenderLimits,
    legacy: Option<LegacyPipelines>,
    textures: BTreeMap<usize, Arc<Texture>>,
    geometries: BTreeMap<GeometryKey, Arc<Geometry>>,
    managed: Option<ManagedRenderer>,
}
impl Drop for EffectRenderer {
    fn drop(&mut self) {
        self.cancel_pending_uploads();
        self.textures.clear();
        self.geometries.clear();
        if let Some(managed) = &mut self.managed {
            managed.bindings.clear();
            managed.textures.clear_unused();
            managed.geometries.clear_unused();
            managed.auxiliary.clear_unused();
        }
    }
}

mod cpu_frame;
mod geometry_and_pipeline;
mod legacy_renderer;
mod managed_renderer;

use cpu_frame::{
    CpuDrawContext, CpuFrame, GeometryPlan, ManagedDraw, ManagedFrame, ManagedRenderer,
    ManagedTexture, TexturePlan, physical_key, private_frame_key,
};
use geometry_and_pipeline::{
    Pending, SortId, atlas_bounds, depth, geometry_data, geometry_depth, gpu_instance, identity,
    pipeline, validate_camera, validated_model_uv,
};
use managed_renderer::reserve_managed_frame;
