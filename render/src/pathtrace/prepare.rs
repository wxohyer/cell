//! Scene preparation: coordinate rebasing, compressed vertex/index packing, parallel per-mesh
//! SAH BLAS construction, dynamic TLAS construction, Skyline material texture atlas packing,
//! emissive light-tree construction, and HDR environment 2D CDF preparation.
use super::{
    atlas::{PackedAtlas, pack_material_atlas},
    bvh::{BvhPrimitive, GpuBvhNode, build_bvh},
    input::*,
    light_tree::{
        BuiltLightAcceleration, EnvironmentCdfData, GpuEmissiveTriangle, MAX_EMISSIVE_TRIANGLES,
        build_environment_cdf, build_light_tree, luminance, pack_analytic_lights,
    },
    material_input::validate_trace_material,
};
use crate::core::device_resources::DeviceResources;
use cell_3d::asset::{DecodedPrimitive, PbrTransmissionProfile};
use std::borrow::Borrow;
use std::mem::size_of;
use std::sync::Arc;

pub const MAX_CPU_BYTES: usize = 512 * 1024 * 1024;
pub const MAX_TEXELS: usize = 64 * 1024 * 1024;
pub const BSDF_ENERGY_TEXELS: usize = 0;
pub const GPU_INSTANCE_VEC4_STRIDE: usize = 12;
pub const GPU_VERTEX_VEC4_STRIDE: usize = 4;
pub const GPU_MATERIAL_VEC4_STRIDE: usize = 16;

/// Scene-level feature flags used to specialize the megakernel pipeline via WGSL `override`s.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TraceFeatureFlags {
    pub has_clearcoat: bool,
    pub has_sheen: bool,
    pub has_transmission: bool,
    pub has_volume: bool,
    pub has_subsurface: bool,
    pub has_anisotropy: bool,
    pub has_alpha: bool,
}

