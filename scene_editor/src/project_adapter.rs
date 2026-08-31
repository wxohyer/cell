use std::collections::{BTreeMap, BTreeSet};

use cell_id::SystemIdGenerator;
use cell_project::{
    ProjectCommandError, ProjectDomainAdapter, ProjectDomainApplyResult, ProjectErrorCode,
};
use cell_semantics::{
    SemanticActionRequest, SemanticChange, SemanticDiff, SemanticIdentity, SemanticName,
    SemanticNode, SemanticOrigin, SemanticPath, SemanticProperty, SemanticRef, SemanticRelation,
    SemanticSnapshot, SemanticState, SemanticValue,
};
use db::{AssetId, AssetKind};

use crate::{
    CameraProjection, LightKind, SceneComponent, SceneComponentId, SceneComponentKind,
    SceneDocument, SceneEntity, SceneEntityId, SceneTransform, SceneValue,
};

#[derive(Default)]
pub struct SceneProjectAdapter;

impl SceneProjectAdapter {
    pub fn new() -> Self {
        Self
    }

    pub fn encode(&self, scene: &SceneDocument) -> Result<Vec<u8>, ProjectCommandError> {
        scene.validate().map_err(adapter_error)?;
        serde_json::to_vec(scene).map_err(adapter_error)
    }

    pub fn decode(&self, bytes: &[u8]) -> Result<SceneDocument, ProjectCommandError> {
        let scene: SceneDocument = serde_json::from_slice(bytes).map_err(adapter_error)?;
        scene.validate().map_err(adapter_error)?;
        Ok(scene)
    }

    fn snapshot(&self, asset: AssetId, revision: u64, scene: &SceneDocument) -> SemanticSnapshot {
        let mut snapshot = SemanticSnapshot::new(name("cell.scene"), revision);
        snapshot.nodes.push(scene_root_node(asset, scene));
        for entity in scene.entities.values() {
            snapshot.nodes.push(entity_node(asset, entity));
        }
        for component in scene.components.values() {
            snapshot.nodes.push(component_node(asset, component));
        }
        snapshot.canonicalize();
        snapshot
    }
}

impl ProjectDomainAdapter for SceneProjectAdapter {
    fn domain(&self) -> SemanticName {
        name("cell.scene")
    }

    fn supports(&self, kind: &AssetKind) -> bool {
        matches!(kind, AssetKind::Scene)
    }

    fn create_document(&self, _asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        self.encode(&SceneDocument::new("Scene"))
    }

    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        if request
            .expected_revision
            .is_some_and(|value| value != revision)
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                format!(
                    "expected Scene revision {:?}, current revision {revision}",
                    request.expected_revision
                ),
            ));
        }
        if request.dry_run {
            return Err(invalid(
                "semantic dry-run must use ProjectCommandRequest.dry_run",
            ));
        }
        let mut scene = self.decode(bytes)?;
        let before = self.snapshot(asset, revision, &scene);
        apply_request(&mut scene, request)?;
        scene.validate().map_err(adapter_error)?;
        let after = self.snapshot(asset, revision + 1, &scene);
        Ok(ProjectDomainApplyResult {
            bytes: self.encode(&scene)?,
            diff: snapshot_diff(&before, &after),
            reverse_diff: snapshot_diff(&after, &before),
        })
    }

    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.decode(bytes).map(|_| ())
    }
}

