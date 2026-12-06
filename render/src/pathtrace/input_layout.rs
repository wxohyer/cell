//! Directly owned tracing-input layouts and fallible, cancellable helpers.
//! Shared `Arc` payloads (`VerifiedTextureMips` / `DecodedPrimitive`) avoid deep copies.
use super::input::*;
use cell_3d::asset::{DecodedPrimitive, DecodedTextureMip, PixelFormat, TexturePixels};
use std::mem::{align_of, size_of};

fn add(a: usize, b: usize) -> TraceResult<usize> {
    a.checked_add(b).ok_or("CPU scene layout overflow".into())
}

pub fn tree_node_bytes<K, V>() -> TraceResult<usize> {
    let alignment = align_of::<K>()
        .max(align_of::<V>())
        .max(align_of::<usize>());
    let slots = add(size_of::<K>(), size_of::<V>())?
        .checked_mul(11)
        .ok_or("CPU tree layout overflow")?;
    add(add(slots, 13 * size_of::<usize>() + 4)?, 8 * alignment)
}

pub fn tree_layout_bytes<K, V>(entries: usize) -> TraceResult<usize> {
    if entries == 0 {
        return Ok(0);
    }
    add(entries, 1)?
        .checked_mul(tree_node_bytes::<K, V>()?)
        .ok_or_else(|| "CPU tree layout overflow".into())
}

fn vector<T>(values: &Vec<T>, retained: bool) -> TraceResult<usize> {
    (if retained {
        values.capacity()
    } else {
        values.len()
    })
    .checked_mul(size_of::<T>())
    .ok_or("CPU scene layout overflow".into())
}

fn string(value: &String, retained: bool) -> usize {
    if retained {
        value.capacity()
    } else {
        value.len()
    }
}

fn check(cancelled: &dyn Fn() -> bool) -> TraceResult<()> {
    if cancelled() {
        Err("CPU scene copy cancelled".into())
    } else {
        Ok(())
    }
}

fn optional<T>(value: &Option<Vec<T>>, retained: bool) -> TraceResult<usize> {
    value.as_ref().map_or(Ok(0), |v| vector(v, retained))
}

