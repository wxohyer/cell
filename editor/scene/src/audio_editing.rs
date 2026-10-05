//! Audio author edits use the same Scene/Prefab semantic transaction as other components.
use cell_3d::{
    audio::{AudioListener, AudioSource},
    document::{SceneComponentKind, SceneDocument, SceneTransform},
};
use cell_id::IdGenerator;
use cell_project::{
    ProjectCommandError, ProjectDomainSchema, ProjectErrorCode, domain_operation as op,
    domain_parameter as p,
};
use cell_semantics::{
    SemanticActionRequest, SemanticName, SemanticProperty, SemanticValue, SemanticValueKind,
};
use serde::{Serialize, de::DeserializeOwned};
use std::collections::BTreeMap;
fn name(value: &str) -> SemanticName {
    value.parse().expect("builtin audio key")
}
fn invalid(value: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, value.to_string())
}
pub(crate) fn arguments<T: Serialize>(
    key: &str,
    config: &T,
) -> Result<BTreeMap<SemanticName, SemanticValue>, ProjectCommandError> {
    let json = serde_json::to_string(config).map_err(invalid)?;
    if json.len() > 4096 {
        return Err(invalid("Audio configuration exceeds 4 KiB"));
    }
    Ok(BTreeMap::from([(name(key), SemanticValue::Text(json))]))
}
fn read<T: DeserializeOwned>(
    request: &SemanticActionRequest,
    key: &str,
) -> Result<T, ProjectCommandError> {
    let json = super::project_adapter::argument_text(request, key)?;
    if json.len() > 4096 {
        return Err(invalid("Audio configuration exceeds 4 KiB"));
    }
    serde_json::from_str(json).map_err(invalid)
}
pub(crate) fn register(schema: &mut ProjectDomainSchema) {
    for (operation, targets, key, description) in [
        (
            "scene.audio_source_create",
            vec!["scene.document", "scene.entity"],
            "scene.audio_source",
            "Create Entity, Transform and AudioSource atomically.",
        ),
        (
            "scene.audio_source_add",
            vec!["scene.entity"],
            "scene.audio_source",
            "Add a bounded sound source; an empty clip is allowed.",
        ),
        (
            "scene.audio_source_set",
            vec!["scene.component"],
            "scene.audio_source",
            "Replace all AudioSource author parameters, preserving identity.",
        ),
        (
            "scene.audio_listener_add",
            vec!["scene.entity"],
            "scene.audio_listener",
            "Add one listener on the entity; its Transform is the only pose.",
        ),
        (
            "scene.audio_listener_set",
            vec!["scene.component"],
            "scene.audio_listener",
            "Replace AudioListener author parameters.",
        ),
    ] {
        let mut parameters = vec![p(
            key,
            Some(SemanticValueKind::Text),
            true,
            "Complete configuration JSON, at most 4 KiB",
        )];
        if operation == "scene.audio_source_create" {
            parameters.push(p(
                "scene.name",
                Some(SemanticValueKind::Text),
                true,
                "Entity name",
            ));
            parameters.push(p(
                "scene.initial_transform",
                Some(SemanticValueKind::Text),
                true,
                "Complete SceneTransform JSON",
            ));
        }
        schema
            .operations
            .push(op(operation, &targets, description, parameters));
    }
    schema.operations.push(op(
        "scene.audio_listener_main_set",
        &["scene.document"],
        "Select the Scene's main listener; null selects the frozen camera fallback.",
        vec![p(
            "scene.main_audio_listener",
            None,
            true,
            "Listener component ID or null",
        )],
    ));
}
pub(crate) fn apply<G: IdGenerator>(
    scene: &mut SceneDocument,
    request: &SemanticActionRequest,
    ids: &mut G,
) -> Result<(), ProjectCommandError> {
    use super::project_adapter::{argument_text, target_component, target_entity, target_parent};
    match request.operation.as_str() {
        "scene.audio_source_create" | "scene.audio_source_add" => {
            let source: AudioSource = read(request, "scene.audio_source")?;
            source.validate().map_err(invalid)?;
            let entity = if request.operation.as_str() == "scene.audio_source_create" {
                let transform: SceneTransform = read(request, "scene.initial_transform")?;
                transform.validate().map_err(invalid)?;
                let entity = scene
                    .create_entity(
                        ids,
                        target_parent(&request.target)?,
                        argument_text(request, "scene.name")?,
                    )
                    .map_err(invalid)?;
                scene.set_transform(entity, transform).map_err(invalid)?;
                entity
            } else {
                target_entity(&request.target)?
            };
            scene
                .add_component(ids, entity, SceneComponentKind::AudioSource(source))
                .map_err(invalid)?;
        }
        "scene.audio_source_set" => {
            let source: AudioSource = read(request, "scene.audio_source")?;
            source.validate().map_err(invalid)?;
            let component = scene
                .component_mut(target_component(&request.target)?)
                .ok_or_else(|| invalid("missing AudioSource"))?;
            if !matches!(component.kind, SceneComponentKind::AudioSource(_)) {
                return Err(invalid("target is not an AudioSource"));
            }
            component.kind = SceneComponentKind::AudioSource(source);
        }
        "scene.audio_listener_add" => {
            let listener: AudioListener = read(request, "scene.audio_listener")?;
            scene
                .add_component(
                    ids,
                    target_entity(&request.target)?,
                    SceneComponentKind::AudioListener(listener),
                )
                .map_err(invalid)?;
        }
        "scene.audio_listener_set" => {
            let listener: AudioListener = read(request, "scene.audio_listener")?;
            let component = scene
                .component_mut(target_component(&request.target)?)
                .ok_or_else(|| invalid("missing AudioListener"))?;
            if !matches!(component.kind, SceneComponentKind::AudioListener(_)) {
                return Err(invalid("target is not an AudioListener"));
            }
            component.kind = SceneComponentKind::AudioListener(listener);
        }
        "scene.audio_listener_main_set" => {
            let listener = match request.arguments.get(&name("scene.main_audio_listener")) {
                Some(SemanticValue::Null) => None,
                Some(SemanticValue::Text(value)) => Some(
                    value
                        .parse()
                        .map_err(|_| invalid("invalid AudioListener ID"))?,
                ),
                _ => return Err(invalid("main listener requires a component ID or null")),
            };
            scene.set_main_audio_listener(listener).map_err(invalid)?;
        }
        _ => return Err(invalid("unknown Audio operation")),
    }
    scene.validate().map_err(invalid)
}
pub(crate) fn properties(
    kind: &SceneComponentKind,
) -> Option<(SemanticName, BTreeMap<SemanticName, SemanticProperty>)> {
    let (kind, values) = match kind {
        SceneComponentKind::AudioSource(source) => (
            "scene.component.audio_source",
            arguments("scene.audio_source", source),
        ),
        SceneComponentKind::AudioListener(listener) => (
            "scene.component.audio_listener",
            arguments("scene.audio_listener", listener),
        ),
        _ => return None,
    };
    Some((
        name(kind),
        values
            .expect("validated audio configuration")
            .into_iter()
            .map(|(key, value)| {
                (
                    key,
                    SemanticProperty {
                        value,
                        mutable: false,
                        sensitive: false,
                    },
                )
            })
            .collect(),
    ))
}