fn apply_request(
    scene: &mut SceneDocument,
    request: &SemanticActionRequest,
) -> Result<(), ProjectCommandError> {
    let mut ids = SystemIdGenerator;
    match request.operation.as_str() {
        "scene.entity_create" => {
            let parent = target_parent(&request.target)?;
            let entity_name = argument_text(request, "scene.name")?;
            scene
                .create_entity(&mut ids, parent, entity_name)
                .map_err(adapter_error)?;
        }
        "scene.entity_delete" => {
            let entity = target_entity(&request.target)?;
            if !scene.delete_entity(entity) {
                return Err(invalid("Scene entity does not exist"));
            }
        }
        "scene.entity_reparent" => {
            let entity = target_entity(&request.target)?;
            let parent = match request.arguments.get(&name("scene.parent")) {
                Some(SemanticValue::Reference(reference)) => Some(target_entity(reference)?),
                Some(SemanticValue::Null) | None => None,
                _ => return Err(invalid("scene.parent must be an entity reference or null")),
            };
            let index = argument_integer(request, "scene.index")?.max(0) as usize;
            scene
                .reparent(entity, parent, index)
                .map_err(adapter_error)?;
        }
        "scene.entity_reorder" => {
            scene
                .reorder(
                    target_entity(&request.target)?,
                    argument_integer(request, "scene.index")?.max(0) as usize,
                )
                .map_err(adapter_error)?;
        }
        "scene.transform_set" => {
            let entity = target_entity(&request.target)?;
            let transform = SceneTransform {
                translation: [
                    argument_number(request, "scene.translation_x")?,
                    argument_number(request, "scene.translation_y")?,
                    argument_number(request, "scene.translation_z")?,
                ],
                rotation: [
                    argument_number(request, "scene.rotation_x")?,
                    argument_number(request, "scene.rotation_y")?,
                    argument_number(request, "scene.rotation_z")?,
                    argument_number(request, "scene.rotation_w")?,
                ],
                scale: [
                    argument_number(request, "scene.scale_x")?,
                    argument_number(request, "scene.scale_y")?,
                    argument_number(request, "scene.scale_z")?,
                ],
            };
            scene
                .set_transform(entity, transform)
                .map_err(adapter_error)?;
        }
        "scene.component_add" => {
            let entity = target_entity(&request.target)?;
            let kind = component_from_request(request)?;
            scene
                .add_component(&mut ids, entity, kind)
                .map_err(adapter_error)?;
        }
        "scene.component_remove" => {
            let component = target_component(&request.target)?;
            if !scene.remove_component(component) {
                return Err(invalid("Transform or missing component cannot be removed"));
            }
        }
        "scene.component_property_set" => {
            let component = target_component(&request.target)?;
            let property = argument_text(request, "scene.property_name")?;
            let value = argument(request, "scene.property_value")?;
            set_component_property(
                scene
                    .component_mut(component)
                    .ok_or_else(|| invalid("Scene component does not exist"))?,
                property,
                value,
            )?;
        }
        "scene.prefab_instantiate" => {
            let parent = target_parent(&request.target)?;
            let prefab = argument_asset(request, "scene.prefab")?;
            let instance_name = request
                .arguments
                .get(&name("scene.name"))
                .map(text)
                .transpose()?
                .unwrap_or("Prefab Instance");
            scene
                .instantiate_prefab(&mut ids, parent, prefab, instance_name)
                .map_err(adapter_error)?;
        }
        "scene.asset_reference_set" => {
            let component = target_component(&request.target)?;
            let slot = argument_text(request, "scene.asset_slot")?;
            let asset = argument_asset(request, "scene.asset")?;
            set_asset_reference(
                scene
                    .component_mut(component)
                    .ok_or_else(|| invalid("Scene component does not exist"))?,
                slot,
                asset,
            )?;
        }
        operation => return Err(invalid(format!("unsupported Scene operation {operation}"))),
    }
    Ok(())
}

fn component_from_request(
    request: &SemanticActionRequest,
) -> Result<SceneComponentKind, ProjectCommandError> {
    Ok(match argument_text(request, "scene.component_kind")? {
        "mesh_renderer" => SceneComponentKind::MeshRenderer {
            model: argument_asset(request, "scene.model")?,
            materials: argument_assets(request, "scene.materials")?,
            cast_shadows: true,
            receive_shadows: true,
        },
        "skinned_mesh_renderer" => SceneComponentKind::SkinnedMeshRenderer {
            model: argument_asset(request, "scene.model")?,
            materials: argument_assets(request, "scene.materials")?,
            skin: None,
        },
        "animator" => SceneComponentKind::Animator {
            controller: request
                .arguments
                .get(&name("scene.controller"))
                .map(asset)
                .transpose()?,
            clips: argument_assets(request, "scene.clips")?,
            autoplay: true,
            speed: 1.0,
        },
        "camera" => SceneComponentKind::Camera {
            projection: CameraProjection::Perspective,
            field_of_view: 60.0,
            near: 0.1,
            far: 1_000.0,
        },
        "light" => SceneComponentKind::Light {
            kind: LightKind::Directional,
            color: [1.0; 3],
            intensity: 1.0,
            range: 10.0,
        },
        custom if custom.starts_with("custom.") => SceneComponentKind::Custom {
            type_name: custom.to_owned(),
            properties: BTreeMap::new(),
        },
        value => return Err(invalid(format!("unknown Scene component kind {value}"))),
    })
}

