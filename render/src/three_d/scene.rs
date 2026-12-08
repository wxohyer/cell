//! 3D 静态场景渲染器门面：定义核心几何/材质/绘制数据结构与状态，并聚合初始化、增量更新、CPU 材质与 GPU 资源子模块。

#[path = "material_updates.rs"]
mod material_updates;
#[path = "streamed_resources.rs"]
mod streamed_resources;
use material_updates::{
    CommittedMaterialState, PreparedUpdateMode, material_signature_bytes, next_committed_generation,
};
pub use material_updates::{
    MaterialBindingUpdate, MaterialReplacement, PreparedMaterialOwner, PreparedMaterialSlot,
};
pub use streamed_resources::{StreamedPumpReport, StreamedResourceError, StreamedResourceStatus};

use super::shared_resources::*;
use super::*;
use crate::core::gpu_texture::{TextureAllocation as Texture, upload_texture};
use crate::core::{resource_budget::*, shared_gpu_pool::*};
use bytemuck::{Pod, Zeroable};
use cell_3d::{
    asset::*,
    projection::{
        DrawIdentity, GeometrySourceKey, ModelProjection, ProjectedModelPrimitive, SceneProjection,
        StaticDraw,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use wgpu::util::DeviceExt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewDiagnostic {
    /// This material requires a lit view to preview its PBR properties. Reported only for BaseColor.
    PbrBaseColorOnly(ResourceVersion),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StaticSceneStats {
    /// Monotonic successful update sequence, local to this renderer.
    pub update_generation: u64,
    pub draws: usize,
    pub line_segments: usize,
    pub geometries: usize,
    pub materials: usize,
    pub textures: usize,
    pub geometry_bytes: u64,
    pub texture_bytes: u64,
    /// This successful update only; a transform-only update uploads zero resource bytes.
    pub geometry_upload_bytes: u64,
    pub texture_upload_bytes: u64,
    pub material_upload_bytes: u64,
    /// CPU payloads decoded during this successful update, not source IO or GPU time.
    pub geometry_decode_bytes: u64,
    pub texture_decode_bytes: u64,
    pub geometry_cache_hits: usize,
    pub geometry_cpu_cache_hits: usize,
    pub texture_cpu_cache_hits: usize,
    pub texture_cache_hits: usize,
    pub shared_geometry_hits: usize,
    pub shared_texture_hits: usize,
    pub shared_material_hits: usize,
    /// Allocations made by this update; excludes the renderer's identity palette.
    pub skin_palette_allocations: usize,
    pub skin_palette_bytes: u64,
    pub skin_palette_upload_bytes: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Vertex {
    pub position: [f32; 3],
    pub color: [f32; 4],
    pub uv: [[f32; 2]; 4],
    pub normal: [f32; 3],
    pub tangent: [f32; 4],
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct SkinVertex {
    /// Each lane stores a 16-bit joint index and a 16-bit normalized weight.
    pub influences: [u32; 4],
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SkinPaletteUniform {
    matrices: [[[f32; 4]; 4]; cell_3d::skinning::MAX_JOINTS],
}
pub(super) struct SkinPalette {
    _uniform: wgpu::Buffer,
    pub bind_group: wgpu::BindGroup,
    allocation: Option<ResourceLease>,
}
const SKIN_PALETTE_BYTES: u64 = std::mem::size_of::<SkinPaletteUniform>() as u64;
type PaletteValues = Arc<[[[f32; 4]; 4]]>;
type PaletteKey = (GeometrySourceKey, LocalId, u64);
type PaletteCache = BTreeMap<PaletteKey, Vec<(PaletteValues, Arc<SkinPalette>)>>;
fn palette_allocation_key() -> PhysicalKey {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_add(1))
        .expect("palette identity exhausted");
    let mut digest = [0; 32];
    digest[..8].copy_from_slice(&id.to_le_bytes());
    let mut representation = [0; 32];
    representation[..20].copy_from_slice(b"cell.skin.palette.v1");
    PhysicalKey {
        digest,
        representation,
    }
}
fn palette_key(draw: &RenderDraw, values: &PaletteValues) -> PaletteKey {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    values.len().hash(&mut hash);
    for value in values.iter().flatten().flatten() {
        // Equality considers -0 equal to +0; use the same normalization in the accelerator.
        (if *value == 0. { 0 } else { value.to_bits() }).hash(&mut hash);
    }
    (draw.geometry.clone(), draw.node.clone(), hash.finish())
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct TextureCoordinates {
    offset_scale: [f32; 4],
    // Rotation cos/sin and the exact UV set (0..3), followed by padding.
    rotation_uv: [f32; 4],
}
impl Default for TextureCoordinates {
    fn default() -> Self {
        Self {
            offset_scale: [0., 0., 1., 1.],
            rotation_uv: [1., 0., 0., 0.],
        }
    }
}
impl TextureCoordinates {
    fn from_binding(binding: &TextureBinding) -> Result<Self, StaticRenderError> {
        let value = Self {
            offset_scale: [
                binding.transform.offset[0] as f32,
                binding.transform.offset[1] as f32,
                binding.transform.scale[0] as f32,
                binding.transform.scale[1] as f32,
            ],
            rotation_uv: [
                binding.transform.rotation.cos() as f32,
                binding.transform.rotation.sin() as f32,
                binding.uv_set as f32,
                0.,
            ],
        };
        if !value
            .offset_scale
            .iter()
            .chain(value.rotation_uv.iter())
            .all(|v| v.is_finite())
        {
            return Err(StaticRenderError::NonFinite);
        }
        Ok(value)
    }
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MaterialUniform {
    color: [f32; 4],
    // Reserved lane, anisotropy rotation radians, cutoff, alpha mode.
    params: [f32; 4],
    factors: [f32; 4],
    emission: [f32; 4],
    map_flags: [u32; 4],
    // Base/MatCap, MR, normal, AO, emission, specular weight and color.
    coordinates: [TextureCoordinates; 7],
    extension_factors: [f32; 4],
    specular_f0: [f32; 4],
    specular_map_flags: [u32; 4],
    coat_factors: [f32; 4],
    coat_tint: [f32; 4],
    transmission: [f32; 4],
    volume: [f32; 4],
    volume_log: [f32; 4],
}
const _: () = {
    assert!(std::mem::size_of::<MaterialUniform>() == 432);
    assert!(std::mem::offset_of!(MaterialUniform, coordinates) == 80);
    assert!(std::mem::offset_of!(MaterialUniform, extension_factors) == 304);
    assert!(std::mem::offset_of!(MaterialUniform, transmission) == 384);
    assert!(std::mem::offset_of!(MaterialUniform, volume) == 400);
};
fn dielectric_f0(ior: f64) -> f64 {
    if ior == 0. {
        1.
    } else {
        let ratio = (ior - 1.) / (ior + 1.);
        ratio * ratio
    }
}
pub(super) struct GeometryBuffer {
    buffer: wgpu::Buffer,
    range: std::ops::Range<u64>,
}
impl GeometryBuffer {
    fn whole(buffer: wgpu::Buffer) -> Self {
        let size = buffer.size();
        Self {
            buffer,
            range: 0..size,
        }
    }
    pub fn slice(&self, _: std::ops::RangeFull) -> wgpu::BufferSlice<'_> {
        self.buffer.slice(self.range.clone())
    }
}
pub(super) struct Geometry {
    pub vertices: GeometryBuffer,
    pub skin_vertices: GeometryBuffer,
    pub indices: GeometryBuffer,
    pub wire_indices: Option<GeometryBuffer>,
    pub index_count: u32,
    pub uv_sets: usize,
    pub center: [f64; 3],
    pub bounds: Bounds,
    pub max_joint_index: Option<u16>,
    pub bytes: u64,
}

pub(super) struct MaterialGpu {
    _uniform: wgpu::Buffer,
    pub bind_group: wgpu::BindGroup,
    // A cached bind group retains its sampled resources until its own eviction.
    _builtin: Arc<SharedGpuResource<Builtins>>,
    _textures: Vec<Arc<SharedGpuResource<Texture>>>,
    _samplers: Vec<Arc<SharedGpuResource<super::auxiliary::StaticSampler>>>,
}

pub(super) struct Material {
    pub gpu: Arc<SharedGpuResource<MaterialGpu>>,
    pub blend: bool,
    /// Derived from accepted author AlphaMode; remains in opaque ordering.
    pub mask: bool,
    pub transmission: bool,
    pub solid_transmission: bool,
    pub double_sided: bool,
    allocation: ResourceLease,
    dependencies: Vec<ResourceLease>,
}

/// Logical binding slot selected by a full projection. A material-only replacement records
/// its current source version separately; builtins never allocate Catalog assets/versions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum MaterialSourceKey {
    Asset(ResourceVersion),
    ModelDefault,
    BuiltinGeneratedNeutral,
}
impl MaterialSourceKey {
    fn version(self) -> Option<ResourceVersion> {
        match self {
            Self::Asset(version) => Some(version),
            _ => None,
        }
    }
}

/// Transient per-frame binding that maps a live offscreen UI texture onto an entity's 3D
/// model material slot (`BaseColor`, `Emissive`, or both) without mutating persisted assets.
#[derive(Clone)]
pub struct DynamicUiMaterialOverride {
    pub entity: cell_3d::projection::ProjectedEntityId,
    pub primitive_index: Option<u32>,
    pub slot: cell_3d::ui_surface::UiMaterialSlot,
    pub texture: Arc<crate::ui::external_image::ExternalImageTarget>,
}

pub(super) struct DynamicUiMaterialGpu {
    _uniform: wgpu::Buffer,
    pub bind_group: wgpu::BindGroup,
    _texture: Arc<crate::ui::external_image::ExternalImageTarget>,
}

/// Internal draw data shared by Scene and standalone Model projections. Only
/// real Scene draws carry an editor identity; previews never manufacture one.
#[derive(Clone)]
pub(super) struct RenderDraw {
    pub cast_shadows: bool,
    pub receive_shadows: bool,
    pub scene_id: Option<DrawIdentity>,
    pub entity: Option<cell_3d::projection::ProjectedEntityId>,
    pub node: LocalId,
    pub geometry: GeometrySourceKey,
    pub world: math::core::Affine3d,
    pub section_plane: Option<[f64; 4]>,
    pub material: Option<AssetRef>,
    pub skin_palette: Option<Arc<[[[f32; 4]; 4]]>>,
}
impl From<&StaticDraw> for RenderDraw {
    fn from(draw: &StaticDraw) -> Self {
        Self {
            scene_id: Some(draw.id.clone()),
            entity: Some(draw.entity),
            cast_shadows: draw.cast_shadows,
            receive_shadows: draw.receive_shadows,
            node: draw.id.node.clone(),
            geometry: draw.geometry.clone(),
            world: draw.world,
            section_plane: draw.section_plane.map(|section| section.plane),
            material: draw.material,
            skin_palette: draw
                .skin_palette
                .as_ref()
                .map(|values| Arc::from(values.clone())),
        }
    }
}
impl From<&ProjectedModelPrimitive> for RenderDraw {
    fn from(draw: &ProjectedModelPrimitive) -> Self {
        Self {
            scene_id: None,
            entity: None,
            cast_shadows: true,
            receive_shadows: true,
            node: draw.node.clone(),
            geometry: draw.geometry.clone().into(),
            world: draw.world,
            section_plane: None,
            material: draw.material,
            skin_palette: draw
                .skin_palette
                .as_ref()
                .map(|values| Arc::from(values.clone())),
        }
    }
}

/// One immutable host snapshot on one device. All camera views share this resource set.
/// Input/limit errors preserve the prior scene; GPU allocation/device errors use wgpu's scopes.
pub struct StaticSceneRenderer {
    pub(super) preparation_cache: std::sync::Mutex<super::shared_resources::PreparationCache>,
    pub(super) resources: Arc<crate::DeviceResources>,
    consumer: ConsumerLease,
    geometry_pool: Arc<GeometryPool>,
    texture_pool: Arc<TexturePool>,
    material_pool: Arc<MaterialPool>,
    resource_leases: Vec<ResourceLease>,
    material_owner: Arc<()>,
    material_states: BTreeMap<MaterialSourceKey, CommittedMaterialState>,
    material_source_slots: BTreeMap<ResourceVersion, BTreeSet<MaterialSourceKey>>,
    texture_users: BTreeMap<ResourceVersion, usize>,
    texture_physical_users: BTreeMap<PhysicalKey, usize>,
    pub(super) prepared_demand: cell_3d::display::ResourceDemand,
    pub(super) device: Arc<wgpu::Device>,
    pub(super) queue: wgpu::Queue,
    limits: StaticSceneLimits,
    pub(super) view_layout: wgpu::BindGroupLayout,
    pub(super) hdr_layout: wgpu::BindGroupLayout,
    pub(super) skin_layout: wgpu::BindGroupLayout,
    pub(super) lights: Vec<cell_3d::projection::ProjectedLight>,
    pub(super) material_layout: wgpu::BindGroupLayout,
    pub(super) auxiliary: Arc<super::auxiliary::StaticAuxiliary>,
    pub(super) auxiliary_leases:
        std::sync::Mutex<BTreeMap<crate::core::resource_budget::PhysicalKey, ResourceLease>>,
    pub(super) environment_layout: wgpu::BindGroupLayout,
    pub(super) builtins: Arc<SharedGpuResource<Builtins>>,
    pub(super) identity_skin: Arc<SkinPalette>,
    skin_palettes: PaletteCache,
    pub(super) geometries: BTreeMap<GeometrySourceKey, Arc<SharedGpuResource<Geometry>>>,
    pub(super) materials: BTreeMap<MaterialSourceKey, Arc<Material>>,
    textures: BTreeMap<ResourceVersion, Arc<SharedGpuResource<Texture>>>,
    pub(super) draws: Vec<(RenderDraw, MaterialSourceKey, Arc<SkinPalette>)>,
    pub(super) dynamic_ui_materials: Vec<DynamicUiMaterialGpu>,
    pub(super) dynamic_ui_draw_map: BTreeMap<usize, usize>,
    dynamic_ui_sampler: wgpu::Sampler,
    dynamic_fallback_sampler: wgpu::Sampler,
    pub(super) lines: Vec<super::lines::RenderLine>,
    stats: StaticSceneStats,
    diagnostics: Vec<PreviewDiagnostic>,
    diagnostic_keys: Vec<MaterialSourceKey>,
    diagnostic_slots: BTreeMap<MaterialSourceKey, usize>,
    streamed: Option<streamed_resources::PendingUpdate>,
    streamed_generation: u64,
    streamed_last_status: StreamedResourceStatus,
    streamed_upload_priority: crate::core::upload_scheduler::UploadPriority,
}
impl Drop for StaticSceneRenderer {
    fn drop(&mut self) {
        // A document owns these working-set Arcs. Release them before pruning the
        // device-wide pools so another open Scene keeps shared versions alive.
        self.streamed = None;
        self.draws.clear();
        self.materials.clear();
        self.textures.clear();
        self.geometries.clear();
        self.skin_palettes.clear();
        self.resource_leases.clear();
        self.auxiliary_leases.lock().unwrap().clear();
        self.material_pool.clear_unused();
        self.geometry_pool.clear_unused();
        self.texture_pool.clear_unused();
    }
}
#[derive(Clone)]
struct PreparedUpdate {
    mode: PreparedUpdateMode,
    material_states: BTreeMap<MaterialSourceKey, CommittedMaterialState>,
    model_owners: BTreeMap<ResourceVersion, SourceModelOwner>,
    stats: StaticSceneStats,
    draws: Vec<(RenderDraw, MaterialSourceKey)>,
    lines: Vec<super::lines::RenderLine>,
    geometry_keys: BTreeSet<GeometrySourceKey>,
    material_keys: BTreeSet<MaterialSourceKey>,
    texture_keys: BTreeSet<ResourceVersion>,
    physical_geometry: GeometryKeys,
    candidate_geometry: BTreeMap<GeometrySourceKey, Arc<SharedGpuResource<Geometry>>>,
    new_geometry: BTreeMap<GeometrySourceKey, (Arc<VerifiedPrimitive>, [f64; 3], u64)>,
    new_materials: BTreeMap<MaterialSourceKey, CpuMaterial>,
    physical_materials: BTreeMap<MaterialSourceKey, PhysicalKey>,
    physical_textures: BTreeMap<ResourceVersion, PhysicalKey>,
    candidate_textures: BTreeMap<ResourceVersion, Arc<SharedGpuResource<Texture>>>,
    new_textures: BTreeMap<ResourceVersion, Arc<VerifiedTextureMips>>,
    lights: Vec<cell_3d::projection::ProjectedLight>,
    diagnostics: Vec<PreviewDiagnostic>,
    demand: cell_3d::display::ResourceDemand,
}

mod cpu_materials;
mod gpu_resources;
mod renderer_setup;
mod scene_updates;
#[cfg(test)]
mod tests;

use cpu_materials::MaterialRetention;
pub(super) use cpu_materials::CpuMaterial;
use gpu_resources::{
    create_sampler, decoded_max_joint, sampler_signature, upload_geometry,
    upload_managed_skin_palette, validate_joint_context,
};
#[cfg(test)]
use gpu_resources::wrap;
pub(super) use gpu_resources::{
    BUILTIN_BYTES, Builtins, StaticLayouts, create_builtins, create_layouts, skin_vertex_bytes,
    vertex_bytes,
};