pub fn geometry_bytes(
    g: &DecodedPrimitive,
    retained: bool,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<usize> {
    let fields = [
        vector(&g.positions, retained)?,
        optional(&g.normals, retained)?,
        optional(&g.tangents, retained)?,
        vector(&g.texcoords, retained)?,
        optional(&g.colors, retained)?,
        optional(&g.joints, retained)?,
        optional(&g.weights, retained)?,
        vector(&g.indices, retained)?,
    ];
    let mut bytes = fields.into_iter().try_fold(0, add)?;
    for (i, uv) in g.texcoords.iter().enumerate() {
        if i % 64 == 0 {
            check(cancelled)?;
        }
        bytes = add(bytes, vector(uv, retained)?)?;
    }
    Ok(bytes)
}

fn layout<G: std::borrow::Borrow<DecodedPrimitive>>(
    scene: &TraceScene<G>,
    retained: bool,
    environment: bool,
    charge_geometry: bool,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<usize> {
    check(cancelled)?;
    let mut bytes = size_of::<TraceScene<G>>();
    for amount in [
        string(&scene.name, retained),
        vector(&scene.meshes, retained)?,
        vector(&scene.instances, retained)?,
        vector(&scene.materials, retained)?,
        vector(&scene.textures, retained)?,
        vector(&scene.lights, retained)?,
        vector(&scene.diagnostics, retained)?,
        if environment {
            vector(&scene.environment.pixels, retained)?
        } else {
            size_of::<[f32; 3]>()
        },
    ] {
        bytes = add(bytes, amount)?;
    }
    for mesh in &scene.meshes {
        check(cancelled)?;
        bytes = add(bytes, string(&mesh.name, retained))?;
        if charge_geometry {
            bytes = add(
                bytes,
                geometry_bytes(mesh.geometry.borrow(), retained, cancelled)?,
            )?;
        }
    }
    for material in &scene.materials {
        check(cancelled)?;
        bytes = add(bytes, string(&material.name, retained))?;
    }
    for texture in &scene.textures {
        check(cancelled)?;
        match texture {
            TraceTexture::Authored { mips } => {
                bytes = add(bytes, vector(mips, retained)?)?;
                for mip in mips {
                    check(cancelled)?;
                    bytes = add(
                        bytes,
                        if retained {
                            mip.capacity_bytes() as usize
                        } else {
                            mip.bytes().len()
                        },
                    )?;
                }
            }
            // Shared `Arc<VerifiedTextureMips>` owns zero private heap in this scene wrapper.
            TraceTexture::Shared { .. } => {}
        }
    }
    for diagnostic in &scene.diagnostics {
        check(cancelled)?;
        bytes = add(bytes, string(diagnostic, retained))?;
    }
    Ok(bytes)
}

pub fn retained_scene_bytes(scene: &TraceScene) -> TraceResult<usize> {
    layout(scene, true, true, true, &|| false)
}

pub fn retained_shared_scene_bytes<G: std::borrow::Borrow<DecodedPrimitive>>(
    scene: &TraceScene<G>,
    charge_geometry: bool,
) -> TraceResult<usize> {
    layout(scene, true, true, charge_geometry, &|| false)
}

pub fn estimate_scene_copy(
    scene: &TraceScene,
    environment: bool,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<usize> {
    layout(scene, false, environment, true, cancelled)
}

pub fn reserve<T>(count: usize) -> TraceResult<Vec<T>> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(count)
        .map_err(|_| "cannot allocate CPU scene copy")?;
    if values.capacity() != count {
        return Err("CPU scene copy capacity differs from forecast".into());
    }
    Ok(values)
}

fn copy<T: Copy>(values: &[T], cancelled: &dyn Fn() -> bool) -> TraceResult<Vec<T>> {
    check(cancelled)?;
    let mut result = reserve(values.len())?;
    for part in values.chunks(4096) {
        check(cancelled)?;
        result.extend_from_slice(part);
    }
    Ok(result)
}

fn copy_option<T: Copy>(
    values: &Option<Vec<T>>,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<Option<Vec<T>>> {
    values.as_ref().map(|v| copy(v, cancelled)).transpose()
}

pub fn copy_string(value: &str, cancelled: &dyn Fn() -> bool) -> TraceResult<String> {
    String::from_utf8(copy(value.as_bytes(), cancelled)?)
        .map_err(|_| "invalid UTF-8 in CPU scene copy".into())
}

pub fn copy_mip(
    mip: &DecodedTextureMip,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<DecodedTextureMip> {
    Ok(DecodedTextureMip {
        width: mip.width,
        height: mip.height,
        pixels: match mip.format() {
            PixelFormat::Rgba8Unorm => TexturePixels::Rgba8Unorm(copy(mip.bytes(), cancelled)?),
            PixelFormat::Rgba16Float => TexturePixels::Rgba16Float(copy(mip.bytes(), cancelled)?),
        },
    })
}

pub fn copy_geometry(
    g: &DecodedPrimitive,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<DecodedPrimitive> {
    let mut texcoords = reserve(g.texcoords.len())?;
    for uv in &g.texcoords {
        texcoords.push(copy(uv, cancelled)?);
    }
    Ok(DecodedPrimitive {
        positions: copy(&g.positions, cancelled)?,
        normals: copy_option(&g.normals, cancelled)?,
        tangents: copy_option(&g.tangents, cancelled)?,
        texcoords,
        colors: copy_option(&g.colors, cancelled)?,
        joints: copy_option(&g.joints, cancelled)?,
        weights: copy_option(&g.weights, cancelled)?,
        indices: copy(&g.indices, cancelled)?,
    })
}

pub fn copy_scene(
    scene: &TraceScene,
    include_environment: bool,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<TraceScene> {
    check(cancelled)?;
    let mut meshes = reserve(scene.meshes.len())?;
    for m in &scene.meshes {
        meshes.push(TraceMesh {
            name: copy_string(&m.name, cancelled)?,
            geometry: copy_geometry(&m.geometry, cancelled)?,
        });
    }
    let mut instances = reserve(scene.instances.len())?;
    for inst in &scene.instances {
        check(cancelled)?;
        instances.push(inst.clone());
    }
    let mut materials = reserve(scene.materials.len())?;
    for mat in &scene.materials {
        let mut cloned = mat.clone();
        cloned.name = copy_string(&mat.name, cancelled)?;
        materials.push(cloned);
    }
    let mut textures = reserve(scene.textures.len())?;
    for tex in &scene.textures {
        match tex {
            TraceTexture::Authored { mips } => {
                let mut copied = reserve(mips.len())?;
                for mip in mips {
                    copied.push(copy_mip(mip, cancelled)?);
                }
                textures.push(TraceTexture::Authored { mips: copied });
            }
            TraceTexture::Shared { mips } => {
                textures.push(TraceTexture::Shared { mips: mips.clone() });
            }
        }
    }
    let mut lights = reserve(scene.lights.len())?;
    for light in &scene.lights {
        check(cancelled)?;
        lights.push(light.clone());
    }
    let mut diagnostics = reserve(scene.diagnostics.len())?;
    for d in &scene.diagnostics {
        diagnostics.push(copy_string(d, cancelled)?);
    }
    let environment = if include_environment {
        TraceEnvironment {
            width: scene.environment.width,
            height: scene.environment.height,
            pixels: copy(&scene.environment.pixels, cancelled)?,
            intensity: scene.environment.intensity,
            rotation: scene.environment.rotation,
        }
    } else {
        TraceEnvironment::default()
    };
    Ok(TraceScene {
        name: copy_string(&scene.name, cancelled)?,
        meshes,
        instances,
        materials,
        textures,
        lights,
        environment,
        default_camera: scene.default_camera,
        diagnostics,
    })
}
