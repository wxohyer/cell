//! Native worker snapshot for the formal raster renderer. Imported resources
//! remain canonical; only added stage/built-in meshes acquire temporary Models.
use crate::{
    adapters::CanonicalPreview,
    cpu_budget::{CpuBudget, CpuReservation},
    cpu_resources as layout,
    input::{TraceLight, TraceScene},
};
use cell_3d::{asset::*, light::PunctualLight, projection::*};
use cell_3d_tools::{
    ImportControl, PreviewGeometryLimits, encode_preview_geometry, estimate_preview_geometry,
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use db::BlobId;
use math::core::Affine3d;
use render::three_d::{
    PreparedEnvironment, PreparedPreviewLights, PreviewLight, SceneRenderSource, SourceModelOwner,
};
use std::{collections::BTreeMap, mem::size_of, sync::Arc};

#[derive(Debug)]
pub struct RasterPreview {
    source: Arc<RasterResources>,
    projections: Arc<Vec<ModelProjection>>,
    environment: Arc<PreparedEnvironment>,
    lights: PreparedPreviewLights,
    material_slots: Vec<Option<ResourceVersion>>,
    environment_intensity: f32,
    environment_rotation: f32,
}
impl RasterPreview {
    pub fn source(&self) -> &dyn SceneRenderSource {
        self.source.as_ref()
    }
    pub fn projections(&self) -> &[ModelProjection] {
        &self.projections
    }
    pub fn environment(&self) -> &PreparedEnvironment {
        &self.environment
    }
    pub fn lights(&self) -> PreparedPreviewLights {
        self.lights.clone()
    }
    pub fn environment_parameters(&self) -> (f32, f32) {
        (self.environment_intensity, self.environment_rotation)
    }
    pub fn material_slots(&self) -> &[Option<ResourceVersion>] {
        &self.material_slots
    }
    fn direct_layout(&self) -> Result<usize, String> {
        layout::add(
            size_of::<Self>() + layout::ARC_HEADER,
            layout::multiply(
                self.material_slots.capacity(),
                size_of::<Option<ResourceVersion>>(),
            )?,
        )
    }
    /// Temporary material factors for the same built-in preview controls as trace.
    /// Geometry, original resources, IBL and light payload owners are shared.
    pub(crate) fn with_material_factors(
        &self,
        updates: &[(usize, f32, f32)],
        budget: &CpuBudget,
    ) -> Result<Arc<Self>, String> {
        if updates.len() > 128 {
            return Err("raster material override budget exceeded".into());
        }
        for (at, &(index, metallic, roughness)) in updates.iter().enumerate() {
            if self.material_slots.get(index).is_none_or(Option::is_none)
                || !metallic.is_finite()
                || !roughness.is_finite()
                || !(0. ..=1.).contains(&metallic)
                || !(0. ..=1.).contains(&roughness)
                || updates[..at].iter().any(|v| v.0 == index)
            {
                return Err("raster temporary material override is invalid".into());
            }
        }
        let mut root_phase = budget
            .reserve(
                size_of::<RasterResources>()
                    + size_of::<Self>()
                    + 2 * layout::ARC_HEADER
                    + self.material_slots.len() * size_of::<Option<ResourceVersion>>(),
            )
            .map_err(|e| e.to_string())?;
        let mut source = RasterResources {
            inherited: Some(self.source.clone()),
            canonical: None,
            models: BTreeMap::new(),
            blocks: BTreeMap::new(),
            primitives: BTreeMap::new(),
            materials: BTreeMap::new(),
        };
        let mapping_phase = budget
            .reserve(
                size_of::<Vec<(ResourceVersion, ResourceVersion)>>()
                    + updates.len() * size_of::<(ResourceVersion, ResourceVersion)>(),
            )
            .map_err(|e| e.to_string())?;
        let mut mapping = vector(updates.len())?;
        let mut slots = vector(self.material_slots.len())?;
        slots.extend_from_slice(&self.material_slots);
        let mut ids = SystemIdGenerator;
        for &(index, metallic, roughness) in updates {
            let old = self.material_slots[index].expect("validated material slot");
            let original = self
                .source
                .material(old)
                .ok_or("raster preview material disappeared")?;
            if !original.textures.is_empty() {
                return Err(
                    "raster scalar override requires a texture-free temporary material".into(),
                );
            }
            let mut phase = budget
                .reserve(size_of::<MaterialAsset>() + layout::ARC_HEADER)
                .map_err(|e| e.to_string())?;
            let mut material = original.clone();
            let MaterialModel::Pbr {
                metallic: m,
                roughness: r,
                ..
            } = &mut material.model
            else {
                return Err("raster override requires PBR".into());
            };
            *m = f64::from(metallic);
            *r = f64::from(roughness);
            material.validate().map_err(|e| e.to_string())?;
            let material = Arc::new(material);
            phase
                .bind_arc(&material, size_of::<MaterialAsset>() + layout::ARC_HEADER)
                .map_err(|e| e.to_string())?;
            let version = ResourceVersion {
                asset: old.asset,
                revision: ids.generate(),
            };
            add_container_nodes::<ResourceVersion, Arc<MaterialAsset>>(
                &mut root_phase,
                budget,
                source.materials.len(),
            )?;
            source.materials.insert(version, material);
            slots[index] = Some(version);
            mapping.push((old, version));
        }
        let mut upper = size_of::<Vec<ModelProjection>>()
            + layout::ARC_HEADER
            + self.projections.len() * size_of::<ModelProjection>();
        for p in self.projections.iter() {
            upper = layout::add(
                upper,
                layout::projection_layout(p)? - size_of::<ModelProjection>() - layout::ARC_HEADER,
            )?;
        }
        let mut projection_phase = budget.reserve(upper).map_err(|e| e.to_string())?;
        let mut projections = vector(self.projections.len())?;
        for p in self.projections.iter() {
            let mut p = p.clone();
            for draw in &mut p.draws {
                if let Some(reference) = &mut draw.material {
                    if let Some((_, new)) = mapping.iter().find(|(old, _)| {
                        old.asset == reference.asset && Some(old.revision) == reference.revision
                    }) {
                        reference.revision = Some(new.revision);
                    }
                }
            }
            projections.push(p);
        }
        drop(mapping);
        drop(mapping_phase);
        let source = Arc::new(source);
        root_phase
            .bind_arc(&source, source.direct_layout()?)
            .map_err(|e| e.to_string())?;
        let projections = Arc::new(projections);
        let mut actual = size_of::<Vec<ModelProjection>>()
            + layout::ARC_HEADER
            + projections.capacity() * size_of::<ModelProjection>();
        for p in projections.iter() {
            actual = layout::add(
                actual,
                layout::projection_layout(p)? - size_of::<ModelProjection>() - layout::ARC_HEADER,
            )?;
        }
        projection_phase
            .bind_arc(&projections, actual)
            .map_err(|e| e.to_string())?;
        let output = Arc::new(Self {
            source,
            projections,
            environment: self.environment.clone(),
            lights: self.lights.clone(),
            material_slots: slots,
            environment_intensity: self.environment_intensity,
            environment_rotation: self.environment_rotation,
        });
        root_phase
            .bind_arc(&output, output.direct_layout()?)
            .map_err(|e| e.to_string())?;
        Ok(output)
    }
}
#[derive(Debug)]
struct RasterResources {
    inherited: Option<Arc<RasterResources>>,
    canonical: Option<Arc<CanonicalPreview>>,
    models: BTreeMap<ResourceVersion, Arc<ModelAsset>>,
    blocks: BTreeMap<BlobId, Arc<Vec<u8>>>,
    primitives: BTreeMap<PrimitiveKey, Arc<VerifiedPrimitive>>,
    materials: BTreeMap<ResourceVersion, Arc<MaterialAsset>>,
}
impl RasterResources {
    fn direct_layout(&self) -> Result<usize, String> {
        let mut bytes = size_of::<Self>() + layout::ARC_HEADER;
        for part in [
            layout::tree::<ResourceVersion, Arc<ModelAsset>>(self.models.len())?,
            layout::tree::<BlobId, Arc<Vec<u8>>>(self.blocks.len())?,
            layout::tree::<PrimitiveKey, Arc<VerifiedPrimitive>>(self.primitives.len())?,
            layout::tree::<ResourceVersion, Arc<MaterialAsset>>(self.materials.len())?,
        ] {
            bytes = layout::add(bytes, part)?;
        }
        for key in self.primitives.keys() {
            bytes = layout::add(bytes, key.primitive.heap_capacity_bytes())?;
        }
        Ok(bytes)
    }
}
impl SceneRenderSource for RasterResources {
    fn model_owner(&self, version: ResourceVersion) -> Option<SourceModelOwner> {
        self.models
            .get(&version)
            .map(|v| SourceModelOwner::Plain(v.clone()))
            .or_else(|| self.inherited.as_ref()?.model_owner(version))
            .or_else(|| self.canonical.as_ref()?.resources().model_owner(version))
    }
    fn decoded_primitive(&self, key: &PrimitiveKey) -> Option<Arc<VerifiedPrimitive>> {
        self.primitives
            .get(key)
            .cloned()
            .or_else(|| self.inherited.as_ref()?.decoded_primitive(key))
            .or_else(|| self.canonical.as_ref()?.resources().decoded_primitive(key))
    }
    fn decoded_mips(&self, version: ResourceVersion) -> Option<Arc<VerifiedTextureMips>> {
        self.inherited
            .as_ref()
            .and_then(|s| s.decoded_mips(version))
            .or_else(|| self.canonical.as_ref()?.resources().decoded_mips(version))
    }
    fn resolve(&self, reference: &AssetRef) -> Option<ResourceVersion> {
        self.models
            .keys()
            .chain(self.materials.keys())
            .copied()
            .find(|v| {
                v.asset == reference.asset
                    && (reference.revision.is_none() || reference.revision == Some(v.revision))
            })
            .or_else(|| self.inherited.as_ref()?.resolve(reference))
            .or_else(|| self.canonical.as_ref()?.resources().resolve(reference))
    }
    fn model(&self, version: ResourceVersion) -> Option<&ModelAsset> {
        self.models
            .get(&version)
            .map(Arc::as_ref)
            .or_else(|| self.inherited.as_ref()?.model(version))
            .or_else(|| self.canonical.as_ref()?.resources().model(version))
    }
    fn material(&self, version: ResourceVersion) -> Option<&MaterialAsset> {
        self.materials
            .get(&version)
            .map(Arc::as_ref)
            .or_else(|| self.inherited.as_ref()?.material(version))
            .or_else(|| self.canonical.as_ref()?.resources().material(version))
    }
    fn texture(&self, version: ResourceVersion) -> Option<&TextureAsset> {
        self.inherited
            .as_ref()
            .and_then(|s| s.texture(version))
            .or_else(|| self.canonical.as_ref()?.resources().texture(version))
    }
    fn block(&self, descriptor: &DataBlock) -> Option<&[u8]> {
        self.blocks
            .get(&descriptor.blob)
            .map(|v| v.as_slice())
            .or_else(|| self.inherited.as_ref()?.block(descriptor))
            .or_else(|| self.canonical.as_ref()?.resources().block(descriptor))
    }
}

/// Called after trace composition, on its existing worker. The input owners are
/// already admitted by the loader; a standalone caller owns its input budget.
pub(crate) fn prepare(
    scene: &TraceScene,
    base_meshes: usize,
    canonical: Option<Arc<CanonicalPreview>>,
    budget: &CpuBudget,
    cancelled: &dyn Fn() -> bool,
) -> Result<Arc<RasterPreview>, String> {
    check(cancelled)?;
    let first = if canonical.is_some() { base_meshes } else { 0 };
    let new_meshes = scene
        .meshes
        .len()
        .checked_sub(first)
        .filter(|n| *n <= 128)
        .ok_or("raster temporary mesh budget exceeded")?;
    if scene.instances.len() > 65_536 || scene.materials.len() > 16_384 {
        return Err("raster source object budget exceeded".into());
    }
    let counts_phase = budget
        .reserve(layout::add(
            size_of::<Vec<usize>>(),
            layout::multiply(new_meshes, size_of::<usize>())?,
        )?)
        .map_err(|e| e.to_string())?;
    let mut counts = vector(new_meshes)?;
    counts.resize(new_meshes, 0usize);
    for (index, instance) in scene.instances.iter().enumerate() {
        if index % 4096 == 0 {
            check(cancelled)?;
        }
        if instance.mesh >= scene.meshes.len() || instance.material >= scene.materials.len() {
            return Err("raster instance references missing data".into());
        }
        if instance.mesh >= first {
            counts[instance.mesh - first] += 1;
        }
    }
    if counts.iter().any(|n| *n > 4096) {
        return Err("raster temporary Model node budget exceeded".into());
    }
    let total_draws = counts
        .iter()
        .try_fold(0usize, |n, count| layout::add(n, *count))?;
    let mut root_phase = budget
        .reserve(layout::add(
            size_of::<RasterPreview>() + size_of::<RasterResources>() + 2 * layout::ARC_HEADER,
            layout::multiply(scene.materials.len(), size_of::<Option<ResourceVersion>>())?,
        )?)
        .map_err(|e| e.to_string())?;
    let mut resources = RasterResources {
        inherited: None,
        canonical,
        models: BTreeMap::new(),
        blocks: BTreeMap::new(),
        primitives: BTreeMap::new(),
        materials: BTreeMap::new(),
    };
    let mut slots = vector(scene.materials.len())?;
    slots.resize(scene.materials.len(), None);
    let original = resources.canonical.as_ref().map(|v| v.projection());
    let original_bytes = original
        .map(layout::projection_layout)
        .transpose()?
        .unwrap_or(0);
    let projection_upper = layout::add(
        layout::add(
            size_of::<Vec<ModelProjection>>() + layout::ARC_HEADER,
            original_bytes,
        )?,
        layout::add(
            layout::multiply(
                new_meshes + usize::from(original.is_some()),
                size_of::<ModelProjection>(),
            )?,
            layout::multiply(total_draws, size_of::<ProjectedModelPrimitive>() + 128)?,
        )?,
    )?;
    let mut projections_phase = budget
        .reserve(projection_upper)
        .map_err(|e| e.to_string())?;
    let mut projections = vector(new_meshes + usize::from(original.is_some()))?;
    if let Some(original) = original {
        projections.push(original.clone());
    }
    let mut ids = SystemIdGenerator;
    for (offset, count) in counts.iter().copied().enumerate() {
        check(cancelled)?;
        if count == 0 {
            continue;
        }
        let index = first + offset;
        let mesh = &scene.meshes[index];
        let estimate =
            estimate_preview_geometry(&mesh.geometry, &mesh.name, PreviewGeometryLimits::default())
                .map_err(|e| e.to_string())?;
        let extra_nodes = layout::multiply(count, size_of::<ModelNode>() + 32 + 256 + 32)?;
        // The packaged single-node proof remains valid after adding rest nodes,
        // but full Model validation builds cloned identities, borrowed node and
        // done trees. Every temporary node is a root, so its chain has one item.
        let validation = layout::add(
            layout::add(
                layout::tree::<LocalId, ()>(count + 2)?,
                layout::multiply(count + 2, 32)?,
            )?,
            layout::add(
                layout::tree::<&LocalId, &ModelNode>(count)?,
                layout::tree::<&LocalId, ()>(count)?,
            )?,
        )?;
        let mut mesh_phase = budget
            .reserve(layout::add(
                estimate.managed_peak_bytes().map_err(|e| e.to_string())?,
                layout::add(extra_nodes + 4 * layout::ARC_HEADER, validation)?,
            )?)
            .map_err(|e| e.to_string())?;
        let packaged = encode_preview_geometry(
            &mesh.geometry,
            &mesh.name,
            Default::default(),
            &ImportControl::new(cancelled),
        )
        .map_err(|e| e.to_string())?;
        let mut model = packaged.model;
        let primitive = model.meshes[0].primitives[0].id.clone();
        let mesh_id = model.meshes[0].id.clone();
        let version = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let mut nodes = vector(count)?;
        let mut draws = vector(count)?;
        for (source_index, instance) in scene.instances.iter().enumerate() {
            if source_index % 4096 == 0 {
                check(cancelled)?;
            }
            if instance.mesh != index {
                continue;
            }
            if instance.world.iter().flatten().any(|v| !v.is_finite())
                || instance.world[3][3] != 1.
                || instance.world[..3].iter().any(|c| c[3] != 0.)
            {
                return Err("raster temporary world is not finite affine".into());
            }
            let node =
                LocalId::new(format!("preview-node-{source_index}")).map_err(|e| e.to_string())?;
            nodes.push(ModelNode {
                id: node.clone(),
                name: mesh.name.clone(),
                parent: None,
                transform: Transform::default(),
                mesh: Some(mesh_id.clone()),
            });
            // Model nodes describe rest geometry; the immutable projection carries
            // the exact derived instance pose, including its f64 translation.
            let material = if let Some(version) = slots[instance.material] {
                version
            } else {
                let mut material_phase = budget
                    .reserve(size_of::<MaterialAsset>() + layout::ARC_HEADER)
                    .map_err(|e| e.to_string())?;
                let input = &scene.materials[instance.material];
                if input
                    .maps
                    .iter()
                    .chain(input.specular_maps.iter())
                    .any(Option::is_some)
                {
                    return Err(
                        "temporary raster materials require canonical texture resources".into(),
                    );
                }
                let material = Arc::new(MaterialAsset {
                    model: MaterialModel::Pbr {
                        base_color: input.base_color.map(f64::from),
                        metallic: f64::from(input.metallic),
                        roughness: f64::from(input.roughness),
                        emissive: input.emissive.map(f64::from),
                        normal_scale: f64::from(input.normal_scale),
                        occlusion_strength: 1.,
                        extensions: input.extensions,
                    },
                    alpha: if input.alpha_blend {
                        AlphaMode::Blend
                    } else if let Some(cutoff) = input.alpha_cutoff {
                        AlphaMode::Mask {
                            cutoff: f64::from(cutoff),
                        }
                    } else {
                        AlphaMode::Opaque
                    },
                    double_sided: input.double_sided,
                    textures: vec![],
                });
                material.validate().map_err(|e| e.to_string())?;
                material_phase
                    .bind_arc(&material, size_of::<MaterialAsset>() + layout::ARC_HEADER)
                    .map_err(|e| e.to_string())?;
                let version = ResourceVersion {
                    asset: ids.generate(),
                    revision: ids.generate(),
                };
                add_container_nodes::<ResourceVersion, Arc<MaterialAsset>>(
                    &mut root_phase,
                    budget,
                    resources.materials.len(),
                )?;
                resources.materials.insert(version, material);
                slots[instance.material] = Some(version);
                version
            };
            draws.push(ProjectedModelPrimitive {
                node,
                geometry: PrimitiveKey {
                    model: version,
                    primitive: primitive.clone(),
                },
                world: Affine3d::from_columns(instance.world.map(|v| [v[0], v[1], v[2]])),
                material: Some(AssetRef {
                    asset: material.asset,
                    revision: Some(material.revision),
                }),
                skin_palette: None,
            });
        }
        model.nodes = nodes;
        model.validate().map_err(|e| e.to_string())?;
        let model = Arc::new(model);
        mesh_phase
            .bind_arc(
                &model,
                layout::add(
                    size_of::<ModelAsset>() + layout::ARC_HEADER,
                    layout::model_heap(&model)?,
                )?,
            )
            .map_err(|e| e.to_string())?;
        layout::register_primitive(&packaged.verified, &mut mesh_phase)?;
        let blob = model.blocks[0].blob;
        if !resources.blocks.contains_key(&blob) {
            let bytes = Arc::new(packaged.bytes);
            mesh_phase
                .bind_arc(
                    &bytes,
                    size_of::<Vec<u8>>() + layout::ARC_HEADER + bytes.capacity(),
                )
                .map_err(|e| e.to_string())?;
            add_container_nodes::<BlobId, Arc<Vec<u8>>>(
                &mut root_phase,
                budget,
                resources.blocks.len(),
            )?;
            resources.blocks.insert(blob, bytes);
        }
        add_container_nodes::<ResourceVersion, Arc<ModelAsset>>(
            &mut root_phase,
            budget,
            resources.models.len(),
        )?;
        resources.models.insert(version, model);
        let key = PrimitiveKey {
            model: version,
            primitive,
        };
        let nodes = layout::add(
            layout::inserted_node::<PrimitiveKey, Arc<VerifiedPrimitive>>(
                resources.primitives.len(),
            )?,
            key.primitive.heap_capacity_bytes(),
        )?;
        root_phase
            .merge(budget.reserve(nodes).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        resources.primitives.insert(key, packaged.verified);
        projections.push(ModelProjection {
            model: version,
            draws,
            bounds: None,
            model_nodes: count,
        });
    }
    drop(counts);
    drop(counts_phase);
    let resources = Arc::new(resources);
    root_phase
        .bind_arc(&resources, resources.direct_layout()?)
        .map_err(|e| e.to_string())?;
    let projections = Arc::new(projections);
    let mut actual = size_of::<Vec<ModelProjection>>()
        + layout::ARC_HEADER
        + projections.capacity() * size_of::<ModelProjection>();
    for projection in projections.iter() {
        actual = layout::add(
            actual,
            layout::projection_layout(projection)?
                - size_of::<ModelProjection>()
                - layout::ARC_HEADER,
        )?;
    }
    projections_phase
        .bind_arc(&projections, actual)
        .map_err(|e| e.to_string())?;
    let mut env_phase = budget
        .reserve(PreparedEnvironment::managed_peak_bytes())
        .map_err(|e| e.to_string())?;
    let environment = Arc::new(
        PreparedEnvironment::prepare(
            scene.environment.width,
            scene.environment.height,
            &scene.environment.pixels,
            Default::default(),
            cancelled,
        )
        .map_err(|e| e.to_string())?,
    );
    env_phase
        .bind_arc(
            &environment,
            environment.retained_layout_bytes() + layout::ARC_HEADER,
        )
        .map_err(|e| e.to_string())?;
    drop(env_phase);
    let lights = prepare_lights(&scene.lights, budget, cancelled)?;
    let preview = Arc::new(RasterPreview {
        source: resources,
        projections,
        environment,
        lights,
        material_slots: slots,
        environment_intensity: scene.environment.intensity,
        environment_rotation: scene.environment.rotation,
    });
    root_phase
        .bind_arc(&preview, preview.direct_layout()?)
        .map_err(|e| e.to_string())?;
    check(cancelled)?;
    Ok(preview)
}
fn add_container_nodes<K, V>(
    phase: &mut CpuReservation,
    budget: &CpuBudget,
    previous: usize,
) -> Result<(), String> {
    phase
        .merge(
            budget
                .reserve(layout::inserted_node::<K, V>(previous)?)
                .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())
}
fn vector<T>(count: usize) -> Result<Vec<T>, String> {
    let mut result = Vec::new();
    result
        .try_reserve_exact(count)
        .map_err(|_| "raster snapshot allocation failed")?;
    Ok(result)
}
fn check(cancelled: &dyn Fn() -> bool) -> Result<(), String> {
    if cancelled() {
        Err("raster preparation cancelled".into())
    } else {
        Ok(())
    }
}

fn prepare_lights(
    input: &[TraceLight],
    budget: &CpuBudget,
    cancelled: &dyn Fn() -> bool,
) -> Result<PreparedPreviewLights, String> {
    if input.len() > 96
        || input
            .iter()
            .try_fold(0usize, |n, light| {
                n.checked_add(if matches!(light, TraceLight::Rectangle { .. }) {
                    16
                } else {
                    1
                })
            })
            .is_none_or(|n| n > 96)
    {
        return Err("raster preview supports at most 96 packed lights".into());
    }
    let temporary = budget
        .reserve(size_of::<Vec<PreviewLight>>() + input.len() * size_of::<PreviewLight>())
        .map_err(|e| e.to_string())?;
    let mut lights = vector(input.len())?;
    let color = |rgb: [f32; 3]| -> Result<([f64; 3], f64), String> {
        if rgb.iter().any(|v| !v.is_finite() || *v < 0.) {
            return Err("raster light color must be finite and nonnegative".into());
        }
        let peak = rgb.into_iter().fold(0f32, f32::max);
        Ok((
            if peak > 0. {
                rgb.map(|v| f64::from(v / peak))
            } else {
                [0.; 3]
            },
            f64::from(peak),
        ))
    };
    let world = |position: [f32; 3], direction: [f32; 3]| {
        Affine3d::from_columns([
            [1., 0., 0.],
            [0., 1., 0.],
            direction.map(|v| -f64::from(v)),
            position.map(f64::from),
        ])
    };
    for light in input {
        check(cancelled)?;
        lights.push(match *light {
            TraceLight::Point {
                position,
                intensity,
                range,
            } => {
                let (color_linear, intensity_candela) = color(intensity)?;
                PreviewLight::Punctual {
                    light: PunctualLight::Point {
                        color_linear,
                        intensity_candela,
                        range_meters: range.map(f64::from),
                    },
                    world: world(position, [0., 0., -1.]),
                }
            }
            TraceLight::Directional {
                direction,
                radiance,
            } => {
                let (color_linear, illuminance_lux) = color(radiance)?;
                PreviewLight::Punctual {
                    light: PunctualLight::Directional {
                        color_linear,
                        illuminance_lux,
                    },
                    world: world([0.; 3], direction),
                }
            }
            TraceLight::Spot {
                position,
                direction,
                intensity,
                range,
                inner_angle,
                outer_angle,
            } => {
                let (color_linear, intensity_candela) = color(intensity)?;
                PreviewLight::Punctual {
                    light: PunctualLight::Spot {
                        color_linear,
                        intensity_candela,
                        range_meters: range.map(f64::from),
                        inner_cone_angle_rad: f64::from(inner_angle),
                        outer_cone_angle_rad: f64::from(outer_angle),
                    },
                    world: world(position, direction),
                }
            }
            TraceLight::Rectangle {
                corner,
                u,
                v,
                radiance,
            } => PreviewLight::Rectangle {
                corner: corner.map(f64::from),
                u: u.map(f64::from),
                v: v.map(f64::from),
                radiance: radiance.map(f64::from),
            },
        });
    }
    let mut phase = budget
        .reserve(PreparedPreviewLights::managed_peak_bytes(&lights).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let prepared = PreparedPreviewLights::prepare(&lights).map_err(|e| e.to_string())?;
    let owner = prepared.allocation_owner();
    phase
        .bind_arc(&owner, owner.retained_layout_bytes() + layout::ARC_HEADER)
        .map_err(|e| e.to_string())?;
    drop(lights);
    drop(temporary);
    Ok(prepared)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn builtin_snapshot_uses_real_model_blobs_proofs_and_exact_instance_poses() {
        let scene = crate::samples::material_spheres();
        let budget = CpuBudget::new(32 * 1024 * 1024);
        let preview = prepare(&scene, scene.meshes.len(), None, &budget, &|| false).unwrap();
        assert_eq!(
            preview
                .projections()
                .iter()
                .map(|p| p.draws.len())
                .sum::<usize>(),
            scene.instances.len()
        );
        for projection in preview.projections() {
            let model = preview.source().model(projection.model).unwrap();
            let SourceModelOwner::Plain(owner) =
                preview.source().model_owner(projection.model).unwrap()
            else {
                panic!("temporary Model owner");
            };
            assert!(std::ptr::eq(model, owner.as_ref()));
            for draw in &projection.draws {
                assert!(model.nodes.iter().any(|node| node.id == draw.node));
                let index = draw
                    .node
                    .as_str()
                    .strip_prefix("preview-node-")
                    .unwrap()
                    .parse::<usize>()
                    .unwrap();
                let instance = &scene.instances[index];
                assert_eq!(
                    draw.world.columns(),
                    instance.world.map(|v| [v[0], v[1], v[2]])
                );
                let proof = preview.source().decoded_primitive(&draw.geometry).unwrap();
                assert_eq!(&**proof, &scene.meshes[instance.mesh].geometry);
                assert_eq!(
                    proof.fingerprint(),
                    model
                        .primitive_fingerprint(&draw.geometry.primitive)
                        .unwrap()
                );
                for block in &model.blocks {
                    assert_eq!(
                        BlobId::for_bytes(preview.source().block(block).unwrap()),
                        block.blob
                    );
                }
                let material = preview.source().resolve(&draw.material.unwrap()).unwrap();
                assert_eq!(Some(material), preview.material_slots()[instance.material]);
            }
        }
        drop(preview);
        assert_eq!(budget.stats().unwrap().used, 0);
    }
    #[test]
    fn independent_environment_lights_projection_and_primitive_consumers_keep_charges() {
        let scene = crate::samples::material_spheres();
        let budget = CpuBudget::new(32 * 1024 * 1024);
        let preview = prepare(&scene, scene.meshes.len(), None, &budget, &|| false).unwrap();
        let projections = preview.projections.clone();
        let environment = preview.environment.clone();
        let lights = preview.lights();
        let light_owner = lights.allocation_owner();
        let primitive = preview
            .source()
            .decoded_primitive(&projections[0].draws[0].geometry)
            .unwrap();
        let mut projection_bytes = size_of::<Vec<ModelProjection>>()
            + layout::ARC_HEADER
            + projections.capacity() * size_of::<ModelProjection>();
        for p in projections.iter() {
            projection_bytes += layout::projection_layout(p).unwrap()
                - size_of::<ModelProjection>()
                - layout::ARC_HEADER;
        }
        let expected = projection_bytes
            + environment.retained_layout_bytes()
            + layout::ARC_HEADER
            + light_owner.retained_layout_bytes()
            + layout::ARC_HEADER
            + primitive.retained_bytes() as usize
            + 2 * layout::ARC_HEADER;
        drop(preview);
        assert_eq!(budget.stats().unwrap().used, expected);
        drop(light_owner);
        assert!(budget.stats().unwrap().used > 0);
        drop((projections, environment, lights, primitive));
        assert_eq!(budget.stats().unwrap().used, 0);
    }
    #[test]
    fn temporary_model_node_limit_keeps_unique_real_nodes_and_global_f64_poses() {
        let mut scene = crate::samples::material_spheres();
        scene.instances.clear();
        for index in 0..4096 {
            let mut world = crate::input::IDENTITY;
            world[3][0] = 16_777_217.125 + index as f64 * 0.0001;
            scene.instances.push(crate::input::TraceInstance {
                mesh: 0,
                material: 0,
                world,
            });
        }
        let budget = CpuBudget::new(32 * 1024 * 1024);
        let preview = prepare(&scene, scene.meshes.len(), None, &budget, &|| false).unwrap();
        let p = &preview.projections()[0];
        assert_eq!(p.draws.len(), 4096);
        assert_eq!(preview.source().model(p.model).unwrap().nodes.len(), 4096);
        assert_eq!(
            p.draws[123].world.columns()[3][0],
            scene.instances[123].world[3][0]
        );
        drop(preview);
        assert_eq!(budget.stats().unwrap().used, 0);
    }
    #[test]
    fn material_variant_keeps_geometry_and_original_pinned_revision_immutable() {
        let scene = crate::samples::material_spheres();
        let budget = CpuBudget::new(32 * 1024 * 1024);
        let base = prepare(&scene, scene.meshes.len(), None, &budget, &|| false).unwrap();
        let old = base.material_slots()[0].unwrap();
        let variant = base
            .with_material_factors(&[(0, 0.35, 0.75)], &budget)
            .unwrap();
        let new = variant.material_slots()[0].unwrap();
        assert_eq!(old.asset, new.asset);
        assert_ne!(old.revision, new.revision);
        assert!(std::ptr::eq(
            base.source().model(base.projections()[0].model).unwrap(),
            variant.source().model(base.projections()[0].model).unwrap()
        ));
        assert!(Arc::ptr_eq(&base.environment, &variant.environment));
        assert!(Arc::ptr_eq(
            &base.lights.allocation_owner(),
            &variant.lights.allocation_owner()
        ));
        let MaterialModel::Pbr {
            metallic,
            roughness,
            ..
        } = variant.source().material(new).unwrap().model
        else {
            panic!("PBR");
        };
        assert_eq!((metallic, roughness), (0.35f32 as f64, 0.75));
        assert_eq!(variant.source().material(old), base.source().material(old));
        assert!(
            base.with_material_factors(&[(0, f32::NAN, 0.5)], &budget)
                .is_err()
        );
        drop(base);
        assert!(
            variant
                .source()
                .model(variant.projections()[0].model)
                .is_some()
        );
        drop(variant);
        assert_eq!(budget.stats().unwrap().used, 0);
    }
    #[test]
    fn raster_admission_cancel_and_invalid_light_refund_without_replacing_old_source() {
        let mut scene = crate::samples::cornell_box();
        let budget = CpuBudget::new(32 * 1024 * 1024);
        let preview = prepare(&scene, scene.meshes.len(), None, &budget, &|| false).unwrap();
        let used = budget.stats().unwrap().used;
        let hold = budget
            .reserve(budget.stats().unwrap().limit - used)
            .unwrap();
        assert!(prepare(&scene, scene.meshes.len(), None, &budget, &|| false).is_err());
        assert_eq!(
            preview
                .projections()
                .iter()
                .map(|p| p.draws.len())
                .sum::<usize>(),
            scene.instances.len()
        );
        drop(hold);
        drop(preview);
        assert_eq!(budget.stats().unwrap().used, 0);
        let count = std::cell::Cell::new(0);
        assert!(
            prepare(&scene, scene.meshes.len(), None, &budget, &|| {
                count.set(count.get() + 1);
                count.get() == 8
            })
            .is_err()
        );
        assert_eq!(budget.stats().unwrap().used, 0);
        scene.lights = vec![TraceLight::Point {
            position: [0.; 3],
            intensity: [-1.; 3],
            range: None,
        }];
        assert!(prepare(&scene, scene.meshes.len(), None, &budget, &|| false).is_err());
        assert_eq!(budget.stats().unwrap().used, 0);
    }
}
