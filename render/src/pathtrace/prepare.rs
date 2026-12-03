//! Bounded CPU validation, BLAS/TLAS construction and explicit GPU wire layouts.
use super::input::*;
use bytemuck::{Pod, Zeroable};
use cell_3d::asset::DecodedPrimitive;
use sha2::{Digest, Sha256};
use std::borrow::Borrow;

/// Digest domains for exact base GPU inputs, before transient material patches.
/// Every transport uses the environment proposal on the exact u24 selector grid.
pub const SUBSURFACE_PREPARED_INPUT_PROFILE: &str =
    "cell-pathtrace-material32-subsurface-homogeneous-random-walk-v1-env-u24-v1";
pub const SOLID_PREPARED_INPUT_PROFILE: &str =
    "cell-pathtrace-material32-solid-closed-ggx-radiance-absorption-v1-env-u24-v1";
pub const SHEEN_PREPARED_INPUT_PROFILE: &str =
    "cell-pathtrace-material32-microfiber-ltc-volume32-directional-layer-v1-env-u24-v1";
pub const PREPARED_INPUT_PROFILE: &str = "cell-pathtrace-material32-ior-specular-f90-unified-ms-horizon95-scalar-diffuse-node-loss-u24-mips-source-alpha-sah16-input-v3-env-u24-v1";
pub const THIN_PREPARED_INPUT_PROFILE: &str =
    "cell-pathtrace-material32-smooth-thin-flat-axis-finite-depth-u24-input-v1-env-u24-v1";
pub const ANISOTROPY_PREPARED_INPUT_PROFILE: &str =
    "cell-anisotropic-metal-directional-energy-v1-env-u24-v1";
/// Multiple independent surface closure families in one immutable scene.
pub const COMPOSITE_SURFACE_PREPARED_INPUT_PROFILE: &str =
    "cell-pathtrace-material32-composite-surface-anisotropy-sheen-v1-env-u24-v1";
/// Multiple closure families sharing the checked closed-medium transport.
pub const COMPOSITE_CLOSED_PREPARED_INPUT_PROFILE: &str =
    "cell-pathtrace-material32-composite-closed-anisotropy-sheen-subsurface-v1-env-u24-v1";
const MODEL_ANISOTROPY: u8 = 1;
const MODEL_SHEEN: u8 = 2;
const MODEL_SUBSURFACE: u8 = 4;
const MODEL_GLASS: u8 = 8;
const MODEL_COAT: u8 = 16;
/// Fixed rendering coefficients included in the texel binding and its budget.
pub const COAT_PREPARED_INPUT_PROFILE: &str = "cell-pathtrace-material32-smooth-coat-same-point-reciprocal-u24-ms-horizon95-source-alpha-sah16-input-v4-env-u24-v1";
pub const ROUGH_LAMBERT_PREPARED_INPUT_PROFILE: &str = "cell-pathtrace-material32-ss-ggx-coat-normalized-lambert-node-loss-eb-bounded-normal-r1-u24-input-v2-env-u24-v1";
pub const ROUGH_PBR_PREPARED_INPUT_PROFILE: &str = "cell-pathtrace-material32-ss-ggx-coat-reciprocal-joint-diffuse-correlated-base-exact-coat-pbr-u24-input-v5-env-u24-v1";
pub const LAYER_DIFFUSE_ENERGY_TEXELS: usize =
    super::bsdf_layer_diffuse_energy_data::ENERGY_TABLE.len();
pub const BSDF_ENERGY_TEXELS: usize = super::bsdf_energy_data::ENERGY_TABLE.len();
pub const COAT_FRESNEL_ENERGY_TEXELS: usize =
    super::bsdf_coat_fresnel_energy_data::ENERGY_TABLE.len();
pub const CORRELATED_BSDF_ENERGY_TEXELS: usize =
    super::bsdf_correlated_energy_data::ENERGY_TABLE.len();
#[cfg(test)]
mod abi_bytes_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod abi_gpu_tests;
#[cfg(test)]
mod anisotropy_tests;
mod bvh;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod bvh_gpu_tests;
mod environment;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod environment_gpu_tests;
mod lights;
pub use bvh::BvhBuildStatistics;
use bvh::build_bvh_with_stats;
mod input_digest;
mod interactive_mesh;
pub(super) use interactive_mesh::MeshRange;
#[cfg(test)]
mod input_validation_tests;
mod memory;
mod observation;
use observation::emit;
pub use observation::{PreparationEvent, PreparationPhase};
mod refit;
pub use refit::{
    InstanceRefitCandidate, InstanceRefitCandidateEstimate, InstanceRefitEstimate,
    InstanceRefitStatistics,
};
pub(super) mod interactive_textures;
#[cfg(test)]
mod material_layers_tests;
mod solid_planes;
mod solid_state;
#[cfg(test)]
mod source_identity_tests;
mod textures;
mod thin_capability;
#[cfg(test)]
mod thin_flat_geometry_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod thin_flat_surface_gpu_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod thin_optical_gpu_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod thin_ray_interval_tests;
mod thin_state;
#[cfg(test)]
mod work_item_tests;
pub use memory::{
    PreparationEstimate, estimate_preparation, estimate_preparation_preflight_bytes,
    estimate_preparation_with_cancel,
};

