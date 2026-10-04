//! Read-only canonical Cell resources and bounded self-contained source adapters.
use crate::input::*;
use cell_3d::{asset::*, projection::*};
use cell_3d_tools::{
    BlobSink, DependencyRequest, ImportControl, ImportError, ImportFuture, ImportOptions,
    SourceResolver,
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use db::{AssetId, AssetRevisionId, BlobId};
use math::core::Affine3d;
use render::three_d::SceneRenderSource;
use std::{collections::BTreeMap, io::Cursor, sync::Arc};

const MAX_INPUT_BYTES: usize = 64 * 1024 * 1024;
const MAX_DECODED_BYTES: u64 = 128 * 1024 * 1024;

struct NoExternal;
impl SourceResolver for NoExternal {
    fn resolve<'a>(&'a mut self, _request: &'a DependencyRequest) -> ImportFuture<'a, Arc<[u8]>> {
        Box::pin(async {
            Err(ImportError::Unsupported(
                "only self-contained GLB is supported; external dependencies are disabled".into(),
            ))
        })
    }
}
#[derive(Default)]
struct MemorySink {
    blocks: BTreeMap<BlobId, Arc<[u8]>>,
    bytes: usize,
}
impl BlobSink for MemorySink {
    fn emit<'a>(&'a mut self, bytes: &'a [u8]) -> ImportFuture<'a, BlobId> {
        Box::pin(async move {
            let id = BlobId::for_bytes(bytes);
            if !self.blocks.contains_key(&id) {
                if self
                    .bytes
                    .checked_add(bytes.len())
                    .is_none_or(|v| v > 256 * 1024 * 1024)
                {
                    return Err(ImportError::Budget("in-memory GLB blocks"));
                }
                self.bytes += bytes.len();
                self.blocks.insert(id, Arc::from(bytes));
            }
            Ok(id)
        })
    }
}
struct MemorySource {
    assets: BTreeMap<AssetId, (AssetRevisionId, AssetData)>,
    blocks: BTreeMap<BlobId, Arc<[u8]>>,
}
impl SceneRenderSource for MemorySource {
    fn resolve(&self, r: &AssetRef) -> Option<ResourceVersion> {
        let (revision, _) = self.assets.get(&r.asset)?;
        (r.revision.is_none() || r.revision == Some(*revision)).then_some(ResourceVersion {
            asset: r.asset,
            revision: *revision,
        })
    }
    fn model(&self, v: ResourceVersion) -> Option<&ModelAsset> {
        match self.assets.get(&v.asset)? {
            (r, AssetData::Model(m)) if *r == v.revision => Some(m),
            _ => None,
        }
    }
    fn material(&self, v: ResourceVersion) -> Option<&MaterialAsset> {
        match self.assets.get(&v.asset)? {
            (r, AssetData::Material(m)) if *r == v.revision => Some(m),
            _ => None,
        }
    }
    fn texture(&self, v: ResourceVersion) -> Option<&TextureAsset> {
        match self.assets.get(&v.asset)? {
            (r, AssetData::Texture(m)) if *r == v.revision => Some(m),
            _ => None,
        }
    }
    fn block(&self, b: &DataBlock) -> Option<&[u8]> {
        self.blocks.get(&b.blob).map(AsRef::as_ref)
    }
}

pub async fn import_glb(bytes: &[u8]) -> TraceResult<TraceScene> {
    import_glb_with_cancel(bytes, &|| false).await
}
pub async fn import_glb_with_cancel(
    bytes: &[u8],
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<TraceScene> {
    if bytes.len() > MAX_INPUT_BYTES || bytes.get(..4) != Some(b"glTF".as_slice()) {
        return Err("expected a self-contained GLB up to 64 MiB".into());
    }
    let mut options = ImportOptions::new("raytrace.readonly", "model.glb");
    options.limits.max_root_bytes = MAX_INPUT_BYTES as u64;
    options.limits.max_input_bytes = MAX_INPUT_BYTES as u64;
    options.limits.max_json_bytes = 4 * 1024 * 1024;
    options.limits.max_decoded_bytes = MAX_DECODED_BYTES;
    options.limits.max_output_bytes = 256 * 1024 * 1024;
    options.limits.max_working_bytes = 256 * 1024 * 1024;
    options.limits.max_indices = 600_000;
    options.limits.max_vertices = 600_000;
    options.limits.max_assets = 1024;
    options.limits.max_objects = 4096;
    options.limits.max_image_dimension = 4096;
    options.limits.max_image_pixels = 4_194_304;
    let mut sink = MemorySink::default();
    let mut ids = SystemIdGenerator;
    let draft = cell_3d_tools::import_static_gltf(
        bytes,
        &options,
        &mut NoExternal,
        &mut sink,
        &mut ids,
        &ImportControl::new(cancelled),
    )
    .await
    .map_err(|e| e.to_string())?;
    if cancelled() {
        return Err("GLB import cancelled".into());
    }
    // Optional material extensions may be representational losses in Cell's importer. The
    // experiment refuses such files instead of claiming its image preserves their appearance.
    let losses: Vec<_> = draft
        .outcomes
        .iter()
        .flat_map(|o| &o.losses)
        .filter(|l| l.feature.starts_with("KHR_") || l.feature.starts_with("EXT_"))
        .map(|l| format!("{}: {}", l.feature, l.description))
        .collect();
    if !losses.is_empty() {
        return Err(format!("unsupported GLB extensions: {}", losses.join("; ")));
    }
    let identities: BTreeMap<_, _> = draft
        .assets
        .iter()
        .map(|a| {
            (
                a.key.clone(),
                (ids.generate::<AssetId>(), ids.generate::<AssetRevisionId>()),
            )
        })
        .collect();
    let mut source = MemorySource {
        assets: BTreeMap::new(),
        blocks: sink.blocks,
    };
    let mut model_id = None;
    for asset in &draft.assets {
        if cancelled() {
            return Err("GLB import cancelled".into());
        }
        let bindings = asset
            .bindings
            .iter()
            .map(|(role, key)| {
                identities
                    .get(key)
                    .map(|(asset, _)| {
                        (
                            role.clone(),
                            AssetRef {
                                asset: *asset,
                                revision: None,
                            },
                        )
                    })
                    .ok_or_else(|| "unresolved import binding".to_owned())
            })
            .collect::<TraceResult<BTreeMap<_, _>>>()?;
        let doc = asset
            .document
            .resolve(&bindings)
            .map_err(|e| e.to_string())?;
        let (id, revision) = identities[&asset.key];
        if matches!(doc.data, AssetData::Model(_)) {
            if model_id.is_some() {
                return Err("multiple model roots are not supported".into());
            }
            model_id = Some(ResourceVersion {
                asset: id,
                revision,
            });
        }
        source.assets.insert(id, (revision, doc.data));
    }
    let version = model_id.ok_or("GLB produced no Model")?;
    let model = source.model(version).ok_or("missing imported Model")?;
    let mut result = from_model_with_cancel(
        &Versioned {
            version,
            document: model.clone(),
        },
        &source,
        cancelled,
    )?;
    result.name = draft.prefab.name;
    for warning in draft.warnings {
        result
            .diagnostics
            .push(format!("{}: {}", warning.code, warning.message));
    }
    for loss in draft.outcomes.into_iter().flat_map(|o| o.losses) {
        result
            .diagnostics
            .push(format!("{}: {}", loss.feature, loss.description));
    }
    Ok(result)
}

/// Consumes the caller's frozen, authorized canonical resource set; never reads a Project head.
pub fn from_model(
    model: &Versioned<ModelAsset>,
    source: &dyn SceneRenderSource,
) -> TraceResult<TraceScene> {
    from_model_with_cancel(model, source, &|| false)
}
pub fn from_model_with_cancel(
    model: &Versioned<ModelAsset>,
    source: &dyn SceneRenderSource,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<TraceScene> {
    if model.document.skinning.is_some() {
        return Err(
            "skinned models require explicit frozen-pose geometry; first version is static".into(),
        );
    }
    let projection = project_static_model(model, ProjectionLimits::default(), cancelled)
        .map_err(|e| e.to_string())?;
    let mut result = TraceScene {
        name: "Imported model".into(),
        ..Default::default()
    };
    result.materials.push(TraceMaterial {
        name: "Default material".into(),
        base_color: [1.; 4],
        metallic: 0.,
        roughness: 0.8,
        ..Default::default()
    });
    let mut meshes = BTreeMap::<LocalId, usize>::new();
    let mut materials = BTreeMap::<ResourceVersion, usize>::new();
    let mut textures = BTreeMap::<ResourceVersion, usize>::new();
    let mut decoded = 0u64;
    for draw in &projection.draws {
        if cancelled() {
            return Err("model adaptation cancelled".into());
        }
        if draw.skin_palette.is_some() {
            return Err("skinned draw cannot be silently flattened".into());
        }
        let mesh = if let Some(i) = meshes.get(&draw.geometry.primitive) {
            *i
        } else {
            let budget = model
                .document
                .primitive_output_bytes(&draw.geometry.primitive)
                .map_err(|e| e.to_string())?;
            decoded = decoded
                .checked_add(budget)
                .ok_or("decode budget overflow")?;
            if decoded > MAX_DECODED_BYTES {
                return Err("decoded model budget exceeded".into());
            }
            let geometry = model
                .document
                .decode_primitive(&draw.geometry.primitive, budget, |b| source.block(b))
                .map_err(|e| e.to_string())?;
            let i = result.meshes.len();
            result.meshes.push(TraceMesh {
                name: draw.geometry.primitive.as_str().into(),
                geometry,
            });
            meshes.insert(draw.geometry.primitive.clone(), i);
            i
        };
        let material = if let Some(reference) = draw.material {
            let version = resolve(source, reference)?;
            if let Some(index) = materials.get(&version) {
                *index
            } else {
                let canonical = source.material(version).ok_or("missing frozen Material")?;
                let adapted = adapt_material(
                    canonical,
                    source,
                    &mut textures,
                    &mut result,
                    &mut decoded,
                    cancelled,
                )?;
                let index = result.materials.len();
                result.materials.push(adapted);
                materials.insert(version, index);
                index
            }
        } else {
            0
        };
        let columns = draw.world.columns();
        let mut world = IDENTITY;
        for c in 0..4 {
            world[c][..3].copy_from_slice(&columns[c]);
        }
        result.instances.push(TraceInstance {
            mesh,
            material,
            world,
        });
    }
    add_model_lights(&model.document, &mut result)?;
    if let Some(bounds) = projection.bounds {
        let extent: [f64; 3] = std::array::from_fn(|i| bounds.max[i] - bounds.min[i]);
        if bounds
            .min
            .iter()
            .chain(bounds.max.iter())
            .any(|v| !v.is_finite())
            || extent.iter().any(|v| !v.is_finite() || *v < 0.)
        {
            return Err("invalid model bounds for default camera fitting".into());
        }
        let center: [f64; 3] = std::array::from_fn(|i| bounds.min[i] + extent[i] * 0.5);
        let direction: [f64; 3] = [1.5, 0.85, 2.8];
        let length = direction.iter().map(|v| v * v).sum::<f64>().sqrt();
        let back = direction.map(|v| v / length);
        let horizontal_length = (back[0] * back[0] + back[2] * back[2]).sqrt();
        let right = [
            back[2] / horizontal_length,
            0.,
            -back[0] / horizontal_length,
        ];
        let up = [
            back[1] * right[2] - back[2] * right[1],
            back[2] * right[0] - back[0] * right[2],
            back[0] * right[1] - back[1] * right[0],
        ];
        let tangent = 20.0f64.to_radians().tan();
        let mut distance = 0.0f64;
        // Square default viewport: fit all model AABB corners in both camera axes.
        // This keeps the current viewing direction without a bounding-sphere margin
        // that leaves elongated models unnecessarily small. Stage bounds are not used.
        for corner in 0..8 {
            let delta: [f64; 3] = std::array::from_fn(|i| {
                if corner & (1 << i) == 0 {
                    -extent[i] * 0.5
                } else {
                    extent[i] * 0.5
                }
            });
            let dot = |axis: [f64; 3]| (0..3).map(|i| delta[i] * axis[i]).sum::<f64>();
            distance = distance.max(dot(back) + dot(right).abs() / tangent);
            distance = distance.max(dot(back) + dot(up).abs() / tangent);
        }
        distance = (distance * 1.1).max(1e-4);
        let position: [f32; 3] = std::array::from_fn(|i| (center[i] + back[i] * distance) as f32);
        if position.iter().any(|v| !v.is_finite()) {
            return Err("fitted model camera exceeds f32 range".into());
        }
        result.default_camera = TraceCamera {
            position,
            target: center.map(|x| x as f32),
            up: [0., 1., 0.],
            fov_y: 40.,
        };
    }
    result.diagnostics.push(
        "Static self-contained source: no animation, skinning, glass or MatCap conversion.".into(),
    );
    Ok(result)
}
fn resolve(source: &dyn SceneRenderSource, r: AssetRef) -> TraceResult<ResourceVersion> {
    let v = source
        .resolve(&r)
        .ok_or("missing frozen resource revision")?;
    if v.asset != r.asset || r.revision.is_some_and(|rev| rev != v.revision) {
        return Err("resource resolver changed exact identity".into());
    }
    Ok(v)
}
fn adapt_material(
    c: &MaterialAsset,
    source: &dyn SceneRenderSource,
    textures: &mut BTreeMap<ResourceVersion, usize>,
    scene: &mut TraceScene,
    decoded: &mut u64,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<TraceMaterial> {
    c.validate().map_err(|e| e.to_string())?;
    let MaterialModel::Pbr {
        base_color,
        metallic,
        roughness,
        emissive,
        normal_scale,
        ..
    } = c.model
    else {
        return Err(
            "Unlit and MatCap are not physical BSDFs; conversion is intentionally unsupported"
                .into(),
        );
    };
    let mut m = TraceMaterial {
        name: "GLB PBR".into(),
        base_color: base_color.map(|x| x as f32),
        metallic: metallic as f32,
        roughness: roughness as f32,
        emissive: emissive.map(|x| x as f32),
        normal_scale: normal_scale as f32,
        double_sided: c.double_sided,
        alpha_cutoff: match c.alpha {
            AlphaMode::Opaque => None,
            AlphaMode::Mask { cutoff } => Some(cutoff as f32),
            AlphaMode::Blend => None,
        },
        alpha_blend: matches!(c.alpha, AlphaMode::Blend),
        ..Default::default()
    };
    if m.alpha_blend {
        scene.diagnostics.push("Alpha Blend uses stochastic coverage; this does not simulate glass refraction or volume transmission.".into());
    }
    for binding in &c.textures {
        if cancelled() {
            return Err("texture adaptation cancelled".into());
        }
        let usage = match binding.usage {
            TextureUsage::BaseColor => 0,
            TextureUsage::MetallicRoughness => 1,
            TextureUsage::Normal => 2,
            TextureUsage::Emissive => 3,
            TextureUsage::Occlusion => {
                scene.diagnostics.push("Occlusion texture intentionally omitted: paths compute geometric indirect occlusion.".into());
                continue;
            }
            TextureUsage::MatCap => return Err("MatCap texture is unsupported".into()),
        };
        let version = resolve(source, binding.texture)?;
        let index = if let Some(i) = textures.get(&version) {
            *i
        } else {
            let t = source.texture(version).ok_or("missing frozen texture")?;
            t.validate().map_err(|e| e.to_string())?;
            let mip = t.mips.first().ok_or("texture without base mip")?;
            let bytes = mip.width as u64 * mip.height as u64 * 4;
            *decoded = decoded.checked_add(bytes).ok_or("texture byte overflow")?;
            if *decoded > MAX_DECODED_BYTES || bytes > 16 * 1024 * 1024 {
                return Err("texture decode budget exceeded".into());
            }
            let image = t
                .decode_mip(0, bytes, |b| source.block(b))
                .map_err(|e| e.to_string())?;
            let i = scene.textures.len();
            scene.textures.push(TraceTexture {
                width: image.width,
                height: image.height,
                rgba8: image.rgba8,
            });
            textures.insert(version, i);
            i
        };
        m.maps[usage] = Some(TraceTextureBinding {
            texture: index,
            uv_set: binding.uv_set,
            transform: binding.transform,
            sampler: binding.sampler,
        });
    }
    Ok(m)
}
fn add_model_lights(model: &ModelAsset, scene: &mut TraceScene) -> TraceResult<()> {
    let Some(lighting) = &model.lighting else {
        return Ok(());
    };
    let nodes: BTreeMap<_, _> = model.nodes.iter().map(|n| (n.id.clone(), n)).collect();
    let mut worlds = BTreeMap::new();
    fn world(
        id: &LocalId,
        nodes: &BTreeMap<LocalId, &ModelNode>,
        worlds: &mut BTreeMap<LocalId, Affine3d>,
        depth: u32,
    ) -> TraceResult<Affine3d> {
        if let Some(w) = worlds.get(id) {
            return Ok(*w);
        }
        if depth > 256 {
            return Err("model light hierarchy depth exceeds 256".into());
        }
        let n = nodes.get(id).ok_or("light node missing")?;
        let p = if let Some(parent) = &n.parent {
            world(parent, nodes, worlds, depth + 1)?
        } else {
            Affine3d::IDENTITY
        };
        let w = p * Affine3d::from_scale_rotation_translation(
            n.transform.scale,
            n.transform.rotation,
            n.transform.translation,
        );
        worlds.insert(id.clone(), w);
        Ok(w)
    }
    for binding in &lighting.bindings {
        let w = world(&binding.node, &nodes, &mut worlds, 0)?;
        let p = w.transform_point([0.; 3]).map(|x| x as f32);
        let direction = w.transform_vector([0., 0., -1.]).map(|x| x as f32);
        let light = &lighting
            .lights
            .iter()
            .find(|l| l.id == binding.light)
            .ok_or("light declaration missing")?
            .light;
        use cell_3d::light::PunctualLight as L;
        let rgb = light.color().map(|v| (v * light.intensity()) as f32);
        scene.lights.push(match light {
            L::Point { range_meters, .. } => TraceLight::Point {
                position: p,
                intensity: rgb,
                range: range_meters.map(|x| x as f32),
            },
            L::Directional { .. } => TraceLight::Directional {
                direction,
                radiance: rgb,
            },
            L::Spot {
                range_meters,
                inner_cone_angle_rad,
                outer_cone_angle_rad,
                ..
            } => TraceLight::Spot {
                position: p,
                direction,
                intensity: rgb,
                range: range_meters.map(|x| x as f32),
                inner_angle: *inner_cone_angle_rad as f32,
                outer_angle: *outer_cone_angle_rad as f32,
            },
        });
    }
    Ok(())
}

/// Reads only a Radiance HDR byte stream, with dimensions checked before float allocation.
pub fn import_hdr(bytes: &[u8]) -> TraceResult<TraceEnvironment> {
    use image::ImageDecoder;
    if bytes.len() > MAX_INPUT_BYTES {
        return Err("HDR source exceeds 64 MiB".into());
    }
    let decoder =
        image::codecs::hdr::HdrDecoder::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let (width, height) = decoder.dimensions();
    if width == 0
        || height == 0
        || width as u64 * height as u64 > 4_194_304
        || decoder.total_bytes() > 64 * 1024 * 1024
    {
        return Err("HDR pixel budget exceeded".into());
    }
    let image = image::DynamicImage::from_decoder(decoder)
        .map_err(|e| e.to_string())?
        .into_rgb32f();
    let pixels: Vec<_> = image.pixels().map(|p| p.0).collect();
    if pixels.iter().flatten().any(|v| !v.is_finite() || *v < 0.) {
        return Err("non-finite or negative HDR input".into());
    }
    Ok(TraceEnvironment {
        width,
        height,
        pixels,
        intensity: 1.,
        rotation: 0.,
    })
}
