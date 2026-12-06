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
impl StaticSceneRenderer {
    pub fn new(context: &crate::RenderContext<'_>, limits: StaticSceneLimits) -> Self {
        Self::try_new(context, limits).expect("renderer resource consumer admission")
    }
    pub fn try_new(
        context: &crate::RenderContext<'_>,
        limits: StaticSceneLimits,
    ) -> Result<Self, StaticRenderError> {
        let consumer = context
            .device_resources()
            .budget()
            .register_consumer(ConsumerKind::Other, Default::default())?;
        Self::with_consumer(context, limits, consumer)
    }
    /// Compatibility constructor. Formal frame producers use the budgeted entry point below.
    pub fn with_consumer(
        context: &crate::RenderContext<'_>,
        limits: StaticSceneLimits,
        consumer: ConsumerLease,
    ) -> Result<Self, StaticRenderError> {
        Self::with_consumer_inner(context, limits, consumer, None)
            .map(|value| value.expect("unbudgeted initialization cannot defer"))
    }
    /// None is temporary frame exhaustion. A cold defaults bundle larger than the whole frame
    /// limit is an explicit InitializationBudgetExceeded error; a shared cache hit costs zero.
    pub fn with_consumer_and_frame_budget(
        context: &crate::RenderContext<'_>,
        limits: StaticSceneLimits,
        consumer: ConsumerLease,
        budget: &mut crate::core::frame_resources::FrameResourceBudget,
    ) -> Result<Option<Self>, StaticRenderError> {
        Self::with_consumer_inner(context, limits, consumer, Some(budget))
    }
    fn with_consumer_inner(
        context: &crate::RenderContext<'_>,
        limits: StaticSceneLimits,
        consumer: ConsumerLease,
        budget: Option<&mut crate::core::frame_resources::FrameResourceBudget>,
    ) -> Result<Option<Self>, StaticRenderError> {
        let resources = context.device_resources().clone();
        if !resources.budget().owns_consumer(&consumer) {
            return Err(ResourceBudgetError::WrongDomain.into());
        }
        if !consumer.is_valid() {
            return Err(ResourceBudgetError::DeviceLost.into());
        }
        let geometry_pool = resources.shared(|| GeometryPool::new(resources.budget().clone()));
        let texture_pool = resources.shared(|| TexturePool::new(resources.budget().clone()));
        let material_pool = resources.shared(|| MaterialPool::new(resources.budget().clone()));
        let device = context.shared_device();
        let queue = context.queue().clone();
        let auxiliary =
            resources.shared(|| super::auxiliary::StaticAuxiliary::new(resources.budget().clone()));
        let transaction = resources.allocation_transaction();
        let cached_builtins = auxiliary.builtins.peek(super::auxiliary::key(1, 0));
        let required = if cached_builtins.is_none() {
            BUILTIN_BYTES
        } else {
            0
        };
        if !super::auxiliary::reserve_initialization(budget, required)? {
            return Ok(None);
        }
        let auxiliary_leases = std::sync::Mutex::new(BTreeMap::new());
        let layouts = auxiliary.layouts.acquire::<StaticRenderError, _>(
            &consumer,
            super::auxiliary::key(0, 0),
            super::auxiliary::info(0),
            || Ok(create_layouts(&device)),
        )?;
        auxiliary_leases
            .lock()
            .unwrap()
            .insert(layouts.lease.key(), layouts.lease);
        let view_layout = layouts.resource.view.clone();
        let material_layout = layouts.resource.material.clone();
        let hdr_layout = layouts.resource.hdr.clone();
        let skin_layout = layouts.resource.skin.clone();
        let environment_layout = layouts.resource.environment.clone();
        let mut upload_pins = if cached_builtins.is_none() {
            Some(transaction.new_upload_frame()?)
        } else {
            None
        };
        let builtins = auxiliary.builtins.acquire::<StaticRenderError, _>(
            &consumer,
            super::auxiliary::key(1, 0),
            super::auxiliary::info(BUILTIN_BYTES),
            || Ok(create_builtins(&device, &queue, &skin_layout)),
        )?;
        if let Some(pins) = &mut upload_pins {
            pins.retain_resource(&builtins.lease)?;
        }
        auxiliary_leases
            .lock()
            .unwrap()
            .insert(builtins.lease.key(), builtins.lease);
        if builtins.created {
            let encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("static.builtin-upload"),
            });
            transaction.submit_tracked(
                encoder.finish(),
                upload_pins.expect("new builtin upload has frame admission"),
            )?;
        }
        drop(transaction);
        let identity_skin = builtins.resource.identity_skin.clone();
        let streamed_upload_priority = if consumer.stats().kind == ConsumerKind::Thumbnail {
            crate::core::upload_scheduler::UploadPriority::Background
        } else {
            crate::core::upload_scheduler::UploadPriority::Visible
        };
        let dynamic_ui_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.three_d.dynamic_ui.sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let dynamic_fallback_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.three_d.dynamic_ui.fallback_sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        Ok(Some(Self {
            preparation_cache: Default::default(),
            resources,
            consumer,
            geometry_pool,
            texture_pool,
            material_pool,
            resource_leases: Vec::new(),
            material_owner: Arc::new(()),
            material_states: BTreeMap::new(),
            material_source_slots: BTreeMap::new(),
            texture_users: BTreeMap::new(),
            texture_physical_users: BTreeMap::new(),
            prepared_demand: cell_3d::display::ResourceDemand::FULL,
            device,
            queue,
            limits,
            view_layout,
            hdr_layout,
            skin_layout,
            lights: Vec::new(),
            material_layout,
            auxiliary,
            auxiliary_leases,
            environment_layout,
            builtins: builtins.resource,
            identity_skin,
            skin_palettes: BTreeMap::new(),
            geometries: BTreeMap::new(),
            materials: BTreeMap::new(),
            textures: BTreeMap::new(),
            draws: Vec::new(),
            dynamic_ui_materials: Vec::new(),
            dynamic_ui_draw_map: BTreeMap::new(),
            dynamic_ui_sampler,
            dynamic_fallback_sampler,
            lines: Vec::new(),
            stats: StaticSceneStats::default(),
            diagnostics: Vec::new(),
            diagnostic_keys: Vec::new(),
            diagnostic_slots: BTreeMap::new(),
            streamed: None,
            streamed_generation: 0,
            streamed_last_status: Default::default(),
            streamed_upload_priority,
        }))
    }
    pub fn consumer(&self) -> &ConsumerLease {
        &self.consumer
    }

    /// Clear transient per-frame dynamic UI material overrides.
    pub fn clear_dynamic_ui_materials(&mut self) {
        self.dynamic_ui_materials.clear();
        self.dynamic_ui_draw_map.clear();
    }

    /// Bind live offscreen UI textures directly onto committed 3D model material slots for this
    /// frame without mutating any persisted material asset or scene document.
    pub fn set_dynamic_ui_materials(
        &mut self,
        overrides: &[DynamicUiMaterialOverride],
        pins: &mut FramePins,
    ) -> Result<(), StaticRenderError> {
        self.dynamic_ui_materials.clear();
        self.dynamic_ui_draw_map.clear();
        if overrides.is_empty() {
            return Ok(());
        }
        let mut entity_primitive_counts: BTreeMap<cell_3d::projection::ProjectedEntityId, u32> =
            BTreeMap::new();
        for (draw_index, (draw, material_key, _)) in self.draws.iter().enumerate() {
            let Some(entity) = draw.entity else {
                continue;
            };
            let prim_ordinal = {
                let entry = entity_primitive_counts.entry(entity).or_insert(0);
                let current = *entry;
                *entry = entry.saturating_add(1);
                current
            };
            let Some(matched) = overrides.iter().find(|ov| {
                ov.entity == entity
                    && ov
                        .primitive_index
                        .is_none_or(|target| target == prim_ordinal)
            }) else {
                continue;
            };
            matched.texture.pin_frame(pins)?;

            let committed = self.material_states.get(material_key);
            let mut uniform = committed.map_or(
                MaterialUniform {
                    color: [1.; 4],
                    params: [1., 0., 0., 0.],
                    factors: [1.; 4],
                    emission: [0., 0., 0., 1.],
                    map_flags: [0; 4],
                    coordinates: [TextureCoordinates::default(); 7],
                    extension_factors: [0.04, 1., 0., 1.5],
                    specular_f0: [0.04, 0.04, 0.04, 0.],
                    specular_map_flags: [0; 4],
                    coat_factors: [0., 0., 0.04, 1.],
                    coat_tint: [1., 1., 1., 0.],
                    transmission: [0., 0., 1., 0.],
                    volume: [1., 1., 1., 0.],
                    volume_log: [0.; 4],
                },
                |state| state.cpu.uniform,
            );
            let override_base = matches!(
                matched.slot,
                cell_3d::ui_surface::UiMaterialSlot::BaseColor
                    | cell_3d::ui_surface::UiMaterialSlot::BaseColorAndEmissive
            );
            let override_emissive = matches!(
                matched.slot,
                cell_3d::ui_surface::UiMaterialSlot::Emissive
                    | cell_3d::ui_surface::UiMaterialSlot::BaseColorAndEmissive
            );
            if override_emissive {
                uniform.map_flags[3] = 1;
                if uniform.emission[0] == 0.0
                    && uniform.emission[1] == 0.0
                    && uniform.emission[2] == 0.0
                {
                    uniform.emission[0] = 1.0;
                    uniform.emission[1] = 1.0;
                    uniform.emission[2] = 1.0;
                }
                if uniform.emission[3] <= 0.0 {
                    uniform.emission[3] = 1.0;
                }
            }

            let resolve_tex = |version: Option<ResourceVersion>| -> &Texture {
                version
                    .and_then(|v| self.textures.get(&v))
                    .map_or(&self.builtins.white, |t| t.as_ref())
            };
            let base_tex = resolve_tex(committed.and_then(|s| s.cpu.texture));
            let maps: [&Texture; 6] =
                std::array::from_fn(|i| resolve_tex(committed.and_then(|s| s.cpu.maps[i])));

            let (base_view, base_sampler) = if override_base {
                (matched.texture.view(), &self.dynamic_ui_sampler)
            } else {
                (&base_tex.view, &self.dynamic_fallback_sampler)
            };
            let (emissive_view, emissive_sampler) = if override_emissive {
                (matched.texture.view(), &self.dynamic_ui_sampler)
            } else {
                (&maps[3].view, &self.dynamic_fallback_sampler)
            };

            let uniform_buffer =
                self.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("render.three_d.dynamic_ui.material"),
                        contents: bytemuck::bytes_of(&uniform),
                        usage: wgpu::BufferUsages::UNIFORM,
                    });
            let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("render.three_d.dynamic_ui.bind_group"),
                layout: &self.material_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(base_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(base_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&maps[0].linear_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::Sampler(&self.dynamic_fallback_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::TextureView(&maps[1].linear_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 6,
                        resource: wgpu::BindingResource::Sampler(&self.dynamic_fallback_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 7,
                        resource: wgpu::BindingResource::TextureView(&maps[2].linear_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 8,
                        resource: wgpu::BindingResource::Sampler(&self.dynamic_fallback_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 9,
                        resource: wgpu::BindingResource::TextureView(emissive_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 10,
                        resource: wgpu::BindingResource::Sampler(emissive_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 11,
                        resource: wgpu::BindingResource::TextureView(&maps[4].linear_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 12,
                        resource: wgpu::BindingResource::Sampler(&self.dynamic_fallback_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 13,
                        resource: wgpu::BindingResource::TextureView(&maps[5].view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 14,
                        resource: wgpu::BindingResource::Sampler(&self.dynamic_fallback_sampler),
                    },
                ],
            });
            let dynamic_index = self.dynamic_ui_materials.len();
            self.dynamic_ui_materials.push(DynamicUiMaterialGpu {
                _uniform: uniform_buffer,
                bind_group,
                _texture: matched.texture.clone(),
            });
            self.dynamic_ui_draw_map.insert(draw_index, dynamic_index);
        }
        Ok(())
    }
    pub fn shared_pool_stats(&self) -> (SharedGpuPoolStats, SharedGpuPoolStats) {
        (self.geometry_pool.stats(), self.texture_pool.stats())
    }
    pub fn material_pool_stats(&self) -> SharedGpuPoolStats {
        self.material_pool.stats()
    }
    pub fn pin_frame(&self, pins: &mut FramePins) -> Result<(), StaticRenderError> {
        if !pins.belongs_to(self.resources.budget()) {
            return Err(ResourceBudgetError::WrongDomain.into());
        }
        for lease in self.auxiliary_leases.lock().unwrap().values() {
            pins.retain_resource(lease)?;
        }
        for lease in &self.resource_leases {
            pins.retain_resource(lease)?;
        }
        for material in self.materials.values() {
            pins.retain_resource(&material.allocation)?;
            for dependency in &material.dependencies {
                pins.retain_resource(dependency)?;
            }
        }
        for (_, palette) in self.skin_palettes.values().flatten() {
            if let Some(lease) = &palette.allocation {
                pins.retain_resource(lease)?;
            }
        }
        Ok(())
    }
    /// Exact author identities currently accepted for drawing (including the zero-scale filter).
    pub fn scene_draw_identities(&self) -> impl Iterator<Item = &DrawIdentity> {
        self.draws
            .iter()
            .filter_map(|(draw, _, _)| draw.scene_id.as_ref())
    }
    pub fn stats(&self) -> StaticSceneStats {
        self.stats
    }
    /// Diagnostics for the default BaseColor view; lit callers should use
    /// diagnostics_for_shading because the same resources can serve both modes.
    pub fn diagnostics(&self) -> &[PreviewDiagnostic] {
        self.diagnostics_for_shading(ShadingMode::BaseColor)
    }
    pub fn diagnostics_for_shading(&self, mode: ShadingMode) -> &[PreviewDiagnostic] {
        if mode == ShadingMode::BaseColor {
            &self.diagnostics
        } else {
            &[]
        }
    }
    pub fn limits(&self) -> StaticSceneLimits {
        self.limits
    }

    pub fn update(
        &mut self,
        projection: &SceneProjection,
        source: &dyn SceneRenderSource,
    ) -> Result<(), StaticRenderError> {
        let lights = super::area_lighting::render_lights(projection)?;
        let mut prepared = self.prepare_update(
            projection.draws.iter().map(RenderDraw::from),
            &lights,
            source,
            false,
            None,
        )?;
        prepared.lines = super::lines::collect(projection)?;
        prepared.stats.line_segments = prepared.lines.iter().map(|line| line.segment_count()).sum();
        self.cancel_streamed_update();
        self.commit_update(prepared)
    }

    /// Update a standalone Model projection without an author Scene, entity or
    /// component. Uses the same validated resources, budgets and GPU cache as update.
    pub fn update_model(
        &mut self,
        projection: &ModelProjection,
        source: &dyn SceneRenderSource,
    ) -> Result<(), StaticRenderError> {
        if projection
            .draws
            .iter()
            .any(|draw| draw.geometry.model != projection.model)
        {
            return Err(StaticRenderError::Missing("model projection identity"));
        }
        self.update_draws(projection.draws.iter().map(RenderDraw::from), &[], source)
    }

    /// Compose independent Model projections (for example a skinned subject and preview floor)
    /// without manufacturing Scene identities. Budgets apply to the complete accepted set.
    pub fn update_models(
        &mut self,
        projections: &[ModelProjection],
        source: &dyn SceneRenderSource,
    ) -> Result<(), StaticRenderError> {
        let count = projections.iter().try_fold(0_usize, |count, projection| {
            count
                .checked_add(projection.draws.len())
                .filter(|count| *count <= self.limits.max_draws && *count <= u32::MAX as usize)
                .ok_or(StaticRenderError::Budget("draws"))
        })?;
        if projections.iter().any(|projection| {
            projection
                .draws
                .iter()
                .any(|draw| draw.geometry.model != projection.model)
        }) {
            return Err(StaticRenderError::Missing("model projection identity"));
        }
        let mut draws = Vec::with_capacity(count);
        draws.extend(
            projections
                .iter()
                .flat_map(|projection| projection.draws.iter().map(RenderDraw::from)),
        );
        self.update_draws(draws.into_iter(), &[], source)
    }

    fn update_draws(
        &mut self,
        input: impl ExactSizeIterator<Item = RenderDraw>,
        lights: &[cell_3d::projection::ProjectedLight],
        source: &dyn SceneRenderSource,
    ) -> Result<(), StaticRenderError> {
        let prepared = self.prepare_update(input, lights, source, false, None)?;
        self.cancel_streamed_update();
        self.commit_update(prepared)
    }
    fn prepare_update(
        &self,
        input: impl ExactSizeIterator<Item = RenderDraw>,
        lights: &[cell_3d::projection::ProjectedLight],
        source: &dyn SceneRenderSource,
        require_prepared: bool,
        wireframe_model: Option<ResourceVersion>,
    ) -> Result<PreparedUpdate, StaticRenderError> {
        self.preparation_work(|stats| stats.preparation_calls += 1);
        if lights.len() > super::area_lighting::MAX_RENDER_LIGHTS {
            return Err(StaticRenderError::Budget("lights"));
        }
        for light in lights {
            light.light.validate()?;
            if !light.world.is_finite() {
                return Err(StaticRenderError::NonFinite);
            }
        }
        if input.len() > self.limits.max_draws || input.len() > u32::MAX as usize {
            return Err(StaticRenderError::Budget("draws"));
        }
        let mut stats = StaticSceneStats::default();
        let mut draws = Vec::with_capacity(input.len());
        let mut geometry_keys = BTreeSet::new();
        let mut material_keys = BTreeSet::new();
        let mut material_geometry =
            BTreeMap::<MaterialSourceKey, BTreeSet<GeometrySourceKey>>::new();
        let mut draw_counter = FullDrawCounter {
            renderer: self,
            examined: 0,
        };
        for draw in input {
            draw_counter.examined = draw_counter.examined.saturating_add(1);
            if let Some(plane) = draw.section_plane {
                let length = plane[0].hypot(plane[1]).hypot(plane[2]);
                if !plane.iter().all(|v| v.is_finite()) || (length - 1.).abs() > 1e-6 {
                    return Err(StaticRenderError::NonFinite);
                }
            }
            let determinant = draw.world.determinant();
            if !draw.world.is_finite() || !determinant.is_finite() {
                return Err(StaticRenderError::NonFinite);
            }
            if let Some(palette) = &draw.skin_palette {
                if palette.len() > cell_3d::skinning::MAX_JOINTS {
                    return Err(StaticRenderError::Budget("skin palette"));
                }
                if palette
                    .iter()
                    .flatten()
                    .flatten()
                    .any(|value| !value.is_finite())
                {
                    return Err(StaticRenderError::NonFinite);
                }
            }
            let material = draw
                .material
                .as_ref()
                .map(|r| resolve(source, r))
                .transpose()?;
            let material = match material {
                Some(version) => MaterialSourceKey::Asset(version),
                None if matches!(draw.geometry, GeometrySourceKey::Generated(_)) => {
                    MaterialSourceKey::BuiltinGeneratedNeutral
                }
                None => MaterialSourceKey::ModelDefault,
            };
            geometry_keys.insert(draw.geometry.clone());
            material_keys.insert(material);
            material_geometry
                .entry(material)
                .or_default()
                .insert(draw.geometry.clone());
            // A zero-scale Model node is hidden at this pose. Keep its resources authorized and
            // resident, then admit its draw when an animation makes the transform invertible.
            if determinant != 0.0 {
                draws.push((draw, material));
            }
        }
        stats.draws = draws.len();
        if geometry_keys.len() > self.limits.max_geometries {
            return Err(StaticRenderError::Budget("geometries"));
        }
        if material_keys.len() > self.limits.max_materials {
            return Err(StaticRenderError::Budget("materials"));
        }
        // Bound all unique dynamic poses before decoding or allocating GPU resources. Hashes
        // only accelerate lookup; compare complete matrices to make collisions harmless.
        let mut required_palettes = BTreeMap::<PaletteKey, Vec<PaletteValues>>::new();
        for (draw, _) in &draws {
            if let Some(values) = &draw.skin_palette {
                let variants = required_palettes
                    .entry(palette_key(draw, values))
                    .or_default();
                if !variants
                    .iter()
                    .any(|saved| saved.as_ref() == values.as_ref())
                {
                    add_bytes(
                        &mut stats.skin_palette_bytes,
                        SKIN_PALETTE_BYTES,
                        self.limits.max_skin_palette_bytes,
                        "skin palette bytes",
                    )?;
                    variants.push(values.clone());
                }
            }
        }
        // Complete input validation and admission before any GPU resource is allocated or uploaded.
        let mut physical_geometry = GeometryKeys::new();
        let mut candidate_geometry = BTreeMap::new();
        let mut counted_geometry = BTreeSet::new();
        let mut new_geometry = BTreeMap::new();
        let mut cpu_geometry: BTreeMap<PhysicalKey, Arc<VerifiedPrimitive>> = BTreeMap::new();
        let mut checked_models = BTreeMap::new();
        let mut model_owners = BTreeMap::new();
        let mut checked_model_versions = BTreeSet::new();
        let mut live_models: BTreeSet<_> = geometry_keys
            .iter()
            .filter_map(|key| key.model().map(|key| key.model))
            .collect();
        live_models.extend(
            self.draws
                .iter()
                .filter_map(|(draw, _, _)| draw.geometry.model().map(|key| key.model)),
        );
        if let Some(pending) = self
            .streamed
            .as_ref()
            .and_then(|pending| pending.prepared.as_ref())
        {
            live_models.extend(
                pending
                    .geometry_keys
                    .iter()
                    .filter_map(|key| key.model().map(|key| key.model)),
            );
        }
        self.retain_preparation_models(&live_models);

        let mut decode_bytes = 0;
        for source_key in &geometry_keys {
            if let GeometrySourceKey::Generated(key) = source_key {
                self.prepare_generated_geometry(
                    key,
                    source_key,
                    source,
                    &mut physical_geometry,
                    &mut candidate_geometry,
                    &mut counted_geometry,
                    &mut new_geometry,
                    &mut cpu_geometry,
                    &mut decode_bytes,
                    &mut stats,
                )?;
                continue;
            }
            let key = source_key.model().expect("Model source branch");
            // Cache residency is not proof that the current authorized snapshot still contains
            // the resource. Require its presence even when no decoding/upload is needed.
            let model = source
                .model(key.model)
                .ok_or(StaticRenderError::Missing("model"))?;
            if checked_model_versions.insert(key.model) {
                if let Some(owner) = self.prepare_model_identity(key.model, model, source)? {
                    model_owners.insert(key.model, owner);
                } else {
                    checked_models.insert(key.model, model.validated()?);
                    self.preparation_work(|stats| stats.model_metadata_validations += 1);
                }
            }
            let mut physical = self.prepare_geometry_identity(
                key.model,
                model_owners.get(&key.model),
                model,
                &key.primitive,
            )?;
            let wireframe = wireframe_model == Some(key.model);
            if wireframe {
                physical = with_wire_indices(physical);
            }
            physical_geometry.insert(source_key.clone(), physical);
            let cached = self
                .geometries
                .get(source_key)
                .filter(|old| old.key() == physical)
                .cloned()
                .or_else(|| self.geometry_pool.peek(physical));
            let bytes = if let Some(old) = cached {
                validate_joint_context(model, old.max_joint_index)?;
                candidate_geometry.insert(source_key.clone(), old.clone());

                if self
                    .geometries
                    .get(source_key)
                    .is_some_and(|old| old.key() == physical)
                {
                    stats.geometry_cache_hits += 1;
                }
                old.bytes
            } else {
                let primitive = model
                    .meshes
                    .iter()
                    .flat_map(|m| &m.primitives)
                    .find(|p| p.id == key.primitive)
                    .ok_or(StaticRenderError::Missing("primitive"))?;
                let index_count = if wireframe {
                    primitive.indices.count.checked_mul(2)
                } else {
                    Some(primitive.indices.count)
                };
                if index_count.is_none_or(|count| count > u32::MAX as u64) {
                    return Err(StaticRenderError::Budget("index count"));
                }
                let pending_decoded = self
                    .streamed
                    .as_ref()
                    .and_then(|pending| pending.prepared.as_ref())
                    .filter(|pending| {
                        model_owners
                            .get(&key.model)
                            .zip(pending.model_owners.get(&key.model))
                            .is_some_and(|(a, b)| a.same_allocation(b))
                            && pending.physical_geometry.get(source_key) == Some(&physical)
                    })
                    .and_then(|pending| pending.new_geometry.get(source_key))
                    .map(|value| value.0.clone());
                let reused_pending = pending_decoded.is_some();
                let (decoded, cpu_hit) = if let Some(prepared) = cpu_geometry.get(&physical) {
                    stats.geometry_cpu_cache_hits += 1;
                    (prepared.clone(), true)
                } else if let Some(prepared) = pending_decoded.or_else(|| {
                    self.preparation_work(|stats| stats.decoded_source_queries += 1);
                    source.decoded_primitive(key)
                }) {
                    if reused_pending {
                        self.preparation_work(|stats| stats.pending_decoded_reuses += 1);
                    }
                    if prepared.fingerprint().as_bytes() != &physical.digest {
                        return Err(StaticRenderError::Missing(
                            "shared decoded primitive identity",
                        ));
                    }
                    stats.geometry_cpu_cache_hits += 1;
                    (prepared, true)
                } else {
                    if require_prepared {
                        return Err(StaticRenderError::Missing("streamed decoded primitive"));
                    }
                    if let std::collections::btree_map::Entry::Vacant(e) =
                        checked_models.entry(key.model)
                    {
                        e.insert(model.validated()?);
                    }
                    (
                        Arc::new(checked_models[&key.model].decode_verified_primitive(
                            &key.primitive,
                            self.limits.max_decode_bytes - decode_bytes,
                            |b| source.block(b),
                        )?),
                        false,
                    )
                };
                if !reused_pending {
                    validate_joint_context(model, decoded_max_joint(&decoded))?;
                }
                let decoded_bytes = decoded.positions.len() as u64 * 12
                    + decoded.indices.len() as u64 * 4
                    + decoded.normals.as_ref().map_or(0, |v| v.len() as u64 * 12)
                    + decoded.tangents.as_ref().map_or(0, |v| v.len() as u64 * 16)
                    + decoded.colors.as_ref().map_or(0, |v| v.len() as u64 * 16)
                    + decoded.joints.as_ref().map_or(0, |v| v.len() as u64 * 8)
                    + decoded.weights.as_ref().map_or(0, |v| v.len() as u64 * 16)
                    + decoded
                        .texcoords
                        .iter()
                        .map(|v| v.len() as u64 * 8)
                        .sum::<u64>();
                if cpu_geometry.insert(physical, decoded.clone()).is_none() {
                    add_bytes(
                        &mut decode_bytes,
                        decoded_bytes,
                        self.limits.max_decode_bytes,
                        "CPU decoded resources",
                    )?;
                }

                if !cpu_hit {
                    stats.geometry_decode_bytes += decoded_bytes;
                }
                let bytes = (decoded.positions.len() as u64)
                    .checked_mul(
                        (std::mem::size_of::<Vertex>() + std::mem::size_of::<SkinVertex>()) as u64,
                    )
                    .and_then(|v| {
                        let index_bytes = if wireframe { 12 } else { 4 };
                        v.checked_add(decoded.indices.len() as u64 * index_bytes)
                    })
                    .ok_or(StaticRenderError::Budget("geometry bytes"))?;
                let center = std::array::from_fn(|i| {
                    primitive.bounds.min[i] * 0.5 + primitive.bounds.max[i] * 0.5
                });
                if !center.iter().all(|v| v.is_finite()) {
                    return Err(StaticRenderError::NonFinite);
                }
                new_geometry.insert(source_key.clone(), (decoded, center, bytes));
                bytes
            };
            if bytes > self.device.limits().max_buffer_size {
                return Err(StaticRenderError::Budget("device geometry buffer"));
            }
            if counted_geometry.insert(physical) {
                add_bytes(
                    &mut stats.geometry_bytes,
                    bytes,
                    self.limits.max_geometry_bytes,
                    "geometry bytes",
                )?;
            }
        }
        let mut live_materials: BTreeSet<_> = material_keys
            .iter()
            .filter_map(|key| key.version())
            .collect();
        live_materials.extend(self.materials.keys().filter_map(|key| key.version()));
        if let Some(pending) = self.streamed.as_ref().and_then(|v| v.prepared.as_ref()) {
            live_materials.extend(pending.material_keys.iter().filter_map(|key| key.version()));
        }
        self.retain_preparation_materials(&live_materials);
        let mut new_materials = BTreeMap::new();
        let mut material_states = BTreeMap::new();
        let mut texture_keys = BTreeSet::new();
        let mut diagnostics = Vec::new();
        for key in &material_keys {
            // A fixed material revision may contain a floating texture reference. Resolve it in
            // every new host snapshot before deciding whether its GPU binding can be reused.
            let document = key
                .version()
                .map(|v| {
                    source
                        .material(v)
                        .ok_or(StaticRenderError::Missing("material"))
                })
                .transpose()?;
            let mut cpu = self.prepare_material_cpu(key.version(), document, source)?;
            if *key == MaterialSourceKey::BuiltinGeneratedNeutral {
                cpu.uniform.color = [0.5, 0.5, 0.5, 1.];
                cpu.uniform.factors = [0., 0.6, 1., 1.];
                cpu.uniform.emission = [0., 0., 0., 1.];
            }
            if let Some(texture) = cpu.texture {
                texture_keys.insert(texture);
            }
            for texture in cpu.maps.into_iter().flatten() {
                texture_keys.insert(texture);
            }
            if let Some(diagnostic) = &cpu.diagnostic {
                diagnostics.push(diagnostic.clone());
            }
            let min_uv_sets = material_geometry[key]
                .iter()
                .map(|geometry| {
                    candidate_geometry.get(geometry).map_or_else(
                        || new_geometry[geometry].0.texcoords.len(),
                        |value| value.uv_sets,
                    )
                })
                .min();
            material_states.insert(
                *key,
                CommittedMaterialState::new(key.version(), document, cpu.clone(), min_uv_sets),
            );
            new_materials.insert(*key, cpu);
        }
        if texture_keys.len() > self.limits.max_textures {
            return Err(StaticRenderError::Budget("textures"));
        }
        let mut live_textures = texture_keys.clone();
        live_textures.extend(self.textures.keys().copied());
        if let Some(pending) = self.streamed.as_ref().and_then(|v| v.prepared.as_ref()) {
            live_textures.extend(pending.texture_keys.iter().copied());
        }
        self.retain_preparation_textures(&live_textures);
        let mut physical_textures = BTreeMap::new();
        let mut candidate_textures = BTreeMap::new();
        let mut counted_textures = BTreeSet::new();
        let mut new_textures = BTreeMap::new();
        let mut cpu_textures: BTreeMap<PhysicalKey, Arc<VerifiedTextureMips>> = BTreeMap::new();
        for key in &texture_keys {
            let texture = source
                .texture(*key)
                .ok_or(StaticRenderError::Missing("texture"))?;
            let physical = self.prepare_texture_identity(*key, texture, source)?;
            if texture.format != cell_3d::asset::PixelFormat::Rgba8Unorm {
                return Err(StaticRenderError::UnsupportedTexture {
                    texture: *key,
                    format: texture.format,
                    reason: "RGBA16F material bindings are not supported by this preview profile; HDR texture storage/upload is available independently",
                });
            }
            physical_textures.insert(*key, physical);
            let cached = self
                .textures
                .get(key)
                .filter(|old| old.key() == physical)
                .cloned()
                .or_else(|| self.texture_pool.peek(physical));
            let bytes = if let Some(old) = cached {
                if old.format != texture.format {
                    return Err(StaticRenderError::UnsupportedTexture {
                        texture: *key,
                        format: texture.format,
                        reason: "cached texture format differs from the qualified source",
                    });
                }
                candidate_textures.insert(*key, old.clone());

                if self
                    .textures
                    .get(key)
                    .is_some_and(|old| old.key() == physical)
                {
                    stats.texture_cache_hits += 1;
                }
                old.bytes
            } else {
                let (mips, cpu_hit) = if let Some(prepared) = cpu_textures.get(&physical) {
                    stats.texture_cpu_cache_hits += 1;
                    (prepared.clone(), true)
                } else if let Some(prepared) = source.decoded_mips(*key) {
                    if prepared.fingerprint() != texture.mip_fingerprint()? {
                        return Err(StaticRenderError::Missing("shared decoded mip identity"));
                    }
                    stats.texture_cpu_cache_hits += 1;
                    (prepared, true)
                } else {
                    if require_prepared {
                        return Err(StaticRenderError::Missing("streamed decoded mips"));
                    }
                    (
                        Arc::new(texture.decode_verified_mips(
                            self.limits.max_decode_bytes - decode_bytes,
                            |b| source.block(b),
                        )?),
                        false,
                    )
                };
                if mips[0].width > self.device.limits().max_texture_dimension_2d
                    || mips[0].height > self.device.limits().max_texture_dimension_2d
                {
                    return Err(StaticRenderError::Budget("device texture dimensions"));
                }
                let bytes = mips.iter().map(|m| m.bytes().len() as u64).sum();
                if cpu_textures.insert(physical, mips.clone()).is_none() {
                    add_bytes(
                        &mut decode_bytes,
                        bytes,
                        self.limits.max_decode_bytes,
                        "CPU decoded resources",
                    )?;
                }

                if !cpu_hit {
                    stats.texture_decode_bytes += bytes;
                }
                new_textures.insert(*key, mips);
                bytes
            };
            if counted_textures.insert(physical) {
                add_bytes(
                    &mut stats.texture_bytes,
                    bytes,
                    self.limits.max_texture_bytes,
                    "texture bytes",
                )?;
            }
        }
        for (draw, key) in &draws {
            let requested_uv_sets = &new_materials[key].uv_sets;
            let uv_sets = if let Some(old) = candidate_geometry.get(&draw.geometry) {
                old.uv_sets
            } else {
                new_geometry[&draw.geometry].0.texcoords.len()
            };
            if requested_uv_sets.iter().flatten().any(|&uv| uv >= uv_sets) {
                return Err(StaticRenderError::Missing("material UV set in primitive"));
            }
        }
        let mut physical_materials = BTreeMap::new();
        for (key, cpu) in &new_materials {
            let versions = [
                cpu.texture,
                cpu.maps[0],
                cpu.maps[1],
                cpu.maps[2],
                cpu.maps[3],
                cpu.maps[4],
                cpu.maps[5],
            ];
            let specs = [
                cpu.sampler,
                cpu.map_samplers[0],
                cpu.map_samplers[1],
                cpu.map_samplers[2],
                cpu.map_samplers[3],
                cpu.map_samplers[4],
                cpu.map_samplers[5],
            ];
            let textures = versions.map(|version| {
                version.map_or_else(
                    || self.builtins.key(),
                    |version| physical_textures[&version],
                )
            });
            let samplers = std::array::from_fn(|index| {
                let mips = versions[index].map_or(1, |version| {
                    candidate_textures
                        .get(&version)
                        .map_or_else(|| new_textures[&version].len() as u32, |value| value.mips)
                });
                sampler_signature(specs[index], mips).0
            });
            physical_materials.insert(
                *key,
                self.prepare_material_signature(
                    key.version(),
                    key.version().and_then(|v| source.material(v)),
                    cpu,
                    textures,
                    samplers,
                ),
            );
        }
        Ok(PreparedUpdate {
            mode: PreparedUpdateMode::Full,
            material_states,
            model_owners,
            stats,
            draws,
            lines: Vec::new(),
            geometry_keys,
            material_keys,
            texture_keys,
            physical_geometry,
            candidate_geometry,
            new_geometry,
            new_materials,
            physical_materials,
            physical_textures,
            candidate_textures,
            new_textures,
            lights: lights.to_vec(),
            diagnostics,
            demand: source.resource_demand(),
        })
    }
    fn commit_update(&mut self, prepared: PreparedUpdate) -> Result<(), StaticRenderError> {
        let PreparedUpdate {
            mode,
            material_states,
            model_owners: _,
            mut stats,
            draws,
            lines,
            geometry_keys,
            material_keys,
            texture_keys,
            physical_geometry,
            candidate_geometry,
            mut new_geometry,
            mut new_materials,
            physical_materials,
            physical_textures,
            candidate_textures,
            mut new_textures,
            lights,
            diagnostics,
            demand,
        } = prepared;
        let next_generation = next_committed_generation(self.stats.update_generation)?;
        if let PreparedUpdateMode::Materials(owner) = &mode {
            self.check_material_owner(owner)?;
        }
        let materials_only = matches!(mode, PreparedUpdateMode::Materials(_));
        let resources = self.resources.clone();
        let transaction = resources.allocation_transaction();
        // Queued texture writes are flushed in one tracked upload submission below. All formal
        // submissions share this gate, so no other submit can consume this checked slot.
        let mut upload_pins = transaction.new_upload_frame()?;
        if texture_keys.len() > resources.budget().limits().max_frame_pins {
            return Err(ResourceBudgetError::LimitExceeded("texture upload pins").into());
        }
        let mut requests = BTreeMap::new();
        for key in &geometry_keys {
            let bytes = candidate_geometry
                .get(key)
                .map_or_else(|| new_geometry[key].2, |v| v.bytes);
            requests.insert(
                physical_geometry[key],
                ResourceInfo {
                    class: ResourceClass::Geometry,
                    bytes,
                },
            );
        }
        for key in &texture_keys {
            let bytes = candidate_textures.get(key).map_or_else(
                || {
                    new_textures[key]
                        .iter()
                        .map(|m| m.bytes().len() as u64)
                        .sum()
                },
                |v| v.bytes,
            );
            requests.insert(
                physical_textures[key],
                ResourceInfo {
                    class: ResourceClass::Texture,
                    bytes,
                },
            );
        }
        for key in &material_keys {
            let allocation = physical_materials[key];
            requests.insert(
                allocation,
                ResourceInfo {
                    class: ResourceClass::Material,
                    bytes: std::mem::size_of::<MaterialUniform>() as u64,
                },
            );
        }
        let mut palette_allocations: BTreeMap<PaletteKey, Vec<(PaletteValues, PhysicalKey)>> =
            BTreeMap::new();
        for (draw, _) in &draws {
            if let Some(values) = &draw.skin_palette {
                let key = palette_key(draw, values);
                let variants = palette_allocations.entry(key.clone()).or_default();
                if variants
                    .iter()
                    .any(|(old, _)| old.as_ref() == values.as_ref())
                {
                    continue;
                }
                let previous = self.skin_palettes.get(&key).and_then(|variants| {
                    variants
                        .iter()
                        .find(|(old, _)| old.as_ref() == values.as_ref())
                });
                let allocation = previous
                    .and_then(|(_, palette)| palette.allocation.as_ref())
                    .map_or_else(palette_allocation_key, ResourceLease::key);
                requests.insert(
                    allocation,
                    ResourceInfo {
                        class: ResourceClass::Instance,
                        bytes: SKIN_PALETTE_BYTES,
                    },
                );
                variants.push((values.clone(), allocation));
            }
        }
        let mut sampler_specs = BTreeMap::new();
        for cpu in new_materials.values() {
            for (spec, texture) in std::iter::once((cpu.sampler, cpu.texture))
                .chain(cpu.map_samplers.into_iter().zip(cpu.maps))
            {
                let mips = texture.map_or(1, |key| {
                    candidate_textures
                        .get(&key)
                        .map_or_else(|| new_textures[&key].len() as u32, |v| v.mips)
                });
                let (key, spec, lod) = sampler_signature(spec, mips);
                requests.insert(key, super::auxiliary::info(0));
                sampler_specs.insert(key, (spec, lod));
            }
        }
        let mut reservations = reserve_candidate(
            resources.budget(),
            &self.consumer,
            &self.geometry_pool,
            &self.texture_pool,
            &self.material_pool,
            &requests,
        )?;
        let mut resource_leases = Vec::new();
        let mut samplers = BTreeMap::new();
        let mut dependency_leases = BTreeMap::new();
        for (key, (spec, lod)) in sampler_specs {
            let reservation = reservations.remove(&key).unwrap();
            let sampler = self
                .auxiliary
                .samplers
                .acquire_reserved::<StaticRenderError, _>(reservation, || {
                    Ok(create_sampler(&self.device, spec, lod))
                })?;
            dependency_leases.insert(key, sampler.lease);
            samplers.insert(key, sampler.resource);
        }
        let mut geometries = BTreeMap::new();
        for key in geometry_keys {
            let physical = physical_geometry[&key];
            let reservation = take_reservation(
                &mut reservations,
                resources.budget(),
                &self.consumer,
                physical,
                requests[&physical],
            )?;
            let acquired = self.geometry_pool.acquire_reserved(
                reservation,
                || -> Result<Geometry, StaticRenderError> {
                    let (decoded, center, bytes) = new_geometry
                        .remove(&key)
                        .ok_or(StaticRenderError::Missing("prepared shared geometry"))?;
                    debug_assert!(
                        !has_wire_indices(physical),
                        "wire index buffers upload through the stream"
                    );
                    Ok(upload_geometry(&self.device, &decoded, center, bytes))
                },
            )?;
            if acquired.created {
                stats.geometry_upload_bytes += acquired.resource.bytes;
            } else {
                stats.shared_geometry_hits += 1;
            }
            resource_leases.push(acquired.lease);
            geometries.insert(key, acquired.resource);
        }
        let mut textures = BTreeMap::new();
        let mut uploaded = false;
        for key in texture_keys {
            let physical = physical_textures[&key];
            let reservation = take_reservation(
                &mut reservations,
                resources.budget(),
                &self.consumer,
                physical,
                requests[&physical],
            )?;
            let acquired = self.texture_pool.acquire_reserved(
                reservation,
                || -> Result<Texture, StaticRenderError> {
                    let mips = new_textures
                        .remove(&key)
                        .ok_or(StaticRenderError::Missing("prepared shared texture"))?;
                    Ok(upload_texture(
                        &self.device,
                        &self.queue,
                        mips.iter().map(AsRef::as_ref),
                    ))
                },
            )?;
            if acquired.created {
                stats.texture_upload_bytes += acquired.resource.bytes;
                upload_pins.retain_resource(&acquired.lease)?;
                uploaded = true;
            } else {
                stats.shared_texture_hits += 1;
            }
            dependency_leases.insert(physical, acquired.lease);
            textures.insert(key, acquired.resource);
        }
        let mut materials = BTreeMap::new();
        let mut material_resources: BTreeMap<
            PhysicalKey,
            (Arc<SharedGpuResource<MaterialGpu>>, ResourceLease),
        > = BTreeMap::new();
        for key in material_keys {
            let cpu = new_materials.remove(&key).unwrap();
            let physical = physical_materials[&key];
            let (gpu, allocation) = if let Some((gpu, allocation)) =
                material_resources.get(&physical)
            {
                stats.shared_material_hits += 1;
                (gpu.clone(), allocation.clone())
            } else {
                let reservation = take_reservation(
                    &mut reservations,
                    resources.budget(),
                    &self.consumer,
                    physical,
                    requests[&physical],
                )?;
                let texture = cpu
                    .texture
                    .map(|key| &**textures[&key])
                    .unwrap_or(&self.builtins.white);
                let maps = std::array::from_fn(|index| {
                    cpu.maps[index]
                        .map(|key| &**textures[&key])
                        .unwrap_or(&self.builtins.white)
                });
                let retained_textures = std::iter::once(cpu.texture)
                    .chain(cpu.maps)
                    .flatten()
                    .map(|version| textures[&version].clone())
                    .collect();
                let retained_samplers = std::iter::once((cpu.sampler, cpu.texture))
                    .chain(cpu.map_samplers.into_iter().zip(cpu.maps))
                    .map(|(spec, version)| {
                        let mips = version.map_or(1, |version| {
                            textures.get(&version).map_or(1, |texture| texture.mips)
                        });
                        samplers[&sampler_signature(spec, mips).0].clone()
                    })
                    .collect();
                let builtin = self.builtins.clone();
                let acquired = self.material_pool.acquire_reserved(reservation, || {
                    cpu.upload(
                        &self.device,
                        &self.material_layout,
                        &samplers,
                        texture,
                        maps,
                        MaterialRetention {
                            builtin,
                            textures: retained_textures,
                            samplers: retained_samplers,
                        },
                    )
                })?;
                if acquired.created {
                    stats.material_upload_bytes += std::mem::size_of::<MaterialUniform>() as u64;
                } else {
                    stats.shared_material_hits += 1;
                }
                let pair = (acquired.resource, acquired.lease);
                material_resources.insert(physical, pair.clone());
                pair
            };
            materials.insert(
                key,
                Arc::new(Material {
                    gpu,
                    blend: cpu.blend,
                    mask: cpu.uniform.params[3] == 1.,
                    transmission: cpu.transmission,
                    solid_transmission: cpu.solid_transmission,
                    double_sided: cpu.double_sided,
                    allocation,
                    dependencies: std::iter::once((cpu.sampler, cpu.texture))
                        .chain(cpu.map_samplers.into_iter().zip(cpu.maps))
                        .flat_map(|(spec, version)| {
                            let mips = version.map_or(1, |version| textures[&version].mips);
                            let sampler = sampler_signature(spec, mips).0;
                            std::iter::once(sampler).chain(version.map(|v| physical_textures[&v]))
                        })
                        .collect::<BTreeSet<_>>()
                        .into_iter()
                        .map(|key| dependency_leases[&key].clone())
                        .collect(),
                }),
            );
        }
        if uploaded {
            let commands = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("render.static.resource.upload"),
                })
                .finish();
            transaction.submit_tracked(commands, upload_pins)?;
        }
        // Retain only the current accepted pose set, never every animation frame seen so far.
        let mut palette_cache = PaletteCache::new();
        let draws = draws
            .into_iter()
            .map(|(draw, material)| {
                let palette = if let Some(values) = &draw.skin_palette {
                    let key = palette_key(&draw, values);
                    let variants = palette_cache.entry(key.clone()).or_default();
                    if let Some((_, palette)) = variants
                        .iter()
                        .find(|(saved, _)| saved.as_ref() == values.as_ref())
                    {
                        palette.clone()
                    } else {
                        let previous = self.skin_palettes.get(&key).and_then(|variants| {
                            variants
                                .iter()
                                .find(|(saved, _)| saved.as_ref() == values.as_ref())
                        });
                        let palette = if let Some((_, palette)) = previous {
                            let allocation = palette
                                .allocation
                                .as_ref()
                                .expect("managed dynamic palette")
                                .key();
                            if let Some(reservation) = reservations.remove(&allocation) {
                                drop(reservation.commit()?);
                            }
                            palette.clone()
                        } else {
                            stats.skin_palette_allocations += 1;
                            stats.skin_palette_upload_bytes += SKIN_PALETTE_BYTES;
                            let allocation = palette_allocations[&key]
                                .iter()
                                .find(|(old, _)| old.as_ref() == values.as_ref())
                                .unwrap()
                                .1;
                            let reservation =
                                reservations.remove(&allocation).expect("admitted palette");
                            Arc::new(upload_managed_skin_palette(
                                &self.device,
                                &self.skin_layout,
                                values,
                                reservation,
                            )?)
                        };
                        variants.push((values.clone(), palette.clone()));
                        palette
                    }
                } else {
                    self.identity_skin.clone()
                };
                Ok((draw, material, palette))
            })
            .collect::<Result<Vec<_>, StaticRenderError>>()?;
        if materials_only {
            self.install_material_states(material_states, &physical_textures);
            for (key, material) in materials {
                self.materials.insert(key, material);
            }
            for (key, texture) in textures {
                if self.texture_users.contains_key(&key) {
                    self.textures.insert(key, texture);
                }
            }

            // The old accepted geometry, draw/skin arrays, lights, lines and their leases stay intact.
        } else {
            self.resource_leases = resource_leases;
            self.geometries = geometries;
            self.materials = materials;
            self.textures = textures;
            self.draws = draws;
            self.dynamic_ui_materials.clear();
            self.dynamic_ui_draw_map.clear();
            self.skin_palettes = palette_cache;
            self.lights = lights.to_vec();
            self.lines = lines;
            self.material_states.clear();
            self.diagnostics.clear();
            self.diagnostic_keys.clear();
            self.diagnostic_slots.clear();
            self.material_source_slots.clear();
            self.texture_users.clear();
            self.texture_physical_users.clear();
            self.install_material_states(material_states, &physical_textures);
            debug_assert_eq!(self.diagnostics.len(), diagnostics.len());
        }
        stats.geometries = self.geometries.len();
        stats.materials = self.materials.len();
        stats.textures = self.textures.len();
        stats.update_generation = next_generation;
        self.stats = stats;
        self.prepared_demand = demand;
        Ok(())
    }
}

struct MaterialRetention {
    builtin: Arc<SharedGpuResource<Builtins>>,
    textures: Vec<Arc<SharedGpuResource<Texture>>>,
    samplers: Vec<Arc<SharedGpuResource<super::auxiliary::StaticSampler>>>,
}

#[derive(Clone)]
pub(super) struct CpuMaterial {
    demand: cell_3d::display::ResourceDemand,
    uniform: MaterialUniform,
    sampler: Option<Sampler>,
    texture: Option<ResourceVersion>,
    maps: [Option<ResourceVersion>; 6],
    map_samplers: [Option<Sampler>; 6],
    blend: bool,
    transmission: bool,
    solid_transmission: bool,
    double_sided: bool,
    uv_sets: [Option<usize>; 7],
    diagnostic: Option<PreviewDiagnostic>,
}
impl CpuMaterial {
    fn new(
        version: Option<ResourceVersion>,
        document: Option<&MaterialAsset>,
        source: &dyn SceneRenderSource,
    ) -> Result<Self, StaticRenderError> {
        let mut result = Self {
            demand: source.resource_demand(),
            uniform: MaterialUniform {
                color: [1.; 4],
                params: [1., 0., 0., 0.],
                factors: [1.; 4],
                emission: [0., 0., 0., 1.],
                map_flags: [0; 4],
                coordinates: [TextureCoordinates::default(); 7],
                extension_factors: [0.04, 1., 0., 1.5],
                specular_f0: [0.04, 0.04, 0.04, 0.],
                specular_map_flags: [0; 4],
                coat_factors: [0., 0., 0.04, 1.],
                coat_tint: [1., 1., 1., 0.],
                transmission: [0., 0., 1., 0.],
                volume: [1., 1., 1., 0.],
                volume_log: [0.; 4],
            },
            sampler: None,
            texture: None,
            maps: [None; 6],
            map_samplers: [None; 6],
            blend: false,
            transmission: false,
            solid_transmission: false,
            double_sided: false,
            uv_sets: [None; 7],
            diagnostic: None,
        };
        let Some(document) = document else {
            return Ok(result);
        };
        document.validate()?;
        if let MaterialModel::Pbr { extensions, .. } = document.model {
            crate::material_layers::validate_extensions(&extensions)
                .map_err(StaticRenderError::Unsupported)?;
        }
        crate::anisotropy::validate_material(document).map_err(StaticRenderError::Unsupported)?;
        let matcap = matches!(document.model, MaterialModel::MatCap { .. });
        let color = match document.model {
            MaterialModel::Pbr {
                base_color,
                metallic,
                roughness,
                emissive,
                normal_scale,
                occlusion_strength,
                extensions,
            } => {
                let raw_ior = extensions.ior;
                let ior_zero = raw_ior == 0. || raw_ior > f64::from(f32::MAX);
                let ior_f0 = dielectric_f0(raw_ior);
                let has_color_map = result.demand.pbr_maps
                    && document
                        .textures
                        .iter()
                        .any(|b| b.usage == TextureUsage::SpecularColor);
                let f0_color = extensions.specular_color.map(|c| {
                    let product = ior_f0 * c;
                    if has_color_map {
                        product as f32
                    } else {
                        product.min(1.) as f32
                    }
                });
                result.uniform.extension_factors = [
                    ior_f0 as f32,
                    extensions.specular_weight as f32,
                    if ior_zero { 1. } else { 0. },
                    if ior_zero { 0. } else { raw_ior as f32 },
                ];
                result.uniform.specular_f0 = [f0_color[0], f0_color[1], f0_color[2], 0.];
                result.uniform.coat_factors = [
                    extensions.clearcoat.weight as f32,
                    extensions.clearcoat.roughness as f32,
                    dielectric_f0(extensions.clearcoat.ior) as f32,
                    if extensions.clearcoat.ior == 1. {
                        0.
                    } else {
                        1.
                    },
                ];
                result.uniform.params[1] = if extensions.anisotropy.strength > 0. {
                    extensions.anisotropy.rotation as f32
                } else {
                    0.
                };
                result.uniform.coat_tint = [
                    extensions.clearcoat.tint[0] as f32,
                    extensions.clearcoat.tint[1] as f32,
                    extensions.clearcoat.tint[2] as f32,
                    if extensions.anisotropy.strength == 0. {
                        0.
                    } else {
                        extensions.anisotropy.strength as f32
                    },
                ];
                result.uniform.transmission = [
                    extensions.transmission.factor as f32,
                    if extensions.transmission.profile
                        == cell_3d::asset::PbrTransmissionProfile::Solid
                    {
                        1.
                    } else {
                        0.
                    },
                    1.,
                    0.,
                ];
                result.uniform.volume = [
                    extensions.volume.attenuation_color[0] as f32,
                    extensions.volume.attenuation_color[1] as f32,
                    extensions.volume.attenuation_color[2] as f32,
                    0.,
                ];
                result.transmission = extensions.transmission.factor != 0.;
                result.solid_transmission = result.transmission
                    && extensions.transmission.profile
                        == cell_3d::asset::PbrTransmissionProfile::Solid;
                let distance = extensions.volume.attenuation_distance as f32;
                let mode = if !distance.is_finite() {
                    2.
                } else if !distance.is_normal() {
                    1.
                } else {
                    0.
                };
                result.uniform.transmission[2] = if mode == 0. { distance } else { 1. };
                result.uniform.transmission[3] = mode;
                let mut zero_mask = 0u32;
                for (index, color) in extensions.volume.attenuation_color.into_iter().enumerate() {
                    if color == 0. {
                        zero_mask |= 1 << index;
                    } else {
                        result.uniform.volume_log[index] = color.ln() as f32;
                    }
                }
                result.uniform.volume_log[3] = zero_mask as f32;
                if let Some(sheen) =
                    crate::sheen::record(&extensions).map_err(StaticRenderError::Unsupported)?
                {
                    result.uniform.specular_map_flags[2] = 1;
                    result.uniform.volume_log = sheen;
                }
                // Preserve the original neutral base model, including its colored
                // metallic diffuse coupling, until an extension changes that model.
                result.uniform.specular_f0[3] = if extensions.ior == 1.5
                    && extensions.specular_weight == 1.
                    && extensions.specular_color == [1.; 3]
                    && !document.textures.iter().any(|b| {
                        matches!(
                            b.usage,
                            TextureUsage::SpecularWeight | TextureUsage::SpecularColor
                        )
                    }) {
                    1.
                } else {
                    0.
                };
                if crate::subsurface::active(&extensions) {
                    crate::subsurface::author_cap(document).map_err(|_| StaticRenderError::Unsupported("subsurface scalar profile: opaque double-sided nonmetal without maps, emission, transmission or coat"))?;
                    let sigma = crate::subsurface::coefficients(&extensions).map_err(|_| {
                        StaticRenderError::Unsupported(
                            "subsurface mean free path outside [1e-6,1e6] world units",
                        )
                    })?;
                    result.uniform.specular_map_flags[2] = 2;
                    result.uniform.volume = [
                        1. / sigma[0],
                        1. / sigma[1],
                        1. / sigma[2],
                        extensions.subsurface.weight as f32,
                    ];
                    result.uniform.volume_log =
                        [0., 0., 0., extensions.subsurface.anisotropy as f32];
                }
                result.uniform.factors = [
                    metallic as f32,
                    roughness as f32,
                    normal_scale as f32,
                    occlusion_strength as f32,
                ];
                result.uniform.emission = [
                    emissive[0] as f32,
                    emissive[1] as f32,
                    emissive[2] as f32,
                    1.,
                ];
                result.diagnostic = Some(PreviewDiagnostic::PbrBaseColorOnly(version.unwrap()));
                base_color
            }
            MaterialModel::Unlit { color } => {
                result.uniform.emission[3] = 0.;
                color
            }
            MaterialModel::MatCap { tint } => {
                // MatCap is view-space normal shading and deliberately ignores scene lights.
                // The mode is carried in the alpha lane of `emission`; it keeps the existing
                // compact material bind group while making the distinction explicit in WGSL.
                result.uniform.emission = [0., 0., 0., 2.];
                tint
            }
        };
        result.uniform.color = color.map(|v| v as f32);
        result.double_sided = document.double_sided;
        match document.alpha {
            AlphaMode::Opaque => {}
            AlphaMode::Mask { cutoff } => {
                result.uniform.params[2] = cutoff as f32;
                result.uniform.params[3] = 1.;
            }
            AlphaMode::Blend => {
                result.uniform.params[3] = 2.;
                result.blend = true;
            }
        }
        if let Some(binding) = document.textures.iter().find(|t| {
            t.usage
                == if matcap {
                    TextureUsage::MatCap
                } else {
                    TextureUsage::BaseColor
                }
        }) {
            result.texture = Some(resolve(source, &binding.texture)?);
            result.sampler = Some(binding.sampler);
            // MatCap derives its sampling coordinates from the surface normal.
            if !matcap {
                result.uv_sets[0] = Some(binding.uv_set as usize);
            }
            result.uniform.coordinates[0] = TextureCoordinates::from_binding(binding)?;
        }
        for (index, usage) in [
            TextureUsage::MetallicRoughness,
            TextureUsage::Normal,
            TextureUsage::Occlusion,
            TextureUsage::Emissive,
            TextureUsage::SpecularWeight,
            TextureUsage::SpecularColor,
        ]
        .into_iter()
        .enumerate()
        {
            if let Some(binding) = document
                .textures
                .iter()
                .find(|binding| binding.usage == usage)
            {
                result.maps[index] = Some(resolve(source, &binding.texture)?);
                result.map_samplers[index] = Some(binding.sampler);
                if index < 4 {
                    result.uniform.map_flags[index] = 1;
                } else {
                    result.uniform.specular_map_flags[index - 4] = 1;
                }
                result.uv_sets[index + 1] = Some(binding.uv_set as usize);
                result.uniform.coordinates[index + 1] = TextureCoordinates::from_binding(binding)?;
            }
        }
        // Keep UV sets and coordinate validation for every declared binding even when no
        // payload is requested. Residency is a separate display choice.
        let demand = source.resource_demand();
        if let Some(binding) = document.textures.iter().find(|t| {
            t.usage
                == if matcap {
                    TextureUsage::MatCap
                } else {
                    TextureUsage::BaseColor
                }
        }) && !demand.needs_texture(document, binding.usage)
        {
            result.texture = None;
        }
        if !demand.pbr_maps {
            result.maps = [None; 6];
            result.uniform.map_flags = [0; 4];
            result.uniform.specular_map_flags[0] = 0;
            result.uniform.specular_map_flags[1] = 0;
        }
        if !result
            .uniform
            .color
            .iter()
            .chain(result.uniform.params.iter())
            .chain(result.uniform.factors.iter())
            .chain(result.uniform.emission.iter())
            .chain(result.uniform.extension_factors.iter())
            .chain(result.uniform.specular_f0.iter())
            .chain(result.uniform.coat_factors.iter())
            .chain(result.uniform.coat_tint.iter())
            .chain(result.uniform.transmission.iter())
            .chain(result.uniform.volume.iter())
            .chain(result.uniform.volume_log.iter())
            .all(|v| v.is_finite())
        {
            return Err(StaticRenderError::NonFinite);
        }
        Ok(result)
    }
    fn upload(
        &self,
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        samplers: &BTreeMap<PhysicalKey, Arc<SharedGpuResource<super::auxiliary::StaticSampler>>>,
        texture: &Texture,
        maps: [&Texture; 6],
        retained: MaterialRetention,
    ) -> Result<MaterialGpu, StaticRenderError> {
        let MaterialRetention {
            builtin,
            textures: retained_textures,
            samplers: retained_samplers,
        } = retained;
        let sampler = &samplers[&sampler_signature(self.sampler, texture.mips).0];
        let map_samplers: [_; 6] = std::array::from_fn(|index| {
            &samplers[&sampler_signature(self.map_samplers[index], maps[index].mips).0]
        });
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.three_d.material"),
            contents: bytemuck::bytes_of(&self.uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.three_d.material.bind-group"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&texture.view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler.0),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&maps[0].linear_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&map_samplers[0].0),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&maps[1].linear_view),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::Sampler(&map_samplers[1].0),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::TextureView(&maps[2].linear_view),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: wgpu::BindingResource::Sampler(&map_samplers[2].0),
                },
                wgpu::BindGroupEntry {
                    binding: 9,
                    resource: wgpu::BindingResource::TextureView(&maps[3].view),
                },
                wgpu::BindGroupEntry {
                    binding: 10,
                    resource: wgpu::BindingResource::Sampler(&map_samplers[3].0),
                },
                wgpu::BindGroupEntry {
                    binding: 11,
                    resource: wgpu::BindingResource::TextureView(&maps[4].linear_view),
                },
                wgpu::BindGroupEntry {
                    binding: 12,
                    resource: wgpu::BindingResource::Sampler(&map_samplers[4].0),
                },
                wgpu::BindGroupEntry {
                    binding: 13,
                    resource: wgpu::BindingResource::TextureView(&maps[5].view),
                },
                wgpu::BindGroupEntry {
                    binding: 14,
                    resource: wgpu::BindingResource::Sampler(&map_samplers[5].0),
                },
            ],
        });
        Ok(MaterialGpu {
            _uniform: uniform,
            bind_group,
            _builtin: builtin,
            _textures: retained_textures,
            _samplers: retained_samplers,
        })
    }
}