fn set_component_property(
    component: &mut SceneComponent,
    property: &str,
    value: &SemanticValue,
) -> Result<(), ProjectCommandError> {
    match &mut component.kind {
        SceneComponentKind::Animator {
            autoplay, speed, ..
        } => match property {
            "autoplay" => *autoplay = boolean(value)?,
            "speed" => *speed = number(value)?,
            _ => return Err(invalid(format!("unsupported Animator property {property}"))),
        },
        SceneComponentKind::Camera {
            field_of_view,
            near,
            far,
            ..
        } => match property {
            "field_of_view" => *field_of_view = number(value)?,
            "near" => *near = number(value)?,
            "far" => *far = number(value)?,
            _ => return Err(invalid(format!("unsupported Camera property {property}"))),
        },
        SceneComponentKind::Light {
            intensity, range, ..
        } => match property {
            "intensity" => *intensity = number(value)?,
            "range" => *range = number(value)?,
            _ => return Err(invalid(format!("unsupported Light property {property}"))),
        },
        SceneComponentKind::Custom { properties, .. } => {
            properties.insert(property.into(), scene_value(value)?);
        }
        _ => return Err(invalid("component properties use a typed Scene action")),
    }
    Ok(())
}

fn set_asset_reference(
    component: &mut SceneComponent,
    slot: &str,
    asset: AssetId,
) -> Result<(), ProjectCommandError> {
    match &mut component.kind {
        SceneComponentKind::MeshRenderer {
            model, materials, ..
        }
        | SceneComponentKind::SkinnedMeshRenderer {
            model, materials, ..
        } => match slot {
            "model" => *model = asset,
            "material" => {
                materials.clear();
                materials.push(asset);
            }
            _ => return Err(invalid(format!("unsupported renderer asset slot {slot}"))),
        },
        SceneComponentKind::Animator {
            controller, clips, ..
        } => match slot {
            "controller" => *controller = Some(asset),
            "clip" => {
                clips.clear();
                clips.push(asset);
            }
            _ => return Err(invalid(format!("unsupported Animator asset slot {slot}"))),
        },
        _ => return Err(invalid("component has no editable AssetId slot")),
    }
    Ok(())
}

fn scene_root_node(asset: AssetId, scene: &SceneDocument) -> SemanticNode {
    SemanticNode {
        reference: scene_root_ref(asset),
        kind: name("scene.document"),
        label: scene.name.clone(),
        description: Some("Scene document root".into()),
        state: SemanticState {
            enabled: true,
            ..SemanticState::default()
        },
        properties: BTreeMap::from([
            property(
                "scene.entity_count",
                SemanticValue::Integer(scene.entities.len() as i64),
            ),
            property(
                "scene.component_count",
                SemanticValue::Integer(scene.components.len() as i64),
            ),
        ]),
        relations: Vec::new(),
        affordances: Vec::new(),
        origin: scene_origin(asset, "scene/root"),
    }
}

fn entity_node(asset: AssetId, entity: &SceneEntity) -> SemanticNode {
    let reference = entity_ref(asset, entity.id);
    SemanticNode {
        reference: reference.clone(),
        kind: name("scene.entity"),
        label: entity.name.clone(),
        description: entity
            .prefab_source
            .as_ref()
            .map(|source| format!("Prefab {}", source.prefab)),
        state: SemanticState {
            enabled: entity.active,
            ..SemanticState::default()
        },
        properties: BTreeMap::from([
            property("scene.name", SemanticValue::Text(entity.name.clone())),
            property("scene.active", SemanticValue::Bool(entity.active)),
        ]),
        relations: vec![SemanticRelation {
            kind: name("semantic.contained_by"),
            source: reference,
            target: entity
                .parent
                .map_or_else(|| scene_root_ref(asset), |parent| entity_ref(asset, parent)),
            label: None,
        }],
        affordances: Vec::new(),
        origin: scene_origin(asset, &format!("scene/entity/{}", entity.id)),
    }
}

