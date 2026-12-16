//! CPU-only Effect presentation helpers shared by Scene and asset preview.
//!
//! Callers supply already authorized immutable descriptors and prepared resources.
//! No ProjectSession, UI Widget, GPU device or submit lives here.
use cell_3d::{
    asset::*,
    effects::*,
    projection::{ResourceVersion, WorldBounds},
    runtime::TimeSample,
};
use render::effects::*;
use std::{collections::BTreeMap, sync::Arc};

pub fn resolve(
    reference: &AssetRef,
    current: &BTreeMap<db::AssetId, ResourceVersion>,
) -> Option<ResourceVersion> {
    reference
        .revision
        .map(|revision| ResourceVersion {
            asset: reference.asset,
            revision,
        })
        .or_else(|| current.get(&reference.asset).copied())
}
/// CPU decode only, using the already authorized snapshot; no runtime source paths or writes.
pub fn build_render_resources<'a>(
    asset: &EffectAsset,
    version: impl Fn(&AssetRef) -> Option<ResourceVersion>,
    texture: impl Fn(ResourceVersion) -> Option<&'a TextureAsset>,
    model: impl Fn(ResourceVersion) -> Option<&'a ModelAsset>,
    block: impl Fn(&DataBlock) -> Option<&'a [u8]>,
    prepared: &cell_resources::PreparedResources,
) -> Result<EffectRenderResources, String> {
    let mut result = EffectRenderResources::default();
    let mut decoded = BTreeMap::<ResourceVersion, Arc<DecodedTextureMip>>::new();
    let mut texture_bytes = 0u64;
    for resource in &asset.resources {
        if let EffectResourceSource::Builtin { builtin } = &resource.source {
            if resource.kind == ResourceKind::Texture {
                let value = Arc::new(
                    decode_builtin_texture(builtin)
                        .ok_or_else(|| format!("未知内置特效贴图：{builtin}"))?,
                );
                if value.bytes().len() as u64 > 64 * 1024 * 1024 - texture_bytes {
                    return Err("特效贴图超过CPU工作集预算".into());
                }
                texture_bytes += value.bytes().len() as u64;
                result.textures.insert(resource.id.clone(), value);
            }
            continue;
        }
        let EffectResourceSource::Asset(reference) = &resource.source else {
            return Err("未解析的特效资源别名".into());
        };
        let v = version(reference).ok_or("特效依赖版本未解析")?;
        if resource.kind == ResourceKind::Texture {
            // Volume mask slots are linear data. Their atlas has exactly one mip and no
            // color-space conversion; the renderer binds the allocation's linear view.
            for volume in asset
                .volumes
                .iter()
                .filter(|v| v.mask.texture == resource.id)
            {
                let source = texture(v).ok_or("体积遮罩贴图缺失")?;
                let base = source.mips.first().ok_or("体积遮罩没有像素")?;
                if source.format != PixelFormat::Rgba8Unorm || source.mips.len() != 1 {
                    return Err("体积遮罩必须为单级 RGBA8 线性切片图集".into());
                }
                volume
                    .mask
                    .validate_dimensions(base.width, base.height)
                    .map_err(|e| e.to_string())?;
            }
            let value = if let Some(value) = decoded.get(&v) {
                value.clone()
            } else {
                let source = texture(v).ok_or("特效贴图缺失")?;
                let base = source.mips.first().ok_or("特效贴图没有像素")?;
                if base.width > 2048 || base.height > 2048 {
                    return Err("特效贴图边长超过2048".into());
                }
                let value = if let Some(shared) = prepared.mips(v, source) {
                    shared.first().ok_or("共享贴图没有mip")?.clone()
                } else {
                    Arc::new(
                        source
                            .decode_mip(0, 64 * 1024 * 1024 - texture_bytes, &block)
                            .map_err(|e| e.to_string())?,
                    )
                };
                if value.bytes().len() as u64 > 64 * 1024 * 1024 - texture_bytes {
                    return Err("特效贴图超过CPU工作集预算".into());
                }
                texture_bytes += value.bytes().len() as u64;
                decoded.insert(v, value.clone());
                value
            };
            if let Some(shared) = texture(v).and_then(|source| prepared.mips(v, source)) {
                result
                    .verified_textures
                    .insert(resource.id.clone(), shared.clone());
            }
            result.textures.insert(resource.id.clone(), value);
        }
    }
    let mut geometry_bytes = 0u64;
    let mut triangles = 0usize;
    for surface in &asset.surfaces {
        if let SurfaceGeometry::ModelPrimitive {
            model: model_id,
            node,
            primitive,
        } = &surface.geometry
        {
            let key = EffectPrimitiveKey {
                model: model_id.clone(),
                node: node.clone(),
                primitive: primitive.clone(),
            };
            if result.primitives.contains_key(&key) {
                continue;
            }
            let resource = asset
                .resources
                .iter()
                .find(|r| r.id == *model_id)
                .ok_or("特效代理模型未声明")?;
            let EffectResourceSource::Asset(reference) = &resource.source else {
                return Err("代理模型别名未解析".into());
            };
            let version = version(reference).ok_or("代理模型版本未解析")?;
            let source = model(version).ok_or("代理模型缺失")?;
            let owner = source
                .nodes
                .iter()
                .find(|n| n.id == *node)
                .ok_or("代理节点不属于该模型")?;
            let mesh = source
                .meshes
                .iter()
                .find(|m| Some(&m.id) == owner.mesh.as_ref())
                .ok_or("代理节点没有Mesh")?;
            if !mesh.primitives.iter().any(|p| p.id == *primitive) {
                return Err("代理Primitive不属于该节点".into());
            }
            let value = if let Some(shared) = prepared.primitive(
                &cell_3d::projection::PrimitiveKey {
                    model: version,
                    primitive: primitive.clone(),
                },
                source,
            ) {
                if source
                    .primitive_output_bytes(primitive)
                    .map_err(|e| e.to_string())?
                    > 8 * 1024 * 1024 - geometry_bytes
                {
                    return Err("特效几何超过CPU工作集预算".into());
                }
                result
                    .verified_primitives
                    .insert(key.clone(), shared.clone());
                shared.decoded_arc()
            } else {
                Arc::new(
                    source
                        .decode_primitive(primitive, 8 * 1024 * 1024 - geometry_bytes, &block)
                        .map_err(|e| e.to_string())?,
                )
            };
            if value.joints.is_some() || value.weights.is_some() || value.texcoords.is_empty() {
                return Err("特效代理仅支持有UV0的静态几何".into());
            }
            triangles += value.indices.len() / 3;
            if triangles > 20_000 {
                return Err("特效代理三角形超过20000".into());
            }
            geometry_bytes += value.positions.len() as u64 * 20 + value.indices.len() as u64 * 4;
            if geometry_bytes > 8 * 1024 * 1024 {
                return Err("特效代理超过8MiB".into());
            }
            result.primitives.insert(key, value);
        }
    }
    Ok(result)
}
fn include(bounds: &mut Option<WorldBounds>, p: [f64; 3], radius: f64) {
    let value = bounds.get_or_insert(WorldBounds { min: p, max: p });
    for (i, coordinate) in p.into_iter().enumerate() {
        value.min[i] = value.min[i].min(coordinate - radius);
        value.max[i] = value.max[i].max(coordinate + radius);
    }
}
pub fn program_bounds(
    program: &EffectProgram,
    resources: &EffectRenderResources,
) -> Result<Option<WorldBounds>, String> {
    program_bounds_instance(program, resources, &EffectInstance::default())
}
pub fn program_bounds_instance(
    program: &EffectProgram,
    resources: &EffectRenderResources,
    instance: &EffectInstance,
) -> Result<Option<WorldBounds>, String> {
    let a = program.asset();
    let mut times = Vec::new();
    for k in 0..=16 {
        times.push(f64::from(a.duration_ticks) * k as f64 / 16.);
    }
    for e in a.emitters() {
        times.push(f64::from(e.window[0]) + f64::from(e.lifetime_ticks[1]) / 2.);
        for b in &e.bursts {
            times.push(f64::from(b.tick) + 1.);
            times.push(f64::from(b.tick) + f64::from(e.lifetime_ticks[1]) / 2.);
        }
    }
    for s in &a.surfaces {
        times.push(f64::from(s.window[0]));
        times.push(f64::from(s.window[0]) + 0.5 * f64::from(s.window[1] - s.window[0]));
        for k in &s.scale_over_phase {
            times.push(f64::from(s.window[0]) + k.u * f64::from(s.window[1] - s.window[0]));
        }
    }
    let mut bounds = None;
    for (index, t) in times.into_iter().enumerate() {
        let f = program
            .evaluate(
                TimeSample::from_ticks(t, 0).map_err(|e| e.to_string())?,
                instance,
            )
            .map_err(|e| e.to_string())?;
        if index == 0 {
            for draw in &f.fluid {
                let world = transformed_bounds(fluid_bounds(&draw.definition), draw.local_to_world);
                bounds = Some(bounds.map_or(world, |prev| union(prev, world)));
            }
            for draw in &f.fire {
                if let Some(local) = simulation_bounds(&draw.definition) {
                    let world = transformed_bounds(local, draw.local_to_world);
                    bounds = Some(bounds.map_or(world, |prev| union(prev, world)));
                }
            }
        }
        for volume in &f.volumes {
            for x in [volume.bounds_min[0], volume.bounds_max[0]] {
                for y in [volume.bounds_min[1], volume.bounds_max[1]] {
                    for z in [volume.bounds_min[2], volume.bounds_max[2]] {
                        include(
                            &mut bounds,
                            transform_point(volume.local_to_world, [x, y, z]),
                            0.,
                        );
                    }
                }
            }
        }
        for p in f.particles {
            include(&mut bounds, p.position, p.size * 0.5);
        }
        for s in f.surfaces {
            let points: Vec<[f64; 3]> = match &s.geometry {
                SurfaceGeometry::Quad { size } => vec![
                    [-size[0] / 2., -size[1] / 2., 0.],
                    [size[0] / 2., size[1] / 2., 0.],
                    [-size[0] / 2., size[1] / 2., 0.],
                    [size[0] / 2., -size[1] / 2., 0.],
                ],
                SurfaceGeometry::CylinderShell {
                    radius,
                    height,
                    pivot,
                    ..
                } => {
                    let top = match pivot {
                        CylinderPivot::Center => height / 2.,
                        CylinderPivot::Top => 0.,
                        CylinderPivot::Bottom => *height,
                    };
                    let mut p = Vec::new();
                    for x in [-*radius, *radius] {
                        for y in [top - height, top] {
                            for z in [-*radius, *radius] {
                                p.push([x, y, z]);
                            }
                        }
                    }
                    p
                }
                SurfaceGeometry::ModelPrimitive {
                    model,
                    node,
                    primitive,
                } => resources
                    .primitives
                    .get(&EffectPrimitiveKey {
                        model: model.clone(),
                        node: node.clone(),
                        primitive: primitive.clone(),
                    })
                    .map(|p| p.positions.iter().map(|p| p.map(f64::from)).collect())
                    .unwrap_or_default(),
            };
            for p in points {
                include(&mut bounds, transform_point(s.transform, p), 0.);
            }
        }
    }
    Ok(bounds)
}