impl StaticSceneRenderer {
    fn prepare_material_cpu(
        &self,
        version: Option<ResourceVersion>,
        document: Option<&MaterialAsset>,
        source: &dyn SceneRenderSource,
    ) -> Result<CpuMaterial, StaticRenderError> {
        let (Some(version), Some(document)) = (version, document) else {
            return CpuMaterial::new(version, document, source);
        };
        let owner = self
            .preparation_cache
            .lock()
            .unwrap()
            .materials
            .get(&version)
            .filter(|entry| entry.owner.matches(version, document))
            .map(|entry| entry.owner.clone());
        let owner = owner.or_else(|| source.material_owner(version));
        let Some(owner) = owner else {
            // Preserve the exact borrowed-source path, including a single role resolution.
            self.preparation_work(|s| s.material_metadata_validations += 1);
            return CpuMaterial::new(Some(version), Some(document), source);
        };
        if !owner.matches(version, document) {
            return Err(StaticRenderError::Missing("material owner identity"));
        }
        // Resolve every declared supported role on every snapshot, even if demand omits its
        // payload. This is source qualification, separate from immutable descriptor proof.
        let base = if matches!(document.model, MaterialModel::MatCap { .. }) {
            TextureUsage::MatCap
        } else {
            TextureUsage::BaseColor
        };
        let usages = [
            base,
            TextureUsage::MetallicRoughness,
            TextureUsage::Normal,
            TextureUsage::Occlusion,
            TextureUsage::Emissive,
            TextureUsage::SpecularWeight,
            TextureUsage::SpecularColor,
        ];
        if document.textures.len() > usages.len() {
            // Preserve the canonical descriptor's fast resource-budget rejection before
            // scanning any unvalidated, externally supplied binding collection.
            self.preparation_work(|s| s.material_metadata_validations += 1);
            return CpuMaterial::new(Some(version), Some(document), source);
        }
        let mut versions = [None; 7];
        for (slot, usage) in usages.into_iter().enumerate() {
            versions[slot] = document
                .textures
                .iter()
                .find(|b| b.usage == usage)
                .map(|b| resolve(source, &b.texture))
                .transpose()?;
        }
        let demand = source.resource_demand();
        let mut cache = self.preparation_cache.lock().unwrap();
        if let Some(entry) = cache.materials.get(&version).filter(|e| {
            e.owner.matches(version, document) && e.demand == demand && e.versions == versions
        }) {
            let cpu = entry.cpu.clone();
            cache.stats.material_owner_hits += 1;
            return Ok(cpu);
        }
        drop(cache);
        self.preparation_work(|s| s.material_metadata_validations += 1);
        let cpu = CpuMaterial::new(Some(version), Some(document), source)?;
        self.preparation_cache.lock().unwrap().materials.insert(
            version,
            MaterialIdentity {
                owner,
                demand,
                versions,
                cpu: cpu.clone(),
                physical: None,
            },
        );
        Ok(cpu)
    }
    fn prepare_material_signature(
        &self,
        version: Option<ResourceVersion>,
        document: Option<&MaterialAsset>,
        cpu: &CpuMaterial,
        textures: [PhysicalKey; 7],
        samplers: [PhysicalKey; 7],
    ) -> PhysicalKey {
        let mut cache = self.preparation_cache.lock().unwrap();
        let entry = version
            .zip(document)
            .and_then(|(v, d)| cache.materials.get(&v).filter(|e| e.owner.matches(v, d)));
        let same_cpu = entry.is_some_and(|entry| {
            entry.cpu.demand == cpu.demand
                && entry.cpu.blend == cpu.blend
                && entry.cpu.double_sided == cpu.double_sided
                && bytemuck::bytes_of(&entry.cpu.uniform) == bytemuck::bytes_of(&cpu.uniform)
        });
        if same_cpu
            && let Some((old_textures, old_samplers, key)) = entry.and_then(|e| e.physical)
            && old_textures == textures
            && old_samplers == samplers
        {
            cache.stats.material_signature_hits += 1;
            return key;
        }
        cache.stats.material_signature_bytes += material_signature_bytes();
        let key = material_key(
            bytemuck::bytes_of(&cpu.uniform),
            textures,
            samplers,
            cpu.demand,
            cpu.blend,
            cpu.double_sided,
        );
        if same_cpu && let Some(entry) = version.and_then(|v| cache.materials.get_mut(&v)) {
            entry.physical = Some((textures, samplers, key));
        }
        key
    }
}

