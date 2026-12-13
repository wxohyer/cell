//! Read-only static scene and model expansion. Author documents and identities are never mutated.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use crate::{
    asset::{AssetRef, LocalId, ModelAsset, ModelNode, Transform},
    document::*,
};
use db::{AssetId, AssetRevisionId};
use math::core::Affine3d;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ResourceVersion {
    pub asset: AssetId,
    pub revision: AssetRevisionId,
}
#[derive(Clone, Debug)]
pub struct Versioned<T> {
    pub version: ResourceVersion,
    pub document: T,
}
#[derive(Clone, Debug, Default)]
pub struct SceneProjectionResources {
    /// References without a persisted pin are resolved once by the authorized host snapshot.
    pub prefabs: BTreeMap<AssetId, Arc<Versioned<PrefabDocument>>>,
    pub models: BTreeMap<AssetId, Arc<Versioned<ModelAsset>>>,
    pub gaussians: BTreeMap<AssetId, ResourceVersion>,
    pub generated: BTreeMap<GeneratedGeometryKey, Arc<crate::parametric::GeneratedCurve>>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProjectedEntityId {
    Author(SceneEntityId),
    Prefab {
        instance: PrefabInstanceId,
        entity: SceneEntityId,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProjectedComponentId {
    Author(SceneComponentId),
    Prefab {
        instance: PrefabInstanceId,
        component: SceneComponentId,
    },
}
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectedEntity {
    pub id: ProjectedEntityId,
    pub parent: Option<ProjectedEntityId>,
    pub name: String,
    pub world: Affine3d,
    pub active: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PrimitiveKey {
    pub model: ResourceVersion,
    pub primitive: LocalId,
}
/// A derived source is addressed by generator ABI and immutable parameter fingerprint.
/// It never reserves a Catalog asset or fabricates a Model resource identity.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GeneratedGeometryKey {
    pub generator_version: u32,
    pub fingerprint: db::BlobId,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GeometrySourceKey {
    Model(PrimitiveKey),
    Generated(GeneratedGeometryKey),
}
impl From<PrimitiveKey> for GeometrySourceKey {
    fn from(key: PrimitiveKey) -> Self {
        Self::Model(key)
    }
}
impl GeometrySourceKey {
    pub fn model_mut(&mut self) -> Option<&mut PrimitiveKey> {
        match self {
            Self::Model(key) => Some(key),
            Self::Generated(_) => None,
        }
    }
    pub fn model(&self) -> Option<&PrimitiveKey> {
        match self {
            Self::Model(key) => Some(key),
            Self::Generated(_) => None,
        }
    }
}
/// A standalone Model projection, without synthetic Scene entities or components.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelProjection {
    pub model: ResourceVersion,
    pub draws: Vec<ProjectedModelPrimitive>,
    pub bounds: Option<WorldBounds>,
    pub model_nodes: usize,
}
/// Standalone Model light identity and f64 transform, without synthetic Scene components.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectedModelLight {
    pub model: ResourceVersion,
    pub node: LocalId,
    pub light: LocalId,
    pub definition: crate::light::PunctualLight,
    pub world: Affine3d,
}
/// Geometry and lights from one canonical Model hierarchy preparation.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelAndLightProjection {
    pub model: ModelProjection,
    pub lights: Vec<ProjectedModelLight>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectedModelPrimitive {
    /// Stable Model node identity; paired with `geometry` it identifies a draw.
    pub node: LocalId,
    pub geometry: PrimitiveKey,
    pub world: Affine3d,
    /// The Model slot's default reference, retaining its explicit pin or floating semantics.
    pub material: Option<AssetRef>,
    /// Mesh-local rest-pose joint matrices, using the same convention as `StaticDraw`.
    pub skin_palette: Option<Vec<[[f32; 4]; 4]>>,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DrawIdentity {
    pub component: ProjectedComponentId,
    pub node: LocalId,
    pub primitive: LocalId,
}
/// One frozen half-space with its actual author owner retained for transient transform drafts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProjectedSectionPlane {
    pub owner: ProjectedEntityId,
    pub plane: [f64; 4],
}
impl ProjectedSectionPlane {
    /// Move a frozen world plane with its owning draft subtree; inherited external planes stay
    /// unchanged. The caller decides ownership, this method preserves it and validates math.
    pub fn transformed(self, delta: Affine3d) -> Result<Self, ProjectionError> {
        let inverse = delta
            .try_inverse()
            .ok_or(ProjectionError::WorldOverflow)?
            .columns();
        let dot = |v: [f64; 3]| (0..3).map(|i| self.plane[i] * v[i]).sum::<f64>();
        let plane = [
            dot(inverse[0]),
            dot(inverse[1]),
            dot(inverse[2]),
            self.plane[3] + dot(inverse[3]),
        ];
        let length = plane[0].hypot(plane[1]).hypot(plane[2]);
        let plane = plane.map(|v| v / length);
        if !plane.iter().all(|v| v.is_finite()) {
            return Err(ProjectionError::WorldOverflow);
        }
        Ok(Self { plane, ..self })
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct StaticDraw {
    pub id: DrawIdentity,
    pub entity: ProjectedEntityId,
    pub geometry: GeometrySourceKey,
    pub world: Affine3d,
    pub material: Option<AssetRef>,
    /// Frozen world half-space; keep dot(world.xyz, xyz) + w >= 0.
    pub section_plane: Option<ProjectedSectionPlane>,
    pub cast_shadows: bool,
    pub receive_shadows: bool,
    /// Optional joint palette used by the renderer for a skinned primitive. The matrices are
    /// mesh-local (joint global * inverse bind, rebased by the mesh node inverse) and are
    /// transient projection data; the author document remains the source of truth.
    pub skin_palette: Option<Vec<[[f32; 4]; 4]>>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectedLine {
    pub id: DrawIdentity,
    pub entity: ProjectedEntityId,
    pub geometry: GeneratedGeometryKey,
    pub world: Affine3d,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectedGaussian {
    pub component: ProjectedComponentId,
    pub entity: ProjectedEntityId,
    pub source: ResourceVersion,
    pub world: Affine3d,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectedUiSurface {
    pub component: ProjectedComponentId,
    pub entity: ProjectedEntityId,
    pub world: Affine3d,
    pub section_plane: Option<ProjectedSectionPlane>,
    pub surface: crate::ui_surface::UiSurface,
}
impl ProjectedUiSurface {
    pub fn hit(
        &self,
        geometry: &crate::ui_surface::UiSurfaceGeometry,
        ray: crate::picking::PickRay,
    ) -> Option<crate::ui_surface::UiSurfaceHit> {
        geometry.hit_where(self.world, ray, |[x, y, z]| {
            self.section_plane.is_none_or(|section| {
                let [a, b, c, d] = section.plane;
                a * x + b * y + c * z + d >= 0.
            })
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialBindingSource {
    Model,
    Renderer,
    Instance,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolvedMaterialBinding {
    pub model_default: Option<AssetRef>,
    pub renderer_override: Option<Option<AssetRef>>,
    pub instance_override: Option<Option<AssetRef>>,
    pub effective: Option<AssetRef>,
    pub source: MaterialBindingSource,
}
/// Resolve already validated targets. A present empty override stops inheritance.
pub fn resolve_material_inheritance(
    model_default: Option<AssetRef>,
    renderer_override: Option<Option<AssetRef>>,
    instance_override: Option<Option<AssetRef>>,
) -> ResolvedMaterialBinding {
    let (effective, source) = match (instance_override, renderer_override) {
        (Some(value), _) => (value, MaterialBindingSource::Instance),
        (None, Some(value)) => (value, MaterialBindingSource::Renderer),
        (None, None) => (model_default, MaterialBindingSource::Model),
    };
    ResolvedMaterialBinding {
        model_default,
        renderer_override,
        instance_override,
        effective,
        source,
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldBounds {
    pub min: [f64; 3],
    pub max: [f64; 3],
}
#[derive(Clone, Copy, Debug)]
pub struct ProjectionLimits {
    pub max_document_entities: usize,
    pub max_document_components: usize,
    pub max_expanded_entities: usize,
    pub max_model_nodes: usize,
    pub max_draws: usize,
    pub max_depth: usize,
    pub max_name_bytes: usize,
}
impl Default for ProjectionLimits {
    fn default() -> Self {
        Self {
            max_document_entities: 65_536,
            max_document_components: 262_144,
            max_expanded_entities: 100_000,
            max_model_nodes: 250_000,
            max_draws: 200_000,
            max_depth: 1024,
            max_name_bytes: 16 * 1024 * 1024,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SceneProjection {
    pub entities: Vec<ProjectedEntity>,
    pub draws: Vec<StaticDraw>,
    pub lines: Vec<ProjectedLine>,
    pub generated: BTreeMap<GeneratedGeometryKey, Arc<crate::parametric::GeneratedCurve>>,
    pub gaussians: Vec<ProjectedGaussian>,
    pub ui_surfaces: Vec<ProjectedUiSurface>,
    pub bounds: Option<WorldBounds>,
    pub unique_primitives: usize,
    pub model_nodes: usize,
    pub lights: Vec<ProjectedLight>,
    pub area_lights: Vec<ProjectedAreaLight>,
    pub cameras: Vec<ProjectedCamera>,
}

impl SceneProjection {
    /// 聚焦使用已授权的轻量几何边界，包含选中对象的子树，无需解码顶点。
    pub fn subtree_bounds(
        &self,
        root: ProjectedEntityId,
        resources: &SceneProjectionResources,
    ) -> Result<Option<WorldBounds>, ProjectionError> {
        // 投影按层级先父后子输出，展开的预制件也使用同一父子关系。
        let mut subtree = BTreeSet::from([root]);
        for entity in &self.entities {
            if entity
                .parent
                .is_some_and(|parent| subtree.contains(&parent))
            {
                subtree.insert(entity.id);
            }
        }
        let mut bounds = None;
        let mut model_bounds = BTreeMap::new();
        for draw in self
            .draws
            .iter()
            .filter(|draw| subtree.contains(&draw.entity))
        {
            let local = match &draw.geometry {
                GeometrySourceKey::Generated(key) => {
                    self.generated.get(key).map(|mesh| mesh.bounds())
                }
                GeometrySourceKey::Model(key) => {
                    let Some(model) = resources
                        .models
                        .get(&key.model.asset)
                        .filter(|model| model.version == key.model)
                    else {
                        continue;
                    };
                    let primitives = model_bounds.entry(model.version).or_insert_with(|| {
                        model
                            .document
                            .meshes
                            .iter()
                            .flat_map(|mesh| &mesh.primitives)
                            .map(|primitive| (&primitive.id, primitive.bounds))
                            .collect::<BTreeMap<_, _>>()
                    });
                    primitives.get(&key.primitive).copied()
                }
            };
            if let Some(local) = local {
                extend_world_bounds(&mut bounds, local, draw.world)?;
            }
        }
        for line in self
            .lines
            .iter()
            .filter(|line| subtree.contains(&line.entity))
        {
            if let Some(geometry) = self.generated.get(&line.geometry) {
                extend_world_bounds(&mut bounds, geometry.bounds(), line.world)?;
            }
        }
        for surface in self
            .ui_surfaces
            .iter()
            .filter(|surface| subtree.contains(&surface.entity))
        {
            extend_world_bounds(&mut bounds, surface.surface.local_bounds(), surface.world)?;
        }
        Ok(bounds)
    }
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProjectedLightId {
    Author(ProjectedComponentId),
    /// A transient light derived from one frozen Effect layer sample.
    Effect {
        component: ProjectedComponentId,
        layer: LocalId,
    },
    /// Renderer-only deterministic quadrature point; never a second author component.
    AreaSample {
        component: ProjectedComponentId,
        index: u8,
    },
    Model {
        component: ProjectedComponentId,
        model: ResourceVersion,
        node: LocalId,
        light: LocalId,
    },
}
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectedLight {
    pub id: ProjectedLightId,
    pub light: crate::light::PunctualLight,
    pub world: Affine3d,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectedAreaLight {
    pub component: ProjectedComponentId,
    pub entity: ProjectedEntityId,
    pub light: crate::light::AreaLight,
    pub world: Affine3d,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectedCamera {
    pub component: ProjectedComponentId,
    pub entity: ProjectedEntityId,
    pub projection: CameraProjection,
    pub field_of_view: f64,
    pub orthographic_height: f64,
    pub near: f64,
    pub far: f64,
    pub world: Affine3d,
}
#[derive(Debug, thiserror::Error)]
pub enum ProjectionError {
    #[error("invalid Scene document: {0}")]
    Scene(#[from] SceneDocumentError),
    #[error("invalid Prefab document: {0}")]
    Prefab(#[from] PrefabDocumentError),
    #[error("invalid Model resource: {0}")]
    Model(#[from] crate::asset::AssetError),
    #[error("projection budget exceeded: {0}")]
    Budget(&'static str),
    #[error("scene projection cancelled")]
    Cancelled,
    #[error("missing or mismatched resource: {0}")]
    Resource(AssetId),
    #[error("inconsistent Prefab instance: {0}")]
    InvalidInstance(SceneEntityId),
    #[error("runtime Prefab instance does not belong to Scene: {0}")]
    RuntimePrefabTarget(PrefabInstanceId),
    #[error("invalid stable material binding target: {0}")]
    InvalidMaterialBinding(&'static str),
    #[error("static projection does not support skinned rendering: {0:?}")]
    SkinnedRenderer(ProjectedComponentId),
    #[error("runtime target does not belong to this scene projection: {0:?}")]
    RuntimeTarget(ProjectedEntityId),
    #[error("world transform or bounds overflow")]
    WorldOverflow,
    #[error("invalid node animation: {0}")]
    Animation(#[from] crate::animation::AnimationError),
    #[error("invalid parametric geometry: {0}")]
    Parametric(#[from] crate::parametric::ParametricError),
}
fn check_cancel(cancelled: &dyn Fn() -> bool) -> Result<(), ProjectionError> {
    if cancelled() {
        Err(ProjectionError::Cancelled)
    } else {
        Ok(())
    }
}
fn add_count(
    current: usize,
    extra: usize,
    max: usize,
    field: &'static str,
) -> Result<usize, ProjectionError> {
    let value = current
        .checked_add(extra)
        .ok_or(ProjectionError::Budget(field))?;
    if value > max {
        Err(ProjectionError::Budget(field))
    } else {
        Ok(value)
    }
}
fn author_matrix(transform: &SceneTransform) -> Affine3d {
    Affine3d::from_scale_rotation_translation(
        transform.scale,
        transform.rotation,
        transform.translation,
    )
}
fn checked_world(matrix: Affine3d) -> Result<Affine3d, ProjectionError> {
    if matrix.is_finite() {
        Ok(matrix)
    } else {
        Err(ProjectionError::WorldOverflow)
    }
}
fn extend_world_bounds(
    output: &mut Option<WorldBounds>,
    local: crate::asset::Bounds,
    world: Affine3d,
) -> Result<(), ProjectionError> {
    for corner in 0..8 {
        let point = world.transform_point(std::array::from_fn(|axis| {
            if corner & (1 << axis) == 0 {
                local.min[axis]
            } else {
                local.max[axis]
            }
        }));
        if !point.iter().all(|value| value.is_finite()) {
            return Err(ProjectionError::WorldOverflow);
        }
        let bounds = output.get_or_insert(WorldBounds {
            min: point,
            max: point,
        });
        for (axis, value) in point.into_iter().enumerate() {
            bounds.min[axis] = bounds.min[axis].min(value);
            bounds.max[axis] = bounds.max[axis].max(value);
        }
    }
    Ok(())
}
fn check_document(scene: &SceneDocument, limits: &ProjectionLimits) -> Result<(), ProjectionError> {
    add_count(
        0,
        scene.entities.len(),
        limits.max_document_entities,
        "document entities",
    )?;
    add_count(
        0,
        scene.components.len(),
        limits.max_document_components,
        "document components",
    )?;
    scene.validate_metadata()?;
    Ok(())
}

/// Author metadata and each immutable generator result are checked once before traversal.
/// Cached values are sealed private results and must still match the complete current parameters.
fn prepare_generated_document(
    prefab: Option<AssetId>,
    scene: &SceneDocument,
    resources: &SceneProjectionResources,
    cache: &mut BTreeMap<GeneratedGeometryKey, Arc<crate::parametric::GeneratedCurve>>,
    component_keys: &mut BTreeMap<(Option<AssetId>, SceneComponentId), GeneratedGeometryKey>,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), ProjectionError> {
    for component in scene.components.values() {
        check_cancel(cancelled)?;
        let Some(fingerprint) = crate::parametric::component_fingerprint(&component.kind)? else {
            continue;
        };
        let key = GeneratedGeometryKey {
            generator_version: crate::parametric::PARAMETRIC_GENERATOR_VERSION,
            fingerprint,
        };
        component_keys.insert((prefab, component.id), key.clone());
        if cache.contains_key(&key) {
            continue;
        }
        let value = if let Some(value) = resources.generated.get(&key) {
            value.clone()
        } else {
            Arc::new(
                crate::parametric::generate_component_with_cancel(&component.kind, cancelled)?
                    .ok_or(ProjectionError::WorldOverflow)?,
            )
        };
        if value.fingerprint() != fingerprint {
            return Err(ProjectionError::WorldOverflow);
        }
        cache.insert(key, value);
        let bytes = cache.values().try_fold(0u64, |bytes, value| {
            bytes
                .checked_add(value.resident_bytes())
                .ok_or(ProjectionError::Budget("generated CPU residency"))
        })?;
        if bytes > 128 * 1024 * 1024 {
            return Err(ProjectionError::Budget("generated CPU residency"));
        }
    }
    Ok(())
}

/// Validates the non-nested v1 instance profile without changing its persistent bytes.
/// Only the author root is mapped; Definition descendants remain derived identities.
pub fn validate_static_instances(scene: &SceneDocument) -> Result<(), ProjectionError> {
    let mut instances = BTreeSet::new();
    for entity in scene.entities.values() {
        let components: Vec<_> = entity
            .components
            .iter()
            .filter_map(|id| match &scene.components.get(id)?.kind {
                SceneComponentKind::PrefabInstance {
                    prefab,
                    instance,
                    local_to_entity,
                    ..
                } => Some((prefab, instance, local_to_entity)),
                _ => None,
            })
            .collect();
        match (&entity.prefab_source, components.as_slice()) {
            (None, []) => {}
            (Some(source), [(prefab, instance, map)]) => {
                if source.prefab != **prefab
                    || source.instance != **instance
                    || source.local_key != "root"
                    || map.len() != 1
                    || map.get("root") != Some(&entity.id)
                    || !instances.insert(**instance)
                {
                    return Err(ProjectionError::InvalidInstance(entity.id));
                }
            }
            _ => return Err(ProjectionError::InvalidInstance(entity.id)),
        }
    }
    Ok(())
}

struct ModelDraw {
    node: LocalId,
    primitive: LocalId,
    world: Affine3d,
    material: Option<AssetRef>,
    slot: Option<LocalId>,
    bounds: crate::asset::Bounds,
    skin_palette: Option<Vec<[[f32; 4]; 4]>>,
}
struct PreparedModel {
    version: ResourceVersion,
    nodes: usize,
    draws: Vec<ModelDraw>,
    slots: BTreeSet<LocalId>,
    lights: Vec<(LocalId, LocalId, crate::light::PunctualLight, Affine3d)>,
}
fn prepare_model(
    model: &Versioned<ModelAsset>,
    limits: &ProjectionLimits,
    cancelled: &dyn Fn() -> bool,
) -> Result<PreparedModel, ProjectionError> {
    prepare_model_parts(model.version, &model.document, limits, cancelled)
}
fn prepare_model_parts(
    version: ResourceVersion,
    document: &ModelAsset,
    limits: &ProjectionLimits,
    cancelled: &dyn Fn() -> bool,
) -> Result<PreparedModel, ProjectionError> {
    document.validate()?;
    let nodes: BTreeMap<_, _> = document.nodes.iter().map(|node| (&node.id, node)).collect();
    let meshes: BTreeMap<_, _> = document
        .meshes
        .iter()
        .map(|mesh| (&mesh.id, mesh))
        .collect();
    let slots: BTreeMap<_, _> = document
        .material_slots
        .iter()
        .map(|slot| (&slot.id, slot.material))
        .collect();
    let mut worlds = BTreeMap::<LocalId, (Affine3d, usize)>::new();
    for node in nodes.values() {
        check_cancel(cancelled)?;
        let mut chain = Vec::new();
        let mut current = Some(&node.id);
        while let Some(id) = current {
            check_cancel(cancelled)?;
            if worlds.contains_key(id) {
                break;
            }
            let node = nodes[id];
            chain.push(node);
            if chain.len().saturating_sub(1) > limits.max_depth {
                return Err(ProjectionError::Budget("model depth"));
            }
            current = node.parent.as_ref();
        }
        let (mut parent, mut depth) = current
            .map(|id| (worlds[id].0, Some(worlds[id].1)))
            .unwrap_or((Affine3d::IDENTITY, None));
        for node in chain.into_iter().rev() {
            let node_depth = depth.map_or(0, |depth| depth + 1);
            if node_depth > limits.max_depth {
                return Err(ProjectionError::Budget("model depth"));
            }
            depth = Some(node_depth);
            parent = checked_world(
                parent
                    * Affine3d::from_scale_rotation_translation(
                        node.transform.scale,
                        node.transform.rotation,
                        node.transform.translation,
                    ),
            )?;
            worlds.insert(node.id.clone(), (parent, node_depth));
        }
    }
    let mut draws = Vec::new();
    for node in nodes.values() {
        check_cancel(cancelled)?;
        let Some(mesh) = node.mesh.as_ref().map(|id| meshes[id]) else {
            continue;
        };
        let primitives: BTreeMap<_, _> = mesh
            .primitives
            .iter()
            .map(|primitive| (&primitive.id, primitive))
            .collect();
        add_count(
            draws.len(),
            primitives.len(),
            limits.max_draws,
            "model draws",
        )?;
        for primitive in primitives.values() {
            check_cancel(cancelled)?;
            let material = primitive.material_slot.as_ref().and_then(|id| slots[id]);
            draws.push(ModelDraw {
                node: node.id.clone(),
                primitive: primitive.id.clone(),
                world: worlds[&node.id].0,
                material,
                slot: primitive.material_slot.clone(),
                bounds: primitive.bounds,
                skin_palette: document
                    .skinning
                    .as_ref()
                    .map(|skinning| skin_palette_for(&worlds, node, skinning))
                    .transpose()?,
            });
        }
    }
    Ok(PreparedModel {
        version,
        nodes: nodes.len(),
        draws,
        lights: document
            .lighting
            .as_ref()
            .map(|lighting| {
                lighting
                    .bindings
                    .iter()
                    .map(|binding| {
                        let light = lighting
                            .lights
                            .iter()
                            .find(|l| l.id == binding.light)
                            .expect("validated light binding");
                        (
                            binding.node.clone(),
                            binding.light.clone(),
                            light.light.clone(),
                            worlds[&binding.node].0,
                        )
                    })
                    .collect()
            })
            .unwrap_or_default(),
        slots: document
            .material_slots
            .iter()
            .map(|slot| slot.id.clone())
            .collect(),
    })
}

/// Expands one already authorized, exact Model version using its node transforms and material
/// defaults. Skinned geometry retains the rest-pose palette; animation is not evaluated. This
/// pure projection performs no resource reads and allocates no persistent identities.
pub fn project_static_model(
    model: &Versioned<ModelAsset>,
    limits: ProjectionLimits,
    cancelled: &dyn Fn() -> bool,
) -> Result<ModelProjection, ProjectionError> {
    project_static_model_from_asset(model.version, &model.document, limits, cancelled)
}
/// The same canonical projection over a borrowed immutable descriptor. Hosts retain its owner
/// and exact version; this function does not clone the complete Model or authorize that version.
pub fn project_static_model_from_asset(
    version: ResourceVersion,
    document: &ModelAsset,
    limits: ProjectionLimits,
    cancelled: &dyn Fn() -> bool,
) -> Result<ModelProjection, ProjectionError> {
    Ok(project_model_parts(version, document, limits, cancelled, false)?.model)
}
/// Project geometry and declared lights in one bounded hierarchy pass. World positions remain
/// f64, allowing a renderer to subtract its explicit coordinate origin before narrowing.
pub fn project_static_model_and_lights_from_asset(
    version: ResourceVersion,
    document: &ModelAsset,
    limits: ProjectionLimits,
    cancelled: &dyn Fn() -> bool,
) -> Result<ModelAndLightProjection, ProjectionError> {
    project_model_parts(version, document, limits, cancelled, true)
}
fn project_model_parts(
    version: ResourceVersion,
    document: &ModelAsset,
    limits: ProjectionLimits,
    cancelled: &dyn Fn() -> bool,
    include_lights: bool,
) -> Result<ModelAndLightProjection, ProjectionError> {
    check_cancel(cancelled)?;
    add_count(
        0,
        document.nodes.len(),
        limits.max_model_nodes,
        "model nodes",
    )?;
    let prepared = prepare_model_parts(version, document, &limits, cancelled)?;
    let mut output = ModelProjection {
        model: prepared.version,
        draws: Vec::with_capacity(prepared.draws.len()),
        bounds: None,
        model_nodes: prepared.nodes,
    };
    for draw in prepared.draws {
        check_cancel(cancelled)?;
        extend_world_bounds(&mut output.bounds, draw.bounds, draw.world)?;
        output.draws.push(ProjectedModelPrimitive {
            node: draw.node,
            geometry: PrimitiveKey {
                model: prepared.version,
                primitive: draw.primitive,
            },
            world: draw.world,
            material: draw.material,
            skin_palette: draw.skin_palette,
        });
    }
    check_cancel(cancelled)?;
    let mut lights = Vec::new();
    if include_lights {
        lights
            .try_reserve_exact(prepared.lights.len())
            .map_err(|_| ProjectionError::Budget("model light projection allocation"))?;
        for (node, light, definition, world) in prepared.lights {
            check_cancel(cancelled)?;
            lights.push(ProjectedModelLight {
                model: version,
                node,
                light,
                definition,
                world,
            });
        }
    }
    Ok(ModelAndLightProjection {
        model: output,
        lights,
    })
}

fn skin_palette_for(
    worlds: &BTreeMap<LocalId, (Affine3d, usize)>,
    mesh_node: &ModelNode,
    skinning: &crate::skinning::SkinnedModel,
) -> Result<Vec<[[f32; 4]; 4]>, ProjectionError> {
    let binding = skinning
        .bindings
        .first()
        .ok_or(ProjectionError::WorldOverflow)?;
    let mesh_inverse = worlds
        .get(&mesh_node.id)
        .and_then(|(world, _)| world.try_inverse())
        .ok_or(ProjectionError::WorldOverflow)?;
    binding
        .joint_nodes
        .iter()
        .zip(&binding.inverse_bind)
        .map(|(joint, inverse_bind)| {
            let joint_world = worlds
                .get(joint)
                .map(|(world, _)| *world)
                .ok_or(ProjectionError::WorldOverflow)?;
            let inverse_bind = Affine3d::from_columns([
                [inverse_bind[0][0], inverse_bind[0][1], inverse_bind[0][2]],
                [inverse_bind[1][0], inverse_bind[1][1], inverse_bind[1][2]],
                [inverse_bind[2][0], inverse_bind[2][1], inverse_bind[2][2]],
                [inverse_bind[3][0], inverse_bind[3][1], inverse_bind[3][2]],
            ]);
            let matrix = mesh_inverse * joint_world * inverse_bind;
            let columns = matrix.columns();
            let result = std::array::from_fn(|column| {
                [
                    columns[column][0] as f32,
                    columns[column][1] as f32,
                    columns[column][2] as f32,
                    if column == 3 { 1. } else { 0. },
                ]
            });
            if result.iter().flatten().all(|value| value.is_finite()) {
                Ok(result)
            } else {
                Err(ProjectionError::WorldOverflow)
            }
        })
        .collect()
}

fn ensure_model(
    model: AssetId,
    resources: &SceneProjectionResources,
    limits: &ProjectionLimits,
    cancelled: &dyn Fn() -> bool,
    models: &mut BTreeMap<AssetId, Arc<PreparedModel>>,
    cache: Option<&PreparedRuntimeProjection>,
    nodes: &mut usize,
    draws: &mut usize,
) -> Result<(), ProjectionError> {
    if models.contains_key(&model) {
        return Ok(());
    }
    let resource = resources
        .models
        .get(&model)
        .filter(|resource| resource.version.asset == model)
        .ok_or(ProjectionError::Resource(model))?;
    *nodes = add_count(
        *nodes,
        resource.document.nodes.len(),
        limits.max_model_nodes,
        "cached model nodes",
    )?;
    let remaining = ProjectionLimits {
        max_draws: limits.max_draws - *draws,
        ..*limits
    };
    let cached = cache.and_then(|cache| {
        cache
            .models
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&model)
            .cloned()
    });
    let prepared = if let Some(prepared) = cached {
        // The per-traversal remaining draw budget still applies to a cache hit.
        if prepared.draws.len() > remaining.max_draws {
            return Err(ProjectionError::Budget("model draws"));
        }
        prepared
    } else {
        Arc::new(prepare_model(resource, &remaining, cancelled)?)
    };
    *draws = add_count(
        *draws,
        prepared.draws.len(),
        limits.max_draws,
        "cached model draws",
    )?;
    models.insert(model, prepared);
    Ok(())
}

/// Expands static mesh renderers. Camera, light, animation and custom author data remain in the
/// supplied documents for their own consumers; this projection does not evaluate those systems.
/// Runtime-local overrides for one scene instance. Caller qualifies this map by
/// Run/Owner generation; persistent author IDs are never widened or rewritten.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RuntimeProjectionOverrides {
    pub transforms: BTreeMap<ProjectedEntityId, SceneTransform>,
    pub active: BTreeMap<ProjectedEntityId, bool>,
    /// Runtime tombstones; persisted PrefabInstance author components remain intact.
    pub retired_prefabs: BTreeSet<PrefabInstanceId>,
}

pub fn project_static_scene(
    scene: &SceneDocument,
    resources: &SceneProjectionResources,
    limits: ProjectionLimits,
    cancelled: &dyn Fn() -> bool,
) -> Result<SceneProjection, ProjectionError> {
    project_runtime_scene(
        scene,
        resources,
        &RuntimeProjectionOverrides::default(),
        limits,
        cancelled,
    )
}
/// Reuses the validated static traversal with runtime local TRS and Active
/// decisions before hierarchy expansion, drawing, Gaussian and light assembly.
pub fn project_runtime_scene(
    scene: &SceneDocument,
    resources: &SceneProjectionResources,
    overrides: &RuntimeProjectionOverrides,
    limits: ProjectionLimits,
    cancelled: &dyn Fn() -> bool,
) -> Result<SceneProjection, ProjectionError> {
    validate_runtime_overrides(scene, overrides, &limits)?;
    // A skinned Model's rest pose is geometrically identical to a MeshRenderer. Normalize the
    // component only for this read-only static projection; playback later supplies a transient
    // animated pose. The author document remains typed and unchanged.
    if scene.components.values().any(|component| {
        matches!(
            component.kind,
            SceneComponentKind::SkinnedMeshRenderer { .. }
        )
    }) {
        let mut normalized = scene.clone();
        for component in normalized.components.values_mut() {
            if let SceneComponentKind::SkinnedMeshRenderer { model, .. } = &component.kind {
                if resources
                    .models
                    .get(model)
                    .and_then(|model| model.document.skinning.as_ref())
                    .is_none()
                {
                    return Err(ProjectionError::SkinnedRenderer(
                        ProjectedComponentId::Author(component.id),
                    ));
                }
                component.kind = SceneComponentKind::MeshRenderer {
                    model: *model,
                    material_bindings: Vec::new(),
                    cast_shadows: true,
                    receive_shadows: true,
                };
            }
        }
        return project_static_scene_internal(
            &normalized,
            resources,
            overrides,
            limits,
            cancelled,
            None,
        );
    }
    project_static_scene_internal(scene, resources, overrides, limits, cancelled, None)
}

/// An exact, privately owned immutable Scene/resource preparation for repeated runtime projection.
/// Documents and generated geometry are validated once. Model hierarchy preparation remains lazy,
/// so unused resources retain the ordinary projection's validation and activation behavior.
/// This is a derived CPU cache, not an authorization or source-identity certificate.
pub struct PreparedRuntimeProjection {
    scene: SceneDocument,
    resources: SceneProjectionResources,
    limits: ProjectionLimits,
    generated: BTreeMap<GeneratedGeometryKey, Arc<crate::parametric::GeneratedCurve>>,
    generated_keys: BTreeMap<(Option<AssetId>, SceneComponentId), GeneratedGeometryKey>,
    models: Mutex<BTreeMap<AssetId, Arc<PreparedModel>>>,
}
impl PreparedRuntimeProjection {
    pub fn new(
        mut scene: SceneDocument,
        resources: SceneProjectionResources,
        limits: ProjectionLimits,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Self, ProjectionError> {
        check_cancel(cancelled)?;
        // Match the ordinary runtime projector's rest-pose normalization exactly.
        for component in scene.components.values_mut() {
            if let SceneComponentKind::SkinnedMeshRenderer { model, .. } = &component.kind {
                if resources
                    .models
                    .get(model)
                    .and_then(|model| model.document.skinning.as_ref())
                    .is_none()
                {
                    return Err(ProjectionError::SkinnedRenderer(
                        ProjectedComponentId::Author(component.id),
                    ));
                }
                component.kind = SceneComponentKind::MeshRenderer {
                    model: *model,
                    material_bindings: Vec::new(),
                    cast_shadows: true,
                    receive_shadows: true,
                };
            }
        }
        check_document(&scene, &limits)?;
        validate_static_instances(&scene)?;
        let mut generated = BTreeMap::new();
        let mut generated_keys = BTreeMap::new();
        prepare_generated_document(
            None,
            &scene,
            &resources,
            &mut generated,
            &mut generated_keys,
            cancelled,
        )?;
        for (prefab_id, prefab) in &resources.prefabs {
            check_cancel(cancelled)?;
            prefab.document.validate_metadata()?;
            check_document(&prefab.document.scene, &limits)?;
            prepare_generated_document(
                Some(*prefab_id),
                &prefab.document.scene,
                &resources,
                &mut generated,
                &mut generated_keys,
                cancelled,
            )?;
        }
        check_cancel(cancelled)?;
        Ok(Self {
            scene,
            resources,
            limits,
            generated,
            generated_keys,
            models: Mutex::new(BTreeMap::new()),
        })
    }
    pub fn project(
        &self,
        overrides: &RuntimeProjectionOverrides,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<SceneProjection, ProjectionError> {
        check_cancel(cancelled)?;
        validate_runtime_overrides(&self.scene, overrides, &self.limits)?;
        project_static_scene_internal(
            &self.scene,
            &self.resources,
            overrides,
            self.limits,
            cancelled,
            Some(self),
        )
    }
}
fn validate_runtime_overrides(
    scene: &SceneDocument,
    overrides: &RuntimeProjectionOverrides,
    limits: &ProjectionLimits,
) -> Result<(), ProjectionError> {
    for prefix in &overrides.retired_prefabs {
        if !scene.components.values().any(|c| matches!(c.kind,SceneComponentKind::PrefabInstance {instance,..} if instance==*prefix)) {
            return Err(ProjectionError::RuntimePrefabTarget(*prefix));
        }
    }
    for transform in overrides.transforms.values() {
        transform.validate()?;
    }
    if overrides
        .transforms
        .len()
        .saturating_add(overrides.active.len())
        > limits.max_expanded_entities.saturating_mul(2)
    {
        return Err(ProjectionError::Budget("runtime overrides"));
    }
    Ok(())
}

fn project_static_scene_internal(
    scene: &SceneDocument,
    resources: &SceneProjectionResources,
    overrides: &RuntimeProjectionOverrides,
    limits: ProjectionLimits,
    cancelled: &dyn Fn() -> bool,
    prepared: Option<&PreparedRuntimeProjection>,
) -> Result<SceneProjection, ProjectionError> {
    check_cancel(cancelled)?;
    let mut generated_cache = BTreeMap::new();
    let mut generated_keys_owned = BTreeMap::new();
    let generated_keys = if let Some(prepared) = prepared {
        generated_cache.clone_from(&prepared.generated);
        &prepared.generated_keys
    } else {
        check_document(scene, &limits)?;
        validate_static_instances(scene)?;
        prepare_generated_document(
            None,
            scene,
            resources,
            &mut generated_cache,
            &mut generated_keys_owned,
            cancelled,
        )?;
        for (prefab_id, prefab) in &resources.prefabs {
            check_cancel(cancelled)?;
            prefab.document.validate_metadata()?;
            check_document(&prefab.document.scene, &limits)?;
            prepare_generated_document(
                Some(*prefab_id),
                &prefab.document.scene,
                resources,
                &mut generated_cache,
                &mut generated_keys_owned,
                cancelled,
            )?;
        }
        &generated_keys_owned
    };
    let mut output = SceneProjection::default();
    let mut prepared_models = BTreeMap::<AssetId, Arc<PreparedModel>>::new();
    let mut validated_prefabs = BTreeSet::new();
    let mut unique_primitives = BTreeSet::new();
    let mut name_bytes = 0usize;
    let mut prepared_draws = 0usize;
    let mut prepared_nodes = 0usize;
    let mut renderer_bindings =
        BTreeMap::<(Option<AssetId>, SceneComponentId), BTreeMap<LocalId, Option<AssetRef>>>::new();
    let mut instance_bindings = BTreeMap::<
        PrefabInstanceId,
        BTreeMap<(SceneEntityId, SceneComponentId, AssetId, LocalId), Option<AssetRef>>,
    >::new();
    // Stack references only authoritative input. No persistent ID allocation or copied author tree.
    let mut stack: Vec<_> = scene
        .roots
        .iter()
        .rev()
        .map(|id| {
            (
                scene,
                *id,
                None,
                Affine3d::IDENTITY,
                true,
                0usize,
                None::<(PrefabInstanceId, AssetId)>,
                None::<ProjectedSectionPlane>,
            )
        })
        .collect();
    while let Some((
        document,
        id,
        parent,
        parent_world,
        parent_active,
        depth,
        instance,
        inherited_plane,
    )) = stack.pop()
    {
        check_cancel(cancelled)?;
        if depth > limits.max_depth {
            return Err(ProjectionError::Budget("entity depth"));
        }
        add_count(
            output.entities.len(),
            1,
            limits.max_expanded_entities,
            "expanded entities",
        )?;
        let entity = &document.entities[&id];
        name_bytes = add_count(
            name_bytes,
            entity.name.len(),
            limits.max_name_bytes,
            "entity names",
        )?;
        let key = instance
            .map(|(instance, _)| ProjectedEntityId::Prefab {
                instance,
                entity: id,
            })
            .unwrap_or(ProjectedEntityId::Author(id));
        let world = checked_world(
            parent_world
                * author_matrix(
                    overrides
                        .transforms
                        .get(&key)
                        .unwrap_or_else(|| document.transform(id).expect("document validated")),
                ),
        )?;
        let section_plane = match entity.section_plane {
            Some(plane) => plane
                .world_plane(world)?
                .map(|plane| ProjectedSectionPlane { owner: key, plane }),
            None => inherited_plane,
        };
        let active = parent_active && overrides.active.get(&key).copied().unwrap_or(entity.active);
        output.entities.push(ProjectedEntity {
            id: key,
            parent,
            name: entity.name.clone(),
            world,
            active,
        });
        // Authored children remain under the placement root, unaffected by Definition root TRS.
        stack.extend(entity.children.iter().rev().map(|child| {
            (
                document,
                *child,
                Some(key),
                world,
                active,
                depth + 1,
                instance,
                section_plane,
            )
        }));
        for component in entity.components.iter().map(|id| &document.components[id]) {
            let component_key = instance
                .map(|(instance, _)| ProjectedComponentId::Prefab {
                    instance,
                    component: component.id,
                })
                .unwrap_or(ProjectedComponentId::Author(component.id));
            match &component.kind {
                SceneComponentKind::UiSurface(surface) if active => {
                    if output.ui_surfaces.len() >= crate::ui_surface::MAX_UI_SURFACES {
                        return Err(ProjectionError::Budget("scene UI surfaces"));
                    }
                    if surface.source.is_some() {
                        extend_world_bounds(&mut output.bounds, surface.local_bounds(), world)?;
                    }
                    output.ui_surfaces.push(ProjectedUiSurface {
                        component: component_key,
                        entity: key,
                        world,
                        section_plane,
                        surface: surface.clone(),
                    });
                }
                SceneComponentKind::GaussianRenderer { source } if active => {
                    let version = resources
                        .gaussians
                        .get(source)
                        .filter(|version| version.asset == *source)
                        .copied()
                        .ok_or(ProjectionError::Resource(*source))?;
                    output.gaussians.push(ProjectedGaussian {
                        component: component_key,
                        entity: key,
                        source: version,
                        world,
                    });
                }
                SceneComponentKind::PointLight(light) if active => {
                    if output.lights.len() + output.area_lights.len()
                        >= crate::light::MAX_PUNCTUAL_LIGHTS
                    {
                        return Err(ProjectionError::Budget("scene lights"));
                    }
                    output.lights.push(ProjectedLight {
                        id: ProjectedLightId::Author(component_key),
                        light: light.into(),
                        world,
                    });
                }
                SceneComponentKind::DirectionalLight(light) if active => {
                    if output.lights.len() + output.area_lights.len()
                        >= crate::light::MAX_PUNCTUAL_LIGHTS
                    {
                        return Err(ProjectionError::Budget("scene lights"));
                    }
                    output.lights.push(ProjectedLight {
                        id: ProjectedLightId::Author(component_key),
                        light: light.into(),
                        world,
                    });
                }
                SceneComponentKind::SpotLight(light) if active => {
                    if output.lights.len() + output.area_lights.len()
                        >= crate::light::MAX_PUNCTUAL_LIGHTS
                    {
                        return Err(ProjectionError::Budget("scene lights"));
                    }
                    output.lights.push(ProjectedLight {
                        id: ProjectedLightId::Author(component_key),
                        light: light.into(),
                        world,
                    });
                }
                SceneComponentKind::AreaLight(light) if active => {
                    if output.area_lights.len() >= crate::light::MAX_AREA_LIGHTS
                        || output.lights.len() + output.area_lights.len()
                            >= crate::light::MAX_PUNCTUAL_LIGHTS
                    {
                        return Err(ProjectionError::Budget("scene area lights"));
                    }
                    output.area_lights.push(ProjectedAreaLight {
                        component: component_key,
                        entity: key,
                        light: light.clone(),
                        world,
                    });
                }
                SceneComponentKind::Camera {
                    projection,
                    field_of_view,
                    orthographic_height,
                    near,
                    far,
                } => {
                    if output.cameras.len() >= 64 {
                        return Err(ProjectionError::Budget("scene cameras"));
                    }
                    output.cameras.push(ProjectedCamera {
                        component: component_key,
                        entity: key,
                        projection: *projection,
                        field_of_view: *field_of_view,
                        orthographic_height: *orthographic_height,
                        near: *near,
                        far: *far,
                        world,
                    });
                }
                SceneComponentKind::PrefabInstance {
                    prefab,
                    instance,
                    material_bindings,
                    ..
                } => {
                    if overrides.retired_prefabs.contains(instance) {
                        continue;
                    }
                    let prefab_resource = resources
                        .prefabs
                        .get(prefab)
                        .filter(|resource| resource.version.asset == *prefab)
                        .ok_or(ProjectionError::Resource(*prefab))?;
                    if validated_prefabs.insert(*prefab) && prepared.is_none() {
                        check_document(&prefab_resource.document.scene, &limits)?;
                        prefab_resource.document.validate_metadata()?;
                    }
                    let definition = &prefab_resource.document.scene;
                    let mut bindings = BTreeMap::new();
                    // Validate all targets, including hidden entities and slots with no draw.
                    for binding in material_bindings {
                        check_cancel(cancelled)?;
                        let target = definition
                            .components
                            .get(&binding.component)
                            .filter(|component| component.entity == binding.entity)
                            .ok_or(ProjectionError::InvalidMaterialBinding(
                                "Definition component owner",
                            ))?;
                        let owner = definition
                            .entities
                            .get(&binding.entity)
                            .filter(|entity| entity.components.contains(&target.id))
                            .ok_or(ProjectionError::InvalidMaterialBinding("Definition entity"))?;
                        if binding.prefab != *prefab
                            || !matches!(&target.kind, SceneComponentKind::MeshRenderer { model, .. } if *model == binding.model)
                        {
                            return Err(ProjectionError::InvalidMaterialBinding(
                                "Definition renderer Model",
                            ));
                        }
                        ensure_model(
                            binding.model,
                            resources,
                            &limits,
                            cancelled,
                            &mut prepared_models,
                            prepared,
                            &mut prepared_nodes,
                            &mut prepared_draws,
                        )?;
                        if !prepared_models[&binding.model]
                            .slots
                            .contains(&binding.slot)
                        {
                            return Err(ProjectionError::InvalidMaterialBinding("Model slot"));
                        }
                        bindings.insert(
                            (owner.id, target.id, binding.model, binding.slot.clone()),
                            binding.material,
                        );
                    }
                    instance_bindings.insert(*instance, bindings);
                    stack.push((
                        &prefab_resource.document.scene,
                        prefab_resource.document.root,
                        Some(key),
                        world,
                        active,
                        depth + 1,
                        Some((*instance, *prefab)),
                        section_plane,
                    ));
                }
                SceneComponentKind::MeshRenderer {
                    model,
                    cast_shadows,
                    receive_shadows,
                    material_bindings,
                } => {
                    ensure_model(
                        *model,
                        resources,
                        &limits,
                        cancelled,
                        &mut prepared_models,
                        prepared,
                        &mut prepared_nodes,
                        &mut prepared_draws,
                    )?;
                    let prepared = &prepared_models[model];
                    let binding_key = (instance.map(|(_, prefab)| prefab), component.id);
                    if let std::collections::btree_map::Entry::Vacant(entry) =
                        renderer_bindings.entry(binding_key)
                    {
                        let mut bindings = BTreeMap::new();
                        for binding in material_bindings {
                            check_cancel(cancelled)?;
                            if binding.model != *model || !prepared.slots.contains(&binding.slot) {
                                return Err(ProjectionError::InvalidMaterialBinding(
                                    "Renderer Model slot",
                                ));
                            }
                            bindings.insert(binding.slot.clone(), binding.material);
                        }
                        entry.insert(bindings);
                    }
                    output.model_nodes = add_count(
                        output.model_nodes,
                        prepared.nodes,
                        limits.max_model_nodes,
                        "expanded model nodes",
                    )?;
                    if !active {
                        continue;
                    }
                    add_count(
                        output.draws.len(),
                        prepared.draws.len(),
                        limits.max_draws,
                        "scene draws",
                    )?;
                    if output
                        .lights
                        .len()
                        .saturating_add(output.area_lights.len())
                        .saturating_add(prepared.lights.len())
                        > crate::light::MAX_PUNCTUAL_LIGHTS
                    {
                        return Err(ProjectionError::Budget("scene lights"));
                    }
                    for (node, light_id, light, local) in &prepared.lights {
                        output.lights.push(ProjectedLight {
                            id: ProjectedLightId::Model {
                                component: component_key,
                                model: prepared.version,
                                node: node.clone(),
                                light: light_id.clone(),
                            },
                            light: light.clone(),
                            world: checked_world(world * *local)?,
                        });
                    }
                    for draw in &prepared.draws {
                        check_cancel(cancelled)?;
                        let world = checked_world(world * draw.world)?;
                        let geometry = PrimitiveKey {
                            model: prepared.version,
                            primitive: draw.primitive.clone(),
                        };
                        unique_primitives.insert(GeometrySourceKey::Model(geometry.clone()));
                        extend_world_bounds(&mut output.bounds, draw.bounds, world)?;
                        output.draws.push(StaticDraw {
                            id: DrawIdentity {
                                component: component_key,
                                node: draw.node.clone(),
                                primitive: draw.primitive.clone(),
                            },
                            entity: key,
                            geometry: geometry.into(),
                            world,
                            material: resolve_material_inheritance(
                                draw.material,
                                draw.slot.as_ref().and_then(|slot| {
                                    renderer_bindings[&binding_key].get(slot).copied()
                                }),
                                instance.and_then(|(instance, _)| {
                                    draw.slot.as_ref().and_then(|slot| {
                                        instance_bindings[&instance]
                                            .get(&(id, component.id, *model, slot.clone()))
                                            .copied()
                                    })
                                }),
                            )
                            .effective,
                            section_plane,
                            cast_shadows: *cast_shadows,
                            receive_shadows: *receive_shadows,
                            skin_palette: draw.skin_palette.clone(),
                        });
                    }
                }
                SceneComponentKind::SkinnedMeshRenderer { .. } => {
                    return Err(ProjectionError::SkinnedRenderer(component_key));
                }
                _ => {
                    if !active {
                        continue;
                    }
                    if let Some(geometry) =
                        generated_keys.get(&(instance.map(|(_, prefab)| prefab), component.id))
                    {
                        check_cancel(cancelled)?;
                        let geometry = geometry.clone();
                        let generated = generated_cache
                            .get(&geometry)
                            .ok_or(ProjectionError::WorldOverflow)?
                            .clone();
                        if generated.fingerprint() != geometry.fingerprint {
                            return Err(ProjectionError::WorldOverflow);
                        }
                        let surface =
                            crate::parametric::ParametricMesh::from_component(&component.kind)
                                .map(|m| m.surface().clone())
                                .or_else(|| {
                                    crate::parametric::ParametricCurve::from_component(
                                        &component.kind,
                                    )
                                    .map(|c| c.surface().clone())
                                })
                                .ok_or(ProjectionError::WorldOverflow)?;
                        let id = DrawIdentity {
                            component: component_key,
                            node: LocalId::new("generated")?,
                            primitive: LocalId::new("surface")?,
                        };
                        match generated.as_ref() {
                            crate::parametric::GeneratedCurve::Tube(mesh) => {
                                add_count(output.draws.len(), 1, limits.max_draws, "scene draws")?;
                                extend_world_bounds(&mut output.bounds, mesh.bounds(), world)?;
                                let source = GeometrySourceKey::Generated(geometry.clone());
                                unique_primitives.insert(source.clone());
                                output.draws.push(StaticDraw {
                                    id,
                                    entity: key,
                                    geometry: source,
                                    world,
                                    material: surface.material,
                                    section_plane,
                                    cast_shadows: surface.cast_shadows,
                                    receive_shadows: surface.receive_shadows,
                                    skin_palette: None,
                                });
                            }
                            crate::parametric::GeneratedCurve::Line(line) => {
                                extend_world_bounds(&mut output.bounds, line.bounds(), world)?;
                                output.lines.push(ProjectedLine {
                                    id,
                                    entity: key,
                                    geometry: geometry.clone(),
                                    world,
                                });
                            }
                        }
                        output.generated.insert(geometry, generated);
                        if output
                            .draws
                            .iter()
                            .filter(|d| matches!(d.geometry, GeometrySourceKey::Generated(_)))
                            .count()
                            + output.lines.len()
                            > 256
                        {
                            return Err(ProjectionError::Budget("visible generated components"));
                        }
                        let bytes: u64 =
                            output.generated.values().map(|g| g.resident_bytes()).sum();
                        if bytes > 128 * 1024 * 1024 {
                            return Err(ProjectionError::Budget("generated CPU residency"));
                        }
                        let segments: usize = output
                            .lines
                            .iter()
                            .map(|l| match output.generated[&l.geometry].as_ref() {
                                crate::parametric::GeneratedCurve::Line(line) => {
                                    line.segment_count()
                                }
                                _ => 0,
                            })
                            .sum();
                        if segments > 262_144 {
                            return Err(ProjectionError::Budget("generated line segments"));
                        }
                    }
                }
            }
        }
    }
    output.unique_primitives = unique_primitives.len();
    let identities: BTreeSet<_> = output.entities.iter().map(|entity| entity.id).collect();
    if let Some(target) = overrides
        .transforms
        .keys()
        .chain(overrides.active.keys())
        .find(|target| !identities.contains(target))
    {
        return Err(ProjectionError::RuntimeTarget(*target));
    }
    // A cancelled or failed traversal never publishes partially prepared cache entries.
    if let Some(prepared) = prepared {
        check_cancel(cancelled)?;
        let mut cached = prepared
            .models
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // Keep only resources visited by this successful traversal. Dynamic retirement or
        // activation combinations cannot grow residency beyond one projection's budgets.
        *cached = prepared_models;
    }
    Ok(output)
}

/// Sample a Model node, including non-mesh ancestors, in Model-local world space.
/// The immutable Model must originate from a validated descriptor. No history or frame delta is
/// consumed, so callers can use the same exact sample time for mechanical and FX anchors.
pub fn sample_model_node_transform(
    model: &ModelAsset,
    node: &LocalId,
    animation: Option<(&crate::animation::AnimationClip, f64)>,
) -> Result<Affine3d, ProjectionError> {
    let mut locals: BTreeMap<_, _> = model
        .nodes
        .iter()
        .map(|n| (n.id.clone(), n.transform))
        .collect();
    if let Some((clip, time)) = animation {
        if !time.is_finite() || clip.tracks.iter().any(|t| !locals.contains_key(&t.node)) {
            return Err(ProjectionError::WorldOverflow);
        }
        let sampled = clip.sample(time, |id| {
            let t = locals[id];
            SceneTransform {
                translation: t.translation,
                rotation: t.rotation,
                scale: t.scale,
            }
        })?;
        for sample in sampled {
            let t = sample.transform;
            locals.insert(
                sample.node,
                Transform {
                    translation: t.translation,
                    rotation: t.rotation,
                    scale: t.scale,
                },
            );
        }
    }
    let nodes: BTreeMap<_, _> = model.nodes.iter().map(|n| (&n.id, n)).collect();
    let mut chain = Vec::new();
    let mut current = Some(node);
    let mut seen = BTreeSet::new();
    while let Some(id) = current {
        if !seen.insert(id) || chain.len() >= model.nodes.len() {
            return Err(ProjectionError::WorldOverflow);
        }
        let n = nodes.get(id).ok_or(ProjectionError::WorldOverflow)?;
        chain.push(id);
        current = n.parent.as_ref();
    }
    let mut result = Affine3d::IDENTITY;
    for id in chain.into_iter().rev() {
        let t = locals[id];
        result = checked_world(
            result
                * author_matrix(&SceneTransform {
                    translation: t.translation,
                    rotation: t.rotation,
                    scale: t.scale,
                }),
        )?;
    }
    Ok(result)
}

/// Apply one node TRS clip as a transient projection overlay. The returned projection owns no
/// author state; callers may discard it after the frame. Model hierarchy ancestors are evaluated
/// in full, so non-joint parents and rest transforms remain part of the animated result.
pub fn apply_node_animation(
    projection: &SceneProjection,
    model: &Versioned<ModelAsset>,
    clip: &crate::animation::AnimationClip,
    time: f64,
) -> Result<SceneProjection, ProjectionError> {
    apply_node_animation_filtered(projection, model, clip, time, None)
}
/// Sample exactly one renderer instance. Other instances of the same Model retain their poses.
pub fn apply_node_animation_to_instance(
    projection: &SceneProjection,
    model: &Versioned<ModelAsset>,
    clip: &crate::animation::AnimationClip,
    time: f64,
    component: ProjectedComponentId,
) -> Result<SceneProjection, ProjectionError> {
    apply_node_animation_filtered(projection, model, clip, time, Some(component))
}
fn apply_node_animation_filtered(
    projection: &SceneProjection,
    model: &Versioned<ModelAsset>,
    clip: &crate::animation::AnimationClip,
    time: f64,
    component: Option<ProjectedComponentId>,
) -> Result<SceneProjection, ProjectionError> {
    let mut rest = BTreeMap::<LocalId, Transform>::new();
    let mut nodes = BTreeMap::<LocalId, &ModelNode>::new();
    for node in &model.document.nodes {
        rest.insert(node.id.clone(), node.transform);
        nodes.insert(node.id.clone(), node);
    }
    let mut animated_world = BTreeMap::new();
    fn world(
        id: &LocalId,
        nodes: &BTreeMap<LocalId, &ModelNode>,
        locals: &BTreeMap<LocalId, Transform>,
        cache: &mut BTreeMap<LocalId, Affine3d>,
    ) -> Result<Affine3d, ProjectionError> {
        if let Some(value) = cache.get(id) {
            return Ok(*value);
        }
        let node = nodes.get(id).ok_or(ProjectionError::WorldOverflow)?;
        let parent = match &node.parent {
            Some(parent) => world(parent, nodes, locals, cache)?,
            None => Affine3d::IDENTITY,
        };
        let local = locals.get(id).ok_or(ProjectionError::WorldOverflow)?;
        let value = checked_world(
            parent
                * author_matrix(&SceneTransform {
                    translation: local.translation,
                    rotation: local.rotation,
                    scale: local.scale,
                }),
        )?;
        cache.insert(id.clone(), value);
        Ok(value)
    }
    if clip
        .tracks
        .iter()
        .any(|track| !rest.contains_key(&track.node))
    {
        return Err(ProjectionError::WorldOverflow);
    }
    let sampled = clip.sample(time, |id| {
        let transform = rest[id];
        SceneTransform {
            translation: transform.translation,
            rotation: transform.rotation,
            scale: transform.scale,
        }
    })?;
    let mut locals = rest.clone();
    for sample in sampled {
        locals.insert(
            sample.node,
            Transform {
                translation: sample.transform.translation,
                rotation: sample.transform.rotation,
                scale: sample.transform.scale,
            },
        );
    }
    for id in nodes.keys() {
        world(id, &nodes, &locals, &mut animated_world)?;
    }
    let mut result = projection.clone();
    let entity_worlds: BTreeMap<_, _> = projection
        .entities
        .iter()
        .map(|entity| (entity.id, entity.world))
        .collect();
    for draw in &mut result.draws {
        if draw.geometry.model().map(|key| key.model) != Some(model.version)
            || component.is_some_and(|id| draw.id.component != id)
        {
            continue;
        }
        let base = entity_worlds
            .get(&draw.entity)
            .ok_or(ProjectionError::WorldOverflow)?;
        let new = animated_world
            .get(&draw.id.node)
            .ok_or(ProjectionError::WorldOverflow)?;
        // Rebuild from the hosting Scene entity. Rest Model nodes may have zero scale to hide
        // geometry, so their world transform is not invertible.
        draw.world = checked_world(*base * *new)?;
        if let Some(skinning) = &model.document.skinning {
            let node = nodes
                .get(&draw.id.node)
                .ok_or(ProjectionError::WorldOverflow)?;
            draw.skin_palette = Some(skin_palette_for_worlds(&animated_world, node, skinning)?);
        }
    }
    result.bounds = projection.bounds;
    let primitive_bounds: BTreeMap<(&LocalId, &LocalId), crate::asset::Bounds> = model
        .document
        .meshes
        .iter()
        .flat_map(|mesh| {
            mesh.primitives
                .iter()
                .map(move |primitive| ((&mesh.id, &primitive.id), primitive.bounds))
        })
        .collect();
    for draw in &result.draws {
        let Some(primitive_key) = draw.geometry.model() else {
            continue;
        };
        let bounds_opt = nodes
            .get(&draw.id.node)
            .and_then(|node| node.mesh.as_ref())
            .and_then(|mesh_id| primitive_bounds.get(&(mesh_id, &primitive_key.primitive)));
        if let Some(local_bounds) = bounds_opt {
            for corner in 0..8 {
                let point = draw.world.transform_point(std::array::from_fn(|axis| {
                    if corner & (1 << axis) == 0 {
                        local_bounds.min[axis]
                    } else {
                        local_bounds.max[axis]
                    }
                }));
                let bounds = result.bounds.get_or_insert(WorldBounds {
                    min: point,
                    max: point,
                });
                for (axis, value) in point.into_iter().enumerate() {
                    bounds.min[axis] = bounds.min[axis].min(value);
                    bounds.max[axis] = bounds.max[axis].max(value);
                }
            }
        }
    }
    Ok(result)
}

fn skin_palette_for_worlds(
    worlds: &BTreeMap<LocalId, Affine3d>,
    mesh_node: &ModelNode,
    skinning: &crate::skinning::SkinnedModel,
) -> Result<Vec<[[f32; 4]; 4]>, ProjectionError> {
    let binding = skinning
        .bindings
        .first()
        .ok_or(ProjectionError::WorldOverflow)?;
    let mesh_inverse = worlds
        .get(&mesh_node.id)
        .and_then(|world| world.try_inverse())
        .ok_or(ProjectionError::WorldOverflow)?;
    binding
        .joint_nodes
        .iter()
        .zip(&binding.inverse_bind)
        .map(|(joint, inverse_bind)| {
            let joint_world = *worlds.get(joint).ok_or(ProjectionError::WorldOverflow)?;
            let inverse_bind = Affine3d::from_columns([
                [inverse_bind[0][0], inverse_bind[0][1], inverse_bind[0][2]],
                [inverse_bind[1][0], inverse_bind[1][1], inverse_bind[1][2]],
                [inverse_bind[2][0], inverse_bind[2][1], inverse_bind[2][2]],
                [inverse_bind[3][0], inverse_bind[3][1], inverse_bind[3][2]],
            ]);
            let columns = (mesh_inverse * joint_world * inverse_bind).columns();
            let matrix = std::array::from_fn(|column| {
                [
                    columns[column][0] as f32,
                    columns[column][1] as f32,
                    columns[column][2] as f32,
                    if column == 3 { 1. } else { 0. },
                ]
            });
            if matrix.iter().flatten().all(|value| value.is_finite()) {
                Ok(matrix)
            } else {
                Err(ProjectionError::WorldOverflow)
            }
        })
        .collect()
}

#[cfg(test)]
#[path = "projection_prepared_tests.rs"]
mod prepared_tests;
