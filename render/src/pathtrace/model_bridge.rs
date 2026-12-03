//! Pure sealed static Model -> owned trace input. No Project, source IO, UUID, or author state.
//! Planning admits metadata before projection, then forecasts the copy before deep allocation.
//! Host source/cache/old-job residency is separate; camera/environment are explicitly installed.
use super::{input::*, input_layout, material_input};
use crate::three_d::{SceneRenderSource, SourceModelOwner};
use cell_3d::{
    asset::*,
    light::PunctualLight,
    projection::{
        PrimitiveKey, ProjectedModelLight, ProjectedModelPrimitive, ProjectionLimits,
        ResourceVersion, WorldBounds, project_static_model_and_lights_from_asset,
        project_static_model_from_asset,
    },
    render_recipe::{ProjectRecipeSettings, RecipeLighting, RecipeStage, StageRecipe},
};
use std::{collections::BTreeMap, mem::size_of, sync::Arc};
type ReferenceKey = AssetRef;
const MAX_METADATA: usize = 512 * 1024 * 1024;
const MAX_INSTANCES: usize = 65_536;
const MAX_MESHES: usize = 16_384;
const MAX_MATERIALS: usize = 4096;
const MAX_DECODED: usize = 128 * 1024 * 1024;
const SCENE_NAME: &str = "Sealed Model trace input";
const BLEND_NOTE: &str =
    "Alpha Blend uses stochastic coverage, not glass refraction or volume transmission.";
const AO_NOTE: &str =
    "AO references are checked; path integration does not multiply an AO texture.";