fn wrap(mode: WrapMode) -> wgpu::AddressMode {
    match mode {
        WrapMode::Repeat => wgpu::AddressMode::Repeat,
        WrapMode::ClampToEdge => wgpu::AddressMode::ClampToEdge,
        WrapMode::MirroredRepeat => wgpu::AddressMode::MirrorRepeat,
    }
}
fn filter(mode: FilterMode) -> wgpu::FilterMode {
    match mode {
        FilterMode::Nearest => wgpu::FilterMode::Nearest,
        FilterMode::Linear => wgpu::FilterMode::Linear,
    }
}
fn uniform_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    size: u64,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: wgpu::BufferSize::new(size),
        },
        count: None,
    }
}
fn decoded_max_joint(decoded: &DecodedPrimitive) -> Option<u16> {
    decoded
        .joints
        .as_ref()
        .and_then(|joints| joints.iter().flatten().copied().max())
}
fn validate_joint_context(
    model: &ModelAsset,
    max_joint: Option<u16>,
) -> Result<(), StaticRenderError> {
    if max_joint.is_some_and(|joint| {
        usize::from(joint)
            >= model
                .skinning
                .as_ref()
                .map_or(0, |skin| skin.skeleton.joints.len())
    }) {
        return Err(AssetError::Invalid("joint index in current model context").into());
    }
    Ok(())
}
fn upload_geometry(
    device: &wgpu::Device,
    decoded: &DecodedPrimitive,
    center: [f64; 3],
    bytes: u64,
) -> Geometry {
    let vertices: Vec<_> = decoded
        .positions
        .iter()
        .enumerate()
        .map(|(i, &position)| Vertex {
            position,
            normal: decoded.normals.as_ref().map_or([0.; 3], |v| v[i]),
            tangent: decoded.tangents.as_ref().map_or([0.; 4], |v| v[i]),
            color: decoded.colors.as_ref().map_or([1.; 4], |colors| colors[i]),
            uv: std::array::from_fn(|set| decoded.texcoords.get(set).map_or([0.; 2], |uv| uv[i])),
        })
        .collect();
    let skin_vertices: Vec<_> = decoded
        .positions
        .iter()
        .enumerate()
        .map(|(i, _)| {
            let joints = decoded.joints.as_ref().map_or([0; 4], |v| v[i]);
            let weights = decoded.weights.as_ref().map_or([1., 0., 0., 0.], |v| v[i]);
            SkinVertex {
                influences: std::array::from_fn(|lane| {
                    let joint = u32::from(joints[lane]);
                    let weight = (weights[lane].clamp(0., 1.) * 65535.).round() as u32;
                    joint | (weight << 16)
                }),
            }
        })
        .collect();
    Geometry {
        vertices: GeometryBuffer::whole(device.create_buffer_init(
            &wgpu::util::BufferInitDescriptor {
                label: Some("render.three_d.geometry.vertices"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            },
        )),
        skin_vertices: GeometryBuffer::whole(device.create_buffer_init(
            &wgpu::util::BufferInitDescriptor {
                label: Some("render.three_d.geometry.skin-vertices"),
                contents: bytemuck::cast_slice(&skin_vertices),
                usage: wgpu::BufferUsages::VERTEX,
            },
        )),
        indices: GeometryBuffer::whole(device.create_buffer_init(
            &wgpu::util::BufferInitDescriptor {
                label: Some("render.three_d.geometry.indices"),
                contents: bytemuck::cast_slice(&decoded.indices),
                usage: wgpu::BufferUsages::INDEX,
            },
        )),
        wire_indices: None,
        index_count: decoded.indices.len() as u32,
        uv_sets: decoded.texcoords.len(),
        center,
        max_joint_index: decoded_max_joint(decoded),
        bounds: Bounds {
            min: std::array::from_fn(|i| {
                decoded
                    .positions
                    .iter()
                    .map(|p| f64::from(p[i]))
                    .fold(f64::INFINITY, f64::min)
            }),
            max: std::array::from_fn(|i| {
                decoded
                    .positions
                    .iter()
                    .map(|p| f64::from(p[i]))
                    .fold(f64::NEG_INFINITY, f64::max)
            }),
        },
        bytes,
    }
}

fn upload_skin_palette(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    values: &[[[f32; 4]; 4]],
) -> SkinPalette {
    let matrices = std::array::from_fn(|index| values.get(index).copied().unwrap_or([[0.; 4]; 4]));
    let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("render.three_d.skin.palette"),
        contents: bytemuck::bytes_of(&SkinPaletteUniform { matrices }),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("render.three_d.skin.palette.binding"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }],
    });
    SkinPalette {
        _uniform: uniform,
        bind_group,
        allocation: None,
    }
}

