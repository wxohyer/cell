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

pub fn estimate_preparation_with_cancel(
    scene: &TraceScene,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<PreparationEstimate> {
    let check = || {
        if cancelled() {
            Err("preparation cancelled".to_owned())
        } else {
            Ok(())
        }
    };
    check()?;
    let instances = scene.instances.len();
    let materials = scene.materials.len();
    if scene.meshes.is_empty() || instances == 0 || materials == 0 {
        return Err("scene requires geometry, instances and materials".into());
    }
    if instances > MAX_INSTANCES || materials > 4096 || scene.meshes.len() > 16384 {
        return Err("scene object budget exceeded".into());
    }
    if scene.lights.len() > MAX_ANALYTIC_LIGHTS {
        return Err("analytic light count exceeds 256 (separate from emissive mesh lights)".into());
    }
    let key_slots = mul(materials, 4)?;
    let preflight_bytes = sum(&[
        mul(scene.meshes.len(), size_of::<usize>())?,
        mul(key_slots, size_of::<textures::TextureKey>())?,
    ])?;
    let mut counts = reserved(scene.meshes.len())?;
    let mut triangles = 0usize;
    let mut nodes = bvh_nodes(instances)?;
    let mut max_raw = 0usize;
    for mesh in &scene.meshes {
        check()?;
        let g = &mesh.geometry;
        let raw = g.indices.len() / 3;
        // Preserve the existing per-mesh admission rule: prior FILTERED triangles
        // plus this mesh's RAW triangles. A sum-of-raw limit would reject valid sources.
        if g.positions.is_empty()
            || raw == 0
            || g.indices.len() % 3 != 0
            || add(triangles, raw)? > MAX_TRIANGLES
        {
            return Err(format!(
                "empty, non-triangle or oversized mesh {}",
                mesh.name
            ));
        }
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
    for material in &scene.materials {
        check()?;
        for (role, binding) in material.maps.iter().enumerate() {
            if let Some(binding) = binding {
                let texture = scene
                    .textures
                    .get(binding.texture)
                    .ok_or("missing texture")?;
                keys.push(textures::key(binding, role, texture));
            }
        }
    }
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
    texels = add(add(texels, environment_texels)?, BSDF_ENERGY_TEXELS)?;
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
    // Clone strings use their length. Three generated diagnostics have bounded text;
    // double source lengths conservatively covers their String allocation capacity.
    let mut source_diagnostic_bytes = 0;
    for (i, diagnostic) in scene.diagnostics.iter().enumerate() {
        if i % 64 == 0 {
            check()?;
        }
        source_diagnostic_bytes = add(source_diagnostic_bytes, mul(diagnostic.len(), 2)?)?;
    }
    let metadata = sum(&[
        size_of::<PreparedScene>(),
        mul(scene.name.len(), 2)?,
        mul(add(scene.diagnostics.len(), 3)?, size_of::<String>())?,
        3 * 512,
        source_diagnostic_bytes,
    ])?;
    let retained_bytes = sum(&[
        triangle_bytes,
        mul(record_bytes, 2)?,
        texel_bytes,
        metadata,
        mul(instances, size_of::<Bounds>())?,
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
    let scratch_bytes = add(common, phase)?;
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
    })
}

pub(super) fn retained_bytes(out: &PreparedScene) -> TraceResult<usize> {
    sum(&[
        size_of::<PreparedScene>(),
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

    #[test]
    fn bvh_capacity_bound_is_checked_and_independent_of_split_balance() {
        assert!(bvh_nodes(0).is_err());
        assert!(bvh_nodes(usize::MAX).is_err());
        for count in 1..=9 {
            assert_eq!(bvh_nodes(count).unwrap(), 2 * count - 1);
        }
        assert_eq!(bvh_nodes(MAX_TRIANGLES).unwrap(), 399_999);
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
