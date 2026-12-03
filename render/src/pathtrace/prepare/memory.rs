//! Checked layout accounting for this preparation algorithm, independent of a GPU/Host.
use super::*;
use std::mem::{align_of, size_of};

/// Successful preparation's managed allocation bounds. Input ownership, allocator
/// bookkeeping, recursive stacks, decoder working sets and GPU resources are excluded.
/// This is a forecast, not validation of all PBR/camera/transform semantics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreparationEstimate {
    pub triangles: usize,
    pub bvh_nodes: usize,
    pub instances: usize,
    pub materials: usize,
    pub lights: usize,
    pub texture_variants: usize,
    /// Texture chains, HDR and fixed BSDF coefficient records, all 16 bytes each.
    pub texels: usize,
    pub environment_texels: usize,
    pub triangle_bytes: usize,
    pub record_bytes: usize,
    pub texel_bytes: usize,
    pub retained_bytes: usize,
    /// Worst additional preparation allocations while the retained output is live.
    pub scratch_bytes: usize,
    /// Includes the earlier bounded counting pass; excludes the borrowed source.
    pub managed_peak_bytes: usize,
    pub preflight_bytes: usize,
    /// Private inline admission for derived thin metadata, not a renderer capability.
    pub(super) thin_state: super::thin_state::ThinStateEstimate,
}

fn add(a: usize, b: usize) -> TraceResult<usize> {
    a.checked_add(b)
        .ok_or("preparation byte count overflow".into())
}
fn mul(a: usize, b: usize) -> TraceResult<usize> {
    a.checked_mul(b)
        .ok_or("preparation byte count overflow".into())
}
fn sum(values: &[usize]) -> TraceResult<usize> {
    values.iter().try_fold(0, |total, value| add(total, *value))
}

/// Locked Rust B=6: 11 key/value slots, one parent pointer, 12 child
/// pointers, two u16 counters, plus conservative per-field alignment padding.
/// Values are inline and own no heap. The typed certificate enlarges the value;
/// compute this bound from its actual Rust layout rather than keeping 512 fixed.
fn texture_cache_node_bytes() -> TraceResult<usize> {
    let alignment = align_of::<textures::TextureKey>()
        .max(align_of::<textures::TextureLayout>())
        .max(align_of::<usize>());
    sum(&[
        mul(
            11,
            add(
                size_of::<textures::TextureKey>(),
                size_of::<textures::TextureLayout>(),
            )?,
        )?,
        mul(13, size_of::<usize>())?,
        4,
        mul(8, alignment)?,
    ])
    .map(|bytes| bytes.max(512))
}

/// Allocate exactly the planned layout and reject any surplus reported by Vec.
/// Physical allocator page/granule overhead remains outside managed layout bytes.
pub(super) fn reserved<T>(count: usize) -> TraceResult<Vec<T>> {
    let mut result = Vec::new();
    result
        .try_reserve_exact(count)
        .map_err(|_| "cannot allocate declared preparation layout")?;
    if result.capacity() != count {
        return Err("allocator returned an unexpected preparation capacity".into());
    }
    Ok(result)
}

/// Any binary object split has at most n leaves and n-1 internal nodes.
/// Reserve this checked upper bound for SAH, including spare typed capacity and
/// the conservative packed-record forecast; the global limits do not increase.
fn bvh_nodes(count: usize) -> TraceResult<usize> {
    count
        .checked_mul(2)
        .and_then(|n| n.checked_sub(1))
        .ok_or("BVH node count overflow or empty input".into())
}

pub fn estimate_preparation(scene: &TraceScene) -> TraceResult<PreparationEstimate> {
    estimate_preparation_with_cancel(scene, &|| false)
}

fn texture_key_slots(materials: usize) -> TraceResult<usize> {
    mul(materials, 6)
}

fn preflight_layout_bytes(meshes: usize, materials: usize) -> TraceResult<usize> {
    let key_slots = texture_key_slots(materials)?;
    sum(&[
        mul(meshes, size_of::<usize>())?,
        mul(key_slots, size_of::<textures::TextureKey>())?,
    ])
}