fn component_node(asset: AssetId, component: &SceneComponent) -> SemanticNode {
    let reference = component_ref(asset, component.entity, component.id);
    let (kind, mut properties) = component_properties(&component.kind);
    properties.insert(
        name("scene.component_id"),
        SemanticProperty {
            value: SemanticValue::Text(component.id.to_string()),
            mutable: false,
            sensitive: false,
        },
    );
    SemanticNode {
        reference: reference.clone(),
        kind,
        label: component_label(&component.kind).into(),
        description: None,
        state: SemanticState {
            enabled: true,
            ..SemanticState::default()
        },
        properties,
        relations: vec![SemanticRelation {
            kind: name("semantic.contained_by"),
            source: reference,
            target: entity_ref(asset, component.entity),
            label: None,
        }],
        affordances: Vec::new(),
        origin: scene_origin(
            asset,
            &format!(
                "scene/entity/{}/component/{}",
                component.entity, component.id
            ),
        ),
    }
}

fn component_properties(
    kind: &SceneComponentKind,
) -> (SemanticName, BTreeMap<SemanticName, SemanticProperty>) {
    match kind {
        SceneComponentKind::Transform(transform) => (
            name("scene.component.transform"),
            BTreeMap::from([
                property(
                    "scene.translation",
                    SemanticValue::List(
                        transform
                            .translation
                            .iter()
                            .copied()
                            .map(SemanticValue::Number)
                            .collect(),
                    ),
                ),
                property(
                    "scene.rotation",
                    SemanticValue::List(
                        transform
                            .rotation
                            .iter()
                            .copied()
                            .map(SemanticValue::Number)
                            .collect(),
                    ),
                ),
                property(
                    "scene.scale",
                    SemanticValue::List(
                        transform
                            .scale
                            .iter()
                            .copied()
                            .map(SemanticValue::Number)
                            .collect(),
                    ),
                ),
            ]),
        ),
        SceneComponentKind::MeshRenderer { model, .. } => (
            name("scene.component.mesh_renderer"),
            BTreeMap::from([property(
                "scene.model",
                SemanticValue::Text(model.to_string()),
            )]),
        ),
        SceneComponentKind::SkinnedMeshRenderer { model, .. } => (
            name("scene.component.skinned_mesh_renderer"),
            BTreeMap::from([property(
                "scene.model",
                SemanticValue::Text(model.to_string()),
            )]),
        ),
        SceneComponentKind::Animator {
            autoplay, speed, ..
        } => (
            name("scene.component.animator"),
            BTreeMap::from([
                property("scene.autoplay", SemanticValue::Bool(*autoplay)),
                property("scene.speed", SemanticValue::Number(*speed)),
            ]),
        ),
        SceneComponentKind::Camera {
            field_of_view,
            near,
            far,
            ..
        } => (
            name("scene.component.camera"),
            BTreeMap::from([
                property("scene.field_of_view", SemanticValue::Number(*field_of_view)),
                property("scene.near", SemanticValue::Number(*near)),
                property("scene.far", SemanticValue::Number(*far)),
            ]),
        ),
        SceneComponentKind::Light {
            intensity, range, ..
        } => (
            name("scene.component.light"),
            BTreeMap::from([
                property("scene.intensity", SemanticValue::Number(*intensity)),
                property("scene.range", SemanticValue::Number(*range)),
            ]),
        ),
        SceneComponentKind::PrefabInstance { prefab, .. } => (
            name("scene.component.prefab_instance"),
            BTreeMap::from([property(
                "scene.prefab",
                SemanticValue::Text(prefab.to_string()),
            )]),
        ),
        SceneComponentKind::Custom {
            type_name,
            properties,
        } => (
            name("scene.component.custom"),
            properties
                .iter()
                .map(|(key, value)| {
                    (
                        name(&format!("scene.custom_{}", normalize(key))),
                        SemanticProperty {
                            value: semantic_value(value),
                            mutable: true,
                            sensitive: false,
                        },
                    )
                })
                .chain(std::iter::once(property(
                    "scene.custom_type",
                    SemanticValue::Text(type_name.clone()),
                )))
                .collect(),
        ),
    }
}