fn add(a: usize, b: usize) -> TraceResult<usize> {
    a.checked_add(b).ok_or("Model trace layout overflow".into())
}
fn mul(a: usize, b: usize) -> TraceResult<usize> {
    a.checked_mul(b).ok_or("Model trace layout overflow".into())
}
fn check(c: &dyn Fn() -> bool) -> TraceResult<()> {
    if c() {
        Err("Model trace bridge cancelled".into())
    } else {
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelTraceLights {
    Source,
    None,
}
#[derive(Clone, Copy, Debug)]
pub struct ModelTraceBridgeOptions {
    pub coordinate_origin: [f64; 3],
    pub lights: ModelTraceLights,
    /// Direct owned planning/projection and copy metadata limit; caller additionally admits its
    /// shared sources/cache/old jobs. This is not an allocator/RSS or GPU bound.
    pub metadata_limit_bytes: usize,
}
impl Default for ModelTraceBridgeOptions {
    fn default() -> Self {
        Self {
            coordinate_origin: [0.; 3],
            lights: ModelTraceLights::Source,
            metadata_limit_bytes: MAX_METADATA,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelTraceForecast {
    pub requested_input_bytes: usize,
    pub plan_metadata_bytes: usize,
    pub projection_metadata_peak_bytes: usize,
    pub managed_copy_peak_bytes: usize,
    pub meshes: usize,
    pub instances: usize,
    pub materials: usize,
    pub textures: usize,
    pub lights: usize,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ModelTraceInstanceSource {
    pub model: ResourceVersion,
    pub node: LocalId,
    pub geometry: PrimitiveKey,
    pub material_reference: Option<AssetRef>,
    pub material_version: Option<ResourceVersion>,
}
struct GeometryInput {
    key: PrimitiveKey,
    proof: Arc<VerifiedPrimitive>,
}
struct TextureInput {
    version: ResourceVersion,
    proof: Arc<VerifiedTextureMips>,
}
struct MaterialInput {
    version: Option<ResourceVersion>,
    trace: TraceMaterial,
}
/// Whole immutable owner/proof plan. It authorizes no Project read and is not serializable.
pub struct ModelTracePlan {
    model: ResourceVersion,
    owner: SourceModelOwner,
    origin: [f64; 3],
    bounds: Option<WorldBounds>,
    geometry: Vec<GeometryInput>,
    textures: Vec<TextureInput>,
    materials: Vec<MaterialInput>,
    instances: Vec<TraceInstance>,
    sources: Vec<ModelTraceInstanceSource>,
    lights: Vec<TraceLight>,
    checked_references: Vec<(AssetRef, ResourceVersion)>,
    blend: bool,
    ao: bool,
    forecast: ModelTraceForecast,
}
/// Owned derived input and exact source frame. Ordinals are local to this input only.
pub struct ModelTraceInput {
    scene: TraceScene,
    origin: [f64; 3],
    model: ResourceVersion,
    _owner: SourceModelOwner,
    sources: Vec<ModelTraceInstanceSource>,
    geometry_sources: Vec<PrimitiveKey>,
    material_sources: Vec<Option<ResourceVersion>>,
    texture_sources: Vec<ResourceVersion>,
    checked_references: Vec<(AssetRef, ResourceVersion)>,
}
pub use super::prepare::interactive_textures::InteractiveTextureEstimate;
impl ModelTraceInput {
    /// Append a disposable viewport stage without changing source ordinals.
    pub fn compose_model_preview_stage(
        mut self,
        recipe: &StageRecipe,
        bounds: WorldBounds,
        additional_allowance_bytes: usize,
        cancelled: &dyn Fn() -> bool,
    ) -> TraceResult<Self> {
        super::model_stage::compose(
            &mut self.scene,
            recipe,
            bounds,
            self.origin,
            additional_allowance_bytes,
            cancelled,
        )?;
        Ok(self)
    }

    pub fn estimate_interactive_textures(
        &self,
        max_edge: u32,
    ) -> TraceResult<InteractiveTextureEstimate> {
        super::prepare::interactive_textures::estimate(&self.scene, max_edge)
    }
    pub fn derive_interactive_textures(
        mut self,
        max_edge: u32,
        additional_allowance_bytes: usize,
        cancelled: &dyn Fn() -> bool,
    ) -> TraceResult<Self> {
        let indices = super::prepare::interactive_textures::derive(
            &mut self.scene,
            max_edge,
            additional_allowance_bytes,
            cancelled,
        )?;
        self.texture_sources = indices
            .into_iter()
            .map(|i| self.texture_sources[i])
            .collect();
        Ok(self)
    }
    /// Compose authored analytic lights on this owned derived scene. Host admits
    /// the extra output/scratch forecast while the complete old model is live.
    pub fn compose_recipe_lighting(
        mut self,
        recipe: &cell_3d::render_recipe::StudioRecipe,
        additional_allowance_bytes: usize,
        cancelled: &dyn Fn() -> bool,
    ) -> TraceResult<Self> {
        super::recipe_lighting::compose(
            &mut self.scene,
            recipe,
            additional_allowance_bytes,
            cancelled,
        )?;
        Ok(self)
    }
    /// Unconfigured geometry/material data for forecast only. The Host must install its exact
    /// camera/environment with configure; default camera and black stub are never author facts.
    pub fn unconfigured_scene(&self) -> &TraceScene {
        &self.scene
    }
    pub fn source_origin(&self) -> [f64; 3] {
        self.origin
    }
    pub fn model(&self) -> ResourceVersion {
        self.model
    }
    pub fn instance_sources(&self) -> &[ModelTraceInstanceSource] {
        &self.sources
    }
    pub fn geometry_sources(&self) -> &[PrimitiveKey] {
        &self.geometry_sources
    }
    pub fn material_sources(&self) -> &[Option<ResourceVersion>] {
        &self.material_sources
    }
    pub fn texture_sources(&self) -> &[ResourceVersion] {
        &self.texture_sources
    }
    /// Includes unused AO references, never a permission grant or another author relation.
    pub fn checked_references(&self) -> &[(AssetRef, ResourceVersion)] {
        &self.checked_references
    }
    /// Camera is relative to this scene's source frame before prepare rebasing. Environment is
    /// moved from a separately admitted Host decoder/composition, not copied or defaulted here.
    pub fn configure(
        mut self,
        camera: TraceCamera,
        environment: TraceEnvironment,
    ) -> ConfiguredModelTraceInput {
        self.scene.default_camera = camera;
        self.scene.environment = environment;
        ConfiguredModelTraceInput(self)
    }
    /// Compatibility extraction for callers which separately retain their source qualification.
    /// New Hosts should keep configure's wrapper so provenance and whole owner stay alive.
    pub fn into_scene(self, camera: TraceCamera, environment: TraceEnvironment) -> TraceScene {
        self.configure(camera, environment).0.scene
    }
}
/// Explicit camera/environment installation together with the unchanged sealed input provenance.
/// Construction moves data only; this is not Recipe validation, current permission or GPU support.
/// The configured environment can grow the owned bytes beyond the black-stub build forecast.
pub struct ConfiguredModelTraceInput(ModelTraceInput);
impl ConfiguredModelTraceInput {
    pub fn scene(&self) -> &TraceScene {
        &self.0.scene
    }
    pub fn source_origin(&self) -> [f64; 3] {
        self.0.source_origin()
    }
    pub fn model(&self) -> ResourceVersion {
        self.0.model()
    }
    pub fn instance_sources(&self) -> &[ModelTraceInstanceSource] {
        self.0.instance_sources()
    }
    pub fn geometry_sources(&self) -> &[PrimitiveKey] {
        self.0.geometry_sources()
    }
    pub fn material_sources(&self) -> &[Option<ResourceVersion>] {
        self.0.material_sources()
    }
    pub fn texture_sources(&self) -> &[ResourceVersion] {
        self.0.texture_sources()
    }
    pub fn checked_references(&self) -> &[(AssetRef, ResourceVersion)] {
        self.0.checked_references()
    }
    pub fn retained_bytes(&self) -> TraceResult<usize> {
        self.0.retained_bytes()
    }
}
/// Source projection policy for ordinary trace recipes without a stage.
pub fn model_trace_recipe_lights(
    settings: &ProjectRecipeSettings,
) -> TraceResult<ModelTraceLights> {
    settings.validate().map_err(|e| e.to_string())?;
    if !matches!(settings.stage, RecipeStage::None) {
        return Err("Unsupported Model trace Stage composition".into());
    }
    model_trace_lights(&settings.lighting)
}

/// Compose explicit lights after the model copy and separate budget admission.
/// The caller validates the enclosing settings and qualifies any viewport stage.
pub fn model_trace_lights(lighting: &RecipeLighting) -> TraceResult<ModelTraceLights> {
    match lighting {
        RecipeLighting::Source => Ok(ModelTraceLights::Source),
        RecipeLighting::None => Ok(ModelTraceLights::None),
        RecipeLighting::Lights { recipe } => Ok(if recipe.include_source_lights {
            ModelTraceLights::Source
        } else {
            ModelTraceLights::None
        }),
        _ => Err("Unsupported Model trace Studio/LightBox/custom lights composition".into()),
    }
}
pub(super) fn resolve(source: &dyn SceneRenderSource, r: AssetRef) -> TraceResult<ResourceVersion> {
    let v = source
        .resolve(&r)
        .ok_or("missing exact frozen trace reference")?;
    if v.asset != r.asset || r.revision.is_some_and(|p| p != v.revision) {
        return Err("trace resolver changed complete asset/pin identity".into());
    }
    Ok(v)
}
fn narrow(v: f64, label: &str) -> TraceResult<f32> {
    let n = v as f32;
    if !v.is_finite() || !n.is_finite() || (v != 0. && n == 0.) {
        Err(format!(
            "Unsupported {label}: outside finite nonzero f32 range"
        ))
    } else {
        Ok(n)
    }
}
fn light(input: &ProjectedModelLight, origin: [f64; 3]) -> TraceResult<TraceLight> {
    input.definition.validate().map_err(|e| e.to_string())?;
    let position = || -> TraceResult<[f32; 3]> {
        let absolute = input.world.transform_point([0.; 3]);
        let mut p = [0.; 3];
        for i in 0..3 {
            p[i] = narrow(absolute[i] - origin[i], "rebased Model light position")?;
        }
        Ok(p)
    };
    let direction = || -> TraceResult<[f32; 3]> {
        let d = input.world.transform_vector([0., 0., -1.]);
        let len = d[0].hypot(d[1]).hypot(d[2]);
        if !len.is_finite() || len == 0. {
            return Err("invalid Model light direction".into());
        }
        let mut unit = [0.; 3];
        for i in 0..3 {
            unit[i] = narrow(d[i] / len, "Model light direction")?;
        }
        Ok(unit)
    };
    let mut rgb = [0.; 3];
    for i in 0..3 {
        rgb[i] = narrow(
            input.definition.color()[i] * input.definition.intensity(),
            "Model light intensity",
        )?;
    }
    match input.definition {
        PunctualLight::Point { range_meters, .. } => Ok(TraceLight::Point {
            position: position()?,
            intensity: rgb,
            range: range_meters.map(|v| narrow(v, "light range")).transpose()?,
        }),
        PunctualLight::Directional { .. } => Ok(TraceLight::Directional {
            direction: direction()?,
            radiance: rgb,
        }),
        PunctualLight::Spot {
            range_meters,
            inner_cone_angle_rad,
            outer_cone_angle_rad,
            ..
        } => {
            let inner_angle = narrow(inner_cone_angle_rad, "inner cone")?;
            let outer_angle = narrow(outer_cone_angle_rad, "outer cone")?;
            // The f64 author domain owns a nonzero penumbra. Do not let f32
            // narrowing disguise it as an explicitly authored raw hard cone.
            if inner_cone_angle_rad < outer_cone_angle_rad && inner_angle >= outer_angle {
                return Err(
                    "Unsupported Model spotlight soft edge: distinct author angles collapse in f32; author angles retained".into(),
                );
            }
            super::prepare::spot_cosines(inner_angle, outer_angle)?;
            Ok(TraceLight::Spot {
                position: position()?,
                direction: direction()?,
                intensity: rgb,
                range: range_meters.map(|v| narrow(v, "light range")).transpose()?,
                inner_angle,
                outer_angle,
            })
        }
    }
}
// A conservative bound for canonical descriptor validation/fingerprint temporaries. It
// counts existing algorithms only: no second serializer or fingerprint implementation.
fn primitive_streams(p: &MeshPrimitive) -> impl Iterator<Item = &TypedStream> {
    std::iter::once(&p.positions)
        .chain(std::iter::once(&p.indices))
        .chain(p.normals.iter())
        .chain(p.tangents.iter())
        .chain(p.colors.iter())
        .chain(p.joints.iter())
        .chain(p.weights.iter())
        .chain(p.texcoords.iter())
}
fn escaped_text(bytes: usize) -> TraceResult<usize> {
    mul(bytes, 6)
}
fn block_json_bound(block: &DataBlock) -> TraceResult<usize> {
    add(256, escaped_text(block.role.len())?)
}
fn chunk_json_bound(chunk: &BlobSpan) -> TraceResult<usize> {
    add(128, escaped_text(chunk.role.len())?)
}
fn primitive_fingerprint_scratch(
    p: &MeshPrimitive,
    blocks: &[DataBlock],
    c: &dyn Fn() -> bool,
) -> TraceResult<usize> {
    let mut json = 4096usize;
    let mut chunks = 0usize;
    for stream in primitive_streams(p) {
        check(c)?;
        json = add(json, 256)?;
        for chunk in &stream.chunks {
            check(c)?;
            chunks = add(chunks, 1)?;
            json = add(json, chunk_json_bound(chunk)?)?;
        }
    }
    // All blocks is a conservative superset of the role-filtered fingerprint vector.
    for block in blocks {
        check(c)?;
        json = add(json, block_json_bound(block)?)?;
    }
    let roles = chunks.min(blocks.len());
    let tree = input_layout::tree_layout_bytes::<&str, ()>(roles)?;
    // Pointer vector can grow geometrically during collection; JSON Vec growth can
    // temporarily retain old/new allocations. Four times worst serialized length covers both.
    add(
        add(tree, mul(blocks.len(), size_of::<&DataBlock>() * 4)?)?,
        mul(json.max(128), 4)?,
    )
}
/// Conservative temporary layout for canonical Texture validation/fingerprinting. Hosts admit
/// this before a frozen proof getter which rechecks the descriptor. Borrowed source residency
/// is additional; this forecast neither validates a descriptor nor authorizes its version.
pub fn estimate_texture_descriptor_scratch(
    t: &TextureAsset,
    c: &dyn Fn() -> bool,
) -> TraceResult<usize> {
    check(c)?;
    let mut json = 1024usize;
    for block in &t.blocks {
        check(c)?;
        json = add(json, block_json_bound(block)?)?;
    }
    for mip in &t.mips {
        check(c)?;
        json = add(json, 128)?;
        for chunk in &mip.chunks {
            check(c)?;
            json = add(json, chunk_json_bound(chunk)?)?;
        }
    }
    let maps = add(
        input_layout::tree_layout_bytes::<&str, u64>(t.blocks.len())?,
        input_layout::tree_layout_bytes::<&str, ()>(t.blocks.len())?,
    )?;
    add(maps, mul(json.max(128), 4)?)
}
fn admit_descriptor_scratch(base: usize, scratch: usize, limit: usize) -> TraceResult<usize> {
    let total = add(base, scratch)?;
    if total > limit {
        Err("Model trace descriptor validation/fingerprint metadata budget exceeded before allocation".into())
    } else {
        Ok(total)
    }
}
/// Admission before canonical projection allocates validation/traversal trees or draw arrays.
/// Locked B6 conservative tree helpers are shared with input_layout; nested ID strings included.
fn projection_forecast(
    model: &ModelAsset,
    limit: usize,
    cancelled: &dyn Fn() -> bool,
    admission: &mut dyn FnMut(usize) -> TraceResult<()>,
) -> TraceResult<(usize, usize)> {
    check(cancelled)?;
    if model.nodes.len() > ProjectionLimits::default().max_model_nodes
        || model.meshes.len() > MAX_MESHES
    {
        return Err("Model trace metadata count exceeds bounds".into());
    }
    let primitive_count = model
        .meshes
        .iter()
        .try_fold(0, |n, m| add(n, m.primitives.len()))?;
    let mut heap = 0;
    for node in &model.nodes {
        check(cancelled)?;
        heap = add(heap, node.id.heap_capacity_bytes())?;
    }
    for mesh in &model.meshes {
        check(cancelled)?;
        heap = add(heap, mesh.id.heap_capacity_bytes())?;
        for p in &mesh.primitives {
            heap = add(heap, p.id.heap_capacity_bytes())?;
        }
    }
    for slot in &model.material_slots {
        heap = add(heap, slot.id.heap_capacity_bytes())?;
    }
    let mut bytes = size_of::<cell_3d::projection::ModelAndLightProjection>();
    // Include Model.validate's ID/reference sets and canonical hierarchy trees conservatively.
    bytes = add(
        bytes,
        input_layout::tree_layout_bytes::<LocalId, (math::core::Affine3d, usize)>(
            model.nodes.len(),
        )?,
    )?;
    bytes = add(
        bytes,
        input_layout::tree_layout_bytes::<LocalId, usize>(add(
            add(model.nodes.len(), model.meshes.len())?,
            add(primitive_count, model.material_slots.len())?,
        )?)?,
    )?;
    bytes = add(
        bytes,
        input_layout::tree_layout_bytes::<LocalId, usize>(model.nodes.len())?,
    )?;
    bytes = add(
        bytes,
        input_layout::tree_layout_bytes::<LocalId, usize>(model.meshes.len())?,
    )?;
    bytes = add(
        bytes,
        input_layout::tree_layout_bytes::<LocalId, Option<AssetRef>>(model.material_slots.len())?,
    )?;
    bytes = add(bytes, mul(heap, 8)?)?;
    bytes = add(
        bytes,
        mul(
            model
                .nodes
                .len()
                .min(ProjectionLimits::default().max_depth + 1),
            size_of::<usize>() * 2,
        )?,
    )?;
    bytes = add(
        bytes,
        input_layout::tree_layout_bytes::<&str, u64>(model.blocks.len())?,
    )?;
    bytes = add(
        bytes,
        input_layout::tree_layout_bytes::<&str, ()>(model.blocks.len())?,
    )?;
    let mut max_fingerprint = 0;
    for mesh in &model.meshes {
        for primitive in &mesh.primitives {
            check(cancelled)?;
            max_fingerprint = max_fingerprint.max(primitive_fingerprint_scratch(
                primitive,
                &model.blocks,
                cancelled,
            )?);
        }
    }
    // Validation and cold fingerprint scans are sequential, but reserve their sum to
    // remain conservative with projection and plan allocations alive.
    bytes = add(bytes, max_fingerprint)?;
    if let Some(lighting) = &model.lighting {
        bytes = add(
            bytes,
            input_layout::tree_layout_bytes::<LocalId, ()>(
                lighting
                    .bindings
                    .len()
                    .saturating_add(lighting.lights.len()),
            )?,
        )?;
    }
    if bytes > limit {
        return Err("Model projection metadata budget exceeded before allocation".into());
    }
    admission(bytes)?;
    check(cancelled)?;
    // This lookup is itself admitted above and borrows descriptor IDs, not cloned Model data.
    let meshes = model
        .meshes
        .iter()
        .map(|m| (&m.id, m))
        .collect::<BTreeMap<_, _>>();
    let mut draws = 0;
    let mut draw_ids = 0;
    for node in &model.nodes {
        check(cancelled)?;
        if let Some(id) = &node.mesh {
            let m = meshes.get(id).ok_or("Model projection mesh missing")?;
            draws = add(draws, m.primitives.len())?;
            if draws > MAX_INSTANCES {
                return Err("Model trace instance budget exceeded".into());
            }
            for p in &m.primitives {
                draw_ids = add(draw_ids, add(node.id.as_str().len(), p.id.as_str().len())?)?;
            }
        }
    }
    let slots = draws.checked_next_power_of_two().unwrap_or(0).max(1);
    // Both intermediate ModelDraw and final public draw arrays may coexist; private slots carry
    // bounds/slot/palette metadata. This is an upper bound, not an asserted private struct ABI.
    bytes = add(
        bytes,
        mul(
            slots,
            3 * (size_of::<ProjectedModelPrimitive>()
                + size_of::<LocalId>()
                + size_of::<Bounds>()
                + 128),
        )?,
    )?;
    bytes = add(bytes, mul(draw_ids, 4)?)?;
    bytes = add(
        bytes,
        input_layout::tree_layout_bytes::<LocalId, usize>(primitive_count)?,
    )?;
    if let Some(l) = &model.lighting {
        bytes = add(
            bytes,
            mul(
                l.bindings.len(),
                4 * (size_of::<ProjectedModelLight>() + 128),
            )?,
        )?;
    }
    if bytes > limit {
        return Err("Model projection metadata budget exceeded before projection".into());
    }
    Ok((draws, bytes))
}

pub fn plan_model_trace_input(
    model_version: ResourceVersion,
    source: &dyn SceneRenderSource,
    options: ModelTraceBridgeOptions,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<ModelTracePlan> {
    plan_model_trace_input_impl(
        model_version,
        source,
        options,
        cancelled,
        false,
        &mut |_| Ok(()),
    )
}
/// Frozen Recipe CPU staging only. Rough candidates remain unqualified until
/// the whole RenderPlan checks actual geometry, environment and configuration.
pub fn plan_model_trace_recipe_input(
    model_version: ResourceVersion,
    source: &dyn SceneRenderSource,
    options: ModelTraceBridgeOptions,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<ModelTracePlan> {
    plan_model_trace_input_impl(model_version, source, options, cancelled, true, &mut |_| {
        Ok(())
    })
}
/// The same frozen Recipe planner with caller-owned coexistence admission.
/// The callback receives each unchanged typed metadata peak before its lookup,
/// projection/plan or descriptor scratch is allocated. It grants no source,
/// Project, GPU or complete managed-lifetime qualification.
pub fn plan_model_trace_recipe_input_with_admission(
    model_version: ResourceVersion,
    source: &dyn SceneRenderSource,
    options: ModelTraceBridgeOptions,
    cancelled: &dyn Fn() -> bool,
    admission: &mut dyn FnMut(usize) -> TraceResult<()>,
) -> TraceResult<ModelTracePlan> {
    plan_model_trace_input_impl(model_version, source, options, cancelled, true, admission)
}

/// Project the complete rest-pose bounds when the visible preview geometry uses a different pose.
pub fn project_model_preview_stage_bounds(
    model_version: ResourceVersion,
    model: &ModelAsset,
    metadata_limit_bytes: usize,
    cancelled: &dyn Fn() -> bool,
    admission: &mut dyn FnMut(usize) -> TraceResult<()>,
) -> TraceResult<WorldBounds> {
    let (_, peak) = projection_forecast(model, metadata_limit_bytes, cancelled, admission)?;
    admission(peak)?;
    project_static_model_from_asset(
        model_version,
        model,
        ProjectionLimits {
            max_draws: MAX_INSTANCES,
            ..Default::default()
        },
        cancelled,
    )
    .map_err(|error| error.to_string())?
    .bounds
    .ok_or("Missing model bounds for viewport stage".into())
}

fn plan_model_trace_input_impl(
    model_version: ResourceVersion,
    source: &dyn SceneRenderSource,
    options: ModelTraceBridgeOptions,
    cancelled: &dyn Fn() -> bool,
    recipe_staging: bool,
    admission: &mut dyn FnMut(usize) -> TraceResult<()>,
) -> TraceResult<ModelTracePlan> {
    check(cancelled)?;
    if !options.coordinate_origin.iter().all(|v| v.is_finite())
        || options.metadata_limit_bytes == 0
        || options.metadata_limit_bytes > MAX_METADATA
    {
        return Err("invalid Model trace origin/metadata allowance".into());
    }
    let document = source
        .model(model_version)
        .ok_or("missing sealed Model descriptor")?;
    let owner = source
        .model_owner(model_version)
        .ok_or("Unsupported Model trace source without immutable Model owner")?;
    if !owner.matches(model_version, document) {
        return Err("Model trace whole owner/version differs".into());
    }
    if document.skinning.is_some() {
        return Err("Unsupported Model trace skinning without frozen pose geometry".into());
    }
    let (draws_upper, projection_peak) =
        projection_forecast(document, options.metadata_limit_bytes, cancelled, admission)?;
    if draws_upper == 0 {
        return Err("Model trace source has no static geometry".into());
    }
    let geometry_upper = draws_upper.min(MAX_MESHES);
    let material_upper = add(document.material_slots.len(), 1)?
        .min(add(draws_upper, 1)?)
        .min(MAX_MATERIALS);
    let texture_upper = mul(material_upper.saturating_sub(1), 6)?;
    let reference_upper = mul(material_upper.saturating_sub(1), 7)?;
    let light_upper = if options.lights == ModelTraceLights::Source {
        document.lighting.as_ref().map_or(0, |l| l.bindings.len())
    } else {
        0
    };
    if light_upper > 256 {
        return Err("Model light count exceeds trace analytic placement bound".into());
    }
    let mut plan_upper = size_of::<ModelTracePlan>();
    for (count, slot) in [
        (geometry_upper, size_of::<GeometryInput>()),
        (material_upper, size_of::<MaterialInput>()),
        (texture_upper, size_of::<TextureInput>()),
        (
            draws_upper,
            size_of::<TraceInstance>() + size_of::<ModelTraceInstanceSource>() + 3 * 128,
        ),
        (reference_upper, size_of::<(AssetRef, ResourceVersion)>()),
        (light_upper, size_of::<TraceLight>()),
    ] {
        plan_upper = add(plan_upper, mul(count, slot)?)?;
    }
    plan_upper = add(plan_upper, mul(geometry_upper, 128)?)?;
    plan_upper = add(plan_upper, mul(material_upper, 32)?)?;
    let mut scratch = input_layout::tree_layout_bytes::<PrimitiveKey, usize>(geometry_upper)?;
    scratch = add(scratch, mul(geometry_upper, 128)?)?;
    scratch = add(
        scratch,
        input_layout::tree_layout_bytes::<ResourceVersion, usize>(material_upper)?,
    )?;
    scratch = add(
        scratch,
        input_layout::tree_layout_bytes::<ResourceVersion, usize>(texture_upper)?,
    )?;
    scratch = add(
        scratch,
        input_layout::tree_layout_bytes::<ReferenceKey, ResourceVersion>(reference_upper)?,
    )?;
    let planning_peak = add(projection_peak, add(plan_upper, scratch)?)?;
    let mut descriptor_peak = planning_peak;
    if planning_peak > options.metadata_limit_bytes {
        return Err("Model trace plan metadata budget exceeded before allocation".into());
    }
    admission(planning_peak)?;
    check(cancelled)?;
    let paired = if options.lights == ModelTraceLights::Source {
        project_static_model_and_lights_from_asset(
            model_version,
            document,
            ProjectionLimits {
                max_draws: MAX_INSTANCES,
                ..Default::default()
            },
            cancelled,
        )
        .map_err(|e| e.to_string())?
    } else {
        cell_3d::projection::ModelAndLightProjection {
            model: project_static_model_from_asset(
                model_version,
                document,
                ProjectionLimits {
                    max_draws: MAX_INSTANCES,
                    ..Default::default()
                },
                cancelled,
            )
            .map_err(|e| e.to_string())?,
            lights: Vec::new(),
        }
    };
    if paired.model.model != model_version || paired.model.draws.len() > draws_upper {
        return Err("canonical Model projection exceeds forecast/identity".into());
    }
    let mut geometry = input_layout::reserve::<GeometryInput>(geometry_upper)?;
    let mut materials = input_layout::reserve::<MaterialInput>(material_upper)?;
    let mut textures = input_layout::reserve::<TextureInput>(texture_upper)?;
    let mut instances = input_layout::reserve(paired.model.draws.len())?;
    let mut sources = input_layout::reserve(paired.model.draws.len())?;
    let mut checked_references = input_layout::reserve(reference_upper)?;
    let mut geometries = BTreeMap::<PrimitiveKey, usize>::new();
    let mut material_ids = BTreeMap::<ResourceVersion, usize>::new();
    let mut texture_ids = BTreeMap::<ResourceVersion, usize>::new();
    let mut references = BTreeMap::<ReferenceKey, ResourceVersion>::new();
    let mut payload_copy = 0usize;
    let mut blend = false;
    let mut ao = false;
    materials.push(MaterialInput {
        version: None,
        trace: TraceMaterial {
            name: input_layout::copy_string("Default material", cancelled)?,
            base_color: [1.; 4],
            metallic: 0.,
            roughness: 0.8,
            ..Default::default()
        },
    });
    for draw in &paired.model.draws {
        check(cancelled)?;
        if draw.geometry.model != model_version || draw.skin_palette.is_some() {
            return Err("Model draw identity/unsupported palette differs".into());
        }
        let mesh = if let Some(index) = geometries.get(&draw.geometry) {
            *index
        } else {
            if geometry.len() == geometry.capacity() {
                return Err("Model trace unique geometry count exceeds bound".into());
            }
            let proof = source
                .decoded_primitive(&draw.geometry)
                .ok_or("Unsupported Model trace primitive without sealed decoded proof")?;
            if proof.fingerprint()
                != document
                    .primitive_fingerprint(&draw.geometry.primitive)
                    .map_err(|e| e.to_string())?
            {
                return Err("Model trace primitive proof differs from descriptor".into());
            }
            payload_copy = add(
                payload_copy,
                input_layout::geometry_bytes(&proof, false, cancelled)?,
            )?;
            if payload_copy > MAX_DECODED {
                return Err(
                    "combined Model trace copied geometry/mips exceed 128 MiB profile".into(),
                );
            }
            let index = geometry.len();
            geometries.insert(draw.geometry.clone(), index);
            geometry.push(GeometryInput {
                key: draw.geometry.clone(),
                proof,
            });
            index
        };
        let mut resolved_material = None;
        let material = if let Some(reference) = draw.material {
            let version = resolve(source, reference)?;
            resolved_material = Some(version);
            if let Some(index) = material_ids.get(&version) {
                *index
            } else {
                if materials.len() == materials.capacity() {
                    return Err("Model trace material count exceeds bound".into());
                }
                let canonical = source
                    .material(version)
                    .ok_or("missing exact frozen Material")?;
                canonical.validate().map_err(|e| e.to_string())?;
                for binding in &canonical.textures {
                    check(cancelled)?;
                    let texture_version = resolve(source, binding.texture)?;
                    let descriptor = source
                        .texture(texture_version)
                        .ok_or("missing exact frozen Texture descriptor including AO")?;
                    descriptor_peak = descriptor_peak.max(admit_descriptor_scratch(
                        planning_peak,
                        estimate_texture_descriptor_scratch(descriptor, cancelled)?,
                        options.metadata_limit_bytes,
                    )?);
                    admission(descriptor_peak)?;
                    check(cancelled)?;
                    descriptor.validate().map_err(|e| e.to_string())?;
                    if let Some(old) = references.insert(binding.texture, texture_version) {
                        if old != texture_version {
                            return Err(
                                "frozen texture reference changed during bridge planning".into()
                            );
                        }
                    }
                }
                ao |= canonical
                    .textures
                    .iter()
                    .any(|b| b.usage == TextureUsage::Occlusion);
                let mapper = if recipe_staging {
                    material_input::map_recipe_material
                } else {
                    material_input::map_material
                };
                let trace = mapper(canonical, |binding: &TextureBinding| {
                    check(cancelled)?;
                    let v = resolve(source, binding.texture)?;
                    if references.get(&binding.texture) != Some(&v) {
                        return Err(
                            "frozen sampled texture changed between reference checks".into()
                        );
                    }
                    if let Some(index) = texture_ids.get(&v) {
                        return Ok(*index);
                    }
                    if textures.len() == textures.capacity() {
                        return Err("Model trace sampled texture count exceeds bound".into());
                    }
                    let t = source.texture(v).ok_or("missing frozen sampled Texture")?;
                    if t.format != PixelFormat::Rgba8Unorm {
                        return Err(format!(
                            "Unsupported {:?} material Texture {v:?}: {:?}",
                            binding.usage, t.format
                        ));
                    }
                    let proof = source
                        .decoded_mips(v)
                        .ok_or("Unsupported Model trace Texture without sealed mip proof")?;
                    if proof.fingerprint() != t.mip_fingerprint().map_err(|e| e.to_string())?
                        || proof.len() != t.mips.len()
                    {
                        return Err("Model trace mip proof differs from descriptor/chain".into());
                    }
                    let mut bytes = 0usize;
                    for (mip, declared) in proof.iter().zip(&t.mips) {
                        check(cancelled)?;
                        if mip.format() != t.format
                            || mip.width != declared.width
                            || mip.height != declared.height
                        {
                            return Err("Model trace verified mip format/dimensions differ".into());
                        }
                        bytes = add(bytes, mip.bytes().len())?;
                    }
                    if proof
                        .first()
                        .is_none_or(|m| m.bytes().len() > 16 * 1024 * 1024)
                        || bytes > 32 * 1024 * 1024
                    {
                        return Err("material Texture exceeds base/chain copy profile".into());
                    }
                    payload_copy = add(payload_copy, bytes)?;
                    if payload_copy > MAX_DECODED {
                        return Err(
                            "combined Model trace copied geometry/mips exceed 128 MiB profile"
                                .into(),
                        );
                    }
                    let index = textures.len();
                    texture_ids.insert(v, index);
                    textures.push(TextureInput { version: v, proof });
                    Ok(index)
                })?;
                blend |= trace.alpha_blend;
                let index = materials.len();
                material_ids.insert(version, index);
                materials.push(MaterialInput {
                    version: Some(version),
                    trace,
                });
                index
            }
        } else {
            0
        };
        for (_, binding) in materials[material].trace.texture_bindings() {
            if usize::from(binding.uv_set) >= geometry[mesh].proof.texcoords.len() {
                return Err("material UV set is missing in sealed primitive".into());
            }
        }
        let columns = draw.world.columns();
        let mut world = IDENTITY;
        for column in 0..4 {
            for row in 0..3 {
                world[column][row] = if column == 3 {
                    columns[column][row] - options.coordinate_origin[row]
                } else {
                    columns[column][row]
                };
                if !world[column][row].is_finite() {
                    return Err("Model world rebasing overflow".into());
                }
            }
        }
        instances.push(TraceInstance {
            mesh,
            material,
            world,
        });
        sources.push(ModelTraceInstanceSource {
            model: model_version,
            node: draw.node.clone(),
            geometry: draw.geometry.clone(),
            material_reference: draw.material,
            material_version: resolved_material,
        });
    }
    for (r, v) in references {
        check(cancelled)?;
        if checked_references.len() == checked_references.capacity() {
            return Err("Model trace reference metadata exceeds forecast".into());
        }
        checked_references.push((r, v));
    }
    let mut lights = input_layout::reserve(if options.lights == ModelTraceLights::Source {
        paired.lights.len()
    } else {
        0
    })?;
    if options.lights == ModelTraceLights::Source {
        for projected in &paired.lights {
            check(cancelled)?;
            if projected.model != model_version {
                return Err("Model light identity differs".into());
            }
            lights.push(light(projected, options.coordinate_origin)?);
        }
    }
    let bounds = paired.model.bounds;
    drop(paired);
    drop(geometries);
    drop(material_ids);
    drop(texture_ids);
    let mut plan = ModelTracePlan {
        model: model_version,
        owner,
        origin: options.coordinate_origin,
        bounds,
        geometry,
        textures,
        materials,
        instances,
        sources,
        lights,
        checked_references,
        blend,
        ao,
        forecast: ModelTraceForecast {
            requested_input_bytes: 0,
            plan_metadata_bytes: plan_upper,
            projection_metadata_peak_bytes: descriptor_peak,
            managed_copy_peak_bytes: 0,
            meshes: 0,
            instances: 0,
            materials: 0,
            textures: 0,
            lights: 0,
        },
    };
    plan.forecast = plan.actual_forecast()?;
    if plan.forecast.managed_copy_peak_bytes > MAX_METADATA {
        return Err("Model trace owned copy plus plan exceeds 512 MiB local profile".into());
    }
    check(cancelled)?;
    Ok(plan)
}
impl ModelTracePlan {
    pub fn world_bounds(&self) -> Option<WorldBounds> {
        self.bounds
    }

    pub fn forecast(&self) -> &ModelTraceForecast {
        &self.forecast
    }
    fn actual_forecast(&self) -> TraceResult<ModelTraceForecast> {
        let mut plan = size_of::<Self>();
        for (capacity, slot) in [
            (self.geometry.capacity(), size_of::<GeometryInput>()),
            (self.textures.capacity(), size_of::<TextureInput>()),
            (self.materials.capacity(), size_of::<MaterialInput>()),
            (self.instances.capacity(), size_of::<TraceInstance>()),
            (
                self.sources.capacity(),
                size_of::<ModelTraceInstanceSource>(),
            ),
            (self.lights.capacity(), size_of::<TraceLight>()),
            (
                self.checked_references.capacity(),
                size_of::<(AssetRef, ResourceVersion)>(),
            ),
        ] {
            plan = add(plan, mul(capacity, slot)?)?;
        }
        for g in &self.geometry {
            plan = add(plan, g.key.primitive.heap_capacity_bytes())?;
        }
        for m in &self.materials {
            plan = add(plan, m.trace.name.capacity())?;
        }
        for s in &self.sources {
            plan = add(
                plan,
                add(
                    s.node.heap_capacity_bytes(),
                    s.geometry.primitive.heap_capacity_bytes(),
                )?,
            )?;
        }
        let mut output = size_of::<TraceScene>();
        output = add(output, SCENE_NAME.len())?;
        output = add(output, size_of::<[f32; 3]>())?;
        for (count, slot) in [
            (self.geometry.len(), size_of::<TraceMesh>()),
            (self.instances.len(), size_of::<TraceInstance>()),
            (self.materials.len(), size_of::<TraceMaterial>()),
            (self.textures.len(), size_of::<TraceTexture>()),
            (self.lights.len(), size_of::<TraceLight>()),
            (
                usize::from(self.blend) + usize::from(self.ao),
                size_of::<String>(),
            ),
        ] {
            output = add(output, mul(count, slot)?)?;
        }
        for g in &self.geometry {
            output = add(output, g.key.primitive.as_str().len())?;
            output = add(
                output,
                input_layout::geometry_bytes(&g.proof, false, &|| false)?,
            )?;
        }
        for m in &self.materials {
            output = add(output, m.trace.name.capacity())?;
        }
        for t in &self.textures {
            output = add(output, mul(t.proof.len(), size_of::<DecodedTextureMip>())?)?;
            for mip in t.proof.iter() {
                output = add(output, mip.bytes().len())?;
            }
        }
        if self.blend {
            output = add(output, BLEND_NOTE.len())?;
        }
        if self.ao {
            output = add(output, AO_NOTE.len())?;
        }
        // Output provenance arrays coexist with the consumed plan. All their ID heaps move;
        // count them conservatively on both sides, never source/cache payload allocation twice.
        let mut provenance = size_of::<ModelTraceInput>() - size_of::<TraceScene>();
        provenance = add(
            provenance,
            mul(
                self.sources.capacity(),
                size_of::<ModelTraceInstanceSource>(),
            )?,
        )?;
        provenance = add(
            provenance,
            mul(
                self.checked_references.capacity(),
                size_of::<(AssetRef, ResourceVersion)>(),
            )?,
        )?;
        provenance = add(
            provenance,
            mul(self.geometry.len(), size_of::<PrimitiveKey>())?,
        )?;
        provenance = add(
            provenance,
            mul(self.materials.len(), size_of::<Option<ResourceVersion>>())?,
        )?;
        provenance = add(
            provenance,
            mul(self.textures.len(), size_of::<ResourceVersion>())?,
        )?;
        for g in &self.geometry {
            provenance = add(provenance, g.key.primitive.heap_capacity_bytes())?;
        }
        for s in &self.sources {
            provenance = add(
                provenance,
                add(
                    s.node.heap_capacity_bytes(),
                    s.geometry.primitive.heap_capacity_bytes(),
                )?,
            )?;
        }
        let output_total = add(output, provenance)?;
        Ok(ModelTraceForecast {
            requested_input_bytes: output_total,
            plan_metadata_bytes: plan,
            projection_metadata_peak_bytes: self.forecast.projection_metadata_peak_bytes,
            managed_copy_peak_bytes: add(plan, output_total)?,
            meshes: self.geometry.len(),
            instances: self.instances.len(),
            materials: self.materials.len(),
            textures: self.textures.len(),
            lights: self.lights.len(),
        })
    }
    pub fn build(
        self,
        admitted_managed_peak_bytes: usize,
        cancelled: &dyn Fn() -> bool,
    ) -> TraceResult<ModelTraceInput> {
        check(cancelled)?;
        if admitted_managed_peak_bytes < self.forecast.managed_copy_peak_bytes {
            return Err("Model trace copy admission below forecast".into());
        }
        let mut meshes = input_layout::reserve(self.geometry.len())?;
        let mut geometry_sources = input_layout::reserve(self.geometry.len())?;
        for g in &self.geometry {
            check(cancelled)?;
            meshes.push(TraceMesh {
                name: input_layout::copy_string(g.key.primitive.as_str(), cancelled)?,
                geometry: input_layout::copy_geometry(&g.proof, cancelled)?,
            });
            geometry_sources.push(g.key.clone());
        }
        let mut textures = input_layout::reserve(self.textures.len())?;
        let mut texture_sources = input_layout::reserve(self.textures.len())?;
        for t in &self.textures {
            check(cancelled)?;
            let mut mips = input_layout::reserve(t.proof.len())?;
            for mip in t.proof.iter() {
                mips.push(input_layout::copy_mip(mip, cancelled)?);
            }
            textures.push(TraceTexture::Authored { mips });
            texture_sources.push(t.version);
        }
        let mut diagnostics =
            input_layout::reserve(usize::from(self.blend) + usize::from(self.ao))?;
        if self.blend {
            diagnostics.push(input_layout::copy_string(BLEND_NOTE, cancelled)?);
        }
        if self.ao {
            diagnostics.push(input_layout::copy_string(AO_NOTE, cancelled)?);
        }
        let mut material_sources = input_layout::reserve(self.materials.len())?;
        let mut built_materials = input_layout::reserve(self.materials.len())?;
        for material in self.materials {
            check(cancelled)?;
            material_sources.push(material.version);
            built_materials.push(material.trace);
        }
        let expected = self.forecast.clone();
        let scene = TraceScene {
            name: input_layout::copy_string(SCENE_NAME, cancelled)?,
            meshes,
            instances: self.instances,
            materials: built_materials,
            textures,
            lights: self.lights,
            environment: TraceEnvironment {
                width: 1,
                height: 1,
                pixels: input_layout::reserve::<[f32; 3]>(1)?,
                intensity: 1.,
                rotation: 0.,
            },
            default_camera: TraceCamera::default(),
            diagnostics,
        };
        let mut result = ModelTraceInput {
            scene,
            origin: self.origin,
            model: self.model,
            _owner: self.owner,
            sources: self.sources,
            geometry_sources,
            material_sources,
            texture_sources,
            checked_references: self.checked_references,
        };
        result.scene.environment.pixels.push([0.; 3]);
        let owned = result.retained_bytes()?;
        if owned > expected.requested_input_bytes {
            return Err("Model trace actual owned capacities exceed forecast".into());
        }
        check(cancelled)?;
        Ok(result)
    }
}
impl ModelTraceInput {
    pub fn retained_bytes(&self) -> TraceResult<usize> {
        let mut n = add(
            input_layout::retained_scene_bytes(&self.scene)?,
            size_of::<Self>() - size_of::<TraceScene>(),
        )?;
        for (capacity, slot) in [
            (
                self.sources.capacity(),
                size_of::<ModelTraceInstanceSource>(),
            ),
            (self.geometry_sources.capacity(), size_of::<PrimitiveKey>()),
            (
                self.material_sources.capacity(),
                size_of::<Option<ResourceVersion>>(),
            ),
            (
                self.texture_sources.capacity(),
                size_of::<ResourceVersion>(),
            ),
            (
                self.checked_references.capacity(),
                size_of::<(AssetRef, ResourceVersion)>(),
            ),
        ] {
            n = add(n, mul(capacity, slot)?)?;
        }
        for g in &self.geometry_sources {
            n = add(n, g.primitive.heap_capacity_bytes())?;
        }
        for s in &self.sources {
            n = add(
                n,
                add(
                    s.node.heap_capacity_bytes(),
                    s.geometry.primitive.heap_capacity_bytes(),
                )?,
            )?;
        }
        Ok(n)
    }
}

#[cfg(test)]
#[path = "model_bridge_tests.rs"]
mod tests;