/// 取景使用对象的旋转包围球，发射器额外给上浮的烟火留空间。
pub fn fire_object_bounds(object: &FireObject) -> Option<WorldBounds> {
    let box_radius = |size: [f32; 3]| size.into_iter().map(|x| x * x).sum::<f32>().sqrt() * 0.5;
    let (position, radius) = match &object.kind {
        FireObjectKind::Emitter(e) => (
            e.position,
            if e.burst_mode {
                e.burst.radius
            } else {
                match e.shape {
                    FireShape::Sphere | FireShape::Disk => e.radius,
                    FireShape::Torus => e.radius * 1.4,
                    FireShape::Box => box_radius(e.size),
                }
            },
        ),
        FireObjectKind::Force(force) => match force.field {
            FireForceField::Vortex { center, radius, .. }
            | FireForceField::Radial { center, radius, .. } => (center, radius),
            _ => return None,
        },
        FireObjectKind::Collider(collider) => (
            collider.position,
            match collider.effective_shape() {
                FireColliderShape::Ellipsoid { radii } => radii.into_iter().fold(0., f32::max),
                FireColliderShape::Sphere { radius } => radius,
                FireColliderShape::Box { size } => box_radius(size),
            },
        ),
    };
    let radius = f64::from(radius);
    let position = position.map(f64::from);
    let mut bounds = WorldBounds {
        min: position.map(|p| p - radius),
        max: position.map(|p| p + radius),
    };
    if matches!(object.kind, FireObjectKind::Emitter(_)) {
        let padding = radius.max(0.25);
        bounds.min = position.map(|p| p - 2. * padding);
        bounds.min[1] = position[1] - radius;
        bounds.max = position.map(|p| p + 2. * padding);
        bounds.max[1] = position[1] + 5. * padding;
    }
    Some(bounds)
}