/// Shared borrowed static material check. No Source authority or resource reads.
pub(super) fn controlled_thin_material_inputs(
    material: &TraceMaterial,
) -> TraceResult<Option<(f32, f32)>> {
    thin_capability::ThinMaterialInputs::from_trace_material(material)
        .map(|v| v.map(|v| (v.factor(), v.eta())))
        .map_err(|e| format!("Unsupported pathtrace thin transmission: {e}; author value retained"))
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(super) struct GpuTriangle {
    pub positions: [[f32; 4]; 3],
    /// xyz are normals; normals[0].w is the original mesh-local raw triangle ordinal.
    /// Admitted raw counts stay below 2^24, so this integer is exact as f32.
    pub normals: [[f32; 4]; 3],
    pub tangents: [[f32; 4]; 3],
    pub uv01: [[f32; 4]; 3],
    pub uv23: [[f32; 4]; 3],
    pub colors: [[f32; 4]; 3],
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(super) struct GpuBvhNode {
    pub min: [f32; 4],
    pub max: [f32; 4],
    /// Internal: left,right,0,0. Leaf: 0,0,first,count. TLAS indexes instances; BLAS triangles.
    pub links: [u32; 4],
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(super) struct GpuInstance {
    /// Three ROWS of local-to-world, world-to-local, inverse-transpose normal matrices.
    pub world: [[f32; 4]; 3],
    pub inverse: [[f32; 4]; 3],
    pub normal: [[f32; 4]; 3],
    /// BLAS root, material index, negative determinant (0/1), original source instance.
    pub meta: [u32; 4],
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(super) struct GpuTextureBinding {
    /// offset in texels, width, height, UV set. Width zero means absent.
    pub image: [u32; 4],
    /// offset.xy, scale.xy
    pub transform: [f32; 4],
    /// cos(rotation), sin(rotation), consecutive mip count, generated near-unit normal certificate (0/1)
    pub rotation: [f32; 4],
    /// wrap_u, wrap_v; min (0/1); mag bit0, mip mode bits1..2 (0 none,1 nearest,2 linear)
    pub sampler: [u32; 4],
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(super) struct GpuMaterial {
    pub base_color: [f32; 4],
    pub emission: [f32; 4],
    /// metallic, perceptual roughness, normal scale, cutoff (-1 opaque, -2 stochastic Blend)
    pub factors: [f32; 4],
    /// double sided, thin profile, closed tag (0 surface/1 glass/2 SSS), anisotropy rotation f32 bits
    pub flags: [u32; 4],
    pub maps: [GpuTextureBinding; 4],
    /// Reserved zero, derived IOR F0, specular weight, IOR-zero mode (0/1).
    pub extension_factors: [f32; 4],
    /// Linear specular RGB; w is active transmission IOR, or -1 for microfiber sheen.
    pub specular_color: [f32; 4],
    pub specular_maps: [GpuTextureBinding; 2],
    /// Coating weight, roughness, raw IOR; w is anisotropy table offset only when emission.w>0.
    pub coat_factors: [f32; 4],
    /// Coat tint, solid sigma_a, tagged SSS sigma_t, or sheen weighted RGB + roughness.
    pub coat_tint: [f32; 4],
}
pub const MATERIAL_RECORDS: usize = 32;
pub const MATERIAL_BYTES: usize = 512;
const _: () = {
    assert!(std::mem::size_of::<GpuMaterial>() == MATERIAL_BYTES);
    assert!(std::mem::offset_of!(GpuMaterial, maps) == 64);
    assert!(std::mem::offset_of!(GpuMaterial, extension_factors) == 320);
    assert!(std::mem::offset_of!(GpuMaterial, specular_color) == 336);
    assert!(std::mem::offset_of!(GpuMaterial, specular_maps) == 352);
    assert!(std::mem::offset_of!(GpuMaterial, coat_factors) == 480);
    assert!(std::mem::offset_of!(GpuMaterial, coat_tint) == 496);
};
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(super) struct GpuLight {
    /// 0 point,1 directional,2 spot,3 rectangle,4 emissive triangle. Instance,triangle,CDF f32 bits.
    pub meta: [u32; 4],
    /// Position/corner/p0; w = optional range (0 unlimited).
    pub p0: [f32; 4],
    /// Direction / rectangle u / triangle p1; w = cos(inner) for spot.
    pub p1: [f32; 4],
    /// rectangle v / triangle p2; w = cos(outer) for spot.
    pub p2: [f32; 4],
    /// Linear radiance or point intensity; w = surface area (0 delta).
    pub emission: [f32; 4],
}
#[derive(Clone, Debug)]
pub struct PreparedScene {
    pub(super) name: String,
    pub(super) bvh_statistics: BvhBuildStatistics,
    pub(super) triangles: Vec<GpuTriangle>,
    pub(super) interactive_meshes: Vec<MeshRange>,
    reused_blas: usize,
    pub(super) nodes: Vec<GpuBvhNode>,
    pub(super) instances: Vec<GpuInstance>,
    /// Unexpanded local geometry bounds, in prepared instance order; CPU refit only.
    instance_local_bounds: Vec<Bounds>,
    pub(super) materials: Vec<GpuMaterial>,
    pub(super) lights: Vec<GpuLight>,
    /// Packed nodes, instances, materials and lights: one read-only storage binding.
    /// Retained typed arrays support CPU inspection; both copies count toward the budget.
    pub(super) records: Vec<[u32; 4]>,
    /// Node / instance / material / light starts, measured in 16-byte vec4 records.
    pub(super) record_offsets: [u32; 4],
    /// All texture pixels decoded to linear per binding usage. Environment stored at env_offset;
    /// its alpha holds normalized inclusive CDF with solid-angle luminance weights.
    /// Fixed BSDF coefficients follow the environment and count toward the same budget.
    pub(super) texels: Vec<[f32; 4]>,
    pub(super) tlas_root: u32,
    pub(super) env_offset: u32,
    pub(super) env_width: u32,
    pub(super) env_height: u32,
    pub(super) env_intensity: f32,
    pub(super) env_rotation: f32,
    pub(super) env_radiance_max: f32,
    /// Jointly normalized environment and light proposal power, not absolute f32 power.
    pub(super) light_power: [f32; 2],
    /// Unnormalized HDR solid-angle integral; CPU proposal recomputation only.
    environment_integral: f64,
    pub(super) origin: [f64; 3],
    pub(super) default_camera: TraceCamera,
    pub(super) bounds_min: [f32; 3],
    pub(super) bounds_max: [f32; 3],
    pub(super) diagnostics: Vec<String>,
    /// Private derived qualification; never author data or Source permission.
    thin_state: thin_state::PreparedThinState,
    /// Immutable derived transport fact; never supplied by a Host or author.
    has_coat: bool,
    /// Immutable checked closure presence; getters do not rescan author or GPU records.
    material_model_mask: u8,
    solid_state: solid_state::PreparedSolidState,
    pub(in crate::pathtrace) controlled_r1: Option<super::controlled_rough::PreparedR1State>,
}

fn packed_has_coat(m: &GpuMaterial) -> bool {
    m.flags[2] == 0 && m.specular_color[3] != -1. && m.coat_factors[0] > 0.
}

fn subsurface_material_cap(m: &TraceMaterial) -> TraceResult<()> {
    if !crate::subsurface::active(&m.extensions) {
        return Ok(());
    }
    crate::subsurface::extension_cap(&m.extensions)?;
    if m.metallic != 0.
        || m.emissive != [0.; 3]
        || m.normal_scale != 1.
        || m.base_color[3] != 1.
        || m.base_color[..3]
            .iter()
            .any(|v| !v.is_finite() || !(0. ..=1.).contains(v))
        || !m.double_sided
        || m.alpha_blend
        || m.alpha_cutoff.is_some()
        || m.texture_bindings().next().is_some()
    {
        return Err("Unsupported subsurface requires scalar opaque double-sided nonmetal, unit alpha/normal scale, no maps or emission".into());
    }
    Ok(())
}

impl PreparedScene {
    pub fn reused_blas(&self) -> usize {
        self.reused_blas
    }

    /// Internal fact only. Positive material remains Unsupported until full T2b.
    pub(in crate::pathtrace) fn has_solid(&self) -> bool {
        self.solid_state.has_solid()
    }
    pub(in crate::pathtrace) fn validate_solid_camera(
        &self,
        camera: TraceCamera,
    ) -> TraceResult<()> {
        self.solid_state.validate_camera(camera, self.origin)
    }
    pub(in crate::pathtrace) fn has_thin_transmission(&self) -> bool {
        self.thin_state.has_thin()
    }
    /// Derived from this prepared owner's checked packed material values.
    pub(in crate::pathtrace) fn has_clearcoat(&self) -> bool {
        self.has_coat
    }
    /// Cached checked presence of Anisotropy or Sheen; no Host-supplied switch.
    /// Pure subsurface uses the closed-medium path and does not enable surface lobes.
    pub(in crate::pathtrace) fn has_advanced_surface(&self) -> bool {
        self.material_model_mask & (MODEL_ANISOTROPY | MODEL_SHEEN) != 0
    }
    pub(in crate::pathtrace) fn has_rough_lambert(&self) -> bool {
        self.controlled_r1.is_none()
            && self.materials.iter().any(|m| {
                packed_has_coat(m)
                    && m.coat_factors[1] != 0.
                    && m.coat_factors[2] == 1.5
                    && m.factors[0] == 0.
                    && m.extension_factors[2] == 0.
            })
    }
    pub(in crate::pathtrace) fn has_rough_pbr(&self) -> bool {
        self.controlled_r1.is_none()
            && self.materials.iter().any(|m| {
                packed_has_coat(m)
                    && m.coat_factors[1] != 0.
                    && m.coat_factors[2] == 1.5
                    && (m.factors[0] != 0. || m.extension_factors[2] != 0.)
            })
    }
    fn bsdf_table_texels(&self) -> usize {
        BSDF_ENERGY_TEXELS
            + if self.has_rough_pbr() {
                CORRELATED_BSDF_ENERGY_TEXELS
                    + COAT_FRESNEL_ENERGY_TEXELS
                    + LAYER_DIFFUSE_ENERGY_TEXELS
            } else {
                0
            }
    }
    pub(super) fn bsdf_table_offset(&self, abi: super::TraceAbi) -> u32 {
        match abi {
            super::TraceAbi::Compact4 => (self.texels.len() - self.bsdf_table_texels()) as u32,
            super::TraceAbi::Extended8 => 0,
        }
    }
    /// Borrow existing canonical owners; ABI grouping introduces no CPU payload copy.
    pub(super) fn gpu_scene_bytes(&self, abi: super::TraceAbi, index: usize) -> &[u8] {
        let energy_start = self.texels.len() - self.bsdf_table_texels();
        match abi {
            super::TraceAbi::Compact4 => match index {
                0 => bytemuck::cast_slice(&self.triangles),
                1 => bytemuck::cast_slice(&self.records),
                2 => bytemuck::cast_slice(&self.texels),
                _ => panic!("invalid Compact4 scene buffer"),
            },
            super::TraceAbi::Extended8 => match index {
                0 => bytemuck::cast_slice(&self.triangles),
                1 => bytemuck::cast_slice(&self.nodes),
                2 => bytemuck::cast_slice(&self.instances),
                3 => bytemuck::cast_slice(&self.materials),
                4 => bytemuck::cast_slice(&self.lights),
                5 => bytemuck::cast_slice(&self.texels[..energy_start]),
                6 => bytemuck::cast_slice(&self.texels[energy_start..]),
                _ => panic!("invalid Extended8 scene buffer"),
            },
        }
    }

    /// Managed CPU layout bytes, including spare Vec/String capacity and both GPU record copies.
    /// Excludes allocator bookkeeping, stacks, source data and GPU residency.
    pub fn retained_cpu_bytes(&self) -> TraceResult<usize> {
        memory::retained_bytes(self)
    }
    /// Exact digest domain for this owner; neutral inputs retain their existing domain.
    pub fn input_profile(&self) -> &'static str {
        let new_models =
            self.material_model_mask & (MODEL_ANISOTROPY | MODEL_SHEEN | MODEL_SUBSURFACE);
        let composite = new_models.count_ones() > 1
            || (new_models != 0 && self.material_model_mask & (MODEL_GLASS | MODEL_COAT) != 0);
        if composite {
            if self.has_solid() {
                COMPOSITE_CLOSED_PREPARED_INPUT_PROFILE
            } else {
                COMPOSITE_SURFACE_PREPARED_INPUT_PROFILE
            }
        } else if new_models & MODEL_ANISOTROPY != 0 {
            ANISOTROPY_PREPARED_INPUT_PROFILE
        } else if new_models & MODEL_SHEEN != 0 {
            SHEEN_PREPARED_INPUT_PROFILE
        } else if new_models & MODEL_SUBSURFACE != 0 {
            SUBSURFACE_PREPARED_INPUT_PROFILE
        } else if self.has_solid() {
            SOLID_PREPARED_INPUT_PROFILE
        } else if self.controlled_r1.is_some() {
            "cell-controlled-normalview-r1-author-owner-v1-env-u24-v1"
        } else if self.has_rough_pbr() {
            ROUGH_PBR_PREPARED_INPUT_PROFILE
        } else if self.has_rough_lambert() {
            ROUGH_LAMBERT_PREPARED_INPUT_PROFILE
        } else if self.has_clearcoat() {
            COAT_PREPARED_INPUT_PROFILE
        } else if self.has_thin_transmission() {
            THIN_PREPARED_INPUT_PROFILE
        } else {
            PREPARED_INPUT_PROFILE
        }
    }
    /// Stream the exact uploaded base buffers and uniforms with stable little-endian
    /// encoding. No heap allocation, names, capacity, pointer identity or diagnostics.
    /// Camera/settings/SPP and later material patches are qualified separately by Host.
    pub fn render_input_digest(&self) -> [u8; 32] {
        input_digest::digest(self, None)
    }
    /// Derived owner fact only. A true result requires the opaque Recipe plan;
    /// it is not a Host supplied renderer qualification or resource permission.
    pub fn requires_controlled_recipe_plan(&self) -> bool {
        self.controlled_r1.is_some()
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    /// Potentially supported material normal bindings, not a count of filtered hits.
    pub fn normal_filter_binding_counts(&self) -> (usize, usize) {
        let mut supported = 0;
        let mut total = 0;
        for material in &self.materials {
            let normal = material.maps[2];
            if normal.image[1] > 0 {
                total += 1;
                if normal.rotation[3] == 1. && material.factors[2] == 1. {
                    supported += 1;
                }
            }
        }
        (supported, total)
    }
    pub fn diagnostics(&self) -> &[String] {
        &self.diagnostics
    }
    pub fn default_camera(&self) -> TraceCamera {
        self.default_camera
    }
    pub fn origin(&self) -> [f64; 3] {
        self.origin
    }
    /// Bounds in the same rebased coordinate system as tracing input cameras.
    pub fn bounds(&self) -> [[f32; 3]; 2] {
        [self.bounds_min, self.bounds_max]
    }
    pub fn bvh_statistics(&self) -> BvhBuildStatistics {
        self.bvh_statistics
    }
    pub fn triangle_count(&self) -> usize {
        self.triangles.len()
    }
    pub fn instance_count(&self) -> usize {
        self.instances.len()
    }
    /// Number of distinct geometry acceleration structures referenced by instances.
    pub fn blas_count(&self) -> usize {
        self.instances
            .iter()
            .map(|i| i.meta[0])
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    }
    /// Read-only local-to-world rows in the prepared scene's rebased coordinate space.
    pub fn instance_transform_relative_to_origin(&self, index: usize) -> Option<[[f32; 4]; 3]> {
        self.instances.get(index).map(|instance| instance.world)
    }
}

// 400k × the current 288-byte GpuTriangle fits the unchanged 128 MiB binding
// ceiling. CPU/record/texel/device admission still independently bounds each scene.
const MAX_TRIANGLES: usize = 400_000;
const MAX_INSTANCES: usize = 65_536;
pub(super) const MAX_TEXELS: usize = 8_388_608;
const MAX_LIGHTS: usize = 200_000;
const MAX_ANALYTIC_LIGHTS: usize = 256;
const MAX_STORAGE_BYTES: usize = 128 * 1024 * 1024;
pub(super) const MAX_CPU_BYTES: usize = 512 * 1024 * 1024;

#[cfg(test)]
#[path = "prepare/mesh_admission_tests.rs"]
mod mesh_admission_tests;

/// Keep forecast and packing on the same filtered-prefix + current-raw rule.
/// Different source triangles are never simplified or dropped to meet this limit.
fn admit_mesh_triangles(
    name: &str,
    positions: usize,
    indices: usize,
    previous_filtered: usize,
) -> TraceResult<usize> {
    if positions == 0 {
        return Err(format!("mesh {name} has no vertex positions"));
    }
    if indices == 0 {
        return Err(format!("mesh {name} has no triangle indices"));
    }
    if indices % 3 != 0 {
        return Err(format!(
            "mesh {name} index count {indices} is not divisible by 3"
        ));
    }
    let raw = indices / 3;
    let requested = previous_filtered
        .checked_add(raw)
        .ok_or_else(|| format!("mesh {name} triangle count overflow"))?;
    if requested > MAX_TRIANGLES {
        return Err(format!(
            "mesh {name} triangle admission: previous_filtered={previous_filtered}, this_raw={raw}, requested={requested}, limit={MAX_TRIANGLES}"
        ));
    }
    Ok(raw)
}

#[cfg(test)]
pub(in crate::pathtrace) fn estimate_controlled(
    qualification: &super::controlled_rough::R1SourceQualification<'_>,
) -> TraceResult<PreparationEstimate> {
    estimate_controlled_with_cancel(qualification, &|| false)
}
pub(in crate::pathtrace) fn estimate_controlled_with_cancel(
    qualification: &super::controlled_rough::R1SourceQualification<'_>,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<PreparationEstimate> {
    memory::estimate_preparation_with_qualification(
        qualification.scene(),
        cancelled,
        Some(qualification),
    )
}

pub fn prepare(scene: &TraceScene) -> TraceResult<PreparedScene> {
    prepare_with_cancel(scene, &|| false)
}

pub fn prepare_with_cancel(
    scene: &TraceScene,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<PreparedScene> {
    prepare_with_cancel_and_observer(scene, cancelled, None)
}

/// Observe synchronous CPU preparation without retaining the observer or changing
/// the prepared payload. Events contain no clocks; the Host owns their timing.
/// The observer must not panic or mutate preparation inputs or cancellation.
/// An error or cancellation leaves begun phases without a matching `End`.
pub fn prepare_with_cancel_and_observer(
    scene: &TraceScene,
    cancelled: &dyn Fn() -> bool,
    observer: Option<&dyn Fn(PreparationEvent)>,
) -> TraceResult<PreparedScene> {
    prepare_inner(scene, cancelled, None, observer, None, None)
}

pub(in crate::pathtrace) fn prepare_with_qualification(
    scene: &TraceScene,
    cancelled: &dyn Fn() -> bool,
    qualification: Option<&super::controlled_rough::R1SourceQualification<'_>>,
) -> TraceResult<PreparedScene> {
    if qualification.is_some_and(|owner| !owner.matches_scene(scene)) {
        return Err("Controlled rough preparation belongs to another source".into());
    }
    prepare_inner(scene, cancelled, qualification, None, None, None)
}

pub(super) fn derive_interactive_scene_textures(
    scene: &mut TraceScene<impl Sized>,
    max_edge: u32,
    bytes: usize,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<()> {
    interactive_textures::derive(scene, max_edge, bytes, cancelled).map(|_| ())
}

/// Prepare a transient authorized scene, reusing packed mesh-local BLAS from this device.
pub fn prepare_interactive(
    device: &crate::core::device_resources::DeviceResources,
    scene: &TraceScene<impl Borrow<DecodedPrimitive>>,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<PreparedScene> {
    prepare_interactive_with_fingerprints(device, scene, None, cancelled)
}

pub(super) fn prepare_interactive_with_fingerprints(
    device: &crate::core::device_resources::DeviceResources,
    scene: &TraceScene<impl Borrow<DecodedPrimitive>>,
    fingerprints: Option<&[[u8; 32]]>,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<PreparedScene> {
    let cache = device.shared(interactive_mesh::MeshCache::default);
    prepare_inner(scene, cancelled, None, None, Some(&cache), fingerprints)
}

fn prepare_inner(
    scene: &TraceScene<impl Borrow<DecodedPrimitive>>,
    cancelled: &dyn Fn() -> bool,
    qualification: Option<&super::controlled_rough::R1SourceQualification<'_>>,
    observer: Option<&dyn Fn(PreparationEvent)>,
    cache: Option<&interactive_mesh::MeshCache>,
    fingerprints: Option<&[[u8; 32]]>,
) -> TraceResult<PreparedScene> {
    emit(
        observer,
        PreparationEvent::Begin(PreparationPhase::Preparation),
    );
    use cell_3d::asset::{FilterMode, WrapMode};
    use std::collections::BTreeMap;
    let check = || {
        if cancelled() {
            Err("preparation cancelled".to_owned())
        } else {
            Ok(())
        }
    };
    check()?;
    let estimate =
        memory::estimate_checked_source(scene, cancelled, qualification, cache.is_some())?;
    check()?;
    if scene.instances.len() > MAX_INSTANCES
        || scene.materials.len() > 4096
        || scene.meshes.len() > 16384
    {
        return Err("scene object budget exceeded".into());
    }
    if scene.lights.len() > MAX_ANALYTIC_LIGHTS {
        return Err("analytic light count exceeds 256 (separate from emissive mesh lights)".into());
    }
    let camera = scene.default_camera;
    // Validate the same projection/pose/clip domain that encoding consumes.
    // A unit target only supplies a neutral aspect when the camera has none;
    // preparation does not choose or change the Host's actual output size.
    super::camera::frame(camera, 1, 1)
        .map_err(|reason| format!("invalid camera frame or field of view: {reason}"))?;
    let mut out = PreparedScene {
        name: scene.name.clone(),
        bvh_statistics: BvhBuildStatistics::default(),
        thin_state: thin_state::PreparedThinState::empty(),
        has_coat: false,
        material_model_mask: 0,
        solid_state: solid_state::PreparedSolidState::empty(),
        controlled_r1: qualification.map(|owner| owner.prepared_state()),
        triangles: memory::reserved(estimate.triangles)?,
        interactive_meshes: memory::reserved(if cache.is_some() {
            scene.meshes.len()
        } else {
            0
        })?,
        reused_blas: 0,
        nodes: memory::reserved(estimate.bvh_nodes)?,
        instances: memory::reserved(estimate.instances)?,
        instance_local_bounds: memory::reserved(estimate.instances)?,
        materials: memory::reserved(estimate.materials)?,
        lights: memory::reserved(estimate.lights)?,
        // Defer the packed copy until the forest's actual node count is known.
        // Its forecast space also covers old+compact typed nodes during copying.
        records: Vec::new(),
        record_offsets: [0; 4],
        texels: memory::reserved(estimate.texels)?,
        tlas_root: 0,
        env_offset: 0,
        env_width: 0,
        env_height: 0,
        env_intensity: scene.environment.intensity,
        env_rotation: scene.environment.rotation,
        env_radiance_max: 0.,
        light_power: [0.; 2],
        environment_integral: 0.,
        origin: [0.; 3],
        default_camera: camera,
        bounds_min: [0.; 3],
        bounds_max: [0.; 3],
        diagnostics: {
            let mut values = memory::reserved(scene.diagnostics.len() + 4)?;
            for value in &scene.diagnostics {
                check()?;
                values.push(value.clone());
            }
            values
        },
    };
    emit(
        observer,
        PreparationEvent::Begin(PreparationPhase::MaterialsTextures),
    );
    let mut texture_offsets = BTreeMap::<textures::TextureKey, textures::TextureLayout>::new();
    let wrap = |w| match w {
        WrapMode::Repeat => 0,
        WrapMode::ClampToEdge => 1,
        WrapMode::MirroredRepeat => 2,
    };
    for material in &scene.materials {
        check()?;
        if !material
            .base_color
            .iter()
            .all(|v| v.is_finite() && (0. ..=1.).contains(v))
            || ![material.metallic, material.roughness]
                .iter()
                .all(|v| v.is_finite() && (0. ..=1.).contains(v))
            || !material
                .emissive
                .iter()
                .all(|v| v.is_finite() && *v >= 0. && *v <= 1e8)
            || !material.normal_scale.is_finite()
            || material.normal_scale < 0.
            || (material.alpha_blend && material.alpha_cutoff.is_some())
            || material
                .alpha_cutoff
                .is_some_and(|v| !v.is_finite() || !(0. ..=1.).contains(&v))
        {
            return Err(format!("invalid PBR factors in {}", material.name));
        }
        super::material_input::anisotropy_material_cap(material)?;
        let (extension_factors, specular_color) = if qualification.is_some() {
            super::material_input::extension_records_with_qualification(
                &material.extensions,
                qualification,
            )?
        } else {
            super::material_input::extension_records(&material.extensions)?
        };
        let (coat_factors, coat_tint) = if qualification.is_some() {
            super::material_input::coat_records_with_qualification(
                &material.extensions,
                qualification,
            )?
        } else {
            super::material_input::coat_records(&material.extensions)?
        };
        let mut gpu = GpuMaterial {
            base_color: material.base_color,
            emission: v4(
                material.emissive,
                if material.extensions.anisotropy.strength == 0. {
                    0.
                } else {
                    material.extensions.anisotropy.strength as f32
                },
            ),
            factors: [
                material.metallic,
                material.roughness,
                material.normal_scale,
                if material.alpha_blend {
                    -2.
                } else {
                    material.alpha_cutoff.unwrap_or(-1.)
                },
            ],
            flags: [
                material.double_sided as u32,
                u32::from(controlled_thin_material_inputs(material)?.is_some()),
                0,
                if material.extensions.anisotropy.strength > 0. {
                    (material.extensions.anisotropy.rotation as f32).to_bits()
                } else {
                    0
                },
            ],
            maps: [GpuTextureBinding::zeroed(); 4],
            extension_factors,
            specular_color,
            specular_maps: [GpuTextureBinding::zeroed(); 2],
            coat_factors,
            coat_tint,
        };
        if let Some(sheen) = crate::sheen::record(&material.extensions).map_err(str::to_string)? {
            // Negative sentinel cannot alias any accepted transmission IOR.
            gpu.specular_color[3] = -1.;
            gpu.coat_tint = sheen;
        }
        if super::solid::active(&material.extensions) {
            super::solid::material_cap(material)?;
            gpu.flags[2] = 1;
            // Solid profile requires exact neutral coat author state. Its tagged
            // derived tail carries world-unit sigma_a, never another author record.
            gpu.coat_tint = v4(super::solid::absorption(&material.extensions)?, 0.);
        }
        if crate::subsurface::active(&material.extensions) {
            subsurface_material_cap(material)?;
            gpu.flags[2] = 2;
            gpu.coat_tint = v4(crate::subsurface::coefficients(&material.extensions)?, 0.);
            gpu.coat_factors = [
                material.extensions.subsurface.anisotropy as f32,
                material.extensions.subsurface.weight as f32,
                0.,
                0.,
            ];
            gpu.specular_color[3] = material.extensions.ior as f32;
        }
        for (usage, binding) in material.texture_bindings() {
            if binding.uv_set >= 4
                || !binding
                    .transform
                    .offset
                    .iter()
                    .chain(binding.transform.scale.iter())
                    .chain(std::iter::once(&binding.transform.rotation))
                    .all(|v| v.is_finite() && v.abs() < 1e8)
            {
                return Err("invalid texture transform or UV set".into());
            }
            let t = scene
                .textures
                .get(binding.texture)
                .ok_or("missing texture")?;
            let key = textures::key(binding, usage, t);
            let layout = if let Some(value) = texture_offsets.get(&key) {
                *value
            } else {
                let value = textures::append(t, key.1, key.2, &mut out.texels, &check)
                    .map_err(|error| format!("texture {}: {error}", binding.texture))?;
                texture_offsets.insert(key, value);
                value
            };
            let tr = binding.transform;
            let packed_binding = GpuTextureBinding {
                image: [
                    layout.offset,
                    layout.width,
                    layout.height,
                    binding.uv_set as u32,
                ],
                transform: [
                    tr.offset[0] as f32,
                    tr.offset[1] as f32,
                    tr.scale[0] as f32,
                    tr.scale[1] as f32,
                ],
                rotation: [
                    tr.rotation.cos() as f32,
                    tr.rotation.sin() as f32,
                    layout.levels as f32,
                    if usage == 2 && layout.normal_aa_certified {
                        1.
                    } else {
                        0.
                    },
                ],
                sampler: [
                    wrap(binding.sampler.wrap_u),
                    wrap(binding.sampler.wrap_v),
                    (binding.sampler.min == FilterMode::Linear) as u32,
                    (binding.sampler.mag == FilterMode::Linear) as u32
                        | match binding.sampler.mip {
                            None => 0,
                            Some(FilterMode::Nearest) => 2,
                            Some(FilterMode::Linear) => 4,
                        },
                ],
            };
            if usage < 4 {
                gpu.maps[usage] = packed_binding;
            } else {
                gpu.specular_maps[usage - 4] = packed_binding;
            }
        }
        out.materials.push(gpu);
    }
    emit(
        observer,
        PreparationEvent::End(PreparationPhase::MaterialsTextures),
    );
    emit(
        observer,
        PreparationEvent::Begin(PreparationPhase::GeometryPacking),
    );
    let mut mesh_ranges = memory::reserved(scene.meshes.len())?;
    let mut degenerate_triangles = 0usize;
    let mut tangent_fallback_triangles = 0usize;
    for (mesh_ordinal, mesh) in scene.meshes.iter().enumerate() {
        check()?;
        let g = mesh.geometry.borrow();
        let mut normal_uv = None;
        if g.tangents.is_none() {
            for instance in scene.instances.iter().filter(|i| i.mesh == mesh_ordinal) {
                check()?;
                let material = scene
                    .materials
                    .get(instance.material)
                    .ok_or("instance references missing material")?;
                if let Some(binding) = &material.maps[2] {
                    let uv = binding.uv_set as usize;
                    if normal_uv.is_some_and(|previous| previous != uv) {
                        return Err(
                            "mesh without authored tangents uses conflicting normal-map UV sets"
                                .into(),
                        );
                    }
                    if g.normals.is_none() {
                        return Err("normal mapping requires vertex normals".into());
                    }
                    if uv >= g.texcoords.len() {
                        return Err(format!("missing UV{uv} for {}", material.name));
                    }
                    normal_uv = Some(uv);
                }
            }
        }

        let start = out.triangles.len();
        let node_start = out.nodes.len();
        admit_mesh_triangles(&mesh.name, g.positions.len(), g.indices.len(), start)?;
        let key = cache
            .map(|_| {
                interactive_mesh::MeshCache::key(
                    g,
                    fingerprints.map(|values| values[mesh_ordinal]),
                    normal_uv,
                    &check,
                )
            })
            .transpose()?;
        let reusable = match (cache, key) {
            (Some(cache), Some(key)) => cache.append(key, &mut out, &check)?,
            _ => None,
        };
        let (root, bounds, skipped, fallback) = if let Some((bounds, skipped, fallback)) = reusable
        {
            out.reused_blas += 1;
            (node_start as u32, bounds, skipped, fallback)
        } else {
            let (root, _, bounds, skipped, fallback) = pack_mesh(
                mesh,
                normal_uv,
                &mut out.triangles,
                &mut out.nodes,
                &mut out.bvh_statistics,
                mesh_ordinal,
                observer,
                &check,
            )?;
            debug_assert_eq!(root as usize, node_start);
            (root, bounds, skipped, fallback)
        };
        if let (Some(cache), Some(key)) = (cache, key) {
            let range = MeshRange {
                key,
                triangles: start..out.triangles.len(),
                nodes: node_start..out.nodes.len(),
            };
            if reusable.is_none() {
                cache.save(&range, &out, (bounds, skipped, fallback), &check)?;
            }
            out.interactive_meshes.push(range);
        }
        degenerate_triangles += skipped;
        tangent_fallback_triangles += fallback;
        mesh_ranges.push((root, start, out.triangles.len(), bounds));
    }
    if degenerate_triangles != 0 {
        out.diagnostics.push(format!(
            "Filtered {degenerate_triangles} strictly zero-area triangles (repeated/collinear positions); finite nonzero triangles are retained. Source geometry is unchanged."
        ));
    }
    if tangent_fallback_triangles > 0 {
        out.diagnostics.push(format!("Derived normal-map tangents use a deterministic orthogonal frame for {tangent_fallback_triangles} triangles with degenerate UV derivatives; source geometry and normal maps are unchanged."));
    }
    // Choose the origin from the author scene, never from the observing camera.
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for instance in &scene.instances {
        check()?;
        let (_, _, _, b) = mesh_ranges
            .get(instance.mesh)
            .ok_or("instance references missing mesh")?;
        validate_matrix(instance.world)?;
        for p in b.corners() {
            let w = point64(instance.world, p);
            for k in 0..3 {
                min[k] = min[k].min(w[k]);
                max[k] = max[k].max(w[k]);
            }
        }
    }
    if scene.instances.is_empty() {
        min = [0.; 3];
        max = [0.; 3];
    }
    if fingerprints.is_none() || min.iter().chain(&max).any(|v| v.abs() > 1e8) {
        out.origin = std::array::from_fn(|i| (min[i] + max[i]) * 0.5);
    }
    if min.iter().chain(max.iter()).any(|x| !x.is_finite()) || (0..3).any(|i| max[i] - min[i] > 1e8)
    {
        return Err("scene extent exceeds precision budget".into());
    }
    out.bounds_min = std::array::from_fn(|i| (min[i] - out.origin[i]) as f32);
    out.bounds_max = std::array::from_fn(|i| (max[i] - out.origin[i]) as f32);
    for i in 0..3 {
        out.default_camera.position[i] = (camera.position[i] as f64 - out.origin[i]) as f32;
        out.default_camera.target[i] = (camera.target[i] as f64 - out.origin[i]) as f32;
    }
    let mut instances = memory::reserved(scene.instances.len())?;
    for (id, instance) in scene.instances.iter().enumerate() {
        check()?;
        let (root, _, _, b) = mesh_ranges[instance.mesh];
        let material = scene
            .materials
            .get(instance.material)
            .ok_or("instance references missing material")?;
        let g = scene.meshes[instance.mesh].geometry.borrow();
        for (role, binding) in material.texture_bindings() {
            if binding.uv_set as usize >= g.texcoords.len() {
                return Err(format!(
                    "missing UV{} for {}",
                    binding.uv_set, material.name
                ));
            }
            if role == 2 && g.normals.is_none() {
                return Err("normal mapping requires vertex normals".into());
            }
        }
        let (world, gpu) = pack_instance_transform(
            instance.world,
            out.origin,
            [root, instance.material as u32, 0, id as u32],
        )?;
        let mut bounds = Bounds::empty();
        for p in b.corners() {
            bounds.add(point(world, p));
        }
        instances.push((bounds, gpu));
    }
    emit(observer, PreparationEvent::Begin(PreparationPhase::Tlas));
    if !instances.is_empty() {
        out.tlas_root = build_bvh_with_stats(
            &mut out.nodes,
            &mut instances,
            0,
            0,
            &check,
            &mut out.bvh_statistics,
        )?;
    }
    emit(observer, PreparationEvent::End(PreparationPhase::Tlas));
    // Keep the declared 160-byte element allocation, rather than collect reusing
    // the 184-byte TLAS scratch allocation and hiding its original layout.
    out.instances.extend(instances.into_iter().map(|(_, v)| v));
    for instance in &out.instances {
        check()?;
        out.instance_local_bounds
            .push(mesh_ranges[scene.instances[instance.meta[3] as usize].mesh].3);
    }
    // Sorted instances preserve original membership in meta[3]. Qualify the same
    // packed geometry and effective transforms before publishing this owner.
    out.has_coat = out.materials.iter().any(packed_has_coat);
    out.material_model_mask = out.materials.iter().fold(0, |mask, m| {
        mask | if m.emission[3] > 0. {
            MODEL_ANISOTROPY
        } else {
            0
        } | if m.specular_color[3] == -1. {
            MODEL_SHEEN
        } else {
            0
        } | if m.flags[2] == 2 { MODEL_SUBSURFACE } else { 0 }
            | if m.flags[1] != 0 || m.flags[2] == 1 {
                MODEL_GLASS
            } else {
                0
            }
            | if packed_has_coat(m) { MODEL_COAT } else { 0 }
    });
    out.thin_state = thin_state::PreparedThinState::build_checked(
        scene,
        &out.triangles,
        &out.instances,
        &mesh_ranges,
        estimate.thin_state,
        &check,
    )?;
    out.solid_state = solid_state::PreparedSolidState::build(
        scene,
        &mesh_ranges,
        &out.triangles,
        &out.instances,
        &out.materials,
        &check,
    )?;
    if out.has_solid() && (out.has_thin_transmission() || out.has_clearcoat()) {
        return Err(
            "Unsupported closed medium cannot share the first-profile scene with Thin or Coat; author values retained".into(),
        );
    }
    solid_planes::tag_solid_coplanar_planes(scene, &mesh_ranges, &mut out.triangles, &check)?;
    emit(
        observer,
        PreparationEvent::End(PreparationPhase::GeometryPacking),
    );
    emit(
        observer,
        PreparationEvent::Begin(PreparationPhase::LightProposal),
    );
    for light in &scene.lights {
        check()?;
        out.lights.push(pack_light(light, out.origin)?);
    }
    // Emissive geometry is sampled explicitly and can also be hit by BSDF rays.
    for (instance_index, instance) in out.instances.iter().enumerate() {
        check()?;
        let source = &scene.instances[instance.meta[3] as usize];
        let material = &scene.materials[source.material];
        if material.emissive.iter().all(|v| *v == 0.) {
            continue;
        }
        let (_, start, end, _) = mesh_ranges[source.mesh];
        for tri_index in start..end {
            if tri_index % 1024 == 0 {
                check()?;
            }
            if out.lights.len() >= MAX_LIGHTS {
                return Err("emissive light budget exceeded".into());
            }
            let tri = &out.triangles[tri_index];
            let p = tri
                .positions
                .map(|p| point_rows(instance.world, [p[0], p[1], p[2]]));
            let area = 0.5 * len(cross(sub(p[1], p[0]), sub(p[2], p[0])));
            if !area.is_finite() || area <= 1e-16 {
                return Err("degenerate transformed emitter".into());
            }
            out.lights.push(GpuLight {
                meta: [
                    4,
                    instance_index as u32,
                    tri_index as u32,
                    material.double_sided as u32,
                ],
                p0: v4(p[0], 0.),
                p1: v4(p[1], 0.),
                p2: v4(p[2], 0.),
                emission: v4(material.emissive, area),
            });
        }
    }
    if out.lights.len() > MAX_LIGHTS {
        return Err("light budget exceeded".into());
    }
    let env_power = pack_environment(&scene.environment, &mut out, &check)?;
    out.environment_integral = env_power;
    lights::assign(&mut out, env_power, &check)?;
    check()?;
    emit(
        observer,
        PreparationEvent::End(PreparationPhase::LightProposal),
    );
    emit(
        observer,
        PreparationEvent::Begin(PreparationPhase::EnergyTables),
    );
    // Dynamic anisotropic moments belong to the existing texel owner in both
    // ABIs. Keep the historical fixed tables last so their old offset contract
    // and neutral bytes remain unchanged. Identical axes share one local table.
    let mut anisotropy_tables = BTreeMap::<(u32, u32), u32>::new();
    for (source, material) in scene.materials.iter().zip(&mut out.materials) {
        if source.extensions.anisotropy.strength == 0. {
            continue;
        }
        let key = (
            source.roughness.to_bits(),
            (source.extensions.anisotropy.strength as f32).to_bits(),
        );
        let offset = if let Some(offset) = anisotropy_tables.get(&key) {
            *offset
        } else {
            check()?;
            let values = super::anisotropy_energy::build(
                source.roughness,
                source.extensions.anisotropy.strength as f32,
                cancelled,
            )?;
            let offset = out.texels.len() as u32;
            out.texels.extend_from_slice(&values);
            anisotropy_tables.insert(key, offset);
            offset
        };
        material.coat_factors[3] = offset as f32;
    }
    out.texels
        .extend_from_slice(&super::bsdf_energy_data::ENERGY_TABLE);
    // Both ABIs borrow this canonical contiguous owner: historical table first,
    // correlated PBR-base table second, exact-Fresnel PBR-coat table third, joint diffuse integral fourth.
    // Non-PBR owners keep only the historical table.
    if out.has_rough_pbr() {
        out.texels
            .extend_from_slice(&super::bsdf_correlated_energy_data::ENERGY_TABLE);
        out.texels
            .extend_from_slice(&super::bsdf_coat_fresnel_energy_data::ENERGY_TABLE);
        out.texels
            .extend_from_slice(&super::bsdf_layer_diffuse_energy_data::ENERGY_TABLE);
    }
    emit(
        observer,
        PreparationEvent::End(PreparationPhase::EnergyTables),
    );
    emit(
        observer,
        PreparationEvent::Begin(PreparationPhase::WirePacking),
    );
    // The SAH forecast reserves a worst-case forest. Do not retain that spare
    // capacity in both wire copies. Packed records are still unallocated here:
    // old typed capacity + compact typed length <= two forecast node copies.
    // No caller observes this unpublished output, and cancellation drops both.
    debug_assert_eq!(out.records.capacity(), 0);
    if out.nodes.capacity() != out.nodes.len() {
        let mut compact = memory::reserved(out.nodes.len())?;
        for block in out.nodes.chunks(16_384) {
            check()?;
            compact.extend_from_slice(block);
        }
        out.nodes = compact;
    }
    let records_bytes = out.nodes.len() * std::mem::size_of::<GpuBvhNode>()
        + out.instances.len() * std::mem::size_of::<GpuInstance>()
        + out.materials.len() * std::mem::size_of::<GpuMaterial>()
        + out.lights.len() * std::mem::size_of::<GpuLight>();
    let triangle_bytes = out.triangles.len() * std::mem::size_of::<GpuTriangle>();
    let bytes = triangle_bytes + records_bytes * 2 + out.texels.len() * 16;
    if bytes > MAX_CPU_BYTES
        || records_bytes > MAX_STORAGE_BYTES
        || triangle_bytes > MAX_STORAGE_BYTES
        || out.texels.len() * 16 > MAX_STORAGE_BYTES
    {
        return Err("prepared scene exceeds CPU or 128 MiB storage binding budget".into());
    }
    out.records = memory::reserved(records_bytes / 16)?;
    for (kind, source) in [
        bytemuck::cast_slice::<GpuBvhNode, [u32; 4]>(&out.nodes),
        bytemuck::cast_slice::<GpuInstance, [u32; 4]>(&out.instances),
        bytemuck::cast_slice::<GpuMaterial, [u32; 4]>(&out.materials),
        bytemuck::cast_slice::<GpuLight, [u32; 4]>(&out.lights),
    ]
    .into_iter()
    .enumerate()
    {
        out.record_offsets[kind] = out.records.len() as u32;
        for block in source.chunks(16_384) {
            check()?;
            out.records.extend_from_slice(block);
        }
    }
    let (normal_supported, normal_total) = out.normal_filter_binding_counts();
    out.diagnostics.push(format!("Experimental normal-mip filter supports {normal_supported}/{normal_total} material normal bindings: generated near-unit positive-Z base, normalScale=1; primary mip minification only. Other bindings retain renormalization."));
    out.diagnostics
        .push("Primary texture filtering uses pixel ray differentials; secondary/shadow/emitter samples remain LOD0.".into());
    if out.retained_cpu_bytes()? > estimate.retained_bytes {
        return Err("prepared allocation exceeded its declared layout budget".into());
    }
    if qualification.is_some() {
        let expected_positions = [
            [[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.]],
            [[-1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]],
        ];
        let packed_ok = out
            .triangles
            .iter()
            .zip(expected_positions)
            .all(|(triangle, expected)| {
                triangle
                    .positions
                    .iter()
                    .zip(expected)
                    .all(|(actual, wanted)| actual[..3] == wanted)
                    && triangle
                        .normals
                        .iter()
                        .all(|normal| normal[..3] == [0., 0., 1.])
            });
        let controlled_index = scene.instances[0].material;
        if out.origin != [0.; 3]
            || out.materials.len() != scene.materials.len()
            || out.triangles.len() != 2
            || out.instances.len() != 1
            || !packed_ok
            || out.materials[controlled_index].coat_factors != [1., 1., 1.5, 0.]
            || out.materials[controlled_index].coat_tint != [0.; 4]
        {
            return Err("Controlled rough prepared payload mismatches source qualification".into());
        }
    }
    emit(
        observer,
        PreparationEvent::End(PreparationPhase::WirePacking),
    );
    emit(
        observer,
        PreparationEvent::End(PreparationPhase::Preparation),
    );
    Ok(out)
}

// The same packer produces static source-ordered records or a standalone mesh
// with zero-based node and triangle addresses for interactive reuse.
fn pack_mesh(
    mesh: &TraceMesh<impl Borrow<DecodedPrimitive>>,
    normal_uv: Option<usize>,
    triangles: &mut Vec<GpuTriangle>,
    nodes: &mut Vec<GpuBvhNode>,
    statistics: &mut BvhBuildStatistics,
    mesh_ordinal: usize,
    observer: Option<&dyn Fn(PreparationEvent)>,
    check: &dyn Fn() -> TraceResult<()>,
) -> TraceResult<(u32, usize, Bounds, usize, usize)> {
    let g = mesh.geometry.borrow();
    let n = g.positions.len();
    admit_mesh_triangles(&mesh.name, n, g.indices.len(), triangles.len())?;
    if g.joints.is_some() || g.weights.is_some() {
        return Err("skinned geometry requires an explicit frozen-pose bake".into());
    }
    if g.normals.as_ref().is_some_and(|v| v.len() != n)
        || g.tangents.as_ref().is_some_and(|v| v.len() != n)
        || g.colors.as_ref().is_some_and(|v| v.len() != n)
        || g.texcoords.len() > 4
        || g.texcoords.iter().any(|v| v.len() != n)
    {
        return Err("mesh attribute count mismatch".into());
    }
    if g.positions
        .iter()
        .flatten()
        .any(|v| !v.is_finite() || v.abs() > 1e8)
        || g.normals.iter().flatten().flatten().any(|v| !v.is_finite())
        || g.tangents
            .iter()
            .flatten()
            .flatten()
            .any(|v| !v.is_finite())
        || g.colors
            .iter()
            .flatten()
            .flatten()
            .any(|v| !v.is_finite() || !(0. ..=1.).contains(v))
        || g.texcoords
            .iter()
            .flatten()
            .flatten()
            .any(|v| !v.is_finite() || v.abs() > 1e8)
    {
        return Err("non-finite or out-of-range mesh attribute".into());
    }
    if g.tangents.as_ref().is_some_and(|values| {
        values
            .iter()
            .any(|t| len([t[0], t[1], t[2]]) < 1e-8 || (t[3].abs() - 1.).abs() > 1e-5)
    }) {
        return Err("invalid authored tangent basis".into());
    }
    let start = triangles.len();
    let mut tangent_fallback_triangles = 0;
    let mut items = memory::reserved(g.indices.len() / 3)?;
    let mut skipped_degenerate = 0usize;
    for (i, ix) in g.indices.as_chunks::<3>().0.iter().enumerate() {
        if i % 1024 == 0 {
            check()?;
        }
        if ix.iter().any(|x| *x as usize >= n) {
            return Err("triangle index outside vertex array".into());
        }
        let p = [
            g.positions[ix[0] as usize],
            g.positions[ix[1] as usize],
            g.positions[ix[2] as usize],
        ];
        // Quantized sources can contain repeated or exactly collinear positions. Those
        // triangles have no surface to trace, but do not invalidate the rest of a model.
        // Compute differences and cross product in f64, then normalize after scaling:
        // an arbitrary absolute area threshold would erase valid small geometry that an
        // instance transform can subsequently magnify.
        let Some(_) = geometric_normal(p) else {
            skipped_degenerate += 1;
            continue;
        };
        let mut bounds = Bounds::empty();
        for position in p {
            bounds.add(position);
        }
        // The builder only needs bounds and an immutable source address.
        // Keep full attributes in the borrowed geometry until final ordering.
        items.push((bounds, i as u32));
    }
    if items.is_empty() {
        return Err(format!(
            "mesh {} contains no traceable triangles after filtering {} zero-area triangles",
            mesh.name, skipped_degenerate
        ));
    }
    emit(
        observer,
        PreparationEvent::Begin(PreparationPhase::Blas { mesh_ordinal }),
    );
    let root = build_bvh_with_stats(nodes, &mut items, start as u32, 0, check, statistics)?;
    emit(
        observer,
        PreparationEvent::End(PreparationPhase::Blas { mesh_ordinal }),
    );
    let bounds = items.iter().fold(Bounds::empty(), |b, (v, _)| b.union(*v));
    for (ordered, (_, raw_ordinal)) in items.into_iter().enumerate() {
        if ordered % 1024 == 0 {
            check()?;
        }
        let ix = g.indices.as_chunks::<3>().0[raw_ordinal as usize];
        let p = ix.map(|index| g.positions[index as usize]);
        // Authored normals need no second face calculation. Missing normals
        // retain the exact original f64 face then f32 unit() path.
        let face = if g.normals.is_none() {
            geometric_normal(p).ok_or("traceable source triangle changed during preparation")?
        } else {
            [0.; 3]
        };
        let mut tri = GpuTriangle::zeroed();
        for j in 0..3 {
            let k = ix[j] as usize;
            tri.positions[j] = v4(p[j], 1.);
            let normal = g.normals.as_ref().map(|v| v[k]).unwrap_or(face);
            if len(normal) < 1e-8 {
                return Err("zero vertex normal".into());
            }
            tri.normals[j] = v4(unit(normal), 0.);
            tri.tangents[j] = g.tangents.as_ref().map(|v| v[k]).unwrap_or([0.; 4]);
            tri.colors[j] = g.colors.as_ref().map(|v| v[k]).unwrap_or([1.; 4]);
            for set in 0..g.texcoords.len() {
                let uv = g.texcoords[set][k];
                let dst = if set < 2 {
                    &mut tri.uv01[j]
                } else {
                    &mut tri.uv23[j]
                };
                dst[(set % 2) * 2] = uv[0];
                dst[(set % 2) * 2 + 1] = uv[1];
            }
        }
        if let Some(uv_set) = normal_uv {
            let uv = ix.map(|index| g.texcoords[uv_set][index as usize]);
            let normals =
                std::array::from_fn(|j| [tri.normals[j][0], tri.normals[j][1], tri.normals[j][2]]);
            let (tangents, fallback) = derive_triangle_tangents(p, uv, normals);
            tri.tangents = tangents;
            tangent_fallback_triangles += usize::from(fallback);
        }
        // Keep the source address before filtering/reordering. Gaps from
        // zero-area source primitives must not renumber Alpha random keys.
        tri.normals[0][3] = raw_ordinal as f32;
        triangles.push(tri);
    }
    Ok((
        root,
        start,
        bounds,
        skipped_degenerate,
        tangent_fallback_triangles,
    ))
}

#[derive(Clone, Copy, Debug)]
struct Bounds {
    min: [f32; 3],
    max: [f32; 3],
}
impl Bounds {
    fn empty() -> Self {
        Self {
            min: [f32::INFINITY; 3],
            max: [f32::NEG_INFINITY; 3],
        }
    }
    fn add(&mut self, p: [f32; 3]) {
        for (i, value) in p.into_iter().enumerate() {
            self.min[i] = self.min[i].min(value);
            self.max[i] = self.max[i].max(value);
        }
    }
    fn union(self, other: Self) -> Self {
        Self {
            min: std::array::from_fn(|axis| self.min[axis].min(other.min[axis])),
            max: std::array::from_fn(|axis| self.max[axis].max(other.max[axis])),
        }
    }
    fn corners(self) -> impl Iterator<Item = [f32; 3]> {
        (0..8).map(move |i| {
            std::array::from_fn(|a| {
                if i & (1 << a) == 0 {
                    self.min[a]
                } else {
                    self.max[a]
                }
            })
        })
    }
}
fn pack_environment(
    env: &TraceEnvironment,
    out: &mut PreparedScene,
    check: &dyn Fn() -> TraceResult<()>,
) -> TraceResult<f64> {
    environment::pack(env, out, check)
}

/// Preserve every representable soft edge. An explicitly equal raw angle pair
/// keeps its hard cone; a nonzero author penumbra must not silently become one.
pub(super) fn spot_cosines(inner: f32, outer: f32) -> TraceResult<[f32; 2]> {
    if !inner.is_finite()
        || !outer.is_finite()
        || inner < 0.
        || outer <= 0.
        || inner > outer
        || outer > std::f32::consts::FRAC_PI_2
    {
        return Err("invalid spotlight".into());
    }
    let cosines = [inner.cos(), outer.cos()];
    if inner < outer && cosines[0] <= cosines[1] {
        return Err(
            "Unsupported spotlight soft edge: distinct angles require distinct ordered f32 cosines; author angles retained".into(),
        );
    }
    Ok(cosines)
}

fn pack_light(light: &TraceLight, origin: [f64; 3]) -> TraceResult<GpuLight> {
    let position = |p: [f32; 3]| std::array::from_fn(|i| (p[i] as f64 - origin[i]) as f32);
    let range = |r: Option<f32>| -> TraceResult<f32> {
        match r {
            Some(v) if !v.is_finite() || v <= 0. => Err("invalid light range".into()),
            Some(v) => Ok(v),
            None => Ok(0.),
        }
    };
    let mut g = GpuLight::zeroed();
    match light {
        TraceLight::Point {
            position: p,
            intensity,
            range: r,
        } => {
            g.meta[0] = 0;
            g.p0 = v4(position(*p), range(*r)?);
            g.emission = v4(*intensity, 0.);
        }
        TraceLight::Directional {
            direction,
            radiance,
        } => {
            if len(*direction) < 1e-8 {
                return Err("zero light direction".into());
            }
            g.meta[0] = 1;
            g.p1 = v4(unit(*direction), 0.);
            g.emission = v4(*radiance, 0.);
        }
        TraceLight::Spot {
            position: p,
            direction,
            intensity,
            range: r,
            inner_angle,
            outer_angle,
        } => {
            if len(*direction) < 1e-8 {
                return Err("invalid spotlight".into());
            }
            let [inner_cos, outer_cos] = spot_cosines(*inner_angle, *outer_angle)?;
            g.meta[0] = 2;
            g.p0 = v4(position(*p), range(*r)?);
            g.p1 = v4(unit(*direction), inner_cos);
            g.p2[3] = outer_cos;
            g.emission = v4(*intensity, 0.);
        }
        TraceLight::Rectangle {
            corner,
            u,
            v,
            radiance,
        } => {
            let area = len(cross(*u, *v));
            if area <= 1e-10 {
                return Err("degenerate area light".into());
            }
            g.meta[0] = 3;
            g.p0 = v4(position(*corner), 0.);
            g.p1 = v4(*u, 0.);
            g.p2 = v4(*v, 0.);
            g.emission = v4(*radiance, area);
        }
    }
    if g.p0
        .iter()
        .chain(g.p1.iter())
        .chain(g.p2.iter())
        .chain(g.emission.iter())
        .any(|v| !v.is_finite())
        || g.emission[..3].iter().any(|v| *v < 0.)
    {
        return Err("non-finite light or negative intensity".into());
    }
    Ok(g)
}
pub(crate) fn v4(v: [f32; 3], w: f32) -> [f32; 4] {
    [v[0], v[1], v[2], w]
}
/// A local per-triangle UV derivative frame. Corner normals remain smooth;
/// triangle-local frames preserve mirrored UV seams without splitting source vertices.
fn derive_triangle_tangents(
    p: [[f32; 3]; 3],
    uv: [[f32; 2]; 3],
    normals: [[f32; 3]; 3],
) -> ([[f32; 4]; 3], bool) {
    let edge: [[f64; 3]; 2] = std::array::from_fn(|j| {
        std::array::from_fn(|k| f64::from(p[j + 1][k]) - f64::from(p[0][k]))
    });
    let duv: [[f64; 2]; 2] = std::array::from_fn(|j| {
        std::array::from_fn(|k| f64::from(uv[j + 1][k]) - f64::from(uv[0][k]))
    });
    let determinant = duv[0][0] * duv[1][1] - duv[0][1] * duv[1][0];
    let mut fallback = false;
    let result = normals.map(|normal| {
        let mut n = normal.map(f64::from);
        let normal_length = n.iter().map(|v| v * v).sum::<f64>().sqrt();
        for v in &mut n {
            *v /= normal_length;
        }
        let (t, b) = if determinant != 0. && determinant.is_finite() {
            (
                std::array::from_fn::<_, 3, _>(|k| {
                    (edge[0][k] * duv[1][1] - edge[1][k] * duv[0][1]) / determinant
                }),
                std::array::from_fn::<_, 3, _>(|k| {
                    (edge[1][k] * duv[0][0] - edge[0][k] * duv[1][0]) / determinant
                }),
            )
        } else {
            ([0.; 3], [0.; 3])
        };
        let raw_length = t.iter().map(|v| v * v).sum::<f64>().sqrt();
        let projection = (0..3).map(|k| t[k] * n[k]).sum::<f64>();
        let mut t = std::array::from_fn::<_, 3, _>(|k| t[k] - n[k] * projection);
        let length = t.iter().map(|v| v * v).sum::<f64>().sqrt();
        if length <= raw_length * 1e-12 || !length.is_finite() {
            fallback = true;
            let axis = if normal[0].abs() < 0.8 {
                [1., 0., 0.]
            } else {
                [0., 1., 0.]
            };
            let t = unit(cross(axis, normal));
            [t[0], t[1], t[2], 1.]
        } else {
            for v in &mut t {
                *v /= length;
            }
            let cross = [
                n[1] * t[2] - n[2] * t[1],
                n[2] * t[0] - n[0] * t[2],
                n[0] * t[1] - n[1] * t[0],
            ];
            let handedness = if (0..3).map(|k| cross[k] * b[k]).sum::<f64>() < 0. {
                -1.
            } else {
                1.
            };
            [t[0] as f32, t[1] as f32, t[2] as f32, handedness]
        }
    });
    (result, fallback)
}
pub(crate) fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}
pub(crate) fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub(crate) fn len(v: [f32; 3]) -> f32 {
    v.iter().map(|x| x * x).sum::<f32>().sqrt()
}
pub(crate) fn unit(v: [f32; 3]) -> [f32; 3] {
    let n = len(v);
    if n.is_infinite() && v.iter().all(|x| x.is_finite()) {
        // Finite f32 components can overflow their squared f32 length. Keep
        // the original arithmetic for ordinary inputs (and their exact bits),
        // using f64 only for this otherwise valid finite overflow case.
        let length = v.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>().sqrt();
        return v.map(|x| (f64::from(x) / length) as f32);
    }
    v.map(|x| x / n)
}
fn geometric_normal(p: [[f32; 3]; 3]) -> Option<[f32; 3]> {
    let a: [f64; 3] = std::array::from_fn(|i| p[1][i] as f64 - p[0][i] as f64);
    let b: [f64; 3] = std::array::from_fn(|i| p[2][i] as f64 - p[0][i] as f64);
    let cross = [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ];
    let scale = cross.iter().map(|v| v.abs()).fold(0.0f64, f64::max);
    if scale == 0. {
        return None;
    }
    // Positions were checked finite and bounded before this calculation.
    let scaled = cross.map(|v| v / scale);
    let length = scaled.iter().map(|v| v * v).sum::<f64>().sqrt();
    Some(scaled.map(|v| (v / length) as f32))
}
pub(crate) fn point64(m: Matrix4, p: [f32; 3]) -> [f64; 3] {
    std::array::from_fn(|r| {
        m[0][r] * p[0] as f64 + m[1][r] * p[1] as f64 + m[2][r] * p[2] as f64 + m[3][r]
    })
}
pub(crate) fn point(m: Matrix4, p: [f32; 3]) -> [f32; 3] {
    point64(m, p).map(|x| x as f32)
}
fn point_rows(m: [[f32; 4]; 3], p: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|r| m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2] + m[r][3])
}
fn pack_instance_transform(
    absolute: Matrix4,
    origin: [f64; 3],
    meta: [u32; 4],
) -> TraceResult<(Matrix4, GpuInstance)> {
    validate_matrix(absolute)?;
    let mut world = absolute;
    for (coordinate, origin) in world[3][..3].iter_mut().zip(origin) {
        *coordinate -= origin;
    }
    let (inverse, det) = inverse_affine(world)?;
    let normal = std::array::from_fn(|r| {
        [
            inverse[r][0] as f32,
            inverse[r][1] as f32,
            inverse[r][2] as f32,
            0.,
        ]
    });
    let gpu = GpuInstance {
        world: rows(world),
        inverse: rows(inverse),
        normal,
        meta: [meta[0], meta[1], (det < 0.) as u32, meta[3]],
    };
    if gpu
        .world
        .iter()
        .chain(gpu.inverse.iter())
        .chain(gpu.normal.iter())
        .flatten()
        .any(|v| !v.is_finite())
    {
        return Err("instance f32 transform overflow".into());
    }
    Ok((world, gpu))
}
fn rows(m: Matrix4) -> [[f32; 4]; 3] {
    std::array::from_fn(|r| std::array::from_fn(|c| m[c][r] as f32))
}
fn validate_matrix(m: Matrix4) -> TraceResult<()> {
    if m.iter().flatten().any(|x| !x.is_finite())
        || m[0][3] != 0.
        || m[1][3] != 0.
        || m[2][3] != 0.
        || m[3][3] != 1.
    {
        Err("invalid affine matrix".into())
    } else {
        Ok(())
    }
}
fn inverse_affine(m: Matrix4) -> TraceResult<(Matrix4, f64)> {
    let a = m[0][0];
    let b = m[1][0];
    let c = m[2][0];
    let d = m[0][1];
    let e = m[1][1];
    let f = m[2][1];
    let g = m[0][2];
    let h = m[1][2];
    let i = m[2][2];
    let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    if !det.is_finite() || det.abs() < 1e-15 {
        return Err(
            "singular instance or determinant below the first-version precision threshold".into(),
        );
    }
    let mut out = IDENTITY;
    let r = [
        [
            (e * i - f * h) / det,
            (c * h - b * i) / det,
            (b * f - c * e) / det,
        ],
        [
            (f * g - d * i) / det,
            (a * i - c * g) / det,
            (c * d - a * f) / det,
        ],
        [
            (d * h - e * g) / det,
            (b * g - a * h) / det,
            (a * e - b * d) / det,
        ],
    ];
    for y in 0..3 {
        for x in 0..3 {
            out[x][y] = r[y][x];
        }
        out[3][y] = -(0..3).map(|x| r[y][x] * m[3][x]).sum::<f64>();
    }
    Ok((out, det))
}

#[cfg(test)]
#[path = "prepare/derived_tangent_tests.rs"]
mod derived_tangent_tests;
