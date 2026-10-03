use std::collections::{BTreeMap, BTreeSet};

use super::{MeshMaterialBinding, PrefabMaterialBinding};
use cell_id::{IdGenerator, IdGeneratorExt};
use db::AssetId;
use serde::{Deserialize, Serialize};

cell_id::define_id!(pub struct SceneEntityId("sceneentity"));
cell_id::define_id!(pub struct SceneComponentId("scenecomponent"));
cell_id::define_id!(pub struct PrefabInstanceId("prefabinstance"));

pub const SCENE_DOCUMENT_SCHEMA_VERSION: u32 = 1;
pub const SCENE_MATERIAL_BINDINGS_SCHEMA_VERSION: u32 = 2;
pub const SCENE_RUNTIME_SCHEMA_VERSION: u32 = 3;
pub const SCENE_GAUSSIAN_SCHEMA_VERSION: u32 = 5;
pub const SCENE_BEHAVIOR_SCHEMA_VERSION: u32 = 6;
pub const SCENE_REUSE_SCHEMA_VERSION: u32 = 7;
pub const SCENE_LIGHT_CAMERA_SCHEMA_VERSION: u32 = 8;
pub const SCENE_PARAMETRIC_SCHEMA_VERSION: u32 = 9;

#[derive(Clone, Debug, PartialEq)]
pub struct SceneDocument {
    pub schema_version: u32,
    pub name: String,
    pub roots: Vec<SceneEntityId>,
    pub entities: BTreeMap<SceneEntityId, SceneEntity>,
    pub components: BTreeMap<SceneComponentId, SceneComponent>,
    /// The authored Scene camera. Project and asset identity come from the containing document.
    pub main_camera: Option<SceneComponentId>,
    pub behavior: Option<super::SceneEmbeddedBehavior>,
    pub attachment: Option<super::SceneBehaviorAttachment>,
}