fn snapshot_diff(before: &SemanticSnapshot, after: &SemanticSnapshot) -> SemanticDiff {
    let before_nodes = before
        .nodes
        .iter()
        .map(|node| (node.reference.clone(), node))
        .collect::<BTreeMap<_, _>>();
    let after_nodes = after
        .nodes
        .iter()
        .map(|node| (node.reference.clone(), node))
        .collect::<BTreeMap<_, _>>();
    let mut changes = Vec::new();
    for (reference, node) in &after_nodes {
        let Some(old) = before_nodes.get(reference) else {
            changes.push(SemanticChange::NodeAdded {
                node: Box::new((*node).clone()),
            });
            continue;
        };
        for property_name in old
            .properties
            .keys()
            .chain(node.properties.keys())
            .cloned()
            .collect::<BTreeSet<_>>()
        {
            let before = old
                .properties
                .get(&property_name)
                .map(|property| property.value.clone());
            let after = node
                .properties
                .get(&property_name)
                .map(|property| property.value.clone());
            if before != after {
                changes.push(SemanticChange::PropertyChanged {
                    target: reference.clone(),
                    property: property_name,
                    before,
                    after,
                });
            }
        }
        for relation in &node.relations {
            if !old.relations.contains(relation) {
                changes.push(SemanticChange::RelationAdded {
                    relation: relation.clone(),
                });
            }
        }
        for relation in &old.relations {
            if !node.relations.contains(relation) {
                changes.push(SemanticChange::RelationRemoved {
                    relation: relation.clone(),
                });
            }
        }
    }
    for reference in before_nodes.keys() {
        if !after_nodes.contains_key(reference) {
            changes.push(SemanticChange::NodeRemoved {
                target: reference.clone(),
            });
        }
    }
    SemanticDiff { changes }
}

fn target_parent(reference: &SemanticRef) -> Result<Option<SceneEntityId>, ProjectCommandError> {
    if reference_path(reference)? == "scene/root" {
        Ok(None)
    } else {
        target_entity(reference).map(Some)
    }
}

fn target_entity(reference: &SemanticRef) -> Result<SceneEntityId, ProjectCommandError> {
    reference_path(reference)?
        .strip_prefix("scene/entity/")
        .filter(|suffix| !suffix.contains('/'))
        .ok_or_else(|| invalid("target is not a Scene entity"))?
        .parse()
        .map_err(|_| invalid("invalid SceneEntityId"))
}

fn target_component(reference: &SemanticRef) -> Result<SceneComponentId, ProjectCommandError> {
    reference_path(reference)?
        .rsplit_once("/component/")
        .ok_or_else(|| invalid("target is not a Scene component"))?
        .1
        .parse()
        .map_err(|_| invalid("invalid SceneComponentId"))
}

fn reference_path(reference: &SemanticRef) -> Result<&str, ProjectCommandError> {
    match &reference.identity {
        SemanticIdentity::DocumentPath { path, .. } => Ok(path.as_str()),
        _ => Err(invalid("Scene target must use a document path")),
    }
}

pub fn scene_root_ref(asset: AssetId) -> SemanticRef {
    document_ref(asset, "scene.document", "scene/root")
}

pub fn entity_ref(asset: AssetId, entity: SceneEntityId) -> SemanticRef {
    document_ref(asset, "scene.entity", &format!("scene/entity/{entity}"))
}

pub fn component_ref(
    asset: AssetId,
    entity: SceneEntityId,
    component: SceneComponentId,
) -> SemanticRef {
    document_ref(
        asset,
        "scene.component",
        &format!("scene/entity/{entity}/component/{component}"),
    )
}

fn document_ref(asset: AssetId, kind: &str, path: &str) -> SemanticRef {
    SemanticRef::document_path(
        name(kind),
        asset.into_raw(),
        SemanticPath::new(path).expect("built-in Scene semantic path is valid"),
    )
}

fn scene_origin(asset: AssetId, path: &str) -> Option<SemanticOrigin> {
    Some(SemanticOrigin {
        source_kind: name("scene.editor_document"),
        document: Some(asset.into_raw()),
        path: Some(path.into()),
        span: None,
    })
}

fn argument<'a>(
    request: &'a SemanticActionRequest,
    key: &str,
) -> Result<&'a SemanticValue, ProjectCommandError> {
    request
        .arguments
        .get(&name(key))
        .ok_or_else(|| invalid(format!("missing argument {key}")))
}

fn argument_text<'a>(
    request: &'a SemanticActionRequest,
    key: &str,
) -> Result<&'a str, ProjectCommandError> {
    text(argument(request, key)?)
}

fn argument_number(request: &SemanticActionRequest, key: &str) -> Result<f64, ProjectCommandError> {
    number(argument(request, key)?)
}

fn argument_integer(
    request: &SemanticActionRequest,
    key: &str,
) -> Result<i64, ProjectCommandError> {
    match argument(request, key)? {
        SemanticValue::Integer(value) => Ok(*value),
        _ => Err(invalid(format!("argument {key} must be an integer"))),
    }
}