impl TraceFeatureFlags {
    pub fn bits(self) -> u8 {
        (u8::from(self.has_clearcoat))
            | (u8::from(self.has_sheen) << 1)
            | (u8::from(self.has_transmission) << 2)
            | (u8::from(self.has_volume) << 3)
            | (u8::from(self.has_subsurface) << 4)
            | (u8::from(self.has_anisotropy) << 5)
            | (u8::from(self.has_alpha) << 6)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct MeshBlasRecord {
    pub bvh_nodes: Vec<GpuBvhNode>,
    pub triangles: Vec<[u32; 4]>,
    pub vertices: Vec<[u32; 4]>,
    pub local_min: [f32; 3],
    pub local_max: [f32; 3],
}

#[derive(Clone, Debug)]
pub struct PreparedScene {
    pub(crate) origin: [f64; 3],
    pub(crate) bounds: [[f32; 3]; 2],
    pub(crate) default_camera: TraceCamera,
    pub(crate) features: TraceFeatureFlags,
    pub(crate) meshes: Arc<Vec<MeshBlasRecord>>,
    pub(crate) instance_meshes: Arc<Vec<(usize, usize)>>,
    pub(crate) materials_source: Arc<Vec<TraceMaterial>>,
    pub(crate) source_lights: Arc<Vec<TraceLight>>,

    /// Combined TLAS (`[0..tlas_node_count)`) + all mesh BLAS nodes (`[tlas_node_count..)`).
    pub(crate) bvh_nodes: Vec<GpuBvhNode>,
    pub(crate) tlas_node_count: u32,

    /// Combined `GpuInstance` (`[0..inst_vec4_end)`), `GpuTriangle` (`[tri_vec4_offset..vert_vec4_offset)`),
    /// and `GpuVertex` (`[vert_vec4_offset..)`) in a single `array<vec4<u32>>` stream.
    pub(crate) geo_stream: Arc<Vec<[u32; 4]>>,
    /// Dynamic prefix (`GpuInstance` records, `instance_count * 12` `vec4<u32>`).
    pub(crate) instance_records: Vec<[u32; 4]>,
    pub(crate) instance_count: u32,
    pub(crate) tri_vec4_offset: u32,
    #[allow(dead_code)]
    pub(crate) vert_vec4_offset: u32,

    /// Material + TextureInfo + AnalyticLight + EmissiveTriangle + LightTree stream (`array<vec4<u32>>`).
    pub(crate) mat_light_stream: Vec<[u32; 4]>,
    pub(crate) material_records: Vec<[u32; 4]>,
    pub(crate) tex_info_vec4_offset: u32,
    pub(crate) analytic_light_vec4_offset: u32,
    pub(crate) analytic_light_count: u32,
    pub(crate) analytic_light_weight: f32,
    pub(crate) emissive_tri_vec4_offset: u32,
    pub(crate) emissive_tri_count: u32,
    pub(crate) light_tree_vec4_offset: u32,
    pub(crate) light_tree_node_count: u32,
    pub(crate) emissive_total_power: f32,

    pub(crate) atlas: Arc<PackedAtlas>,
    #[allow(dead_code)]
    pub(crate) material_tex_slots: Arc<Vec<[i32; 13]>>,
    pub(crate) env_cdf: Arc<EnvironmentCdfData>,
    pub(crate) env_intensity: f32,
    pub(crate) env_rotation: f32,
    pub(crate) content_digest: [u8; 32],
}

#[derive(Clone, Debug)]
pub struct InstanceRefitCandidate {
    pub(crate) bounds: [[f32; 3]; 2],
    pub(crate) tlas_nodes: Vec<GpuBvhNode>,
    pub(crate) instance_records: Vec<[u32; 4]>,
    pub(crate) light_accel: BuiltLightAcceleration,
}

impl InstanceRefitCandidate {
    pub fn bounds(&self) -> [[f32; 3]; 2] {
        self.bounds
    }
}

impl PreparedScene {
    pub fn origin(&self) -> [f64; 3] {
        self.origin
    }

    pub fn bounds(&self) -> [[f32; 3]; 2] {
        self.bounds
    }

    pub fn default_camera(&self) -> TraceCamera {
        self.default_camera
    }

    pub fn features(&self) -> TraceFeatureFlags {
        self.features
    }

    pub fn instance_count(&self) -> usize {
        self.instance_count as usize
    }

    pub fn triangle_count(&self) -> usize {
        self.meshes.iter().map(|mesh| mesh.triangles.len()).sum()
    }

    pub fn blas_count(&self) -> usize {
        self.meshes.len()
    }

    pub fn material_count(&self) -> usize {
        self.materials_source.len()
    }

    pub fn content_digest(&self) -> [u8; 32] {
        self.content_digest
    }

    pub fn retained_cpu_bytes(&self) -> TraceResult<usize> {
        Ok(size_of::<Self>()
            + self.bvh_nodes.capacity() * size_of::<GpuBvhNode>()
            + self.geo_stream.capacity() * 16
            + self.instance_records.capacity() * 16
            + self.mat_light_stream.capacity() * 16
            + self.material_records.capacity() * 16
            + self.atlas.data.capacity()
            + self.atlas.infos.capacity() * size_of::<super::atlas::GpuTextureInfo>()
            + self.env_cdf.env_rgba32f.capacity() * 4
            + self.env_cdf.cdf_r32f.capacity() * 4)
    }

    /// Fast dynamic instance transform update (< 1 ms): rebuilds only instance matrices,
    /// TLAS nodes, and world-space emissive/analytic lights without touching BLAS or textures.
    pub fn prepare_instance_refit(
        base: &Self,
        worlds: &[Matrix4],
        _max_bytes: usize,
        cancelled: &dyn Fn() -> bool,
    ) -> TraceResult<InstanceRefitCandidate> {
        if worlds.len() != base.instance_meshes.len() {
            return Err("Instance refit count mismatch".into());
        }
        let rebasing = base.origin;
        let blas_offsets = compute_blas_offsets(&base.meshes, 0);
        let mesh_tri_vert = compute_mesh_stream_offsets(&base.meshes, base.tri_vec4_offset);

        let (tlas_nodes, instance_records, bounds, emissive_tris) = build_instances_and_tlas(
            &base.meshes,
            &base.instance_meshes,
            worlds,
            rebasing,
            &blas_offsets,
            &mesh_tri_vert,
            &base.materials_source,
            cancelled,
        )?;
        let scene_radius = scene_bounding_radius(bounds);
        let (analytic_lights, analytic_total_weight) =
            pack_analytic_lights(&base.source_lights, scene_radius)?;
        let (emissive_triangles, light_tree, emissive_total_power) =
            build_light_tree(emissive_tris, cancelled)?;

        Ok(InstanceRefitCandidate {
            bounds,
            tlas_nodes,
            instance_records,
            light_accel: BuiltLightAcceleration {
                analytic_lights,
                analytic_total_weight,
                emissive_triangles,
                light_tree,
                emissive_total_power,
            },
        })
    }
}

struct MeshPlan<'a> {
    meshes: Vec<(&'a DecodedPrimitive, u8)>,
    instances: Vec<(usize, usize)>,
}

// Keep the source slot for the first variant (also used for bounds). Only distinct
// generated tangent frames need additional packed geometry. Never clone the input.
fn mesh_plan<G: Borrow<DecodedPrimitive>>(scene: &TraceScene<G>) -> TraceResult<MeshPlan<'_>> {
    let mut meshes: Vec<_> = scene
        .meshes
        .iter()
        .map(|m| (m.geometry.borrow(), 0))
        .collect();
    let mut variants = vec![[None; 4]; meshes.len()];
    let mut instances = Vec::with_capacity(scene.instances.len());
    for inst in &scene.instances {
        let slots = variants
            .get_mut(inst.mesh)
            .ok_or("Trace instance mesh index out of bounds")?;
        let material = scene
            .materials
            .get(inst.material)
            .ok_or("Trace instance material index out of bounds")?;
        let geometry = meshes[inst.mesh].0;
        let uv = if geometry.tangents.is_some() {
            0
        } else {
            material.tangent_uv()
        };
        let first = slots.iter().all(Option::is_none);
        let slot = slots
            .get_mut(usize::from(uv))
            .ok_or("Texture UV set out of bounds")?;
        let index = *slot.get_or_insert_with(|| {
            if first {
                meshes[inst.mesh].1 = uv;
                inst.mesh
            } else {
                meshes.push((geometry, uv));
                meshes.len() - 1
            }
        });
        instances.push((index, inst.material));
    }
    Ok(MeshPlan { meshes, instances })
}

pub fn estimate_preparation_preflight_bytes<G: Borrow<DecodedPrimitive>>(
    scene: &TraceScene<G>,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<usize> {
    if cancelled() {
        return Err("Preparation preflight cancelled".into());
    }
    let mut tris = 0usize;
    let mut verts = 0usize;
    for (g, _) in mesh_plan(scene)?.meshes {
        // At most one extra vertex per shared index for the opposite UV orientation.
        let copies = if g.tangents.is_none() && !g.texcoords.is_empty() {
            g.positions.len().min(g.indices.len() / 2)
        } else {
            0
        };
        verts = verts
            .checked_add(g.positions.len())
            .and_then(|v| v.checked_add(copies))
            .ok_or("Vertex count overflow")?;
        tris = tris
            .checked_add(if g.indices.is_empty() {
                g.positions.len() / 3
            } else {
                g.indices.len() / 3
            })
            .ok_or("Triangle count overflow")?;
    }
    let bvh_est = (tris.saturating_mul(2) + scene.instances.len().saturating_mul(2) + 16)
        .checked_mul(size_of::<GpuBvhNode>())
        .ok_or("BVH estimate overflow")?;
    let geo_est = verts
        .checked_mul(GPU_VERTEX_VEC4_STRIDE * 16)
        .and_then(|v| v.checked_add(tris.checked_mul(16)?))
        .and_then(|v| {
            v.checked_add(
                scene
                    .instances
                    .len()
                    .checked_mul(GPU_INSTANCE_VEC4_STRIDE * 16)?,
            )
        })
        .ok_or("Geometry estimate overflow")?;
    let env_est = (scene.environment.width as usize)
        .checked_mul(scene.environment.height as usize)
        .and_then(|n| n.checked_mul(24))
        .ok_or("Environment estimate overflow")?;
    bvh_est
        .checked_add(geo_est)
        .and_then(|n| n.checked_add(env_est))
        .and_then(|n| n.checked_add(64 * 1024))
        .ok_or("Preparation preflight overflow".into())
}

pub fn prepare<G: Borrow<DecodedPrimitive> + Send + Sync>(
    scene: &TraceScene<G>,
) -> TraceResult<PreparedScene> {
    prepare_with_limits(scene, 4096, 256, &|| false)
}

pub fn prepare_for_device<G: Borrow<DecodedPrimitive> + Send + Sync>(
    domain: &DeviceResources,
    scene: &TraceScene<G>,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<PreparedScene> {
    let limits = domain.device().limits();
    prepare_with_limits(
        scene,
        limits.max_texture_dimension_2d.min(4096),
        limits.max_texture_array_layers.min(256),
        cancelled,
    )
}

pub fn prepare_with_cancel<G: Borrow<DecodedPrimitive> + Send + Sync>(
    scene: &TraceScene<G>,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<PreparedScene> {
    prepare_with_limits(scene, 4096, 256, cancelled)
}

pub fn prepare_with_limits<G: Borrow<DecodedPrimitive> + Send + Sync>(
    scene: &TraceScene<G>,
    max_tex_dim: u32,
    max_tex_layers: u32,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<PreparedScene> {
    if cancelled() {
        return Err("Scene preparation cancelled".into());
    }
    if scene.instances.is_empty() || scene.meshes.is_empty() {
        return Err("Trace scene requires at least one mesh and one instance".into());
    }
    if scene.materials.is_empty() {
        return Err("Trace scene requires at least one material".into());
    }
    for mat in &scene.materials {
        validate_trace_material(mat)?;
    }
    for inst in &scene.instances {
        if inst.world.iter().flatten().any(|v| !v.is_finite()) {
            return Err("Trace instance world matrix contains non-finite entries".into());
        }
    }

    let plan = mesh_plan(scene)?;
    let meshes = build_all_mesh_blas(&plan.meshes, cancelled)?;
    let instance_meshes = plan.instances;

    // Compute world bounds in f64 to derive a centered `origin` when coordinates are far from zero.
    let origin = compute_rebase_origin(&meshes, &scene.instances)?;

    // Rebase default camera and punctual/area lights by `origin`.
    let mut default_camera = scene.default_camera;
    for i in 0..3 {
        if origin[i] != 0.0 {
            default_camera.position[i] = (f64::from(default_camera.position[i]) - origin[i]) as f32;
            default_camera.target[i] = (f64::from(default_camera.target[i]) - origin[i]) as f32;
        }
    }
    let rebased_lights = rebase_lights(&scene.lights, origin)?;

    // Pack texture atlas + texture infos.
    let (atlas, material_tex_slots) = pack_material_atlas(
        &scene.textures,
        &scene.materials,
        max_tex_dim,
        max_tex_layers,
        cancelled,
    )?;

    // Pack materials and detect active shading features.
    let (material_records, features) = pack_materials(&scene.materials, &material_tex_slots);

    // Build static geometry suffix (all mesh triangles, then all mesh vertices).
    let inst_vec4_len = scene
        .instances
        .len()
        .checked_mul(GPU_INSTANCE_VEC4_STRIDE)
        .ok_or("Instance buffer size overflow")?;
    let tri_vec4_offset = u32::try_from(inst_vec4_len).map_err(|_| "Instance offset overflow")?;
    let mesh_tri_vert = compute_mesh_stream_offsets(&meshes, tri_vec4_offset);

    let total_tri_vec4: usize = meshes.iter().map(|m| m.triangles.len()).sum();
    let total_vert_vec4: usize = meshes.iter().map(|m| m.vertices.len()).sum();
    let vert_vec4_offset =
        u32::try_from(inst_vec4_len + total_tri_vec4).map_err(|_| "Vertex offset overflow")?;

    let worlds: Vec<Matrix4> = scene.instances.iter().map(|i| i.world).collect();

    // Build TLAS first with provisional `blas_root = 0`, then shift `blas_root` by `tlas.len()`.
    let zero_blas_offsets = compute_blas_offsets(&meshes, 0);
    let (tlas_nodes, mut instance_records, bounds, emissive_tris) = build_instances_and_tlas(
        &meshes,
        &instance_meshes,
        &worlds,
        origin,
        &zero_blas_offsets,
        &mesh_tri_vert,
        &scene.materials,
        cancelled,
    )?;

    let tlas_node_count = u32::try_from(tlas_nodes.len()).map_err(|_| "TLAS node overflow")?;
    patch_instance_blas_roots(&mut instance_records, tlas_node_count);

    // Combine TLAS + all mesh BLAS nodes.
    let total_blas_nodes: usize = meshes.iter().map(|m| m.bvh_nodes.len()).sum();
    let mut bvh_nodes = Vec::with_capacity(tlas_nodes.len() + total_blas_nodes);
    bvh_nodes.extend_from_slice(&tlas_nodes);
    for m in &meshes {
        let base = u32::try_from(bvh_nodes.len()).map_err(|_| "BVH node count overflow")?;
        for node in &m.bvh_nodes {
            let mut shifted = *node;
            if shifted.count == 0 {
                shifted.left_first += base;
            }
            bvh_nodes.push(shifted);
        }
    }

    // Combine instance records + mesh triangles + mesh vertices into `geo_stream`.
    let mut geo_stream = Vec::with_capacity(inst_vec4_len + total_tri_vec4 + total_vert_vec4);
    geo_stream.extend_from_slice(&instance_records);
    for m in &meshes {
        geo_stream.extend_from_slice(&m.triangles);
    }
    for m in &meshes {
        geo_stream.extend_from_slice(&m.vertices);
    }

    // Build lights + emissive LightTree + HDR environment CDF.
    let scene_radius = scene_bounding_radius(bounds);
    let (analytic_lights, analytic_light_weight) =
        pack_analytic_lights(&rebased_lights, scene_radius)?;
    let (emissive_triangles, light_tree, emissive_total_power) =
        build_light_tree(emissive_tris, cancelled)?;
    let env_cdf = build_environment_cdf(&scene.environment, max_tex_dim.max(4096), cancelled)?;

    let (
        mat_light_stream,
        tex_info_vec4_offset,
        analytic_light_vec4_offset,
        emissive_tri_vec4_offset,
        light_tree_vec4_offset,
    ) = assemble_mat_light_stream(
        &material_records,
        &atlas.infos,
        &analytic_lights,
        &emissive_triangles,
        &light_tree,
    );

    let content_digest = {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update((bvh_nodes.len() as u64).to_le_bytes());
        hasher.update((geo_stream.len() as u64).to_le_bytes());
        hasher.update((mat_light_stream.len() as u64).to_le_bytes());
        hasher.update(bytemuck::cast_slice(&instance_records));
        hasher.update(bytemuck::cast_slice(&material_records));
        hasher.update([features.bits()]);
        hasher.finalize().into()
    };

    Ok(PreparedScene {
        origin,
        bounds,
        default_camera,
        features,
        meshes: Arc::new(meshes),
        instance_meshes: Arc::new(instance_meshes),
        materials_source: Arc::new(scene.materials.clone()),
        source_lights: Arc::new(rebased_lights),
        bvh_nodes,
        tlas_node_count,
        geo_stream: Arc::new(geo_stream),
        instance_records,
        instance_count: scene.instances.len() as u32,
        tri_vec4_offset,
        vert_vec4_offset,
        mat_light_stream,
        material_records,
        tex_info_vec4_offset,
        analytic_light_vec4_offset,
        analytic_light_count: analytic_lights.len() as u32,
        analytic_light_weight,
        emissive_tri_vec4_offset,
        emissive_tri_count: emissive_triangles.len() as u32,
        light_tree_vec4_offset,
        light_tree_node_count: light_tree.len() as u32,
        emissive_total_power,
        atlas: Arc::new(atlas),
        material_tex_slots: Arc::new(material_tex_slots),
        env_cdf: Arc::new(env_cdf),
        env_intensity: scene.environment.intensity,
        env_rotation: scene.environment.rotation,
        content_digest,
    })
}

pub(crate) fn assemble_mat_light_stream(
    material_records: &[[u32; 4]],
    tex_infos: &[super::atlas::GpuTextureInfo],
    analytic_lights: &[super::light_tree::GpuAnalyticLight],
    emissive_tris: &[GpuEmissiveTriangle],
    light_tree: &[super::light_tree::GpuLightTreeNode],
) -> (Vec<[u32; 4]>, u32, u32, u32, u32) {
    let tex_vec4: &[[u32; 4]] = bytemuck::cast_slice(tex_infos);
    let ana_vec4: &[[u32; 4]] = bytemuck::cast_slice(analytic_lights);
    let emi_vec4: &[[u32; 4]] = bytemuck::cast_slice(emissive_tris);
    let tree_vec4: &[[u32; 4]] = bytemuck::cast_slice(light_tree);

    let mut out = Vec::with_capacity(
        material_records.len()
            + tex_vec4.len()
            + ana_vec4.len()
            + emi_vec4.len()
            + tree_vec4.len()
            + 1,
    );
    out.extend_from_slice(material_records);
    let tex_off = out.len() as u32;
    out.extend_from_slice(tex_vec4);
    let ana_off = out.len() as u32;
    out.extend_from_slice(ana_vec4);
    let emi_off = out.len() as u32;
    out.extend_from_slice(emi_vec4);
    let tree_off = out.len() as u32;
    out.extend_from_slice(tree_vec4);
    if out.is_empty() {
        out.push([0; 4]);
    }
    (out, tex_off, ana_off, emi_off, tree_off)
}

fn build_all_mesh_blas(
    meshes: &[(&DecodedPrimitive, u8)],
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<Vec<MeshBlasRecord>> {
    if cancelled() {
        return Err("Mesh BLAS preparation cancelled".into());
    }
    #[cfg(not(target_arch = "wasm32"))]
    if meshes.len() >= 4 {
        let threads = std::thread::available_parallelism()
            .map(|n| n.get().min(8))
            .unwrap_or(2)
            .min(meshes.len());
        if threads > 1 {
            let chunk_size = meshes.len().div_ceil(threads);
            let mut results: Vec<Option<TraceResult<Vec<MeshBlasRecord>>>> =
                (0..threads).map(|_| None).collect();
            std::thread::scope(|scope| {
                for (slot, mesh_chunk) in results.iter_mut().zip(meshes.chunks(chunk_size)) {
                    scope.spawn(move || {
                        let mut built = Vec::with_capacity(mesh_chunk.len());
                        for &(geometry, uv) in mesh_chunk {
                            match build_single_mesh(geometry, uv, &|| false) {
                                Ok(rec) => built.push(rec),
                                Err(err) => {
                                    *slot = Some(Err(err));
                                    return;
                                }
                            }
                        }
                        *slot = Some(Ok(built));
                    });
                }
            });
            if cancelled() {
                return Err("Mesh BLAS preparation cancelled".into());
            }
            let mut all = Vec::with_capacity(meshes.len());
            for part in results.into_iter().flatten() {
                all.extend(part?);
            }
            return Ok(all);
        }
    }

    let mut all = Vec::with_capacity(meshes.len());
    for &(geometry, uv) in meshes {
        all.push(build_single_mesh(geometry, uv, cancelled)?);
    }
    Ok(all)
}

fn oct_encode_snorm16x2(v: [f32; 3]) -> u32 {
    let l1 = v[0].abs() + v[1].abs() + v[2].abs();
    if l1 <= 1e-20 || !l1.is_finite() {
        return pack_snorm16x2(0.0, 0.0);
    }
    let mut ox = v[0] / l1;
    let mut oy = v[1] / l1;
    if v[2] < 0.0 {
        let tx = (1.0 - oy.abs()) * if ox >= 0.0 { 1.0 } else { -1.0 };
        let ty = (1.0 - ox.abs()) * if oy >= 0.0 { 1.0 } else { -1.0 };
        ox = tx;
        oy = ty;
    }
    pack_snorm16x2(ox, oy)
}

fn pack_snorm16x2(x: f32, y: f32) -> u32 {
    let qx = (x.clamp(-1.0, 1.0) * 32767.0).round() as i16;
    let qy = (y.clamp(-1.0, 1.0) * 32767.0).round() as i16;
    ((qx as u16) as u32) | (((qy as u16) as u32) << 16)
}

fn f32_to_f16_bits(val: f32) -> u16 {
    let bits = val.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let mant = bits & 0x007f_ffff;
    if exp == 255 {
        return sign | if mant != 0 { 0x7e00 } else { 0x7c00 };
    }
    let new_exp = exp - 127 + 15;
    if new_exp >= 31 {
        return sign | 0x7bff; // clamp finite overflow to max f16 (65504)
    }
    if new_exp <= 0 {
        if new_exp < -10 {
            return sign;
        }
        let m = (mant | 0x0080_0000) >> (1 - new_exp + 13);
        return sign | (m as u16);
    }
    sign | ((new_exp as u16) << 10) | ((mant >> 13) as u16)
}

fn pack_half2(a: f32, b: f32) -> u32 {
    (f32_to_f16_bits(a) as u32) | ((f32_to_f16_bits(b) as u32) << 16)
}

fn build_single_mesh(
    g: &DecodedPrimitive,
    tangent_uv: u8,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<MeshBlasRecord> {
    if g.positions.is_empty() {
        return Err("Mesh has zero vertices".into());
    }
    let vert_count = g.positions.len();
    let tri_count = if g.indices.is_empty() {
        if vert_count % 3 != 0 {
            return Err("Unindexed mesh vertex count is not a multiple of 3".into());
        }
        vert_count / 3
    } else {
        if g.indices.len() % 3 != 0 {
            return Err("Mesh index count is not a multiple of 3".into());
        }
        g.indices.len() / 3
    };
    if tri_count == 0 {
        return Err("Mesh has zero triangles".into());
    }

    if let Some(normals) = &g.normals
        && normals.len() != vert_count
    {
        return Err("Mesh normal count mismatch".into());
    }
    if let Some(tangents) = &g.tangents
        && tangents.len() != vert_count
    {
        return Err("Mesh tangent count mismatch".into());
    }
    if let Some(colors) = &g.colors
        && colors.len() != vert_count
    {
        return Err("Mesh color count mismatch".into());
    }
    for uv in &g.texcoords {
        if uv.len() != vert_count {
            return Err("Mesh texcoord count mismatch".into());
        }
    }

    // Normal and tangent generation both index source attributes before BVH packing.
    if g.indices.iter().any(|&i| i as usize >= vert_count) {
        return Err("Mesh triangle index out of bounds".into());
    }

    let mut local_min = [f32::INFINITY; 3];
    let mut local_max = [f32::NEG_INFINITY; 3];
    for p in &g.positions {
        if p.iter().any(|v| !v.is_finite()) {
            return Err("Mesh contains non-finite vertex position".into());
        }
        for k in 0..3 {
            local_min[k] = local_min[k].min(p[k]);
            local_max[k] = local_max[k].max(p[k]);
        }
    }

    // Generate smooth or face normals when absent, and Lengyel tangents when absent.
    let generated_normals = if g.normals.is_none() {
        Some(generate_vertex_normals(g, tri_count))
    } else {
        None
    };
    let normals = g
        .normals
        .as_deref()
        .unwrap_or_else(|| generated_normals.as_deref().unwrap());

    let generated;
    let (tangents, indices, copies) = if let Some(authored) = &g.tangents {
        (authored.as_slice(), g.indices.as_slice(), &[][..])
    } else {
        generated = generate_lengyel_tangents(g, normals, tangent_uv, tri_count);
        (
            generated.tangents.as_slice(),
            generated.indices.as_deref().unwrap_or(&g.indices),
            generated.copies.as_slice(),
        )
    };

    let mut vertices = Vec::with_capacity(tangents.len() * GPU_VERTEX_VEC4_STRIDE);
    let sources = (0..vert_count).chain(copies.iter().copied());
    for (packed, (v, &tan)) in sources.zip(tangents).enumerate() {
        if packed & 4095 == 0 && cancelled() {
            return Err("Mesh vertex packing cancelled".into());
        }
        let pos = g.positions[v];
        let nrm = normals[v];
        let uv0 = g.texcoords.first().map_or([0.0, 0.0], |set| set[v]);
        let uv1 = g.texcoords.get(1).map_or(uv0, |set| set[v]);
        let uv2 = g.texcoords.get(2).map_or(uv0, |set| set[v]);
        let uv3 = g.texcoords.get(3).map_or(uv0, |set| set[v]);
        let col = g.colors.as_ref().map_or([1.0, 1.0, 1.0, 1.0], |c| c[v]);

        let oct_n = oct_encode_snorm16x2(nrm);
        let oct_t = oct_encode_snorm16x2([tan[0], tan[1], tan[2]]);
        let t_sign = if tan[3] < 0.0 { -1.0f32 } else { 1.0f32 };

        vertices.push([pos[0].to_bits(), pos[1].to_bits(), pos[2].to_bits(), oct_n]);
        vertices.push([
            uv0[0].to_bits(),
            uv0[1].to_bits(),
            uv1[0].to_bits(),
            uv1[1].to_bits(),
        ]);
        vertices.push([
            uv2[0].to_bits(),
            uv2[1].to_bits(),
            uv3[0].to_bits(),
            uv3[1].to_bits(),
        ]);
        vertices.push([
            oct_t,
            t_sign.to_bits(),
            pack_half2(col[0], col[1]),
            pack_half2(col[2], col[3]),
        ]);
    }

    let mut raw_tris = Vec::with_capacity(tri_count);
    let mut bvh_prims = Vec::with_capacity(tri_count);
    for t in 0..tri_count {
        let (i0, i1, i2) = if g.indices.is_empty() {
            ((t * 3) as u32, (t * 3 + 1) as u32, (t * 3 + 2) as u32)
        } else {
            (g.indices[t * 3], g.indices[t * 3 + 1], g.indices[t * 3 + 2])
        };
        let p0 = g.positions[i0 as usize];
        let p1 = g.positions[i1 as usize];
        let p2 = g.positions[i2 as usize];
        let aabb_min = std::array::from_fn(|k| p0[k].min(p1[k]).min(p2[k]));
        let aabb_max = std::array::from_fn(|k| p0[k].max(p1[k]).max(p2[k]));
        let centroid = std::array::from_fn(|k| (p0[k] + p1[k] + p2[k]) * (1.0 / 3.0));
        let flags = u32::from(g.normals.is_none()); // bit 0: use flat geometric normal
        let corners = if indices.is_empty() {
            [i0, i1, i2]
        } else {
            [indices[3 * t], indices[3 * t + 1], indices[3 * t + 2]]
        };
        raw_tris.push([corners[0], corners[1], corners[2], flags]);
        bvh_prims.push(BvhPrimitive {
            index: t as u32,
            aabb_min,
            aabb_max,
            centroid,
        });
    }

    let built = build_bvh(bvh_prims, 4, cancelled)?;
    let triangles = built
        .order
        .into_iter()
        .map(|orig| raw_tris[orig as usize])
        .collect();

    Ok(MeshBlasRecord {
        bvh_nodes: built.nodes,
        triangles,
        vertices,
        local_min,
        local_max,
    })
}

fn generate_vertex_normals(g: &DecodedPrimitive, tri_count: usize) -> Vec<[f32; 3]> {
    let mut normals = vec![[0.0f32; 3]; g.positions.len()];
    for t in 0..tri_count {
        let (i0, i1, i2) = if g.indices.is_empty() {
            (t * 3, t * 3 + 1, t * 3 + 2)
        } else {
            (
                g.indices[t * 3] as usize,
                g.indices[t * 3 + 1] as usize,
                g.indices[t * 3 + 2] as usize,
            )
        };
        let p0 = g.positions[i0];
        let p1 = g.positions[i1];
        let p2 = g.positions[i2];
        let e1 = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
        let e2 = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
        let n = [
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        ];
        for idx in [i0, i1, i2] {
            normals[idx][0] += n[0];
            normals[idx][1] += n[1];
            normals[idx][2] += n[2];
        }
    }
    for n in &mut normals {
        let len2 = n[0] * n[0] + n[1] * n[1] + n[2] * n[2];
        if len2 > 1e-20 {
            let inv = len2.sqrt().recip();
            *n = [n[0] * inv, n[1] * inv, n[2] * inv];
        } else {
            *n = [0.0, 1.0, 0.0];
        }
    }
    normals
}

#[derive(Default)]
struct GeneratedTangents {
    tangents: Vec<[f32; 4]>,
    // Only allocate a replacement index stream if a shared vertex needs both orientations.
    indices: Option<Vec<u32>>,
    copies: Vec<usize>,
}

fn generate_lengyel_tangents(
    g: &DecodedPrimitive,
    normals: &[[f32; 3]],
    uv_set: u8,
    tri_count: usize,
) -> GeneratedTangents {
    let n_verts = g.positions.len();
    let Some(uvs) = g
        .texcoords
        .get(uv_set as usize)
        .or_else(|| g.texcoords.first())
    else {
        return GeneratedTangents {
            tangents: normals.iter().map(|&n| orthonormal_tangent(n)).collect(),
            ..Default::default()
        };
    };
    let mut generated = GeneratedTangents::default();
    let mut orientation = vec![(0i8, None::<u32>); if g.indices.is_empty() { 0 } else { n_verts }];
    let mut tan1 = vec![[0.0f32; 3]; n_verts];
    let mut tan2 = vec![[0.0f32; 3]; n_verts];
    for t in 0..tri_count {
        let (i0, i1, i2) = if g.indices.is_empty() {
            (t * 3, t * 3 + 1, t * 3 + 2)
        } else {
            (
                g.indices[t * 3] as usize,
                g.indices[t * 3 + 1] as usize,
                g.indices[t * 3 + 2] as usize,
            )
        };
        let p0 = g.positions[i0];
        let p1 = g.positions[i1];
        let p2 = g.positions[i2];
        let w0 = uvs[i0];
        let w1 = uvs[i1];
        let w2 = uvs[i2];
        let x1 = p1[0] - p0[0];
        let y1 = p1[1] - p0[1];
        let z1 = p1[2] - p0[2];
        let x2 = p2[0] - p0[0];
        let y2 = p2[1] - p0[1];
        let z2 = p2[2] - p0[2];
        let s1 = w1[0] - w0[0];
        let t1 = w1[1] - w0[1];
        let s2 = w2[0] - w0[0];
        let t2 = w2[1] - w0[1];
        let denom = s1 * t2 - s2 * t1;
        if denom.abs() <= 1e-12 {
            continue;
        }
        let r = 1.0 / denom;
        let sdir = [
            (t2 * x1 - t1 * x2) * r,
            (t2 * y1 - t1 * y2) * r,
            (t2 * z1 - t1 * z2) * r,
        ];
        let tdir = [
            (s1 * x2 - s2 * x1) * r,
            (s1 * y2 - s2 * y1) * r,
            (s1 * z2 - s2 * z1) * r,
        ];
        // A mirrored chart can share positions, normals and UVs along the fold.
        // Keep the two derivative sums separate even if the UV seam is welded.
        let sign = if denom < 0. { -1 } else { 1 };
        for (corner, src) in [i0, i1, i2].into_iter().enumerate() {
            let mut idx = src;
            if !g.indices.is_empty() {
                let (first, copy) = &mut orientation[src];
                if *first == 0 {
                    *first = sign;
                } else if *first != sign {
                    let split = *copy.get_or_insert_with(|| {
                        generated.copies.push(src);
                        tan1.push([0.; 3]);
                        tan2.push([0.; 3]);
                        (tan1.len() - 1) as u32
                    });
                    generated.indices.get_or_insert_with(|| g.indices.clone())[3 * t + corner] =
                        split;
                    idx = split as usize;
                }
            }
            for k in 0..3 {
                tan1[idx][k] += sdir[k];
                tan2[idx][k] += tdir[k];
            }
        }
    }
    let mut out = Vec::with_capacity(tan1.len());
    let sources = (0..n_verts).chain(generated.copies.iter().copied());
    for (v, src) in sources.enumerate() {
        let n = normals[src];
        let t = tan1[v];
        let n_dot_t = n[0] * t[0] + n[1] * t[1] + n[2] * t[2];
        let ortho = [
            t[0] - n[0] * n_dot_t,
            t[1] - n[1] * n_dot_t,
            t[2] - n[2] * n_dot_t,
        ];
        let len2 = ortho[0] * ortho[0] + ortho[1] * ortho[1] + ortho[2] * ortho[2];
        if len2 > 1e-16 {
            let inv = len2.sqrt().recip();
            let unit = [ortho[0] * inv, ortho[1] * inv, ortho[2] * inv];
            let c = [
                n[1] * t[2] - n[2] * t[1],
                n[2] * t[0] - n[0] * t[2],
                n[0] * t[1] - n[1] * t[0],
            ];
            let handed = if c[0] * tan2[v][0] + c[1] * tan2[v][1] + c[2] * tan2[v][2] < 0.0 {
                -1.0
            } else {
                1.0
            };
            out.push([unit[0], unit[1], unit[2], handed]);
        } else {
            out.push(orthonormal_tangent(n));
        }
    }
    generated.tangents = out;
    generated
}

fn orthonormal_tangent(n: [f32; 3]) -> [f32; 4] {
    let helper = if n[0].abs() > 0.5 {
        [0.0, 1.0, 0.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let c = [
        helper[1] * n[2] - helper[2] * n[1],
        helper[2] * n[0] - helper[0] * n[2],
        helper[0] * n[1] - helper[1] * n[0],
    ];
    let len = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt().max(1e-12);
    [c[0] / len, c[1] / len, c[2] / len, 1.0]
}

fn compute_rebase_origin(
    meshes: &[MeshBlasRecord],
    instances: &[TraceInstance],
) -> TraceResult<[f64; 3]> {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for inst in instances {
        let m = &meshes[inst.mesh];
        for mask in 0..8 {
            let p: [f64; 3] = std::array::from_fn(|i| {
                f64::from(if mask & (1 << i) == 0 {
                    m.local_min[i]
                } else {
                    m.local_max[i]
                })
            });
            for r in 0..3 {
                let w = inst.world[3][r]
                    + inst.world[0][r] * p[0]
                    + inst.world[1][r] * p[1]
                    + inst.world[2][r] * p[2];
                lo[r] = lo[r].min(w);
                hi[r] = hi[r].max(w);
            }
        }
    }
    if lo.iter().chain(&hi).any(|v| !v.is_finite()) {
        return Err("Scene world bounds overflow f64".into());
    }
    // Only rebase if world center is far enough from zero that f32 precision would suffer.
    let center: [f64; 3] = std::array::from_fn(|i| 0.5 * (lo[i] + hi[i]));
    if center.iter().any(|c| c.abs() > 1024.0) {
        Ok(center)
    } else {
        Ok([0.0; 3])
    }
}

fn rebase_lights(lights: &[TraceLight], origin: [f64; 3]) -> TraceResult<Vec<TraceLight>> {
    if origin == [0.0; 3] {
        return Ok(lights.to_vec());
    }
    let mut out = Vec::with_capacity(lights.len());
    for light in lights {
        out.push(match *light {
            TraceLight::Point {
                position,
                intensity,
                range,
            } => TraceLight::Point {
                position: std::array::from_fn(|i| (f64::from(position[i]) - origin[i]) as f32),
                intensity,
                range,
            },
            TraceLight::Directional {
                direction,
                radiance,
            } => TraceLight::Directional {
                direction,
                radiance,
            },
            TraceLight::Spot {
                position,
                direction,
                intensity,
                range,
                inner_angle,
                outer_angle,
            } => TraceLight::Spot {
                position: std::array::from_fn(|i| (f64::from(position[i]) - origin[i]) as f32),
                direction,
                intensity,
                range,
                inner_angle,
                outer_angle,
            },
            TraceLight::Rectangle {
                corner,
                u,
                v,
                radiance,
            } => TraceLight::Rectangle {
                corner: std::array::from_fn(|i| (f64::from(corner[i]) - origin[i]) as f32),
                u,
                v,
                radiance,
            },
        });
    }
    Ok(out)
}

fn compute_blas_offsets(meshes: &[MeshBlasRecord], initial: u32) -> Vec<u32> {
    let mut cur = initial;
    let mut out = Vec::with_capacity(meshes.len());
    for m in meshes {
        out.push(cur);
        cur += m.bvh_nodes.len() as u32;
    }
    out
}

fn compute_mesh_stream_offsets(meshes: &[MeshBlasRecord], tri_start: u32) -> Vec<(u32, u32)> {
    let total_tris: u32 = meshes.iter().map(|m| m.triangles.len() as u32).sum();
    let mut cur_tri = tri_start;
    let mut cur_vert = tri_start + total_tris;
    let mut out = Vec::with_capacity(meshes.len());
    for m in meshes {
        out.push((cur_tri, cur_vert));
        cur_tri += m.triangles.len() as u32;
        cur_vert += m.vertices.len() as u32;
    }
    out
}

fn patch_instance_blas_roots(instance_records: &mut [[u32; 4]], tlas_offset: u32) {
    let n = instance_records.len() / GPU_INSTANCE_VEC4_STRIDE;
    for i in 0..n {
        instance_records[i * GPU_INSTANCE_VEC4_STRIDE + 9][0] += tlas_offset;
    }
}

fn invert_affine_3x4(
    cols: [[f64; 3]; 4],
) -> Option<([[f32; 4]; 3], [[f32; 4]; 3], [[f32; 4]; 3], bool)> {
    let m00 = cols[0][0];
    let m10 = cols[0][1];
    let m20 = cols[0][2];
    let m01 = cols[1][0];
    let m11 = cols[1][1];
    let m21 = cols[1][2];
    let m02 = cols[2][0];
    let m12 = cols[2][1];
    let m22 = cols[2][2];
    let tx = cols[3][0];
    let ty = cols[3][1];
    let tz = cols[3][2];

    let c00 = m11 * m22 - m21 * m12;
    let c01 = -(m10 * m22 - m20 * m12);
    let c02 = m10 * m21 - m20 * m11;

    let det = m00 * c00 + m01 * c01 + m02 * c02;
    if !det.is_finite() || det.abs() <= 1e-24 {
        return None;
    }
    let inv_det = 1.0 / det;

    let c10 = -(m01 * m22 - m21 * m02);
    let c11 = m00 * m22 - m20 * m02;
    let c12 = -(m00 * m21 - m20 * m01);

    let c20 = m01 * m12 - m11 * m02;
    let c21 = -(m00 * m12 - m10 * m02);
    let c22 = m00 * m11 - m10 * m01;

    // Inverse 3x3 rows (`A^-1 = adj(A) / det`, where `adj(A)_{r,c} = C_{c,r}`).
    let i00 = c00 * inv_det;
    let i01 = c10 * inv_det;
    let i02 = c20 * inv_det;
    let i10 = c01 * inv_det;
    let i11 = c11 * inv_det;
    let i12 = c21 * inv_det;
    let i20 = c02 * inv_det;
    let i21 = c12 * inv_det;
    let i22 = c22 * inv_det;

    let itx = -(i00 * tx + i01 * ty + i02 * tz);
    let ity = -(i10 * tx + i11 * ty + i12 * tz);
    let itz = -(i20 * tx + i21 * ty + i22 * tz);

    let world_rows = [
        [m00 as f32, m01 as f32, m02 as f32, tx as f32],
        [m10 as f32, m11 as f32, m12 as f32, ty as f32],
        [m20 as f32, m21 as f32, m22 as f32, tz as f32],
    ];
    let inv_rows = [
        [i00 as f32, i01 as f32, i02 as f32, itx as f32],
        [i10 as f32, i11 as f32, i12 as f32, ity as f32],
        [i20 as f32, i21 as f32, i22 as f32, itz as f32],
    ];
    // Normal matrix `(A^-1)^T` rows = columns of `A^-1`.
    let nrm_rows = [
        [i00 as f32, i10 as f32, i20 as f32, 0.0],
        [i01 as f32, i11 as f32, i21 as f32, 0.0],
        [i02 as f32, i12 as f32, i22 as f32, 0.0],
    ];
    if world_rows
        .iter()
        .chain(&inv_rows)
        .chain(&nrm_rows)
        .flatten()
        .any(|v| !v.is_finite())
    {
        return None;
    }
    Some((world_rows, inv_rows, nrm_rows, det < 0.0))
}

#[allow(clippy::too_many_arguments)]
fn build_instances_and_tlas(
    meshes: &[MeshBlasRecord],
    instance_meshes: &[(usize, usize)],
    worlds: &[Matrix4],
    origin: [f64; 3],
    blas_offsets: &[u32],
    mesh_tri_vert: &[(u32, u32)],
    materials: &[TraceMaterial],
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<(
    Vec<GpuBvhNode>,
    Vec<[u32; 4]>,
    [[f32; 3]; 2],
    Vec<GpuEmissiveTriangle>,
)> {
    let count = instance_meshes.len();
    let mut raw_instances = Vec::with_capacity(count);
    let mut tlas_prims = Vec::with_capacity(count);
    let mut scene_min = [f32::INFINITY; 3];
    let mut scene_max = [f32::NEG_INFINITY; 3];

    for (idx, (&(mesh_idx, mat_idx), world)) in instance_meshes.iter().zip(worlds).enumerate() {
        if idx & 255 == 0 && cancelled() {
            return Err("TLAS build cancelled".into());
        }
        let cols = [
            [world[0][0], world[0][1], world[0][2]],
            [world[1][0], world[1][1], world[1][2]],
            [world[2][0], world[2][1], world[2][2]],
            [
                world[3][0] - origin[0],
                world[3][1] - origin[1],
                world[3][2] - origin[2],
            ],
        ];
        let (world_rows, inv_rows, nrm_rows, neg_det) =
            invert_affine_3x4(cols).ok_or("Singular or non-representable instance transform")?;

        let m = &meshes[mesh_idx];
        let mut imin = [f32::INFINITY; 3];
        let mut imax = [f32::NEG_INFINITY; 3];
        for mask in 0..8 {
            let lp = [
                if mask & 1 == 0 {
                    m.local_min[0]
                } else {
                    m.local_max[0]
                },
                if mask & 2 == 0 {
                    m.local_min[1]
                } else {
                    m.local_max[1]
                },
                if mask & 4 == 0 {
                    m.local_min[2]
                } else {
                    m.local_max[2]
                },
            ];
            let wp: [f32; 3] = std::array::from_fn(|r| {
                world_rows[r][0] * lp[0]
                    + world_rows[r][1] * lp[1]
                    + world_rows[r][2] * lp[2]
                    + world_rows[r][3]
            });
            for k in 0..3 {
                imin[k] = imin[k].min(wp[k]);
                imax[k] = imax[k].max(wp[k]);
                scene_min[k] = scene_min[k].min(wp[k]);
                scene_max[k] = scene_max[k].max(wp[k]);
            }
        }
        let centroid = std::array::from_fn(|k| 0.5 * (imin[k] + imax[k]));
        tlas_prims.push(BvhPrimitive {
            index: idx as u32,
            aabb_min: imin,
            aabb_max: imax,
            centroid,
        });

        let (tri_off, vert_off) = mesh_tri_vert[mesh_idx];
        let mut rec = [[0u32; 4]; GPU_INSTANCE_VEC4_STRIDE];
        for r in 0..3 {
            rec[r] = world_rows[r].map(f32::to_bits);
            rec[3 + r] = inv_rows[r].map(f32::to_bits);
            rec[6 + r] = nrm_rows[r].map(f32::to_bits);
        }
        rec[9] = [blas_offsets[mesh_idx], tri_off, vert_off, mat_idx as u32];
        rec[10] = [u32::from(neg_det), idx as u32, 0, 0];
        rec[11] = [
            imin[0].to_bits(),
            imin[1].to_bits(),
            imin[2].to_bits(),
            imax[0].to_bits(),
        ];
        raw_instances.push((rec, world_rows, mesh_idx, mat_idx));
    }

    let built_tlas = build_bvh(tlas_prims, 1, cancelled)?;
    let mut ordered_records = Vec::with_capacity(count * GPU_INSTANCE_VEC4_STRIDE);
    let mut emissive_tris = Vec::new();

    for (tlas_slot, orig_idx) in built_tlas.order.iter().copied().enumerate() {
        let (rec, world_rows, mesh_idx, mat_idx) = &raw_instances[orig_idx as usize];
        ordered_records.extend_from_slice(rec);

        let mat = &materials[*mat_idx];
        let em_lum = luminance(mat.emissive);
        if !mat.unlit && em_lum > 1e-6 && emissive_tris.len() < MAX_EMISSIVE_TRIANGLES {
            let m = &meshes[*mesh_idx];
            for (tri_idx, tri) in m.triangles.iter().enumerate() {
                if emissive_tris.len() >= MAX_EMISSIVE_TRIANGLES {
                    break;
                }
                let load_pos = |vi: u32| -> [f32; 3] {
                    let w0 = m.vertices[vi as usize * GPU_VERTEX_VEC4_STRIDE];
                    let lp = [
                        f32::from_bits(w0[0]),
                        f32::from_bits(w0[1]),
                        f32::from_bits(w0[2]),
                    ];
                    std::array::from_fn(|r| {
                        world_rows[r][0] * lp[0]
                            + world_rows[r][1] * lp[1]
                            + world_rows[r][2] * lp[2]
                            + world_rows[r][3]
                    })
                };
                let p0 = load_pos(tri[0]);
                let p1 = load_pos(tri[1]);
                let p2 = load_pos(tri[2]);
                let e1 = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
                let e2 = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
                let n = [
                    e1[1] * e2[2] - e1[2] * e2[1],
                    e1[2] * e2[0] - e1[0] * e2[2],
                    e1[0] * e2[1] - e1[1] * e2[0],
                ];
                let area = 0.5 * (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                if area <= 1e-12 || !area.is_finite() {
                    continue;
                }
                let sided_scale = if mat.double_sided { 2.0 } else { 1.0 };
                let power = area * std::f32::consts::PI * em_lum * sided_scale;
                emissive_tris.push(GpuEmissiveTriangle {
                    p0_area: [p0[0], p0[1], p0[2], area],
                    e1_inst: [e1[0], e1[1], e1[2], f32::from_bits(tlas_slot as u32)],
                    e2_tri: [e2[0], e2[1], e2[2], f32::from_bits(tri_idx as u32)],
                    selection: [0.0, 0.0, 0.0, power],
                });
            }
        }
    }

    Ok((
        built_tlas.nodes,
        ordered_records,
        [scene_min, scene_max],
        emissive_tris,
    ))
}

fn scene_bounding_radius(bounds: [[f32; 3]; 2]) -> f32 {
    let dx = (bounds[1][0] - bounds[0][0]).max(0.0);
    let dy = (bounds[1][1] - bounds[0][1]).max(0.0);
    let dz = (bounds[1][2] - bounds[0][2]).max(0.0);
    0.5 * (dx * dx + dy * dy + dz * dz).sqrt().max(0.1)
}

pub(crate) fn pack_materials(
    materials: &[TraceMaterial],
    tex_slots: &[[i32; 13]],
) -> (Vec<[u32; 4]>, TraceFeatureFlags) {
    let mut flags_summary = TraceFeatureFlags::default();
    let mut out = Vec::with_capacity(materials.len() * GPU_MATERIAL_VEC4_STRIDE);

    for (mat, slots) in materials.iter().zip(tex_slots) {
        let ext = &mat.extensions;
        let has_coat = ext.clearcoat.weight > 0.0 || slots[7] >= 0;
        let has_sheen = (ext.sheen.weight > 0.0
            && (ext.sheen.tint.iter().any(|&c| c > 0.0) || slots[10] >= 0))
            || slots[10] >= 0;
        let has_trans = ext.transmission.factor > 0.0 || slots[6] >= 0;
        let thin_walled = ext.transmission.profile == PbrTransmissionProfile::ThinSheet;
        let solid_trans = has_trans && !thin_walled;
        let has_sss = ext.subsurface.weight > 0.0 && ext.subsurface.scale > 0.0;
        let has_vol = solid_trans || has_sss;
        let has_aniso = ext.anisotropy.strength > 0.0 || slots[12] >= 0;
        let has_alpha = mat.alpha_cutoff.is_some() || mat.alpha_blend;

        flags_summary.has_clearcoat |= has_coat;
        flags_summary.has_sheen |= has_sheen;
        flags_summary.has_transmission |= has_trans;
        flags_summary.has_volume |= has_vol;
        flags_summary.has_subsurface |= has_sss;
        flags_summary.has_anisotropy |= has_aniso;
        flags_summary.has_alpha |= has_alpha;

        let mut mflags = 0u32;
        if mat.double_sided {
            mflags |= 1;
        }
        if mat.unlit {
            mflags |= 2;
        }
        if mat.alpha_cutoff.is_some() {
            mflags |= 4;
        }
        if mat.alpha_blend {
            mflags |= 8;
        }
        if thin_walled {
            mflags |= 16;
        }
        if has_vol {
            mflags |= 32;
        }
        if has_sss {
            mflags |= 64;
        }

        // Beer-Lambert volume absorption extinction = -ln(clamp(attenuation_color, 1e-6, 1)) / dist.
        let att_dist = ext.volume.attenuation_distance;
        let extinction: [f32; 3] = if solid_trans && att_dist.is_finite() && att_dist > 0.0 {
            let d = (att_dist as f32).max(1e-6);
            std::array::from_fn(|c| {
                let col = (ext.volume.attenuation_color[c] as f32).clamp(1e-6, 1.0);
                (-col.ln()) / d
            })
        } else {
            [0.0; 3]
        };
        let att_dist_f32 = if att_dist.is_finite() {
            att_dist as f32
        } else {
            f32::INFINITY
        };

        let sss_mfp: [f32; 3] = if has_sss {
            let s = ext.subsurface.scale as f32;
            std::array::from_fn(|c| ((ext.subsurface.radius[c] as f32) * s).max(1e-5))
        } else {
            [0.0; 3]
        };

        let f4 = |a: [f32; 4]| a.map(f32::to_bits);
        let i4 = |a: [i32; 4]| a.map(|v| v as u32);

        out.push(f4(mat.base_color)); // 0
        out.push(f4([
            mat.metallic,
            mat.roughness,
            ext.ior as f32,
            ext.transmission.factor as f32,
        ])); // 1
        out.push(f4([
            mat.emissive[0],
            mat.emissive[1],
            mat.emissive[2],
            mat.normal_scale,
        ])); // 2
        out.push(f4([
            ext.specular_color[0] as f32,
            ext.specular_color[1] as f32,
            ext.specular_color[2] as f32,
            ext.specular_weight as f32,
        ])); // 3
        out.push(f4([
            ext.clearcoat.weight as f32,
            ext.clearcoat.roughness as f32,
            ext.clearcoat.ior as f32,
            ext.clearcoat.tint[0] as f32,
        ])); // 4
        out.push(f4([
            ext.clearcoat.tint[1] as f32,
            ext.clearcoat.tint[2] as f32,
            ext.sheen.weight as f32,
            ext.sheen.roughness as f32,
        ])); // 5
        out.push(f4([
            ext.sheen.tint[0] as f32,
            ext.sheen.tint[1] as f32,
            ext.sheen.tint[2] as f32,
            ext.anisotropy.strength as f32,
        ])); // 6
        out.push([
            (ext.anisotropy.rotation.cos() as f32).to_bits(),
            (ext.anisotropy.rotation.sin() as f32).to_bits(),
            mat.alpha_cutoff.unwrap_or(0.5).to_bits(),
            mflags,
        ]); // 7
        out.push([
            extinction[0].to_bits(),
            extinction[1].to_bits(),
            extinction[2].to_bits(),
            att_dist_f32.to_bits(),
        ]); // 8
        out.push(f4([
            mat.base_color[0].clamp(0.0, 1.0),
            mat.base_color[1].clamp(0.0, 1.0),
            mat.base_color[2].clamp(0.0, 1.0),
            ext.subsurface.weight as f32,
        ])); // 9
        out.push(f4([
            sss_mfp[0],
            sss_mfp[1],
            sss_mfp[2],
            ext.subsurface.anisotropy as f32,
        ])); // 10
        out.push(i4([slots[0], slots[1], slots[2], slots[3]])); // 11
        out.push(i4([slots[4], slots[5], slots[6], slots[7]])); // 12
        out.push(i4([slots[8], slots[9], slots[10], slots[11]])); // 13
        out.push(i4([slots[12], -1, -1, -1])); // 14
        out.push([0; 4]); // 15
    }

    (out, flags_summary)
}

#[cfg(test)]
mod emitter_registration_tests {
    use super::*;

    #[test]
    fn capped_emitter_tree_uses_real_hit_ids_and_normalized_probabilities() {
        let mut vertices = vec![[0u32; 4]; GPU_VERTEX_VEC4_STRIDE * 3];
        vertices[GPU_VERTEX_VEC4_STRIDE][0] = 1.0f32.to_bits();
        vertices[2 * GPU_VERTEX_VEC4_STRIDE][1] = 1.0f32.to_bits();
        // One degenerate face followed by the full table and one excess face.
        // A missing ID is therefore possible both inside and beyond the range.
        let mut triangles = vec![[0, 1, 2, 0]; MAX_EMISSIVE_TRIANGLES + 2];
        triangles[1] = [0; 4];
        let mesh = MeshBlasRecord {
            bvh_nodes: vec![],
            triangles,
            vertices,
            local_min: [0.; 3],
            local_max: [1., 1., 0.],
        };
        let material = TraceMaterial {
            emissive: [1.; 3],
            ..Default::default()
        };
        let (_, _, _, mut emitted) = build_instances_and_tlas(
            &[mesh],
            &[(0, 0)],
            &[IDENTITY],
            [0.; 3],
            &[0],
            &[(0, 0)],
            &[material],
            &|| false,
        )
        .unwrap();
        assert_eq!(emitted.len(), MAX_EMISSIVE_TRIANGLES);
        emitted.reverse();
        let (table, nodes, _) = build_light_tree(emitted, &|| false).unwrap();
        let locate = |id| table.binary_search_by_key(&id, |t| t.e2_tri[3].to_bits());
        assert!(locate(0).is_ok());
        assert!(locate(1).is_err());
        assert!(locate(MAX_EMISSIVE_TRIANGLES as u32).is_ok());
        assert!(locate(MAX_EMISSIVE_TRIANGLES as u32 + 1).is_err());
        let mut seen = vec![false; table.len()];
        for node in &nodes {
            if node.left_or_leaf & 0x8000_0000 != 0 {
                let id = (node.left_or_leaf & 0x7fff_ffff) as usize;
                assert!(!std::mem::replace(&mut seen[id], true));
                assert_eq!(table[id].selection[0], 1.0 / table.len() as f32);
            }
        }
        assert!(seen.into_iter().all(|v| v));
    }
}