impl SceneDocument {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            schema_version: SCENE_DOCUMENT_SCHEMA_VERSION,
            name: name.into(),
            roots: Vec::new(),
            entities: BTreeMap::new(),
            components: BTreeMap::new(),
            main_camera: None,
            behavior: None,
            attachment: None,
        }
    }

    /// New author documents opt into the complete light/camera component format.
    /// Existing documents retain their explicit schema until the project migrates.
    pub fn new_light_camera(name: impl Into<String>) -> Self {
        let mut scene = Self::new(name);
        scene.schema_version = SCENE_LIGHT_CAMERA_SCHEMA_VERSION;
        scene
    }

    /// New versioned Mesh/Curve author documents. Existing documents are never auto-upgraded.
    pub fn new_parametric(name: impl Into<String>) -> Self {
        let mut scene = Self::new_light_camera(name);
        scene.schema_version = SCENE_PARAMETRIC_SCHEMA_VERSION;
        scene
    }

    /// The v8 units and light conversion must already be explicit before enabling generators.
    pub fn migrate_parametric(&self) -> Result<Option<Self>, SceneDocumentError> {
        self.validate()?;
        if self.schema_version >= SCENE_PARAMETRIC_SCHEMA_VERSION {
            return Ok(None);
        }
        if self.schema_version < SCENE_LIGHT_CAMERA_SCHEMA_VERSION {
            return Err(SceneDocumentError::UnsupportedSchema(self.schema_version));
        }
        let mut scene = self.clone();
        scene.schema_version = SCENE_PARAMETRIC_SCHEMA_VERSION;
        scene.validate()?;
        Ok(Some(scene))
    }

    /// Explicit upgrade preserving all IDs and the original unitless legacy Light values.
    pub fn migrate_runtime(&self) -> Result<Option<Self>, SceneDocumentError> {
        self.validate()?;
        if self.schema_version >= SCENE_RUNTIME_SCHEMA_VERSION {
            return Ok(None);
        }
        let mut upgraded = self
            .migrate_material_bindings()?
            .unwrap_or_else(|| self.clone());
        upgraded.schema_version = SCENE_RUNTIME_SCHEMA_VERSION;
        upgraded.validate()?;
        Ok(Some(upgraded))
    }

    /// Explicitly enable typed Gaussian scene instances after applying every earlier lossless
    /// Scene migration. Existing v1-v4 documents remain valid until this migration is published.
    pub fn migrate_gaussian(&self) -> Result<Option<Self>, SceneDocumentError> {
        self.validate()?;
        if self.schema_version >= SCENE_GAUSSIAN_SCHEMA_VERSION {
            return Ok(None);
        }
        let mut upgraded = self.migrate_effects()?.unwrap_or_else(|| self.clone());
        upgraded.schema_version = SCENE_GAUSSIAN_SCHEMA_VERSION;
        upgraded.validate()?;
        Ok(Some(upgraded))
    }

    /// Explicitly enable embedded author behavior after preserving all previous upgrades.
    pub fn migrate_behavior(&self) -> Result<Option<Self>, SceneDocumentError> {
        self.validate()?;
        if self.schema_version >= SCENE_BEHAVIOR_SCHEMA_VERSION {
            return Ok(None);
        }
        let mut upgraded = self.migrate_gaussian()?.unwrap_or_else(|| self.clone());
        upgraded.schema_version = SCENE_BEHAVIOR_SCHEMA_VERSION;
        upgraded.validate()?;
        Ok(Some(upgraded))
    }

    /// Explicit migration only; the Project adapter supplies one identity mapping for
    /// both saved and dirty images of the same owner.
    pub fn migrate_reuse(
        &self,
        slot: blueprint_definition::BehaviorSlotId,
    ) -> Result<Option<Self>, SceneDocumentError> {
        self.validate()?;
        if self.schema_version >= SCENE_REUSE_SCHEMA_VERSION {
            return Ok(None);
        }
        let mut upgraded = self.migrate_behavior()?.unwrap_or_else(|| self.clone());
        upgraded.schema_version = SCENE_REUSE_SCHEMA_VERSION;
        upgraded.attachment = upgraded
            .behavior
            .take()
            .map(|behavior| blueprint_definition::BehaviorAttachment::from_inline(slot, behavior));
        upgraded.validate()?;
        Ok(Some(upgraded))
    }

    pub fn create_entity<G: IdGenerator>(
        &mut self,
        ids: &mut G,
        parent: Option<SceneEntityId>,
        name: impl Into<String>,
    ) -> Result<SceneEntityId, SceneDocumentError> {
        if let Some(parent) = parent
            && !self.entities.contains_key(&parent)
        {
            return Err(SceneDocumentError::EntityNotFound(parent));
        }
        let id = ids.generate::<SceneEntityId>();
        let transform_id = ids.generate::<SceneComponentId>();
        self.entities.insert(
            id,
            SceneEntity {
                id,
                name: name.into(),
                active: true,
                parent,
                children: Vec::new(),
                components: vec![transform_id],
                prefab_source: None,
            },
        );
        self.components.insert(
            transform_id,
            SceneComponent {
                id: transform_id,
                entity: id,
                kind: SceneComponentKind::Transform(SceneTransform::default()),
            },
        );
        match parent {
            Some(parent) => self
                .entities
                .get_mut(&parent)
                .expect("parent was validated")
                .children
                .push(id),
            None => self.roots.push(id),
        }
        Ok(id)
    }

    pub fn instantiate_prefab<G: IdGenerator>(
        &mut self,
        ids: &mut G,
        parent: Option<SceneEntityId>,
        prefab: AssetId,
        name: impl Into<String>,
    ) -> Result<SceneEntityId, SceneDocumentError> {
        let entity = self.create_entity(ids, parent, name)?;
        let instance = ids.generate::<PrefabInstanceId>();
        let component = ids.generate::<SceneComponentId>();
        self.entities
            .get_mut(&entity)
            .expect("instantiated entity exists")
            .prefab_source = Some(PrefabSource {
            prefab,
            instance,
            local_key: "root".into(),
        });
        self.entities
            .get_mut(&entity)
            .expect("instantiated entity exists")
            .components
            .push(component);
        self.components.insert(
            component,
            SceneComponent {
                id: component,
                entity,
                kind: SceneComponentKind::PrefabInstance {
                    prefab,
                    instance,
                    local_to_entity: BTreeMap::from([("root".into(), entity)]),
                    overrides: Vec::new(),
                    material_bindings: Vec::new(),
                },
            },
        );
        Ok(entity)
    }

    pub fn instantiate_gaussian<G: IdGenerator>(
        &mut self,
        ids: &mut G,
        parent: Option<SceneEntityId>,
        source: AssetId,
        name: impl Into<String>,
    ) -> Result<SceneEntityId, SceneDocumentError> {
        if self.schema_version < SCENE_GAUSSIAN_SCHEMA_VERSION {
            return Err(SceneDocumentError::InvalidGaussian);
        }
        let entity = self.create_entity(ids, parent, name)?;
        self.add_component(ids, entity, SceneComponentKind::GaussianRenderer { source })?;
        Ok(entity)
    }

    pub fn delete_entity(&mut self, entity: SceneEntityId) -> bool {
        let Some(stored) = self.entities.get(&entity).cloned() else {
            return false;
        };
        if let Some(parent) = stored.parent {
            if let Some(parent) = self.entities.get_mut(&parent) {
                parent.children.retain(|child| *child != entity);
            }
        } else {
            self.roots.retain(|root| *root != entity);
        }
        let mut stack = vec![entity];
        while let Some(current) = stack.pop() {
            if let Some(removed) = self.entities.remove(&current) {
                stack.extend(removed.children);
                for component in removed.components {
                    self.components.remove(&component);
                    if self.main_camera == Some(component) {
                        self.main_camera = None;
                    }
                }
            }
        }
        true
    }

    pub fn reparent(
        &mut self,
        entity: SceneEntityId,
        parent: Option<SceneEntityId>,
        index: usize,
    ) -> Result<(), SceneDocumentError> {
        self.validate()?;
        if !self.entities.contains_key(&entity) {
            return Err(SceneDocumentError::EntityNotFound(entity));
        }
        if let Some(parent) = parent {
            if !self.entities.contains_key(&parent) {
                return Err(SceneDocumentError::EntityNotFound(parent));
            }
            if parent == entity || self.is_descendant(parent, entity) {
                return Err(SceneDocumentError::HierarchyCycle);
            }
        }
        let old_parent = self.entities[&entity].parent;
        match old_parent {
            Some(parent) => self
                .entities
                .get_mut(&parent)
                .expect("old parent exists")
                .children
                .retain(|child| *child != entity),
            None => self.roots.retain(|root| *root != entity),
        }
        self.entities
            .get_mut(&entity)
            .expect("entity was validated")
            .parent = parent;
        match parent {
            Some(parent) => {
                let children = &mut self
                    .entities
                    .get_mut(&parent)
                    .expect("new parent exists")
                    .children;
                children.insert(index.min(children.len()), entity);
            }
            None => self.roots.insert(index.min(self.roots.len()), entity),
        }
        Ok(())
    }

    pub fn reorder(
        &mut self,
        entity: SceneEntityId,
        index: usize,
    ) -> Result<(), SceneDocumentError> {
        self.validate()?;
        let parent = self
            .entities
            .get(&entity)
            .ok_or(SceneDocumentError::EntityNotFound(entity))?
            .parent;
        let siblings = match parent {
            Some(parent) => {
                &mut self
                    .entities
                    .get_mut(&parent)
                    .expect("parent exists")
                    .children
            }
            None => &mut self.roots,
        };
        let current = siblings
            .iter()
            .position(|candidate| *candidate == entity)
            .ok_or(SceneDocumentError::InvalidHierarchy)?;
        let entity = siblings.remove(current);
        siblings.insert(index.min(siblings.len()), entity);
        Ok(())
    }

    pub fn add_component<G: IdGenerator>(
        &mut self,
        ids: &mut G,
        entity: SceneEntityId,
        kind: SceneComponentKind,
    ) -> Result<SceneComponentId, SceneDocumentError> {
        if !self.entities.contains_key(&entity) {
            return Err(SceneDocumentError::EntityNotFound(entity));
        }
        if matches!(kind, SceneComponentKind::Transform(_))
            && self.transform_component(entity).is_some()
        {
            return Err(SceneDocumentError::DuplicateTransform(entity));
        }
        let id = ids.generate::<SceneComponentId>();
        self.components
            .insert(id, SceneComponent { id, entity, kind });
        self.entities
            .get_mut(&entity)
            .expect("entity was validated")
            .components
            .push(id);
        Ok(id)
    }

    pub fn remove_component(&mut self, component: SceneComponentId) -> bool {
        if self.validate().is_err() {
            return false;
        }
        let Some(stored) = self.components.get(&component) else {
            return false;
        };
        if matches!(stored.kind, SceneComponentKind::Transform(_)) {
            return false;
        }
        let entity = stored.entity;
        self.components.remove(&component);
        if self.main_camera == Some(component) {
            self.main_camera = None;
        }
        self.entities
            .get_mut(&entity)
            .expect("component owner exists")
            .components
            .retain(|candidate| *candidate != component);
        true
    }

    pub fn transform(&self, entity: SceneEntityId) -> Option<&SceneTransform> {
        let component = self.transform_component(entity)?;
        match &self.components.get(&component)?.kind {
            SceneComponentKind::Transform(transform) => Some(transform),
            _ => None,
        }
    }

    pub fn set_transform(
        &mut self,
        entity: SceneEntityId,
        transform: SceneTransform,
    ) -> Result<(), SceneDocumentError> {
        transform.validate()?;
        let component = self
            .transform_component(entity)
            .ok_or(SceneDocumentError::MissingTransform(entity))?;
        self.components
            .get_mut(&component)
            .expect("transform component exists")
            .kind = SceneComponentKind::Transform(transform);
        Ok(())
    }

    pub fn entity(&self, id: SceneEntityId) -> Option<&SceneEntity> {
        self.entities.get(&id)
    }

    pub fn component(&self, id: SceneComponentId) -> Option<&SceneComponent> {
        self.components.get(&id)
    }

    pub fn component_mut(&mut self, id: SceneComponentId) -> Option<&mut SceneComponent> {
        self.components.get_mut(&id)
    }

    pub fn set_main_camera(
        &mut self,
        camera: Option<SceneComponentId>,
    ) -> Result<(), SceneDocumentError> {
        if self.schema_version < SCENE_LIGHT_CAMERA_SCHEMA_VERSION
            || camera.is_some_and(|id| {
                !self.components.get(&id).is_some_and(|component| {
                    matches!(component.kind, SceneComponentKind::Camera { .. })
                })
            })
        {
            return Err(SceneDocumentError::InvalidMainCamera);
        }
        self.main_camera = camera;
        Ok(())
    }

    pub fn validate(&self) -> Result<(), SceneDocumentError> {
        self.validate_inner(true)
    }

    /// Checks hierarchy, identity, author parameters and allocation estimates. A consumer must
    /// additionally obtain exact validated derived geometry before rendering or publishing.
    pub fn validate_metadata(&self) -> Result<(), SceneDocumentError> {
        self.validate_inner(false)
    }

    fn validate_inner(&self, verify_geometry: bool) -> Result<(), SceneDocumentError> {
        if !matches!(self.schema_version, 1..=SCENE_PARAMETRIC_SCHEMA_VERSION) {
            return Err(SceneDocumentError::UnsupportedSchema(self.schema_version));
        }
        self.validate_material_bindings()?;
        self.validate_effects()?;
        self.validate_behavior()?;
        let mut seen = BTreeSet::new();
        let mut components_seen = BTreeSet::new();
        let mut area_lights = 0usize;
        let mut generated_components = 0usize;
        let mut generated_bytes = 0u64;
        let mut line_segments = 0usize;
        let mut curve_point_ids = BTreeSet::new();
        let mut generated_summaries = BTreeMap::new();
        let mut stack: Vec<_> = self.roots.iter().map(|id| (*id, None)).collect();
        while let Some((entity, expected_parent)) = stack.pop() {
            if !seen.insert(entity) {
                return Err(SceneDocumentError::HierarchyCycle);
            }
            let stored = self
                .entities
                .get(&entity)
                .ok_or(SceneDocumentError::EntityNotFound(entity))?;
            if stored.id != entity || stored.parent != expected_parent {
                return Err(SceneDocumentError::InvalidHierarchy);
            }
            stack.extend(stored.children.iter().map(|id| (*id, Some(entity))));
            let mut transforms = 0;
            for component_id in &stored.components {
                let component = self
                    .components
                    .get(component_id)
                    .ok_or(SceneDocumentError::ComponentNotFound(*component_id))?;
                if component.id != *component_id
                    || component.entity != entity
                    || !components_seen.insert(*component_id)
                {
                    return Err(SceneDocumentError::InvalidComponentOwner(component.id));
                }
                if let Some(fingerprint) =
                    crate::parametric::component_fingerprint(&component.kind)?
                {
                    if self.schema_version < SCENE_PARAMETRIC_SCHEMA_VERSION {
                        return Err(SceneDocumentError::UnsupportedSchema(self.schema_version));
                    }
                    generated_components += 1;
                    let (_, segments) = if let Some(summary) = generated_summaries.get(&fingerprint)
                    {
                        *summary
                    } else {
                        let (bytes, segments) = if verify_geometry {
                            let generated = crate::parametric::generate_component(&component.kind)?
                                .ok_or(crate::parametric::ParametricError::Invalid(
                                    "generated component",
                                ))?;
                            (
                                generated.resident_bytes(),
                                match &generated {
                                    crate::parametric::GeneratedCurve::Line(line) => {
                                        line.points().len() - usize::from(!line.closed())
                                    }
                                    crate::parametric::GeneratedCurve::Tube(_) => 0,
                                },
                            )
                        } else {
                            let estimate = crate::parametric::component_estimate(&component.kind)?
                                .ok_or(crate::parametric::ParametricError::Invalid(
                                    "generated component",
                                ))?;
                            (estimate.resident_bytes, estimate.line_segments)
                        };
                        generated_bytes = generated_bytes
                            .checked_add(bytes)
                            .ok_or(crate::parametric::ParametricError::Budget)?;
                        generated_summaries.insert(fingerprint, (bytes, segments));
                        (bytes, segments)
                    };
                    line_segments += segments;
                    if generated_components > 256
                        || generated_bytes > 128 * 1024 * 1024
                        || line_segments > 262_144
                    {
                        return Err(crate::parametric::ParametricError::Budget.into());
                    }
                    if let Some(curve) =
                        crate::parametric::ParametricCurve::from_component(&component.kind)
                    {
                        for id in curve.point_ids() {
                            if !curve_point_ids.insert(id) {
                                return Err(
                                    crate::parametric::ParametricError::PointIdentity.into()
                                );
                            }
                        }
                    }
                }
                if let SceneComponentKind::PunctualLight { light } = &component.kind {
                    if self.schema_version < SCENE_RUNTIME_SCHEMA_VERSION
                        || (self.schema_version < SCENE_LIGHT_CAMERA_SCHEMA_VERSION
                            && matches!(light, crate::light::PunctualLight::Spot { .. }))
                        || light.validate().is_err()
                    {
                        return Err(SceneDocumentError::InvalidLight);
                    }
                }
                if self.schema_version < SCENE_LIGHT_CAMERA_SCHEMA_VERSION {
                    if matches!(
                        component.kind,
                        SceneComponentKind::PointLight(_)
                            | SceneComponentKind::DirectionalLight(_)
                            | SceneComponentKind::SpotLight(_)
                            | SceneComponentKind::AreaLight(_)
                    ) {
                        return Err(SceneDocumentError::InvalidLight);
                    }
                    if matches!(component.kind, SceneComponentKind::Camera { orthographic_height, .. }
                        if orthographic_height != default_orthographic_height())
                    {
                        return Err(SceneDocumentError::InvalidCamera);
                    }
                } else {
                    if matches!(component.kind, SceneComponentKind::Light { .. }) {
                        return Err(SceneDocumentError::InvalidLight);
                    }
                    let light_valid = match &component.kind {
                        SceneComponentKind::PointLight(light) => Some(light.validate()),
                        SceneComponentKind::DirectionalLight(light) => Some(light.validate()),
                        SceneComponentKind::SpotLight(light) => Some(light.validate()),
                        SceneComponentKind::AreaLight(light) => Some(light.validate()),
                        _ => None,
                    };
                    if light_valid.is_some_and(|result| result.is_err()) {
                        return Err(SceneDocumentError::InvalidLight);
                    }
                    if matches!(component.kind, SceneComponentKind::AreaLight(_)) {
                        area_lights += 1;
                        if area_lights > crate::light::MAX_AREA_LIGHTS {
                            return Err(SceneDocumentError::InvalidLight);
                        }
                    }
                    if let Some(camera) = SceneCamera::from_component(&component.kind) {
                        camera.validate()?;
                    }
                }
                if matches!(component.kind, SceneComponentKind::GaussianRenderer { .. })
                    && self.schema_version < SCENE_GAUSSIAN_SCHEMA_VERSION
                {
                    return Err(SceneDocumentError::InvalidGaussian);
                }
                if matches!(component.kind, SceneComponentKind::Transform(_)) {
                    transforms += 1;
                }
            }
            if transforms > 1 {
                return Err(SceneDocumentError::DuplicateTransform(entity));
            }
            self.transform(entity)
                .ok_or(SceneDocumentError::MissingTransform(entity))?
                .validate()?;
        }
        if seen.len() != self.entities.len() {
            return Err(SceneDocumentError::InvalidHierarchy);
        }
        if let Some(id) = self
            .components
            .keys()
            .find(|id| !components_seen.contains(id))
        {
            return Err(SceneDocumentError::InvalidComponentOwner(*id));
        }
        if let Some(main) = self.main_camera {
            if self.schema_version < SCENE_LIGHT_CAMERA_SCHEMA_VERSION
                || !self.components.get(&main).is_some_and(|component| {
                    matches!(component.kind, SceneComponentKind::Camera { .. })
                })
            {
                return Err(SceneDocumentError::InvalidMainCamera);
            }
        }
        Ok(())
    }

    fn transform_component(&self, entity: SceneEntityId) -> Option<SceneComponentId> {
        self.entities
            .get(&entity)?
            .components
            .iter()
            .find_map(|id| {
                self.components
                    .get(id)
                    .is_some_and(|component| {
                        matches!(component.kind, SceneComponentKind::Transform(_))
                    })
                    .then_some(*id)
            })
    }

    fn is_descendant(&self, candidate: SceneEntityId, ancestor: SceneEntityId) -> bool {
        let mut current = Some(candidate);
        let mut seen = BTreeSet::new();
        while let Some(entity) = current {
            if !seen.insert(entity) {
                return true;
            }
            if entity == ancestor {
                return true;
            }
            current = self.entities.get(&entity).and_then(|entity| entity.parent);
        }
        false
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SceneEntity {
    pub id: SceneEntityId,
    pub name: String,
    pub active: bool,
    pub parent: Option<SceneEntityId>,
    pub children: Vec<SceneEntityId>,
    pub components: Vec<SceneComponentId>,
    pub prefab_source: Option<PrefabSource>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SceneComponent {
    pub id: SceneComponentId,
    pub entity: SceneEntityId,
    pub kind: SceneComponentKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "component")]
pub enum SceneComponentKind {
    Transform(SceneTransform),
    Effect(super::EffectComponent),
    PlaneMesh(crate::parametric::PlaneMesh),
    CubeMesh(crate::parametric::CubeMesh),
    CircleMesh(crate::parametric::CircleMesh),
    UvSphereMesh(crate::parametric::UvSphereMesh),
    CylinderMesh(crate::parametric::CylinderMesh),
    ConeMesh(crate::parametric::ConeMesh),
    TorusMesh(crate::parametric::TorusMesh),
    GridMesh(crate::parametric::GridMesh),
    BezierCurve(crate::parametric::BezierCurve),
    NurbsCurve(crate::parametric::NurbsCurve),
    MeshRenderer {
        model: AssetId,
        materials: Vec<AssetId>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        material_bindings: Vec<MeshMaterialBinding>,
        cast_shadows: bool,
        receive_shadows: bool,
    },
    SkinnedMeshRenderer {
        model: AssetId,
        materials: Vec<AssetId>,
        skin: Option<String>,
    },
    GaussianRenderer {
        source: AssetId,
    },
    Animator {
        controller: Option<AssetId>,
        clips: Vec<AssetId>,
        autoplay: bool,
        speed: f64,
    },
    Camera {
        projection: CameraProjection,
        field_of_view: f64,
        #[serde(
            default = "default_orthographic_height",
            skip_serializing_if = "is_default_orthographic_height"
        )]
        orthographic_height: f64,
        near: f64,
        far: f64,
    },
    PointLight(crate::light::PointLight),
    DirectionalLight(crate::light::DirectionalLight),
    SpotLight(crate::light::SpotLight),
    AreaLight(crate::light::AreaLight),
    PunctualLight {
        light: crate::light::PunctualLight,
    },
    Light {
        kind: LightKind,
        color: [f64; 3],
        intensity: f64,
        range: f64,
    },
    PrefabInstance {
        prefab: AssetId,
        instance: PrefabInstanceId,
        local_to_entity: BTreeMap<String, SceneEntityId>,
        overrides: Vec<PrefabOverride>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        material_bindings: Vec<PrefabMaterialBinding>,
    },
    Custom {
        type_name: String,
        properties: BTreeMap<String, SceneValue>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneTransform {
    pub translation: [f64; 3],
    pub rotation: [f64; 4],
    pub scale: [f64; 3],
}

impl Default for SceneTransform {
    fn default() -> Self {
        Self {
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
        }
    }
}

impl SceneTransform {
    pub fn validate(&self) -> Result<(), SceneDocumentError> {
        if self
            .translation
            .iter()
            .chain(&self.rotation)
            .chain(&self.scale)
            .any(|value| !value.is_finite())
            || self.scale.contains(&0.0)
        {
            return Err(SceneDocumentError::InvalidTransform);
        }
        let length = self.rotation.iter().map(|value| value * value).sum::<f64>();
        if (length - 1.0).abs() > 1.0e-6 {
            return Err(SceneDocumentError::InvalidTransform);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrefabSource {
    pub prefab: AssetId,
    pub instance: PrefabInstanceId,
    pub local_key: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrefabOverride {
    pub local_key: String,
    pub property_path: String,
    pub value: SceneValue,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraProjection {
    Perspective,
    Orthographic,
}

/// Complete author optics; FOV is the vertical full angle in degrees.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneCamera {
    pub projection: CameraProjection,
    pub field_of_view: f64,
    pub orthographic_height: f64,
    pub near: f64,
    pub far: f64,
}

impl SceneCamera {
    pub const fn perspective_default() -> Self {
        Self {
            projection: CameraProjection::Perspective,
            field_of_view: 60.0,
            orthographic_height: 10.0,
            near: 0.1,
            far: 1000.0,
        }
    }

    pub fn validate(&self) -> Result<(), SceneDocumentError> {
        if self.field_of_view.is_finite()
            && (1.0..=179.0).contains(&self.field_of_view)
            && self.orthographic_height.is_finite()
            && self.orthographic_height > 0.0
            && self.near.is_finite()
            && self.far.is_finite()
            && 0.0 < self.near
            && self.near < self.far
        {
            Ok(())
        } else {
            Err(SceneDocumentError::InvalidCamera)
        }
    }

    pub fn from_component(kind: &SceneComponentKind) -> Option<Self> {
        let SceneComponentKind::Camera {
            projection,
            field_of_view,
            orthographic_height,
            near,
            far,
        } = kind
        else {
            return None;
        };
        Some(Self {
            projection: *projection,
            field_of_view: *field_of_view,
            orthographic_height: *orthographic_height,
            near: *near,
            far: *far,
        })
    }

    pub fn into_component(self) -> SceneComponentKind {
        SceneComponentKind::Camera {
            projection: self.projection,
            field_of_view: self.field_of_view,
            orthographic_height: self.orthographic_height,
            near: self.near,
            far: self.far,
        }
    }
}

pub const fn default_orthographic_height() -> f64 {
    10.0
}

fn is_default_orthographic_height(value: &f64) -> bool {
    *value == default_orthographic_height()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LightKind {
    Directional,
    Point,
    Spot,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum SceneValue {
    Null,
    Bool(bool),
    Integer(i64),
    Number(f64),
    Text(String),
    Vector(Vec<f64>),
    Asset(AssetId),
    Entity(SceneEntityId),
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum SceneDocumentError {
    #[error(transparent)]
    Parametric(#[from] crate::parametric::ParametricError),
    #[error("invalid embedded behavior: {0}")]
    InvalidBehavior(String),
    #[error("Gaussian renderer requires Scene v5")]
    InvalidGaussian,
    #[error("invalid effect binding or unsupported Scene effect schema")]
    InvalidEffect,
    #[error("physical light requires Scene v3 and valid finite parameters")]
    InvalidLight,
    #[error("Camera requires valid finite optical parameters")]
    InvalidCamera,
    #[error("Scene main camera must refer to one of its Camera components")]
    InvalidMainCamera,
    #[error("unsupported Scene schema {0}")]
    UnsupportedSchema(u32),
    #[error("Scene entity not found: {0}")]
    EntityNotFound(SceneEntityId),
    #[error("Scene component not found: {0}")]
    ComponentNotFound(SceneComponentId),
    #[error("Scene hierarchy contains a cycle")]
    HierarchyCycle,
    #[error("Scene hierarchy is inconsistent")]
    InvalidHierarchy,
    #[error("Scene component has an invalid owner: {0}")]
    InvalidComponentOwner(SceneComponentId),
    #[error("Scene entity already has a Transform: {0}")]
    DuplicateTransform(SceneEntityId),
    #[error("Scene entity is missing a Transform: {0}")]
    MissingTransform(SceneEntityId),
    #[error("Scene Transform is invalid")]
    InvalidTransform,
    #[error("invalid stable material binding: {0}")]
    InvalidMaterialBinding(&'static str),
    #[error("legacy material overrides require an explicit identity mapping")]
    LegacyMaterialMigration,
}

#[cfg(test)]
mod tests {
    use cell_id::SequenceIdGenerator;

    use super::*;

    #[test]
    fn hierarchy_components_and_prefab_ids_are_stable() {
        let mut ids = SequenceIdGenerator::default();
        let prefab = ids.generate::<AssetId>();
        let mut scene = SceneDocument::new("Test");
        let root = scene.create_entity(&mut ids, None, "Root").unwrap();
        let child = scene.create_entity(&mut ids, Some(root), "Child").unwrap();
        let instance = scene
            .instantiate_prefab(&mut ids, None, prefab, "Robot")
            .unwrap();
        scene.reparent(child, Some(instance), 0).unwrap();
        assert_eq!(scene.entity(child).unwrap().id, child);
        assert!(scene.entity(instance).unwrap().prefab_source.is_some());
        scene.validate().unwrap();
        let bytes = serde_json::to_vec(&scene).unwrap();
        assert_eq!(
            serde_json::from_slice::<SceneDocument>(&bytes).unwrap(),
            scene
        );
    }

    #[test]
    fn invalid_cycles_and_non_normalized_rotations_are_rejected() {
        let mut ids = SequenceIdGenerator::default();
        let mut scene = SceneDocument::new("Test");
        let root = scene.create_entity(&mut ids, None, "Root").unwrap();
        let child = scene.create_entity(&mut ids, Some(root), "Child").unwrap();
        assert_eq!(
            scene.reparent(root, Some(child), 0),
            Err(SceneDocumentError::HierarchyCycle)
        );
        assert_eq!(
            scene.set_transform(
                child,
                SceneTransform {
                    rotation: [0.0, 0.0, 0.0, 2.0],
                    ..SceneTransform::default()
                }
            ),
            Err(SceneDocumentError::InvalidTransform)
        );
    }

    #[test]
    fn gaussian_instances_require_v5_and_migrate_without_changing_existing_identity() {
        let mut ids = SequenceIdGenerator::default();
        let source = ids.generate::<AssetId>();
        let legacy = SceneDocument::new("Legacy");
        let mut migrated = legacy.migrate_gaussian().unwrap().unwrap();
        assert_eq!(migrated.schema_version, SCENE_GAUSSIAN_SCHEMA_VERSION);
        let entity = migrated
            .instantiate_gaussian(&mut ids, None, source, "Scan")
            .unwrap();
        let gaussian = migrated.entities[&entity]
            .components
            .iter()
            .filter_map(|id| match migrated.components[id].kind {
                SceneComponentKind::GaussianRenderer { source } => Some(source),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(gaussian, [source]);
        assert_eq!(migrated.entities[&entity].components.len(), 2);
        let bytes = serde_json::to_vec(&migrated).unwrap();
        assert_eq!(
            serde_json::from_slice::<SceneDocument>(&bytes).unwrap(),
            migrated
        );
        assert!(migrated.migrate_gaussian().unwrap().is_none());

        let mut invalid = migrated;
        invalid.schema_version = 4;
        assert_eq!(invalid.validate(), Err(SceneDocumentError::InvalidGaussian));
    }

    #[test]
    fn versioned_light_and_camera_roundtrip_and_main_camera_lifecycle() {
        let mut ids = SequenceIdGenerator::default();
        let mut scene = SceneDocument::new_light_camera("Lighting");
        let lamp = scene.create_entity(&mut ids, None, "Area").unwrap();
        scene
            .add_component(
                &mut ids,
                lamp,
                SceneComponentKind::AreaLight(crate::light::AreaLight {
                    color_linear: [1.0; 3],
                    luminous_flux_lm: 500.0,
                    width_meters: 2.0,
                    height_meters: 1.0,
                }),
            )
            .unwrap();
        let camera_entity = scene.create_entity(&mut ids, None, "Camera").unwrap();
        let camera = scene
            .add_component(
                &mut ids,
                camera_entity,
                SceneCamera::perspective_default().into_component(),
            )
            .unwrap();
        scene.set_main_camera(Some(camera)).unwrap();
        scene.validate().unwrap();
        let bytes = serde_json::to_vec(&scene).unwrap();
        assert_eq!(
            serde_json::from_slice::<SceneDocument>(&bytes).unwrap(),
            scene
        );

        let before = scene.clone();
        assert!(scene.delete_entity(camera_entity));
        assert_eq!(scene.main_camera, None);
        scene.validate().unwrap();
        assert_eq!(before.main_camera, Some(camera));
        assert!(scene.set_main_camera(Some(camera)).is_err());
        assert!(scene.remove_component(before.entities[&lamp].components[1]));
        scene.validate().unwrap();
    }

    #[test]
    fn spot_angles_area_size_and_camera_clipping_reject_invalid_author_data() {
        let mut ids = SequenceIdGenerator::default();
        let mut scene = SceneDocument::new_light_camera("Invalid");
        let entity = scene.create_entity(&mut ids, None, "Light").unwrap();
        let spot = scene
            .add_component(
                &mut ids,
                entity,
                SceneComponentKind::SpotLight(crate::light::SpotLight {
                    color_linear: [1.0; 3],
                    intensity_candela: 1000.0,
                    range_meters: Some(20.0),
                    inner_cone_angle_rad: 0.0,
                    outer_cone_angle_rad: std::f64::consts::FRAC_PI_2,
                }),
            )
            .unwrap();
        scene.validate().unwrap();
        if let SceneComponentKind::SpotLight(light) =
            &mut scene.components.get_mut(&spot).unwrap().kind
        {
            light.inner_cone_angle_rad = light.outer_cone_angle_rad;
        }
        assert_eq!(scene.validate(), Err(SceneDocumentError::InvalidLight));
        if let SceneComponentKind::SpotLight(light) =
            &mut scene.components.get_mut(&spot).unwrap().kind
        {
            light.inner_cone_angle_rad = 0.0;
        }
        let camera = scene
            .add_component(
                &mut ids,
                entity,
                SceneCamera::perspective_default().into_component(),
            )
            .unwrap();
        if let SceneComponentKind::Camera { near, far, .. } =
            &mut scene.components.get_mut(&camera).unwrap().kind
        {
            *near = *far;
        }
        assert_eq!(scene.validate(), Err(SceneDocumentError::InvalidCamera));
        if let SceneComponentKind::Camera { near, .. } =
            &mut scene.components.get_mut(&camera).unwrap().kind
        {
            *near = 0.1;
        }
        let area = scene
            .add_component(
                &mut ids,
                entity,
                SceneComponentKind::AreaLight(crate::light::AreaLight {
                    color_linear: [1.0; 3],
                    luminous_flux_lm: 500.0,
                    width_meters: 0.0,
                    height_meters: 1.0,
                }),
            )
            .unwrap();
        assert_eq!(scene.validate(), Err(SceneDocumentError::InvalidLight));
        scene.components.remove(&area);
        scene
            .entities
            .get_mut(&entity)
            .unwrap()
            .components
            .retain(|id| *id != area);
        scene.validate().unwrap();
    }
}