fn upload_managed_skin_palette(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    values: &[[[f32; 4]; 4]],
    mut reservation: Reservation,
) -> Result<SkinPalette, StaticRenderError> {
    let mut palette = upload_skin_palette(device, layout, values);
    match reservation.try_commit() {
        Ok(lease) => palette.allocation = Some(lease),
        Err(error) => {
            drop(palette);
            return Err(error.into());
        }
    }
    Ok(palette)
}

pub(super) fn vertex_bytes() -> usize {
    std::mem::size_of::<Vertex>()
}
pub(super) fn skin_vertex_bytes() -> usize {
    std::mem::size_of::<SkinVertex>()
}

pub(super) struct StaticLayouts {
    pub view: wgpu::BindGroupLayout,
    pub material: wgpu::BindGroupLayout,
    pub hdr: wgpu::BindGroupLayout,
    pub skin: wgpu::BindGroupLayout,
    pub environment: wgpu::BindGroupLayout,
}
pub(super) fn create_layouts(device: &wgpu::Device) -> StaticLayouts {
    let view_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("render.three_d.camera.layout"),
        entries: &[
            uniform_entry(
                0,
                wgpu::ShaderStages::VERTEX_FRAGMENT,
                super::lighting::CAMERA_BYTES,
            ),
            super::studio_environment::layout_entries()[0],
            super::studio_environment::layout_entries()[1],
            super::studio_environment::layout_entries()[2],
        ],
    });
    let material_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("render.three_d.material.layout"),
        entries: &[
            uniform_entry(
                0,
                wgpu::ShaderStages::VERTEX_FRAGMENT,
                std::mem::size_of::<MaterialUniform>() as u64,
            ),
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 4,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 5,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 6,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 7,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 8,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 9,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 10,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 11,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 12,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 13,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 14,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });
    let hdr_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("render.three_d.hdr.layout"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        }],
    });
    let skin_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("render.three_d.skin.layout"),
        entries: &[uniform_entry(
            0,
            wgpu::ShaderStages::VERTEX,
            std::mem::size_of::<SkinPaletteUniform>() as u64,
        )],
    });
    StaticLayouts {
        view: view_layout,
        material: material_layout,
        hdr: hdr_layout,
        skin: skin_layout,
        environment: super::environment::layout(device),
    }
}
pub(super) struct Builtins {
    pub white: Texture,
    pub black_studio: super::studio_environment::StudioTextures,
    pub identity_skin: Arc<SkinPalette>,
}
pub(super) const BUILTIN_BYTES: u64 = 100 + std::mem::size_of::<SkinPaletteUniform>() as u64;
pub(super) fn create_builtins(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    skin_layout: &wgpu::BindGroupLayout,
) -> Builtins {
    let white = upload_texture(
        device,
        queue,
        &[DecodedTextureMip {
            width: 1,
            height: 1,
            pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(vec![255; 4]),
        }],
    );
    let identity = SkinPaletteUniform {
        matrices: std::array::from_fn(|index| {
            if index == 0 {
                [
                    [1., 0., 0., 0.],
                    [0., 1., 0., 0.],
                    [0., 0., 1., 0.],
                    [0., 0., 0., 1.],
                ]
            } else {
                [[0.; 4]; 4]
            }
        }),
    };
    let identity_uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("render.three_d.skin.identity"),
        contents: bytemuck::bytes_of(&identity),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let identity_skin = Arc::new(SkinPalette {
        allocation: None,
        bind_group: device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.three_d.skin.identity.binding"),
            layout: skin_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: identity_uniform.as_entire_binding(),
            }],
        }),
        _uniform: identity_uniform,
    });
    Builtins {
        white,
        identity_skin,
        black_studio: super::studio_environment::StudioTextures::new(device, queue, false),
    }
}

