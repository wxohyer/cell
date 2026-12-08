//! 场景语义节点投影、实体/组件引用解析、参数提取与错误辅助函数。

use super::*;

pub(super) fn scene_root_node(asset: AssetId, scene: &SceneDocument) -> SemanticNode {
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
                "scene.schema_version",
                SemanticValue::Integer(scene.schema_version as i64),
            ),
            property(
                "scene.roots",
                SemanticValue::List(
                    scene
                        .roots
                        .iter()
                        .map(|id| SemanticValue::Reference(Box::new(entity_ref(asset, *id))))
                        .collect(),
                ),
            ),
            property(
                "scene.entity_count",
                SemanticValue::Integer(scene.entities.len() as i64),
            ),
            property(
                "scene.component_count",
                SemanticValue::Integer(scene.components.len() as i64),
            ),
            property(
                "scene.main_camera",
                scene.main_camera.map_or(SemanticValue::Null, |component| {
                    SemanticValue::Text(component.to_string())
                }),
            ),
            property(
                "scene.main_audio_listener",
                scene
                    .main_audio_listener
                    .map_or(SemanticValue::Null, |component| {
                        SemanticValue::Text(component.to_string())
                    }),
            ),
        ]),
        relations: Vec::new(),
        affordances: Vec::new(),
        origin: scene_origin(asset, "scene/root"),
    }
}

// Keep the full persisted author record as typed values, including ordered lists
// and original map keys. This is not a JSON byte/string comparison.
pub(super) fn author_value(value: &impl serde::Serialize) -> Result<SemanticValue, ProjectCommandError> {
    fn convert(value: serde_json::Value) -> SemanticValue {
        match value {
            serde_json::Value::Null => SemanticValue::Null,
            serde_json::Value::Bool(value) => SemanticValue::Bool(value),
            serde_json::Value::String(value) => SemanticValue::Text(value),
            serde_json::Value::Number(value) => match value.as_i64() {
                Some(value) => SemanticValue::Integer(value),
                None if value.is_u64() => SemanticValue::Object(BTreeMap::from([(
                    name("semantic.unsigned"),
                    SemanticValue::Text(value.to_string()),
                )])),
                None => SemanticValue::Number(value.as_f64().expect("JSON finite number")),
            },
            serde_json::Value::Array(values) => {
                SemanticValue::List(values.into_iter().map(convert).collect())
            }
            serde_json::Value::Object(values) => SemanticValue::List(
                values
                    .into_iter()
                    .map(|(key, value)| {
                        SemanticValue::List(vec![SemanticValue::Text(key), convert(value)])
                    })
                    .collect(),
            ),
        }
    }
    serde_json::to_value(value)
        .map(convert)
        .map_err(adapter_error)
}