fn argument_asset(
    request: &SemanticActionRequest,
    key: &str,
) -> Result<AssetId, ProjectCommandError> {
    asset(argument(request, key)?)
}

fn argument_assets(
    request: &SemanticActionRequest,
    key: &str,
) -> Result<Vec<AssetId>, ProjectCommandError> {
    match request.arguments.get(&name(key)) {
        None => Ok(Vec::new()),
        Some(SemanticValue::List(values)) => values.iter().map(asset).collect(),
        Some(_) => Err(invalid(format!("argument {key} must be an AssetId list"))),
    }
}

fn asset(value: &SemanticValue) -> Result<AssetId, ProjectCommandError> {
    match value {
        SemanticValue::Text(value) => value
            .parse()
            .map_err(|_| invalid(format!("invalid AssetId {value}"))),
        _ => Err(invalid("AssetId must be encoded as text")),
    }
}

fn text(value: &SemanticValue) -> Result<&str, ProjectCommandError> {
    match value {
        SemanticValue::Text(value) => Ok(value),
        _ => Err(invalid("value must be text")),
    }
}

fn number(value: &SemanticValue) -> Result<f64, ProjectCommandError> {
    match value {
        SemanticValue::Number(value) => Ok(*value),
        SemanticValue::Integer(value) => Ok(*value as f64),
        _ => Err(invalid("value must be numeric")),
    }
}

fn boolean(value: &SemanticValue) -> Result<bool, ProjectCommandError> {
    match value {
        SemanticValue::Bool(value) => Ok(*value),
        _ => Err(invalid("value must be boolean")),
    }
}

fn scene_value(value: &SemanticValue) -> Result<SceneValue, ProjectCommandError> {
    Ok(match value {
        SemanticValue::Null => SceneValue::Null,
        SemanticValue::Bool(value) => SceneValue::Bool(*value),
        SemanticValue::Integer(value) => SceneValue::Integer(*value),
        SemanticValue::Number(value) => SceneValue::Number(*value),
        SemanticValue::Text(value) => SceneValue::Text(value.clone()),
        SemanticValue::List(values) => {
            SceneValue::Vector(values.iter().map(number).collect::<Result<Vec<_>, _>>()?)
        }
        SemanticValue::Reference(reference) => SceneValue::Entity(target_entity(reference)?),
        SemanticValue::Object(_) => return Err(invalid("nested semantic objects are unsupported")),
    })
}

fn semantic_value(value: &SceneValue) -> SemanticValue {
    match value {
        SceneValue::Null => SemanticValue::Null,
        SceneValue::Bool(value) => SemanticValue::Bool(*value),
        SceneValue::Integer(value) => SemanticValue::Integer(*value),
        SceneValue::Number(value) => SemanticValue::Number(*value),
        SceneValue::Text(value) => SemanticValue::Text(value.clone()),
        SceneValue::Vector(values) => {
            SemanticValue::List(values.iter().copied().map(SemanticValue::Number).collect())
        }
        SceneValue::Asset(value) => SemanticValue::Text(value.to_string()),
        SceneValue::Entity(value) => SemanticValue::Text(value.to_string()),
    }
}

fn component_label(kind: &SceneComponentKind) -> &'static str {
    match kind {
        SceneComponentKind::Transform(_) => "Transform",
        SceneComponentKind::MeshRenderer { .. } => "Mesh Renderer",
        SceneComponentKind::SkinnedMeshRenderer { .. } => "Skinned Mesh Renderer",
        SceneComponentKind::Animator { .. } => "Animator",
        SceneComponentKind::Camera { .. } => "Camera",
        SceneComponentKind::Light { .. } => "Light",
        SceneComponentKind::PrefabInstance { .. } => "Prefab Instance",
        SceneComponentKind::Custom { .. } => "Custom",
    }
}

fn property(key: &str, value: SemanticValue) -> (SemanticName, SemanticProperty) {
    (
        name(key),
        SemanticProperty {
            value,
            mutable: true,
            sensitive: false,
        },
    )
}

fn normalize(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '_' {
                character.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

fn name(value: &str) -> SemanticName {
    SemanticName::new(value).expect("built-in Scene semantic name is valid")
}

fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}

fn adapter_failure(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::AdapterFailure, message)
}

fn adapter_error(error: impl std::fmt::Display) -> ProjectCommandError {
    adapter_failure(error.to_string())
}