fn sampler_signature(sampler: Option<Sampler>, mips: u32) -> (PhysicalKey, Sampler, u32) {
    let sampler = sampler.unwrap_or(Sampler {
        wrap_u: WrapMode::Repeat,
        wrap_v: WrapMode::Repeat,
        min: FilterMode::Linear,
        mag: FilterMode::Linear,
        mip: None,
    });
    let wrap_key = |m| match m {
        WrapMode::Repeat => 0,
        WrapMode::ClampToEdge => 1,
        WrapMode::MirroredRepeat => 2,
    };
    let filter_key = |m| match m {
        FilterMode::Nearest => 0,
        FilterMode::Linear => 1,
    };
    let lod = if sampler.mip.is_some() { mips - 1 } else { 0 };
    let signature = wrap_key(sampler.wrap_u)
        | (wrap_key(sampler.wrap_v) << 2)
        | (filter_key(sampler.min) << 4)
        | (filter_key(sampler.mag) << 5)
        | (u64::from(matches!(sampler.mip, Some(FilterMode::Linear))) << 6)
        | (u64::from(lod) << 8);
    (super::auxiliary::key(11, signature), sampler, lod)
}
fn create_sampler(
    device: &wgpu::Device,
    sampler: Sampler,
    lod: u32,
) -> super::auxiliary::StaticSampler {
    super::auxiliary::StaticSampler(device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("render.three_d.shared-sampler"),
        address_mode_u: wrap(sampler.wrap_u),
        address_mode_v: wrap(sampler.wrap_v),
        min_filter: filter(sampler.min),
        mag_filter: filter(sampler.mag),
        mipmap_filter: match sampler.mip {
            Some(FilterMode::Linear) => wgpu::MipmapFilterMode::Linear,
            _ => wgpu::MipmapFilterMode::Nearest,
        },
        lod_max_clamp: lod as f32,
        ..Default::default()
    }))
}

