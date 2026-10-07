//! Directly owned tracing-input layouts and a fallible, cancellable deep copy.
//! Shared Arc owners are accounted separately by the Host ledger.
use crate::input::*;
use cell_3d::asset::DecodedPrimitive;
use std::mem::size_of;

fn add(a: usize, b: usize) -> TraceResult<usize> {
    a.checked_add(b).ok_or("CPU scene layout overflow".into())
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
pub(crate) fn geometry_bytes(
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
fn layout(
    scene: &TraceScene,
    retained: bool,
    environment: bool,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<usize> {
    check(cancelled)?;
    let mut bytes = size_of::<TraceScene>();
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
        bytes = add(bytes, geometry_bytes(&mesh.geometry, retained, cancelled)?)?;
    }
    for material in &scene.materials {
        check(cancelled)?;
        bytes = add(bytes, string(&material.name, retained))?;
    }
    for texture in &scene.textures {
        check(cancelled)?;
        bytes = add(bytes, vector(&texture.mips, retained)?)?;
        for mip in &texture.mips {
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
    for diagnostic in &scene.diagnostics {
        check(cancelled)?;
        bytes = add(bytes, string(diagnostic, retained))?;
    }
    Ok(bytes)
}
/// Actual capacity bytes, including the Scene object, excluding an outer Arc header.
pub fn retained_scene_bytes(scene: &TraceScene) -> TraceResult<usize> {
    layout(scene, true, true, &|| false)
}
/// Exact requested copy layout before any clone. An omitted environment becomes the
/// normal one-pixel default; the Host replaces it before preparing the derived scene.
pub fn estimate_scene_copy(
    scene: &TraceScene,
    environment: bool,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<usize> {
    layout(scene, false, environment, cancelled)
}
pub(crate) fn reserve<T>(count: usize) -> TraceResult<Vec<T>> {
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
fn copy_string(value: &str, cancelled: &dyn Fn() -> bool) -> TraceResult<String> {
    String::from_utf8(copy(value.as_bytes(), cancelled)?)
        .map_err(|_| "invalid UTF-8 in CPU scene copy".into())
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
    source: &TraceScene,
    environment: bool,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<TraceScene> {
    copy_scene_with_capacity(source, environment, Default::default(), cancelled)
}
/// Additional slots allocated with the initial copy, before appending composition data.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct AdditionalCapacity {
    pub meshes: usize,
    pub materials: usize,
    pub lights: usize,
    pub diagnostics: usize,
}
impl AdditionalCapacity {
    pub fn bytes(self) -> TraceResult<usize> {
        [
            self.meshes
                .checked_mul(size_of::<TraceMesh>() + size_of::<TraceInstance>()),
            self.materials.checked_mul(size_of::<TraceMaterial>()),
            self.lights.checked_mul(size_of::<TraceLight>()),
            self.diagnostics.checked_mul(size_of::<String>()),
        ]
        .into_iter()
        .try_fold(0, |a, b| add(a, b.ok_or("CPU scene layout overflow")?))
    }
}
pub(crate) fn copy_scene_with_capacity(
    source: &TraceScene,
    environment: bool,
    extra: AdditionalCapacity,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<TraceScene> {
    check(cancelled)?;
    let mut meshes = reserve(add(source.meshes.len(), extra.meshes)?)?;
    for mesh in &source.meshes {
        meshes.push(TraceMesh {
            name: copy_string(&mesh.name, cancelled)?,
            geometry: copy_geometry(&mesh.geometry, cancelled)?,
        });
    }
    let mut instances = reserve(add(source.instances.len(), extra.meshes)?)?;
    for instance in &source.instances {
        check(cancelled)?;
        instances.push(instance.clone());
    }
    let mut materials = reserve(add(source.materials.len(), extra.materials)?)?;
    for material in &source.materials {
        check(cancelled)?;
        materials.push(TraceMaterial {
            name: copy_string(&material.name, cancelled)?,
            // The remaining material fields own no heap allocations.
            maps: material.maps.clone(),
            base_color: material.base_color,
            metallic: material.metallic,
            roughness: material.roughness,
            emissive: material.emissive,
            normal_scale: material.normal_scale,
            double_sided: material.double_sided,
            alpha_cutoff: material.alpha_cutoff,
            alpha_blend: material.alpha_blend,
        });
    }
    let mut textures = reserve(source.textures.len())?;
    for texture in &source.textures {
        let mut mips = reserve(texture.mips.len())?;
        for mip in &texture.mips {
            mips.push(cell_3d::asset::DecodedTextureMip {
                width: mip.width,
                height: mip.height,
                pixels: match mip.format() {
                    cell_3d::asset::PixelFormat::Rgba8Unorm => {
                        cell_3d::asset::TexturePixels::Rgba8Unorm(copy(mip.bytes(), cancelled)?)
                    }
                    cell_3d::asset::PixelFormat::Rgba16Float => {
                        cell_3d::asset::TexturePixels::Rgba16Float(copy(mip.bytes(), cancelled)?)
                    }
                },
            });
        }
        textures.push(TraceTexture { mips });
    }
    let mut lights = reserve(add(source.lights.len(), extra.lights)?)?;
    for light in &source.lights {
        check(cancelled)?;
        lights.push(light.clone());
    }
    let mut diagnostics = reserve(add(source.diagnostics.len(), extra.diagnostics)?)?;
    for diagnostic in &source.diagnostics {
        diagnostics.push(copy_string(diagnostic, cancelled)?);
    }
    let copied = TraceScene {
        name: copy_string(&source.name, cancelled)?,
        meshes,
        instances,
        materials,
        textures,
        lights,
        environment: if environment {
            TraceEnvironment {
                width: source.environment.width,
                height: source.environment.height,
                pixels: copy(&source.environment.pixels, cancelled)?,
                intensity: source.environment.intensity,
                rotation: source.environment.rotation,
            }
        } else {
            TraceEnvironment::default()
        },
        default_camera: source.default_camera,
        diagnostics,
    };
    check(cancelled)?;
    Ok(copied)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fallible_copy_preserves_values_and_forecast_matches_requested_capacities() {
        let mut source = crate::samples::material_spheres();
        source.name.reserve(100);
        source.meshes.reserve(10);
        source.textures.push(TraceTexture {
            mips: vec![
                cell_3d::asset::DecodedTextureMip {
                    width: 2,
                    height: 1,
                    pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(vec![31; 8]),
                },
                cell_3d::asset::DecodedTextureMip {
                    width: 1,
                    height: 1,
                    pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(vec![63; 4]),
                },
            ],
        });
        source.textures[0].mips.reserve(5);
        source.textures[0].mips[0]
            .rgba8_bytes_mut()
            .unwrap()
            .reserve(30);
        source.environment = TraceEnvironment {
            width: 8,
            height: 4,
            pixels: vec![[0.2, 0.3, 0.4]; 32],
            intensity: 1.7,
            rotation: 0.3,
        };
        let estimate = estimate_scene_copy(&source, true, &|| false).unwrap();
        assert!(retained_scene_bytes(&source).unwrap() > estimate);
        let copied = copy_scene(&source, true, &|| false).unwrap();
        assert_eq!(retained_scene_bytes(&copied).unwrap(), estimate);
        assert_eq!(copied.meshes[0].geometry, source.meshes[0].geometry);
        assert_eq!(copied.environment.pixels, source.environment.pixels);
        assert_eq!(copied.default_camera, source.default_camera);
        assert_eq!(copied.textures[0].mips, source.textures[0].mips);
        let omitted = copy_scene(&source, false, &|| false).unwrap();
        assert_eq!(
            retained_scene_bytes(&omitted).unwrap(),
            estimate_scene_copy(&source, false, &|| false).unwrap()
        );
        assert_eq!(omitted.environment.pixels.len(), 1);
        assert_eq!(source.environment.pixels.len(), 32);
    }
    #[test]
    fn copying_can_cancel_inside_an_attribute_without_modifying_source() {
        use std::cell::Cell;
        let source = crate::samples::material_spheres();
        let calls = Cell::new(0);
        let cancel = || {
            calls.set(calls.get() + 1);
            calls.get() > 4
        };
        assert!(copy_scene(&source, true, &cancel).is_err());
        assert!(estimate_scene_copy(&source, true, &|| true).is_err());
        assert!(!source.meshes[0].geometry.positions.is_empty());
    }
}
