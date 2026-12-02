use std::collections::{BTreeMap, BTreeSet};

use super::{MeshMaterialBinding, PrefabMaterialBinding, SceneSectionPlane};
use cell_id::{IdGenerator, IdGeneratorExt};
use db::AssetId;
use serde::{Deserialize, Serialize};

cell_id::define_id!(pub struct SceneEntityId("sceneentity"));
cell_id::define_id!(pub struct SceneComponentId("scenecomponent"));
cell_id::define_id!(pub struct PrefabInstanceId("prefabinstance"));

pub const SCENE_DOCUMENT_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq)]
pub struct SceneDocument {
    pub schema_id: String,
    pub schema_version: u32,
    pub name: String,
    pub roots: Vec<SceneEntityId>,
    pub entities: BTreeMap<SceneEntityId, SceneEntity>,
    pub components: BTreeMap<SceneComponentId, SceneComponent>,
    /// The authored Scene camera. Project and asset identity come from the containing document.
    pub main_camera: Option<SceneComponentId>,
    /// The explicitly selected listener; absent means the frozen runtime camera.
    pub main_audio_listener: Option<SceneComponentId>,
    pub attachment: Option<super::SceneBehaviorAttachment>,
}

impl SceneDocument {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            schema_id: "cell.scene".into(),
            schema_version: SCENE_DOCUMENT_SCHEMA_VERSION,
            name: name.into(),
            roots: Vec::new(),
            entities: BTreeMap::new(),
            components: BTreeMap::new(),
            main_camera: None,
            main_audio_listener: None,
            attachment: None,
        }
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
                section_plane: None,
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
                    if self.main_audio_listener == Some(component) {
                        self.main_audio_listener = None;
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
        let existing = &self.entities[&entity].components;
        for id in existing {
            if !self.components.contains_key(id) {
                return Err(SceneDocumentError::ComponentNotFound(*id));
            }
        }
        let has_camera = existing
            .iter()
            .any(|id| matches!(self.components[id].kind, SceneComponentKind::Camera { .. }));
        if matches!(kind, SceneComponentKind::AudioListener(_))
            && existing.iter().any(|id| {
                matches!(
                    self.components[id].kind,
                    SceneComponentKind::AudioListener(_)
                )
            })
        {
            return Err(SceneDocumentError::DuplicateAudioListener(entity));
        }
        if let SceneComponentKind::AudioSource(source) = &kind {
            source.validate()?;
        }
        if let SceneComponentKind::UiSurface(surface) = &kind {
            surface.validate()?;
        }
        let has_controller = existing.iter().any(|id| {
            crate::camera_controller::CameraControllerConfig::from_component(
                &self.components[id].kind,
            )
            .is_some()
        });
        if let Some(camera) = SceneCamera::from_component(&kind) {
            if has_camera {
                return Err(SceneDocumentError::DuplicateCamera(entity));
            }
            camera.validate()?;
        }
        if let Some(controller) =
            crate::camera_controller::CameraControllerConfig::from_component(&kind)
        {
            if has_controller {
                return Err(SceneDocumentError::DuplicateCameraController(entity));
            }
            if !has_camera {
                return Err(SceneDocumentError::CameraControllerRequiresCamera(entity));
            }
            controller.validate()?;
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
        let mut removed = BTreeSet::from([component]);
        if matches!(stored.kind, SceneComponentKind::Camera { .. }) {
            for id in &self.entities[&entity].components {
                if crate::camera_controller::CameraControllerConfig::from_component(
                    &self.components[id].kind,
                )
                .is_some()
                {
                    removed.insert(*id);
                }
            }
        }
        for id in &removed {
            self.components.remove(id);
        }
        if self.main_camera.is_some_and(|id| removed.contains(&id)) {
            self.main_camera = None;
        }
        if self
            .main_audio_listener
            .is_some_and(|id| removed.contains(&id))
        {
            self.main_audio_listener = None;
        }
        self.entities
            .get_mut(&entity)
            .expect("component owner exists")
            .components
            .retain(|id| !removed.contains(id));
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
        if camera.is_some_and(|id| {
            !self.components.get(&id).is_some_and(|component| {
                matches!(component.kind, SceneComponentKind::Camera { .. })
            })
        }) {
            return Err(SceneDocumentError::InvalidMainCamera);
        }
        self.main_camera = camera;
        Ok(())
    }

    pub fn set_main_audio_listener(
        &mut self,
        listener: Option<SceneComponentId>,
    ) -> Result<(), SceneDocumentError> {
        if listener.is_some_and(|id| {
            !self.components.get(&id).is_some_and(|component| {
                matches!(component.kind, SceneComponentKind::AudioListener(_))
            })
        }) {
            return Err(SceneDocumentError::InvalidMainAudioListener);
        }
        self.main_audio_listener = listener;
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
        if self.schema_id != "cell.scene" {
            return Err(SceneDocumentError::UnsupportedFormat);
        }
        if self.schema_version != SCENE_DOCUMENT_SCHEMA_VERSION {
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
            if let Some(plane) = stored.section_plane {
                plane.validate()?;
            }
            stack.extend(stored.children.iter().map(|id| (*id, Some(entity))));
            let mut transforms = 0;
            let mut audio_listeners = 0;
            let mut cameras = 0;
            let mut controllers = 0;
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
                let light_valid = match &component.kind {
                    SceneComponentKind::PointLight(light) => Some(light.validate()),
                    SceneComponentKind::DirectionalLight(light) => Some(light.validate()),
                    SceneComponentKind::SpotLight(light) => Some(light.validate()),
                    SceneComponentKind::AreaLight(light) => Some(light.validate()),
                    _ => None,
                };
                match &component.kind {
                    SceneComponentKind::AudioSource(source) => source.validate()?,
                    SceneComponentKind::UiSurface(surface) => surface.validate()?,
                    SceneComponentKind::AudioListener(_) => audio_listeners += 1,
                    _ => {}
                }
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
                    cameras += 1;
                    camera.validate()?;
                }
                if let Some(controller) =
                    crate::camera_controller::CameraControllerConfig::from_component(
                        &component.kind,
                    )
                {
                    controllers += 1;
                    controller.validate()?;
                }
                if matches!(component.kind, SceneComponentKind::Transform(_)) {
                    transforms += 1;
                }
            }
            if cameras > 1 {
                return Err(SceneDocumentError::DuplicateCamera(entity));
            }
            if audio_listeners > 1 {
                return Err(SceneDocumentError::DuplicateAudioListener(entity));
            }
            if controllers > 1 {
                return Err(SceneDocumentError::DuplicateCameraController(entity));
            }
            if controllers != 0 && cameras == 0 {
                return Err(SceneDocumentError::CameraControllerRequiresCamera(entity));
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
        if self.main_audio_listener.is_some_and(|id| {
            !self
                .components
                .get(&id)
                .is_some_and(|c| matches!(c.kind, SceneComponentKind::AudioListener(_)))
        }) {
            return Err(SceneDocumentError::InvalidMainAudioListener);
        }
        if let Some(main) = self.main_camera
            && !self.components.get(&main).is_some_and(|component| {
                matches!(component.kind, SceneComponentKind::Camera { .. })
            })
        {
            return Err(SceneDocumentError::InvalidMainCamera);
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
#[serde(deny_unknown_fields)]
pub struct SceneEntity {
    pub id: SceneEntityId,
    pub name: String,
    pub active: bool,
    pub parent: Option<SceneEntityId>,
    pub children: Vec<SceneEntityId>,
    pub components: Vec<SceneComponentId>,
    pub prefab_source: Option<PrefabSource>,
    /// Closest explicit ancestor setting scopes clipping to this entity subtree.
    /// None inherits; disabled explicitly stops inheritance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section_plane: Option<SceneSectionPlane>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneComponent {
    pub id: SceneComponentId,
    pub entity: SceneEntityId,
    pub kind: SceneComponentKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "component", deny_unknown_fields)]
pub enum SceneComponentKind {
    Transform(SceneTransform),
    UiSurface(crate::ui_surface::UiSurface),
    AudioSource(crate::audio::AudioSource),
    AudioListener(crate::audio::AudioListener),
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
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        material_bindings: Vec<MeshMaterialBinding>,
        cast_shadows: bool,
        receive_shadows: bool,
    },
    SkinnedMeshRenderer {
        model: AssetId,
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
    OrbitCameraController(crate::camera_controller::OrbitCameraController),
    PlanarMoveCameraController(crate::camera_controller::PlanarMoveCameraController),
    FlyCameraController(crate::camera_controller::FlyCameraController),
    PointLight(crate::light::PointLight),
    DirectionalLight(crate::light::DirectionalLight),
    SpotLight(crate::light::SpotLight),
    AreaLight(crate::light::AreaLight),
    PrefabInstance {
        prefab: AssetId,
        instance: PrefabInstanceId,
        local_to_entity: BTreeMap<String, SceneEntityId>,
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
    #[error("invalid effect binding")]
    InvalidEffect,
    #[error("physical light requires valid finite parameters")]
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
    #[error("Scene section plane requires finite offset and a unit normal")]
    InvalidSectionPlane,
    #[error("invalid stable material binding: {0}")]
    InvalidMaterialBinding(&'static str),
    #[error("unsupported Scene format identity")]
    UnsupportedFormat,
    #[error("Scene entity has multiple Camera components: {0}")]
    DuplicateCamera(SceneEntityId),
    #[error("Scene entity has multiple camera controllers: {0}")]
    DuplicateCameraController(SceneEntityId),
    #[error("camera controller requires a Camera on the same entity: {0}")]
    CameraControllerRequiresCamera(SceneEntityId),
    #[error("invalid camera controller parameter: {0}")]
    InvalidCameraController(&'static str),
    #[error("invalid audio parameter: {0}")]
    InvalidAudio(&'static str),
    #[error("invalid UI surface source, geometry or resolution")]
    InvalidUiSurface,
    #[error("Scene entity has multiple AudioListener components: {0}")]
    DuplicateAudioListener(SceneEntityId),
    #[error("invalid main AudioListener reference")]
    InvalidMainAudioListener,
}

#[cfg(test)]
mod tests {
    use cell_id::SequenceIdGenerator;

    use super::*;

    #[test]
    fn current_schema_requires_exact_header_and_rejects_unknown_versions_without_mutation() {
        let scene = SceneDocument::new("Schema boundary");
        let bytes = serde_json::to_vec(&scene).unwrap();
        let original: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(original["schema_version"], 1);
        assert_eq!(
            serde_json::from_slice::<SceneDocument>(&bytes).unwrap(),
            scene
        );
        for field in ["schema_id", "schema_version"] {
            let mut missing = original.clone();
            missing.as_object_mut().unwrap().remove(field);
            assert!(
                serde_json::from_value::<SceneDocument>(missing).is_err(),
                "missing {field}"
            );
        }
        for version in [0, 2, 3, u32::MAX] {
            let mut invalid = original.clone();
            invalid["schema_version"] = version.into();
            assert!(serde_json::from_value::<SceneDocument>(invalid).is_err());
            let mut typed = scene.clone();
            typed.schema_version = version;
            assert_eq!(
                typed.validate(),
                Err(SceneDocumentError::UnsupportedSchema(version))
            );
            assert_eq!(
                typed.validate_metadata(),
                Err(SceneDocumentError::UnsupportedSchema(version))
            );
            assert!(serde_json::to_vec(&typed).is_err());
        }
        for (field, wrong) in [
            ("schema_id", serde_json::json!("cell.prefab")),
            ("schema_version", serde_json::Value::Null),
            ("schema_epoch", serde_json::json!(2)),
        ] {
            let mut invalid = original.clone();
            invalid[field] = wrong;
            assert!(
                serde_json::from_value::<SceneDocument>(invalid).is_err(),
                "invalid {field}"
            );
        }
        assert_eq!(serde_json::to_vec(&scene).unwrap(), bytes);
    }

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
    fn current_gaussian_instances_roundtrip_without_schema_gates() {
        let mut ids = SequenceIdGenerator::default();
        let source = ids.generate::<AssetId>();
        let mut scene = SceneDocument::new("Gaussian");
        let entity = scene
            .instantiate_gaussian(&mut ids, None, source, "Scan")
            .unwrap();
        let gaussian = scene.entities[&entity]
            .components
            .iter()
            .filter_map(|id| match scene.components[id].kind {
                SceneComponentKind::GaussianRenderer { source } => Some(source),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(gaussian, [source]);
        assert_eq!(scene.entities[&entity].components.len(), 2);
        scene.validate().unwrap();
        let bytes = serde_json::to_vec(&scene).unwrap();
        assert_eq!(
            serde_json::from_slice::<SceneDocument>(&bytes).unwrap(),
            scene
        );
    }

    #[test]
    fn versioned_light_and_camera_roundtrip_and_main_camera_lifecycle() {
        let mut ids = SequenceIdGenerator::default();
        let mut scene = SceneDocument::new("Lighting");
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
        let mut scene = SceneDocument::new("Invalid");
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