impl StaticSceneRenderer {
    #[allow(clippy::too_many_arguments)]
    fn prepare_generated_geometry(
        &self,
        key: &cell_3d::projection::GeneratedGeometryKey,
        source_key: &GeometrySourceKey,
        source: &dyn SceneRenderSource,
        physical_geometry: &mut GeometryKeys,
        candidate_geometry: &mut BTreeMap<GeometrySourceKey, Arc<SharedGpuResource<Geometry>>>,
        counted_geometry: &mut BTreeSet<PhysicalKey>,
        new_geometry: &mut BTreeMap<GeometrySourceKey, (Arc<VerifiedPrimitive>, [f64; 3], u64)>,
        cpu_geometry: &mut BTreeMap<PhysicalKey, Arc<VerifiedPrimitive>>,
        decode_bytes: &mut u64,
        stats: &mut StaticSceneStats,
    ) -> Result<(), StaticRenderError> {
        if key.generator_version != cell_3d::parametric::PARAMETRIC_GENERATOR_VERSION {
            return Err(StaticRenderError::Unsupported(
                "parametric generator version",
            ));
        }
        // Presence in the newly authorized frozen source is required even on a GPU cache hit.
        let decoded = source
            .generated_primitive(key)
            .ok_or(StaticRenderError::Missing("generated primitive"))?;
        if decoded.fingerprint() != key.fingerprint {
            return Err(StaticRenderError::Missing("generated fingerprint"));
        }
        if decoded.generated_mesh().is_none_or(|(version, mesh)| {
            version != key.generator_version || mesh.fingerprint() != key.fingerprint
        }) {
            return Err(StaticRenderError::Missing("generated primitive proof"));
        }
        let physical = generated_geometry_key(key);
        physical_geometry.insert(source_key.clone(), physical);
        let cached = self
            .geometries
            .get(source_key)
            .filter(|g| g.key() == physical)
            .cloned()
            .or_else(|| self.geometry_pool.peek(physical));
        let bytes = if let Some(old) = cached {
            if self.geometries.contains_key(source_key) {
                stats.geometry_cache_hits += 1;
            }
            candidate_geometry.insert(source_key.clone(), old.clone());
            old.bytes
        } else {
            if cpu_geometry.insert(physical, decoded.clone()).is_none() {
                add_bytes(
                    decode_bytes,
                    decoded.retained_bytes(),
                    self.limits.max_decode_bytes,
                    "CPU generated resources",
                )?;
            }
            let bytes = (decoded.positions.len() as u64)
                .checked_mul(
                    (std::mem::size_of::<Vertex>() + std::mem::size_of::<SkinVertex>()) as u64,
                )
                .and_then(|v| v.checked_add(decoded.indices.len() as u64 * 4))
                .ok_or(StaticRenderError::Budget("generated geometry bytes"))?;
            let mut min = [f64::INFINITY; 3];
            let mut max = [f64::NEG_INFINITY; 3];
            for p in &decoded.positions {
                for axis in 0..3 {
                    min[axis] = min[axis].min(f64::from(p[axis]));
                    max[axis] = max[axis].max(f64::from(p[axis]));
                }
            }
            let center = std::array::from_fn(|i| min[i] * 0.5 + max[i] * 0.5);
            new_geometry.insert(source_key.clone(), (decoded, center, bytes));
            stats.geometry_cpu_cache_hits += 1;
            bytes
        };
        if bytes > self.device.limits().max_buffer_size {
            return Err(StaticRenderError::Budget("device generated buffer"));
        }
        if counted_geometry.insert(physical) {
            add_bytes(
                &mut stats.geometry_bytes,
                bytes,
                self.limits.max_geometry_bytes,
                "geometry bytes",
            )?;
        }
        // Generated geometry is a sub-budget of the existing frame/resource domain.
        let generated_bytes: u64 = candidate_geometry
            .iter()
            .filter(|(key, _)| matches!(key, GeometrySourceKey::Generated(_)))
            .map(|(_, v)| v.bytes)
            .sum::<u64>()
            + new_geometry
                .iter()
                .filter(|(key, _)| matches!(key, GeometrySourceKey::Generated(_)))
                .map(|(_, v)| v.2)
                .sum::<u64>();
        if generated_bytes > 128 * 1024 * 1024 {
            return Err(StaticRenderError::Budget("generated GPU residency"));
        }
        let candidate_bytes = new_geometry
            .iter()
            .filter(|(key, _)| matches!(key, GeometrySourceKey::Generated(_)))
            .map(|(_, value)| value.2)
            .sum::<u64>();
        if candidate_bytes > 64 * 1024 * 1024 {
            return Err(StaticRenderError::Budget(
                "generated candidate GPU residency",
            ));
        }
        let current_keys: BTreeSet<_> = candidate_geometry
            .values()
            .map(|value| value.key())
            .chain(
                new_geometry
                    .keys()
                    .filter_map(|key| physical_geometry.get(key).copied()),
            )
            .collect();
        let previous_extra = self
            .geometries
            .iter()
            .filter(|(key, value)| {
                matches!(key, GeometrySourceKey::Generated(_))
                    && !current_keys.contains(&value.key())
            })
            .map(|(_, value)| value.bytes)
            .sum::<u64>();
        if generated_bytes + previous_extra > 128 * 1024 * 1024 {
            return Err(StaticRenderError::Budget(
                "generated replacement GPU residency",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod sampler_tests {
    use super::*;

    fn sampler(wrap_u: WrapMode, wrap_v: WrapMode) -> Sampler {
        Sampler {
            wrap_u,
            wrap_v,
            min: FilterMode::Linear,
            mag: FilterMode::Linear,
            mip: Some(FilterMode::Linear),
        }
    }

    #[test]
    fn standard_gltf_address_modes_reach_distinct_gpu_sampler_keys() {
        assert_eq!(wrap(WrapMode::Repeat), wgpu::AddressMode::Repeat);
        assert_eq!(wrap(WrapMode::ClampToEdge), wgpu::AddressMode::ClampToEdge);
        assert_eq!(
            wrap(WrapMode::MirroredRepeat),
            wgpu::AddressMode::MirrorRepeat
        );

        let repeat = sampler_signature(Some(sampler(WrapMode::Repeat, WrapMode::Repeat)), 4);
        let clamp = sampler_signature(
            Some(sampler(WrapMode::ClampToEdge, WrapMode::ClampToEdge)),
            4,
        );
        let mirrored = sampler_signature(
            Some(sampler(WrapMode::MirroredRepeat, WrapMode::MirroredRepeat)),
            4,
        );
        assert_ne!(repeat.0, clamp.0);
        assert_ne!(repeat.0, mirrored.0);
        assert_ne!(clamp.0, mirrored.0);
    }
}

#[cfg(test)]
mod pbr_extension_tests {
    use super::*;
    struct Empty;
    impl SceneRenderSource for Empty {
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
            panic!("extension rejection must precede texture decode")
        }
        fn block(&self, _: &DataBlock) -> Option<&[u8]> {
            panic!("no payload reads")
        }
    }
    #[test]
    fn scalar_pbr_extensions_map_but_textures_require_authorized_sources() {
        use cell_id::{IdGeneratorExt, SequenceIdGenerator};
        let mut ids = SequenceIdGenerator::new(992131);
        let version = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let mut material = MaterialAsset {
            model: MaterialModel::Pbr {
                base_color: [1.; 4],
                metallic: 1.,
                roughness: 0.5,
                emissive: [0.; 3],
                normal_scale: 1.,
                occlusion_strength: 1.,
                extensions: Default::default(),
            },
            alpha: AlphaMode::Opaque,
            double_sided: false,
            textures: vec![],
        };
        for value in [
            cell_3d::asset::PbrExtensions {
                ior: 0.,
                ..Default::default()
            },
            cell_3d::asset::PbrExtensions {
                specular_weight: 0.,
                ..Default::default()
            },
            cell_3d::asset::PbrExtensions {
                specular_color: [2.; 3],
                ..Default::default()
            },
        ] {
            let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
                panic!()
            };
            *extensions = value;
            assert!(CpuMaterial::new(Some(version), Some(&material), &Empty).is_ok());
        }
        let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
            panic!()
        };
        *extensions = Default::default();
        assert!(CpuMaterial::new(Some(version), Some(&material), &Empty).is_ok());
        let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
            panic!()
        };
        extensions.transmission.factor = 0.5;
        assert!(CpuMaterial::new(Some(version), Some(&material), &Empty).is_ok());
        let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
            panic!()
        };
        *extensions = Default::default();
        extensions.clearcoat.roughness = 0.25;
        extensions.clearcoat.ior = 1.7;
        extensions.clearcoat.tint = [0.8, 0.7, 0.6];
        assert!(CpuMaterial::new(Some(version), Some(&material), &Empty).is_ok());
        let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
            panic!()
        };
        extensions.clearcoat.weight = 0.5;
        assert!(CpuMaterial::new(Some(version), Some(&material), &Empty).is_ok());
        let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
            panic!()
        };
        *extensions = Default::default();
        for (usage, color_space, channels) in [
            (
                TextureUsage::SpecularWeight,
                ColorSpace::Linear,
                TextureChannels::Alpha,
            ),
            (
                TextureUsage::SpecularColor,
                ColorSpace::Srgb,
                TextureChannels::Rgb,
            ),
        ] {
            material.textures = vec![TextureBinding {
                id: LocalId::new("specular").unwrap(),
                texture: AssetRef {
                    asset: ids.generate(),
                    revision: None,
                },
                usage,
                color_space,
                channels,
                uv_set: 0,
                transform: TextureTransform {
                    offset: [0.; 2],
                    scale: [1.; 2],
                    rotation: 0.,
                },
                sampler: Sampler {
                    wrap_u: WrapMode::Repeat,
                    wrap_v: WrapMode::Repeat,
                    min: FilterMode::Linear,
                    mag: FilterMode::Linear,
                    mip: None,
                },
            }];
            assert!(matches!(
                CpuMaterial::new(Some(version), Some(&material), &Empty),
                Err(StaticRenderError::Missing(_))
            ));
        }
    }
    #[test]
    fn raster_extension_uniform_offsets_defaults_and_finite_volume_limits() {
        let mut material = MaterialAsset {
            model: MaterialModel::Pbr {
                base_color: [1.; 4],
                metallic: 0.,
                roughness: 0.3,
                emissive: [0.; 3],
                normal_scale: 1.,
                occlusion_strength: 1.,
                extensions: Default::default(),
            },
            alpha: AlphaMode::Opaque,
            double_sided: true,
            textures: vec![],
        };
        let mut ids = cell_id::SystemIdGenerator;
        use cell_id::IdGeneratorExt;
        let version = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let neutral = CpuMaterial::new(Some(version), Some(&material), &Empty).unwrap();
        assert_eq!(neutral.uniform.specular_f0, [0.04, 0.04, 0.04, 1.]);
        for (distance, mode) in [(1., 0.), (f64::MIN_POSITIVE, 1.), (f64::MAX, 2.)] {
            let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
                panic!()
            };
            extensions.volume = cell_3d::asset::PbrVolume {
                attenuation_color: [0., f64::MIN_POSITIVE, 1.],
                attenuation_distance: distance,
            };
            let before = material.clone();
            let mapped = CpuMaterial::new(Some(version), Some(&material), &Empty).unwrap();
            assert_eq!(mapped.uniform.transmission[3], mode);
            assert_eq!(mapped.uniform.volume_log[3], 1.);
            assert!(
                mapped.uniform.volume_log[1].is_finite() && mapped.uniform.volume_log[1] < -700.
            );
            assert_eq!(mapped.uniform.volume_log[2], 0.);
            assert_eq!(material, before);
        }
        let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
            panic!()
        };
        extensions.ior = f64::MAX;
        extensions.specular_color = [f64::MAX; 3];
        let mapped = CpuMaterial::new(Some(version), Some(&material), &Empty).unwrap();
        assert_eq!(mapped.uniform.extension_factors[2], 1.);
        assert_eq!(mapped.uniform.extension_factors[3], 0.);
        assert_eq!(mapped.uniform.specular_f0[..3], [1.; 3]);
    }
    #[test]
    fn sheen_packing_keeps_raster_stride_and_dormant_values() {
        let mut material = MaterialAsset {
            model: MaterialModel::Pbr {
                base_color: [1.; 4],
                metallic: 0.,
                roughness: 0.5,
                emissive: [0.; 3],
                normal_scale: 1.,
                occlusion_strength: 1.,
                extensions: cell_3d::asset::PbrExtensions {
                    sheen: cell_3d::asset::PbrSheen {
                        weight: 0.5,
                        roughness: 0.25,
                        tint: [0.2, 0.4, 0.8],
                    },
                    ..Default::default()
                },
            },
            alpha: AlphaMode::Opaque,
            double_sided: false,
            textures: vec![],
        };
        use cell_id::IdGeneratorExt;
        let mut ids = cell_id::SequenceIdGenerator::new(6738291);
        let version = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let before = material.clone();
        let mapped = CpuMaterial::new(Some(version), Some(&material), &Empty).unwrap();
        assert_eq!(mapped.uniform.specular_map_flags[2], 1);
        assert_eq!(mapped.uniform.volume_log, [0.1, 0.2, 0.4, 0.25]);
        assert_eq!(std::mem::size_of::<MaterialUniform>(), 432);
        assert_eq!(material, before);
        let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
            panic!()
        };
        extensions.sheen.weight = 0.;
        extensions.sheen.roughness = 0.123456789012345;
        let dormant = CpuMaterial::new(Some(version), Some(&material), &Empty).unwrap();
        assert_eq!(dormant.uniform.specular_map_flags[2], 0);
        assert_eq!(dormant.uniform.volume_log, [0.; 4]);
    }

    #[test]
    fn subsurface_raster_tag_and_derived_lanes_are_atomic_and_mutually_exclusive() {
        use cell_id::{IdGeneratorExt, SequenceIdGenerator};
        let mut ids = SequenceIdGenerator::new(992132);
        let version = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let mut material = MaterialAsset {
            model: MaterialModel::Pbr {
                base_color: [0.8, 0.6, 0.3, 1.],
                metallic: 0.,
                roughness: 0.3,
                emissive: [0.; 3],
                normal_scale: 1.,
                occlusion_strength: 1.,
                extensions: cell_3d::asset::PbrExtensions {
                    subsurface: cell_3d::asset::PbrSubsurface {
                        weight: 0.5,
                        radius: [1., 2., 4.],
                        scale: 0.25,
                        anisotropy: 0.6,
                    },
                    ..Default::default()
                },
            },
            alpha: AlphaMode::Opaque,
            double_sided: true,
            textures: vec![],
        };
        let before = material.clone();
        let mapped = CpuMaterial::new(Some(version), Some(&material), &Empty).unwrap();
        assert_eq!(mapped.uniform.specular_map_flags[2], 2);
        assert_eq!(mapped.uniform.volume, [0.25, 0.5, 1., 0.5]);
        assert_eq!(mapped.uniform.volume_log[3], 0.6);
        assert!(!mapped.transmission);
        assert_eq!(material, before);
        let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
            panic!()
        };
        extensions.clearcoat.weight = 0.5;
        assert!(CpuMaterial::new(Some(version), Some(&material), &Empty).is_err());
    }

    #[test]
    fn new_closure_pairs_reject_in_raster_and_anisotropy_keeps_its_packed_lanes() {
        use cell_id::{IdGeneratorExt, SequenceIdGenerator};
        let mut ids = SequenceIdGenerator::new(998271);
        let version = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let mut material = MaterialAsset {
            model: MaterialModel::Pbr {
                base_color: [1.; 4],
                metallic: 1.,
                roughness: 0.35,
                emissive: [0.; 3],
                normal_scale: 1.,
                occlusion_strength: 1.,
                extensions: cell_3d::asset::PbrExtensions::default(),
            },
            alpha: AlphaMode::Opaque,
            double_sided: true,
            textures: vec![],
        };
        if let MaterialModel::Pbr { extensions, .. } = &mut material.model {
            extensions.anisotropy.strength = 0.75;
            extensions.anisotropy.rotation = -0.6;
        }
        let packed = CpuMaterial::new(Some(version), Some(&material), &Empty).unwrap();
        assert_eq!(std::mem::size_of::<MaterialUniform>(), 432);
        assert_eq!(packed.uniform.coat_tint[3], 0.75);
        assert_eq!(packed.uniform.params[1], -0.6);
        for (a, b) in [(0, 1), (0, 2), (1, 2)] {
            if let MaterialModel::Pbr { extensions, .. } = &mut material.model {
                *extensions = Default::default();
                for kind in [a, b] {
                    match kind {
                        0 => extensions.anisotropy.strength = 0.5,
                        1 => extensions.sheen.weight = 0.5,
                        _ => extensions.subsurface.weight = 0.5,
                    }
                }
            }
            let before = material.clone();
            let error = match CpuMaterial::new(Some(version), Some(&material), &Empty) {
                Err(StaticRenderError::Unsupported(message)) => message,
                _ => panic!("expected unsupported new closure composition"),
            };
            assert!(error.contains("cannot share one material"), "{error}");
            assert_eq!(material, before);
        }
    }
}