pub(super) fn entity_node(asset: AssetId, entity: &SceneEntity) -> SemanticNode {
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
            property(
                "scene.section_plane",
                entity.section_plane.map_or(SemanticValue::Null, |plane| {
                    SemanticValue::Text(
                        serde_json::to_string(&plane).expect("validated section plane"),
                    )
                }),
            ),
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

pub(super) fn component_node(asset: AssetId, component: &SceneComponent) -> SemanticNode {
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

pub(super) fn component_properties(
    kind: &SceneComponentKind,
) -> (SemanticName, BTreeMap<SemanticName, SemanticProperty>) {
    if let Some(value) = crate::ui_surface_editing::properties(kind) {
        return value;
    }
    if let Some(value) = crate::audio_editing::properties(kind) {
        return value;
    }
    if let Some(value) = crate::camera_controller_editing::properties(kind) {
        return value;
    }
    if let Some(value) = crate::parametric_editing::properties(kind) {
        return value;
    }
    match kind {
        SceneComponentKind::PointLight(light) => (
            name("scene.component.point_light"),
            light_arguments(&cell_3d::light::PunctualLight::from(light))
                .into_iter()
                .map(|(key, value)| property(key.as_str(), value))
                .collect(),
        ),
        SceneComponentKind::DirectionalLight(light) => (
            name("scene.component.directional_light"),
            light_arguments(&cell_3d::light::PunctualLight::from(light))
                .into_iter()
                .map(|(key, value)| property(key.as_str(), value))
                .collect(),
        ),
        SceneComponentKind::SpotLight(light) => (
            name("scene.component.spot_light"),
            light_arguments(&cell_3d::light::PunctualLight::from(light))
                .into_iter()
                .map(|(key, value)| property(key.as_str(), value))
                .collect(),
        ),
        SceneComponentKind::AreaLight(light) => (
            name("scene.component.area_light"),
            BTreeMap::from([
                property(
                    "scene.area_light",
                    SemanticValue::Text(serde_json::to_string(light).expect("validated AreaLight")),
                ),
                property(
                    "scene.luminous_flux_lm",
                    SemanticValue::Number(light.luminous_flux_lm),
                ),
                property(
                    "scene.width_meters",
                    SemanticValue::Number(light.width_meters),
                ),
                property(
                    "scene.height_meters",
                    SemanticValue::Number(light.height_meters),
                ),
            ]),
        ),

        SceneComponentKind::Effect(effect) => (
            name("scene.component.effect"),
            BTreeMap::from([property(
                "scene.effect",
                SemanticValue::Text(serde_json::to_string(effect).expect("validated effect")),
            )]),
        ),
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
        SceneComponentKind::GaussianRenderer { source } => (
            name("scene.component.gaussian_renderer"),
            BTreeMap::from([property(
                "scene.gaussian",
                SemanticValue::Text(source.to_string()),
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
            projection,
            field_of_view,
            orthographic_height,
            near,
            far,
            ..
        } => (
            name("scene.component.camera"),
            BTreeMap::from([
                property(
                    "scene.camera_projection",
                    SemanticValue::Text(
                        match projection {
                            CameraProjection::Perspective => "perspective",
                            CameraProjection::Orthographic => "orthographic",
                        }
                        .into(),
                    ),
                ),
                property("scene.field_of_view", SemanticValue::Number(*field_of_view)),
                property(
                    "scene.orthographic_height",
                    SemanticValue::Number(*orthographic_height),
                ),
                property("scene.near", SemanticValue::Number(*near)),
                property("scene.far", SemanticValue::Number(*far)),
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
            BTreeMap::from([
                property("scene.custom_type", SemanticValue::Text(type_name.clone())),
                property(
                    "scene.custom_properties",
                    SemanticValue::List(
                        properties
                            .iter()
                            .map(|(key, value)| {
                                SemanticValue::List(vec![
                                    SemanticValue::Text(key.clone()),
                                    semantic_value(value),
                                ])
                            })
                            .collect(),
                    ),
                ),
            ]),
        ),
        _ => unreachable!("parametric component handled above"),
    }
}

pub(crate) fn target_parent(
    reference: &SemanticRef,
) -> Result<Option<SceneEntityId>, ProjectCommandError> {
    if reference_path(reference)? == "scene/root" {
        Ok(None)
    } else {
        target_entity(reference).map(Some)
    }
}

pub(super) fn validate_reference(
    asset: AssetId,
    scene: &SceneDocument,
    reference: &SemanticRef,
) -> Result<(), ProjectCommandError> {
    let canonical = match reference.kind.as_str() {
        "scene.document" => scene_root_ref(asset),
        "scene.entity" => {
            let id = target_entity(reference)?;
            if !scene.entities.contains_key(&id) {
                return Err(invalid("Scene entity does not exist"));
            }
            entity_ref(asset, id)
        }
        "scene.component" => {
            let id = target_component(reference)?;
            let component = scene
                .components
                .get(&id)
                .ok_or_else(|| invalid("Scene component does not exist"))?;
            component_ref(asset, component.entity, id)
        }
        _ => return Err(invalid("invalid Scene reference kind")),
    };
    if *reference != canonical {
        return Err(invalid(
            "Scene reference document, kind or owner path does not match",
        ));
    }
    Ok(())
}

pub(crate) fn target_entity(reference: &SemanticRef) -> Result<SceneEntityId, ProjectCommandError> {
    reference_path(reference)?
        .strip_prefix("scene/entity/")
        .filter(|suffix| !suffix.contains('/'))
        .ok_or_else(|| invalid("target is not a Scene entity"))?
        .parse()
        .map_err(|_| invalid("invalid SceneEntityId"))
}

pub(crate) fn target_component(
    reference: &SemanticRef,
) -> Result<SceneComponentId, ProjectCommandError> {
    reference_path(reference)?
        .rsplit_once("/component/")
        .ok_or_else(|| invalid("target is not a Scene component"))?
        .1
        .parse()
        .map_err(|_| invalid("invalid SceneComponentId"))
}

pub(super) fn reference_path(reference: &SemanticRef) -> Result<&str, ProjectCommandError> {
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

pub(super) fn document_ref(asset: AssetId, kind: &str, path: &str) -> SemanticRef {
    SemanticRef::document_path(
        name(kind),
        asset.into_raw(),
        SemanticPath::new(path).expect("built-in Scene semantic path is valid"),
    )
}

pub(super) fn scene_origin(asset: AssetId, path: &str) -> Option<SemanticOrigin> {
    Some(SemanticOrigin {
        source_kind: name("scene.editor_document"),
        document: Some(asset.into_raw()),
        path: Some(path.into()),
        span: None,
    })
}

pub(super) fn argument<'a>(
    request: &'a SemanticActionRequest,
    key: &str,
) -> Result<&'a SemanticValue, ProjectCommandError> {
    request
        .arguments
        .get(&name(key))
        .ok_or_else(|| invalid(format!("missing argument {key}")))
}

pub(super) fn argument_entities(
    request: &SemanticActionRequest,
) -> Result<Vec<SceneEntityId>, ProjectCommandError> {
    let SemanticValue::List(values) = argument(request, "scene.entities")? else {
        return Err(invalid(
            "scene.entities must contain complete entity references",
        ));
    };
    if values.is_empty() || values.len() > crate::MAX_SCENE_FRAGMENT_ENTITIES {
        return Err(invalid(
            "Scene selection is empty or exceeds the entity budget",
        ));
    }
    values
        .iter()
        .map(|value| match value {
            SemanticValue::Reference(reference) => target_entity(reference),
            _ => Err(invalid(
                "scene.entities must contain complete entity references",
            )),
        })
        .collect()
}

pub(crate) fn argument_text<'a>(
    request: &'a SemanticActionRequest,
    key: &str,
) -> Result<&'a str, ProjectCommandError> {
    text(argument(request, key)?)
}

pub(super) fn argument_number(request: &SemanticActionRequest, key: &str) -> Result<f64, ProjectCommandError> {
    number(argument(request, key)?)
}

pub(super) fn argument_integer(
    request: &SemanticActionRequest,
    key: &str,
) -> Result<i64, ProjectCommandError> {
    match argument(request, key)? {
        SemanticValue::Integer(value) => Ok(*value),
        _ => Err(invalid(format!("argument {key} must be an integer"))),
    }
}

pub(super) fn argument_asset(
    request: &SemanticActionRequest,
    key: &str,
) -> Result<AssetId, ProjectCommandError> {
    asset(argument(request, key)?)
}

pub(super) fn argument_assets(
    request: &SemanticActionRequest,
    key: &str,
) -> Result<Vec<AssetId>, ProjectCommandError> {
    match request.arguments.get(&name(key)) {
        None => Ok(Vec::new()),
        Some(SemanticValue::List(values)) => values.iter().map(asset).collect(),
        Some(_) => Err(invalid(format!("argument {key} must be an AssetId list"))),
    }
}

pub(super) fn asset(value: &SemanticValue) -> Result<AssetId, ProjectCommandError> {
    match value {
        SemanticValue::Text(value) => value
            .parse()
            .map_err(|_| invalid(format!("invalid AssetId {value}"))),
        _ => Err(invalid("AssetId must be encoded as text")),
    }
}

pub(super) fn text(value: &SemanticValue) -> Result<&str, ProjectCommandError> {
    match value {
        SemanticValue::Text(value) => Ok(value),
        _ => Err(invalid("value must be text")),
    }
}

pub(super) fn number(value: &SemanticValue) -> Result<f64, ProjectCommandError> {
    match value {
        SemanticValue::Number(value) => Ok(*value),
        SemanticValue::Integer(value) => Ok(*value as f64),
        _ => Err(invalid("value must be numeric")),
    }
}

pub(super) fn boolean(value: &SemanticValue) -> Result<bool, ProjectCommandError> {
    match value {
        SemanticValue::Bool(value) => Ok(*value),
        _ => Err(invalid("value must be boolean")),
    }
}

pub(super) fn scene_value(value: &SemanticValue) -> Result<SceneValue, ProjectCommandError> {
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

pub(super) fn semantic_value(value: &SceneValue) -> SemanticValue {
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

pub(super) fn component_label(kind: &SceneComponentKind) -> &'static str {
    match kind {
        SceneComponentKind::AudioSource(_) => return "AudioSource",
        SceneComponentKind::UiSurface(_) => return "UiSurface",
        SceneComponentKind::AudioListener(_) => return "AudioListener",
        _ => {}
    }
    if let Some(label) = crate::camera_controller_editing::label(kind) {
        return label;
    }
    if let Some(label) = crate::parametric_editing::label(kind) {
        return label;
    }
    match kind {
        SceneComponentKind::Effect(_) => "Effect",
        SceneComponentKind::Transform(_) => "Transform",
        SceneComponentKind::MeshRenderer { .. } => "Mesh Renderer",
        SceneComponentKind::SkinnedMeshRenderer { .. } => "Skinned Mesh Renderer",
        SceneComponentKind::GaussianRenderer { .. } => "Gaussian Renderer",
        SceneComponentKind::Animator { .. } => "Animator",
        SceneComponentKind::Camera { .. } => "Camera",
        SceneComponentKind::PointLight(_) => "Point Light",
        SceneComponentKind::DirectionalLight(_) => "Sun Light",
        SceneComponentKind::SpotLight(_) => "Spot Light",
        SceneComponentKind::AreaLight(_) => "Area Light",

        SceneComponentKind::PrefabInstance { .. } => "Prefab Instance",
        SceneComponentKind::Custom { .. } => "Custom",
        _ => unreachable!("parametric component handled above"),
    }
}

pub(super) fn property(key: &str, value: SemanticValue) -> (SemanticName, SemanticProperty) {
    (
        name(key),
        SemanticProperty {
            value,
            mutable: true,
            sensitive: false,
        },
    )
}

pub(super) fn name(value: &str) -> SemanticName {
    SemanticName::new(value).expect("built-in Scene semantic name is valid")
}

pub(super) fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}

pub(super) fn adapter_failure(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::AdapterFailure, message)
}

pub(super) fn adapter_error(error: impl std::fmt::Display) -> ProjectCommandError {
    adapter_failure(error.to_string())
}