/// Managed heap layout used by the estimator's counts and texture-key vectors.
/// The successful path allocates nothing and does not walk geometry or textures.
/// Hosts must admit these bytes together with their already-live source/configured
/// input before calling the full estimator. Object/cancel checks keep the same
/// order as that estimator; this is not full input validation.
pub fn estimate_preparation_preflight_bytes(
    scene: &TraceScene,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<usize> {
    preparation_preflight(scene, cancelled, false)
}
fn preparation_preflight(
    scene: &TraceScene<impl Sized>,
    cancelled: &dyn Fn() -> bool,
    interactive: bool,
) -> TraceResult<usize> {
    if cancelled() {
        return Err("preparation cancelled".to_owned());
    }
    let instances = scene.instances.len();
    let materials = scene.materials.len();
    let empty_projection = interactive && instances == 0 && scene.meshes.is_empty();
    if !empty_projection && (scene.meshes.is_empty() || instances == 0 || materials == 0) {
        return Err("scene requires geometry, instances and materials".into());
    }
    if instances > MAX_INSTANCES || materials > 4096 || scene.meshes.len() > 16384 {
        return Err("scene object budget exceeded".into());
    }
    if scene.lights.len() > MAX_ANALYTIC_LIGHTS {
        return Err("analytic light count exceeds 256 (separate from emissive mesh lights)".into());
    }
    preflight_layout_bytes(scene.meshes.len(), materials)
}

pub fn estimate_preparation_with_cancel(
    scene: &TraceScene,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<PreparationEstimate> {
    estimate_preparation_with_qualification(scene, cancelled, None)
}
pub(in crate::pathtrace) fn estimate_preparation_with_qualification(
    scene: &TraceScene,
    cancelled: &dyn Fn() -> bool,
    qualification: Option<&crate::pathtrace::controlled_rough::R1SourceQualification<'_>>,
) -> TraceResult<PreparationEstimate> {
    if qualification.is_some_and(|owner| !owner.matches_scene(scene)) {
        return Err("Controlled rough estimate belongs to another source".into());
    }
    estimate_checked_source(scene, cancelled, qualification, false)
}
pub(super) fn estimate_checked_source(
    scene: &TraceScene<impl Borrow<DecodedPrimitive>>,
    cancelled: &dyn Fn() -> bool,
    qualification: Option<&crate::pathtrace::controlled_rough::R1SourceQualification<'_>>,
    interactive: bool,
) -> TraceResult<PreparationEstimate> {
    let preflight_bytes = preparation_preflight(scene, cancelled, interactive)?;
    let check = || {
        if cancelled() {
            Err("preparation cancelled".to_owned())
        } else {
            Ok(())
        }
    };
    let instances = scene.instances.len();
    let materials = scene.materials.len();
    let key_slots = texture_key_slots(materials)?;
    let mut counts = reserved(scene.meshes.len())?;
    let mut triangles = 0usize;
    let mut nodes = if instances == 0 {
        0
    } else {
        bvh_nodes(instances)?
    };
    let mut max_raw = 0usize;
    for mesh in &scene.meshes {
        check()?;
        let g = mesh.geometry.borrow();
        // Prior FILTERED triangles plus current RAW faces is the public policy.
        let raw = admit_mesh_triangles(&mesh.name, g.positions.len(), g.indices.len(), triangles)?;
        let mut count = 0usize;
        for (i, ix) in g.indices.as_chunks::<3>().0.iter().enumerate() {
            if i % 1024 == 0 {
                check()?;
            }
            let mut p = [[0.; 3]; 3];
            for k in 0..3 {
                p[k] = *g
                    .positions
                    .get(ix[k] as usize)
                    .ok_or("triangle index outside vertex array")?;
                if p[k].iter().any(|v| !v.is_finite() || v.abs() > 1e8) {
                    return Err("non-finite or out-of-range mesh attribute".into());
                }
            }
            if geometric_normal(p).is_some() {
                count += 1;
            }
        }
        if count == 0 {
            return Err("mesh contains no traceable triangles".into());
        }
        counts.push(count);
        triangles = add(triangles, count)?;
        nodes = add(nodes, bvh_nodes(count)?)?;
        max_raw = max_raw.max(raw);
    }
    let mut lights = scene.lights.len();
    for instance in &scene.instances {
        check()?;
        let count = *counts
            .get(instance.mesh)
            .ok_or("instance references missing mesh")?;
        let material = scene
            .materials
            .get(instance.material)
            .ok_or("instance references missing material")?;
        if material.emissive.iter().any(|v| *v != 0.) {
            lights = add(lights, count)?;
        }
    }
    if lights > MAX_LIGHTS {
        return Err("emissive light budget exceeded".into());
    }
    let mut keys = reserved(key_slots)?;
    let mut has_coat = false;
    let mut has_thin = false;
    let mut has_closed_medium = false;
    // At most sixteen distinct scalar pairs. A fixed array avoids unbounded
    // preflight allocation and records every unique production table.
    let mut anisotropy_keys = [(0u32, 0u32); 16];
    let mut anisotropy_count = 0;
    for material in &scene.materials {
        check()?;
        crate::pathtrace::material_input::extension_range_with_qualification(
            &material.extensions,
            qualification,
        )?;
        if let Some(owner) = qualification {
            owner.validate_material(material)?;
            has_coat = true;
        } else {
            has_coat |= crate::pathtrace::material_input::controlled_coat_material(material)?;
        }
        crate::pathtrace::material_input::anisotropy_material_cap(material)?;
        if material.extensions.anisotropy.strength > 0. {
            let key = (
                material.roughness.to_bits(),
                (material.extensions.anisotropy.strength as f32).to_bits(),
            );
            if !anisotropy_keys[..anisotropy_count].contains(&key) {
                if anisotropy_count == anisotropy_keys.len() {
                    return Err("anisotropy exceeds sixteen unique scalar energy tables".into());
                }
                anisotropy_keys[anisotropy_count] = key;
                anisotropy_count += 1;
            }
        }
        crate::pathtrace::solid::material_cap(material)?;
        super::subsurface_material_cap(material)?;
        has_closed_medium |= crate::pathtrace::solid::active(&material.extensions)
            || crate::subsurface::active(&material.extensions);
        has_thin |= material.extensions.transmission.factor != 0.
            && !crate::pathtrace::solid::active(&material.extensions);
        for (role, binding) in material.texture_bindings() {
            let texture = scene
                .textures
                .get(binding.texture)
                .ok_or("missing texture")?;
            keys.push(textures::key(binding, role, texture));
        }
    }
    if has_closed_medium && (has_thin || has_coat) {
        return Err("Unsupported closed medium cannot share the first-profile scene with Thin or Coat; author values retained".into());
    }
    if has_coat && has_thin {
        return Err("Unsupported pathtrace scene combines active thin transmission and clearcoat; author values retained".into());
    }
    crate::pathtrace::rough_lambert::validate_candidate_vertex_colors(scene, cancelled)?;
    keys.sort_unstable();
    keys.dedup();
    let variants = keys.len();
    let mut texels = 0;
    for (texture, _, generate) in keys {
        check()?;
        let t = scene.textures.get(texture).ok_or("missing texture")?;
        let (_, _, pixels) = textures::dimensions(t, generate)
            .map_err(|error| format!("texture {texture}: {error}"))?;
        texels = add(texels, pixels)?;
        if texels > MAX_TEXELS {
            return Err("texture chain budget invalid".into());
        }
    }
    let env = &scene.environment;
    let environment_texels = mul(env.width as usize, env.height as usize)?;
    let energy_texels = if qualification.is_none()
        && scene
            .materials
            .iter()
            .any(crate::pathtrace::rough_pbr::material_candidate)
    {
        add(
            add(BSDF_ENERGY_TEXELS, CORRELATED_BSDF_ENERGY_TEXELS)?,
            COAT_FRESNEL_ENERGY_TEXELS + LAYER_DIFFUSE_ENERGY_TEXELS,
        )?
    } else {
        BSDF_ENERGY_TEXELS
    };
    let anisotropy_texels = mul(anisotropy_count, 129 * 33)?;
    texels = add(
        add(add(texels, environment_texels)?, energy_texels)?,
        anisotropy_texels,
    )?;
    if environment_texels == 0 || env.pixels.len() != environment_texels || texels > MAX_TEXELS {
        return Err("invalid environment dimensions/intensity or budget".into());
    }
    let triangle_bytes = mul(triangles, size_of::<GpuTriangle>())?;
    let record_bytes = sum(&[
        mul(nodes, size_of::<GpuBvhNode>())?,
        mul(instances, size_of::<GpuInstance>())?,
        mul(materials, size_of::<GpuMaterial>())?,
        mul(lights, size_of::<GpuLight>())?,
    ])?;
    let texel_bytes = mul(texels, size_of::<[f32; 4]>())?;
    // Clone strings use their length. Four generated diagnostics have bounded text;
    // double source lengths conservatively covers their String allocation capacity.
    let mut source_diagnostic_bytes = 0;
    for (i, diagnostic) in scene.diagnostics.iter().enumerate() {
        if i % 64 == 0 {
            check()?;
        }
        source_diagnostic_bytes = add(source_diagnostic_bytes, mul(diagnostic.len(), 2)?)?;
    }
    // After the existing material guard: positive production remains Unsupported.
    // The internal estimate has no heap; payload joins the existing output budget.
    let thin_state = super::thin_state::PreparedThinState::estimate(scene, &check)?;
    let metadata = sum(&[
        size_of::<PreparedScene>(),
        mul(scene.name.len(), 2)?,
        mul(add(scene.diagnostics.len(), 4)?, size_of::<String>())?,
        4 * 512,
        source_diagnostic_bytes,
    ])?;
    let retained_bytes = sum(&[
        triangle_bytes,
        mul(record_bytes, 2)?,
        texel_bytes,
        metadata,
        thin_state.retained_heap_bytes(),
        mul(instances, size_of::<Bounds>())?,
        if interactive {
            mul(scene.meshes.len(), size_of::<MeshRange>())?
        } else {
            0
        },
    ])?;
    if retained_bytes > MAX_CPU_BYTES
        || triangle_bytes > MAX_STORAGE_BYTES
        || record_bytes > MAX_STORAGE_BYTES
        || texel_bytes > MAX_STORAGE_BYTES
    {
        return Err("prepared scene exceeds CPU or 128 MiB storage binding budget".into());
    }
    // At most one node per entry plus one root. Include the inline eligibility
    // certificate and conservative alignment; overall admission limits do not grow.
    let common = sum(&[
        mul(scene.meshes.len(), size_of::<(u32, usize, usize, Bounds)>())?,
        mul(add(variants, 1)?, texture_cache_node_bytes()?)?,
        mul(lights, size_of::<f64>())?,
    ])?;
    let phase = mul(max_raw, size_of::<(Bounds, u32)>())?
        .max(mul(instances, size_of::<(Bounds, GpuInstance)>())?)
        .max(mul(environment_texels, size_of::<f64>())?);
    // Bounded transient convex-shell weld/edge/plane records, up to eight bodies.
    // Allocator bookkeeping remains excluded as in the enclosing contract.
    let solid_scratch = if scene
        .materials
        .iter()
        .any(|m| crate::pathtrace::solid::closed_medium(&m.extensions))
    {
        64 * 1024 * 1024
    } else {
        0
    };
    // One generated f32 table, f64 differential moments and fixed quadrature
    // samples, plus sixteen conservative BTreeMap nodes; not sixteen scratch tables.
    let anisotropy_scratch = if anisotropy_count > 0 { 512 * 1024 } else { 0 };
    let scratch_bytes = add(add(add(common, phase)?, solid_scratch)?, anisotropy_scratch)?;
    let managed_peak_bytes = add(retained_bytes, scratch_bytes)?.max(preflight_bytes);
    check()?;
    Ok(PreparationEstimate {
        triangles,
        bvh_nodes: nodes,
        instances,
        materials,
        lights,
        texture_variants: variants,
        texels,
        environment_texels,
        triangle_bytes,
        record_bytes,
        texel_bytes,
        retained_bytes,
        scratch_bytes,
        managed_peak_bytes,
        preflight_bytes,
        thin_state,
    })
}

pub(super) fn retained_bytes(out: &PreparedScene) -> TraceResult<usize> {
    sum(&[
        size_of::<PreparedScene>(),
        mul(out.interactive_meshes.capacity(), size_of::<MeshRange>())?,
        out.thin_state.retained_heap_bytes()?,
        out.name.capacity(),
        mul(out.triangles.capacity(), size_of::<GpuTriangle>())?,
        mul(out.nodes.capacity(), size_of::<GpuBvhNode>())?,
        mul(out.instances.capacity(), size_of::<GpuInstance>())?,
        mul(out.instance_local_bounds.capacity(), size_of::<Bounds>())?,
        mul(out.materials.capacity(), size_of::<GpuMaterial>())?,
        mul(out.lights.capacity(), size_of::<GpuLight>())?,
        mul(out.records.capacity(), size_of::<[u32; 4]>())?,
        mul(out.texels.capacity(), size_of::<[f32; 4]>())?,
        mul(out.diagnostics.capacity(), size_of::<String>())?,
        out.diagnostics
            .iter()
            .try_fold(0, |n, s| add(n, s.capacity()))?,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preflight_scene() -> TraceScene {
        let mesh = TraceMesh {
            name: "preflight".into(),
            geometry: cell_3d::asset::DecodedPrimitive {
                positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
                indices: vec![0, 1, 2],
                normals: None,
                tangents: None,
                texcoords: vec![],
                colors: None,
                joints: None,
                weights: None,
            },
        };
        TraceScene {
            meshes: vec![mesh.clone(), mesh],
            materials: vec![TraceMaterial::default(); 3],
            instances: vec![TraceInstance {
                mesh: 0,
                material: 0,
                world: IDENTITY,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn preparation_preflight_matches_actual_estimator_vector_capacities() {
        let mut scene = preflight_scene();
        // Borrowed source spare capacity is not the estimator's scratch layout.
        scene.meshes.reserve(23);
        scene.materials.reserve(29);
        let bytes = estimate_preparation_preflight_bytes(&scene, &|| false).unwrap();
        let counts = reserved::<usize>(scene.meshes.len()).unwrap();
        let keys =
            reserved::<textures::TextureKey>(texture_key_slots(scene.materials.len()).unwrap())
                .unwrap();
        assert_eq!(counts.capacity(), scene.meshes.len());
        assert_eq!(keys.capacity(), scene.materials.len() * 6);
        assert_eq!(
            bytes,
            counts.capacity() * size_of::<usize>()
                + keys.capacity() * size_of::<textures::TextureKey>()
        );
        assert_eq!(estimate_preparation(&scene).unwrap().preflight_bytes, bytes);
        scene.meshes[0].geometry.indices[0] = 99;
        assert_eq!(
            estimate_preparation_preflight_bytes(&scene, &|| false).unwrap(),
            bytes,
            "preflight does not scan or allocate for geometry validation"
        );
        assert!(estimate_preparation(&scene).is_err());
    }

    #[test]
    fn preparation_preflight_preserves_cancel_empty_and_count_check_order() {
        let empty = TraceScene::default();
        assert_eq!(
            estimate_preparation_preflight_bytes(&empty, &|| true).unwrap_err(),
            "preparation cancelled"
        );
        for missing in 0..3 {
            let mut scene = preflight_scene();
            match missing {
                0 => scene.meshes.clear(),
                1 => scene.instances.clear(),
                _ => scene.materials.clear(),
            }
            assert_eq!(
                estimate_preparation_preflight_bytes(&scene, &|| false).unwrap_err(),
                "scene requires geometry, instances and materials"
            );
        }
        let mut scene = preflight_scene();
        scene.materials.resize(4097, TraceMaterial::default());
        scene.lights = vec![
            TraceLight::Directional {
                direction: [0., -1., 0.],
                radiance: [1.; 3],
            };
            MAX_ANALYTIC_LIGHTS + 1
        ];
        assert_eq!(
            estimate_preparation_preflight_bytes(&scene, &|| false).unwrap_err(),
            "scene object budget exceeded"
        );
        scene.materials.truncate(3);
        assert_eq!(
            estimate_preparation_preflight_bytes(&scene, &|| false).unwrap_err(),
            "analytic light count exceeds 256 (separate from emissive mesh lights)"
        );
    }

    #[test]
    fn preparation_preflight_checked_layout_rejects_overflow_without_allocating() {
        // Safe Scene vectors cannot reach these counts after the object caps.
        // Test the shared arithmetic directly rather than fabricate invalid Vecs.
        assert!(preflight_layout_bytes(usize::MAX, 1).is_err());
        assert!(preflight_layout_bytes(1, usize::MAX).is_err());
        assert_eq!(preflight_layout_bytes(0, 0).unwrap(), 0);
        assert!(preflight_layout_bytes(16384, 4096).unwrap() <= MAX_CPU_BYTES);
    }

    #[test]
    fn bvh_capacity_bound_is_checked_and_independent_of_split_balance() {
        assert!(bvh_nodes(0).is_err());
        assert!(bvh_nodes(usize::MAX).is_err());
        for count in 1..=9 {
            assert_eq!(bvh_nodes(count).unwrap(), 2 * count - 1);
        }
        assert_eq!(bvh_nodes(MAX_TRIANGLES).unwrap(), 799_999);
        assert_eq!(MAX_CPU_BYTES, 512 * 1024 * 1024);
        assert_eq!(MAX_STORAGE_BYTES, 128 * 1024 * 1024);
    }

    #[test]
    fn texture_cache_bound_includes_the_typed_certificate_without_changing_limits() {
        let slots = 11 * (size_of::<textures::TextureKey>() + size_of::<textures::TextureLayout>());
        let pointers_and_counters = 13 * size_of::<usize>() + 4;
        let upper = texture_cache_node_bytes().unwrap();
        assert!(upper >= slots + pointers_and_counters);
        #[cfg(target_pointer_width = "64")]
        assert_eq!(upper, 568);
        #[cfg(target_pointer_width = "32")]
        assert_eq!(upper, 512);
        assert_eq!(MAX_CPU_BYTES, 512 * 1024 * 1024);
        assert_eq!(MAX_STORAGE_BYTES, 128 * 1024 * 1024);
    }
}