/// Stable camera framing for the authored tank, including an initially dry bed.
/// Do not refit the camera every time a wave crosses the domain.
pub fn fluid_bounds(settings: &FluidSystemDefinition) -> WorldBounds {
    WorldBounds {
        min: [-4., 0., -4.],
        max: [4., f64::from(settings.initial_depth) + 1.25, 4.],
    }
}

pub fn simulation_bounds(settings: &FireSimulationDefinition) -> Option<WorldBounds> {
    settings
        .objects
        .iter()
        .filter(|object| object.enabled)
        .filter_map(fire_object_bounds)
        .reduce(union)
}

pub fn union(a: WorldBounds, b: WorldBounds) -> WorldBounds {
    WorldBounds {
        min: std::array::from_fn(|i| a.min[i].min(b.min[i])),
        max: std::array::from_fn(|i| a.max[i].max(b.max[i])),
    }
}

pub fn transformed_bounds(local: WorldBounds, transform: [[f64; 4]; 4]) -> WorldBounds {
    let mut bounds = None;
    for x in [local.min[0], local.max[0]] {
        for y in [local.min[1], local.max[1]] {
            for z in [local.min[2], local.max[2]] {
                include(&mut bounds, transform_point(transform, [x, y, z]), 0.);
            }
        }
    }
    bounds.expect("eight transformed corners")
}

#[test]
fn fire_framing_uses_scaled_major_radius_independent_of_rotation() {
    let object = FireObject::new(
        LocalId::new("collider").unwrap(),
        "椭球",
        FireObjectKind::Collider(FireCollider {
            shape: FireColliderShape::Sphere { radius: 0.5 },
            scale: [1., 4., 0.5],
            position: [1., 2., 3.],
            rotation: [10., 20., 30.],
        }),
    );
    let bounds = fire_object_bounds(&object).unwrap();
    assert_eq!(bounds.min, [-1., 0., 1.]);
    assert_eq!(bounds.max, [3., 4., 5.]);
}
