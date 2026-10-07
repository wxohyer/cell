//! Managed canonical output layouts. Parser/validation trees and decoder internals
//! are separate working sets; these counters do not describe process RSS.
use crate::{cpu_budget::CpuReservation, cpu_scene::geometry_bytes, input::TraceResult};
use cell_3d::{asset::*, projection::*};
use std::{
    mem::{align_of, size_of},
    sync::Arc,
};

pub(crate) const ARC_HEADER: usize = 2 * size_of::<usize>();
pub(crate) fn add(a: usize, b: usize) -> TraceResult<usize> {
    a.checked_add(b).ok_or("canonical layout overflow".into())
}
pub(crate) fn multiply(a: usize, b: usize) -> TraceResult<usize> {
    a.checked_mul(b).ok_or("canonical layout overflow".into())
}
fn vector<T>(v: &Vec<T>) -> TraceResult<usize> {
    multiply(v.capacity(), size_of::<T>())
}
/// Conservative node bound for the locked Rust B=6 BTree implementation. Includes
/// inline keys/values and alignment, excludes nested allocations in live entries.
pub(crate) fn tree_node<K, V>() -> TraceResult<usize> {
    let align = align_of::<K>()
        .max(align_of::<V>())
        .max(align_of::<usize>());
    add(
        add(
            multiply(11, add(size_of::<K>(), size_of::<V>())?)?,
            13 * size_of::<usize>() + 4,
        )?,
        8 * align,
    )
}
pub(crate) fn tree<K, V>(len: usize) -> TraceResult<usize> {
    if len == 0 {
        Ok(0)
    } else {
        multiply(add(len, 1)?, tree_node::<K, V>()?)
    }
}
pub(crate) fn inserted_node<K, V>(previous: usize) -> TraceResult<usize> {
    multiply(if previous == 0 { 2 } else { 1 }, tree_node::<K, V>()?)
}
fn blocks(v: &Vec<DataBlock>) -> TraceResult<usize> {
    v.iter()
        .try_fold(vector(v)?, |n, b| add(n, b.role.capacity()))
}
fn spans(v: &Vec<BlobSpan>) -> TraceResult<usize> {
    v.iter()
        .try_fold(vector(v)?, |n, b| add(n, b.role.capacity()))
}
fn stream(s: &TypedStream) -> TraceResult<usize> {
    spans(&s.chunks)
}
/// Nested directly owned allocations; the containing struct is counted by its owner.
pub(crate) fn model_heap(m: &ModelAsset) -> TraceResult<usize> {
    if m.skinning.is_some() {
        return Err("static canonical budget does not support skinning".into());
    }
    let mut n = blocks(&m.blocks)?;
    n = add(n, vector(&m.nodes)?)?;
    for node in &m.nodes {
        n = add(n, node.id.heap_capacity_bytes())?;
        n = add(n, node.name.capacity())?;
        for id in node.parent.iter().chain(node.mesh.iter()) {
            n = add(n, id.heap_capacity_bytes())?;
        }
    }
    n = add(n, vector(&m.meshes)?)?;
    for mesh in &m.meshes {
        n = add(n, mesh.id.heap_capacity_bytes())?;
        n = add(n, vector(&mesh.primitives)?)?;
        for p in &mesh.primitives {
            n = add(n, p.id.heap_capacity_bytes())?;
            if let Some(id) = &p.material_slot {
                n = add(n, id.heap_capacity_bytes())?;
            }
            n = add(n, vector(&p.texcoords)?)?;
            for s in std::iter::once(&p.positions)
                .chain(std::iter::once(&p.indices))
                .chain(p.normals.iter())
                .chain(p.tangents.iter())
                .chain(p.colors.iter())
                .chain(p.joints.iter())
                .chain(p.weights.iter())
                .chain(p.texcoords.iter())
            {
                n = add(n, stream(s)?)?;
            }
        }
    }
    n = add(n, vector(&m.material_slots)?)?;
    for slot in &m.material_slots {
        n = add(n, slot.id.heap_capacity_bytes())?;
    }
    if let Some(l) = &m.lighting {
        n = add(n, vector(&l.lights)?)?;
        n = add(n, vector(&l.bindings)?)?;
        for light in &l.lights {
            n = add(n, light.id.heap_capacity_bytes())?;
            n = add(n, light.name.capacity())?;
        }
        for b in &l.bindings {
            n = add(
                add(n, b.node.heap_capacity_bytes())?,
                b.light.heap_capacity_bytes(),
            )?;
        }
    }
    Ok(n)
}
pub(crate) fn texture_heap(t: &TextureAsset) -> TraceResult<usize> {
    t.mips
        .iter()
        .try_fold(add(blocks(&t.blocks)?, vector(&t.mips)?)?, |n, mip| {
            add(n, spans(&mip.chunks)?)
        })
}
pub(crate) fn material_heap(m: &MaterialAsset) -> TraceResult<usize> {
    m.textures.iter().try_fold(vector(&m.textures)?, |n, b| {
        add(n, b.id.heap_capacity_bytes())
    })
}
pub(crate) fn asset_heap(a: &AssetData) -> TraceResult<usize> {
    match a {
        AssetData::Model(m) => model_heap(m),
        AssetData::Material(m) => material_heap(m),
        AssetData::Texture(t) => texture_heap(t),
        _ => Err("unsupported canonical budget asset kind".into()),
    }
}
pub(crate) fn resolved_heap_upper(draft: &ResourceDraftData) -> TraceResult<usize> {
    match draft {
        ResourceDraftData::Model(m) => model_heap(m),
        ResourceDraftData::Texture(t) => texture_heap(t),
        ResourceDraftData::Material(m) => {
            // Fallible iterator collect may grow from the minimum Vec capacity.
            m.textures.iter().try_fold(
                multiply(
                    multiply(m.textures.len().max(4), 2)?,
                    size_of::<TextureBinding>(),
                )?,
                |n, b| add(n, b.id.heap_capacity_bytes()),
            )
        }
        _ => Err("unsupported static import budget asset kind".into()),
    }
}
pub(crate) fn projection_layout(p: &ModelProjection) -> TraceResult<usize> {
    let mut n = add(size_of::<ModelProjection>() + ARC_HEADER, vector(&p.draws)?)?;
    for draw in &p.draws {
        n = add(
            add(n, draw.node.heap_capacity_bytes())?,
            draw.geometry.primitive.heap_capacity_bytes(),
        )?;
        if let Some(s) = &draw.skin_palette {
            n = add(n, vector(s)?)?;
        }
    }
    Ok(n)
}
/// Counts instanced draws before projection. The bound covers its retained output
/// and intermediate draw/light arrays; validation/traversal maps are excluded.
pub(crate) fn projection_output_peak(m: &ModelAsset) -> TraceResult<usize> {
    let mut count = 0;
    let mut ids = 0;
    for node in &m.nodes {
        let Some(mesh_id) = &node.mesh else {
            continue;
        };
        let mesh = m
            .meshes
            .iter()
            .find(|mesh| &mesh.id == mesh_id)
            .ok_or("projection mesh missing")?;
        count = add(count, mesh.primitives.len())?;
        for p in &mesh.primitives {
            ids = add(ids, node.id.heap_capacity_bytes())?;
            ids = add(ids, p.id.heap_capacity_bytes())?;
            if let Some(id) = &p.material_slot {
                ids = add(ids, id.heap_capacity_bytes())?;
            }
        }
    }
    if count > ProjectionLimits::default().max_draws {
        return Err("projection draw budget exceeded".into());
    }
    // ModelDraw additionally holds slot and local bounds. Both it and the final
    // ProjectedModelPrimitive can be live during the move into the output array.
    let slot =
        size_of::<ProjectedModelPrimitive>() + size_of::<LocalId>() + size_of::<Bounds>() + 128;
    let mut lights = 0;
    if let Some(l) = &m.lighting {
        lights = multiply(
            multiply(l.bindings.len().max(4), 2)?,
            size_of::<(
                LocalId,
                LocalId,
                cell_3d::light::PunctualLight,
                math::core::Affine3d,
            )>(),
        )?;
        for b in &l.bindings {
            lights = add(
                add(lights, b.node.heap_capacity_bytes())?,
                b.light.heap_capacity_bytes(),
            )?;
        }
    }
    add(
        add(
            size_of::<ModelProjection>() + ARC_HEADER,
            multiply(count.max(4), multiply(3, slot)?)?,
        )?,
        add(lights, add(ids, multiply(model_heap(m)?, 2)?)?)?,
    )
}
pub(crate) fn primitive_output_layout(model: &ModelAsset, id: &LocalId) -> TraceResult<usize> {
    let primitive = model
        .meshes
        .iter()
        .flat_map(|m| &m.primitives)
        .find(|p| &p.id == id)
        .ok_or("primitive missing")?;
    let output = usize::try_from(
        model
            .primitive_output_bytes(id)
            .map_err(|e| e.to_string())?,
    )
    .map_err(|_| "primitive size overflow")?;
    // Result<Vec<_>> collect can use a minimum capacity for its UV Vec headers.
    add(
        output,
        size_of::<VerifiedPrimitive>()
            + size_of::<DecodedPrimitive>()
            + 2 * ARC_HEADER
            + 8 * size_of::<Vec<[f32; 2]>>()
            + multiply(primitive.texcoords.len(), size_of::<Vec<[f32; 2]>>())?,
    )
}
pub(crate) fn register_primitive(
    p: &Arc<VerifiedPrimitive>,
    phase: &mut CpuReservation,
) -> TraceResult<()> {
    let decoded = p.decoded_arc();
    let bytes = add(
        size_of::<DecodedPrimitive>() + ARC_HEADER,
        geometry_bytes(&decoded, true, &|| false)?,
    )?;
    phase.bind_arc(&decoded, bytes).map_err(|e| e.to_string())?;
    phase
        .bind_arc(p, size_of::<VerifiedPrimitive>() + ARC_HEADER)
        .map_err(|e| e.to_string())
}
pub(crate) fn mip_output_peak(t: &TextureAsset) -> TraceResult<usize> {
    let bytes = usize::try_from(t.mip_output_bytes().map_err(|e| e.to_string())?)
        .map_err(|_| "mip size overflow")?;
    add(
        bytes,
        add(
            size_of::<VerifiedTextureMips>() + ARC_HEADER,
            multiply(
                t.mips.len().max(4),
                2 * size_of::<DecodedTextureMip>()
                    + 2 * ARC_HEADER
                    + 2 * size_of::<Arc<DecodedTextureMip>>(),
            )?,
        )?,
    )
}
pub(crate) fn register_mips(
    p: &Arc<VerifiedTextureMips>,
    phase: &mut CpuReservation,
) -> TraceResult<()> {
    for mip in p.iter() {
        let bytes = add(
            size_of::<DecodedTextureMip>() + ARC_HEADER,
            mip.capacity_bytes() as usize,
        )?;
        phase.bind_arc(mip, bytes).map_err(|e| e.to_string())?;
    }
    let direct = usize::try_from(p.direct_layout_bytes()).map_err(|_| "mip layout overflow")?;
    phase
        .bind_arc(p, add(direct, ARC_HEADER)?)
        .map_err(|e| e.to_string())
}
