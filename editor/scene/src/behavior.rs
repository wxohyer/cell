//! Scene/Prefab author capabilities for one owner-level embedded definition.
use blueprint_definition::{EventParameterSpec, PinType};
use blueprint_editor::behavior::BehaviorHost;
use cell_3d::document::{SceneBehaviorResource, SceneBehaviorTarget, SceneDocument};
use cell_project::{ProjectCommandError, ProjectDomainAssetReference, ProjectErrorCode};
use cell_semantics::{SemanticRef, SemanticValue};
use db::AssetId;

pub(crate) struct SceneBehaviorHost<'a> {
    pub asset: Option<AssetId>,
    pub scene: &'a SceneDocument,
    pub is_prefab: bool,
}
impl SceneBehaviorHost<'_> {
    pub(crate) fn owner_events(&self) -> &'static [&'static str] {
        if self.is_prefab {
            &["prefab.ready", "prefab.closed"]
        } else {
            &["scene.ready", "scene.closed"]
        }
    }
    pub(crate) fn event_catalog(&self) -> SemanticValue {
        let mut events = self
            .owner_events()
            .iter()
            .map(|event| event_descriptor(event, "owner", false, Vec::new()))
            .collect::<Vec<_>>();
        events.push(event_descriptor(
            "audio.ended",
            "audio_source",
            true,
            audio_ended_schema(),
        ));
        SemanticValue::List(events)
    }
}

fn audio_ended_schema() -> Vec<EventParameterSpec> {
    vec![
        EventParameterSpec {
            name: "serial".into(),
            data_type: PinType::Integer,
        },
        EventParameterSpec {
            name: "reason".into(),
            data_type: PinType::Text,
        },
    ]
}
fn event_descriptor(
    event: &str,
    kind: &str,
    local: bool,
    parameters: Vec<EventParameterSpec>,
) -> SemanticValue {
    let parameters = parameters
        .into_iter()
        .map(|p| {
            SemanticValue::Object(std::collections::BTreeMap::from([
                (
                    "behavior.name".parse().unwrap(),
                    SemanticValue::Text(p.name),
                ),
                (
                    "behavior.type".parse().unwrap(),
                    SemanticValue::Text(
                        blueprint_editor::behavior::data_type_name(p.data_type).into(),
                    ),
                ),
            ]))
        })
        .collect();
    SemanticValue::Object(std::collections::BTreeMap::from([
        (
            "behavior.event".parse().unwrap(),
            SemanticValue::Text(event.into()),
        ),
        (
            "behavior.target_kind".parse().unwrap(),
            SemanticValue::Text(kind.into()),
        ),
        (
            "behavior.target_required".parse().unwrap(),
            SemanticValue::Bool(local),
        ),
        (
            "behavior.target_allowed".parse().unwrap(),
            SemanticValue::Bool(local),
        ),
        (
            "behavior.parameters".parse().unwrap(),
            SemanticValue::List(parameters),
        ),
    ]))
}

fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidTarget, message)
}
impl BehaviorHost<SceneBehaviorResource, SceneBehaviorTarget> for SceneBehaviorHost<'_> {
    fn library_host_kind(&self) -> Option<blueprint_definition::LibraryHostKind> {
        Some(if self.is_prefab {
            blueprint_definition::LibraryHostKind::Prefab
        } else {
            blueprint_definition::LibraryHostKind::Scene
        })
    }
    fn local_object_kind(
        &self,
        target: &SceneBehaviorTarget,
    ) -> Result<blueprint_definition::ObjectKind, ProjectCommandError> {
        crate::attachment::local_kind(self.scene, target)
    }
    fn local_from_reference(
        &self,
        reference: &SemanticRef,
    ) -> Result<SceneBehaviorTarget, ProjectCommandError> {
        let asset = self
            .asset
            .ok_or_else(|| invalid("local reference resolution requires the owning asset"))?;
        let target = if let Some(entity) = self
            .scene
            .entities
            .values()
            .find(|entity| crate::entity_ref(asset, entity.id) == *reference)
        {
            SceneBehaviorTarget::Entity { entity: entity.id }
        } else if let Some(component) = self.scene.components.values().find(|component| {
            crate::component_ref(asset, component.entity, component.id) == *reference
        }) {
            SceneBehaviorTarget::Component {
                entity: component.entity,
                component: component.id,
            }
        } else {
            return Err(invalid(
                "behavior local target must be a complete current entity/component reference in the owning resource",
            ));
        };
        self.validate_local(&target)?;
        Ok(target)
    }
    fn event_schema(
        &self,
        event: &str,
        target: Option<&SceneBehaviorTarget>,
    ) -> Result<Vec<EventParameterSpec>, ProjectCommandError> {
        if event == "audio.ended" {
            let target = target.ok_or_else(|| {
                invalid("audio.ended requires an explicit AudioSource component target")
            })?;
            if self.local_object_kind(target)? != blueprint_definition::ObjectKind::AudioSource {
                return Err(invalid(
                    "audio.ended target must be a current AudioSource component",
                ));
            }
            return Ok(audio_ended_schema());
        }
        if !self.owner_events().contains(&event) || target.is_some() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "only declared owner lifecycle events and targeted audio.ended are supported",
            ));
        }
        Ok(Vec::new())
    }
    fn validate_unbound_event(
        &self,
        event: &str,
        parameters: &[blueprint_definition::PortDeclaration],
    ) -> Result<(), ProjectCommandError> {
        // A removed source may retain the declared event for explicit rebinding.
        // This validates the closed schema without fabricating a current target.
        let expected = audio_ended_schema();
        if event != "audio.ended"
            || parameters.len() != expected.len()
            || parameters.iter().zip(expected).any(|(actual, expected)| {
                actual.name != expected.name || actual.data_type != expected.data_type
            })
        {
            return Err(invalid(
                "unbound Scene event has an unsupported name or parameter schema",
            ));
        }
        Ok(())
    }
    fn is_ui_resource_binding(
        &self,
        _: blueprint_definition::BindingId,
        resource: Option<&SceneBehaviorResource>,
    ) -> bool {
        resource.is_some_and(
            |resource| matches!(&resource.kind, db::AssetKind::Custom(kind) if kind == "ui"),
        )
    }
    fn resource_from_value(
        &self,
        value: &SemanticValue,
    ) -> Result<SceneBehaviorResource, ProjectCommandError> {
        let reference = blueprint_editor::behavior::parse_resource_reference(value)?;
        let kind = reference
            .expected_kind
            .ok_or_else(|| invalid("Scene resource binding requires an explicit expected_kind"))?;
        let resource = SceneBehaviorResource {
            asset: reference.asset,
            revision: reference.pinned_revision,
            kind,
        };
        self.validate_resource(&resource)?;
        Ok(resource)
    }
    fn validate_resource(
        &self,
        resource: &SceneBehaviorResource,
    ) -> Result<(), ProjectCommandError> {
        if matches!(&resource.kind, db::AssetKind::Custom(name) if name.is_empty() || name.len() > 128)
        {
            return Err(invalid("invalid resource binding kind"));
        }
        Ok(())
    }
    fn validate_local(&self, target: &SceneBehaviorTarget) -> Result<(), ProjectCommandError> {
        self.scene
            .validate_behavior_target(target)
            .map_err(|error| invalid(error.to_string()))
    }
}

pub(crate) fn project_reference(resource: &SceneBehaviorResource) -> ProjectDomainAssetReference {
    ProjectDomainAssetReference {
        asset: resource.asset,
        pinned_revision: resource.revision,
        expected_kind: Some(resource.kind.clone()),
    }
}

pub(crate) fn references(scene: &SceneDocument) -> Vec<ProjectDomainAssetReference> {
    let mut result: Vec<_> = scene
        .attachment
        .iter()
        .flat_map(|a| a.slot.resources.values())
        .map(project_reference)
        .collect();
    if let Some(blueprint_definition::BehaviorSource::Shared { resource, .. }) =
        scene.attachment.as_ref().map(|a| &a.source)
    {
        result.push(project_reference(resource));
    }
    for definition in scene
        .attachment
        .iter()
        .filter_map(|a| a.inline_definition())
    {
        result.extend(blueprint_editor::public_interface::definition_referenced_assets(definition));
    }
    result
}

pub(crate) fn validate_host(
    asset: Option<AssetId>,
    scene: &SceneDocument,
    is_prefab: bool,
) -> Result<(), ProjectCommandError> {
    let host = SceneBehaviorHost {
        asset,
        scene,
        is_prefab,
    };

    if let Some(attachment) = &scene.attachment {
        if let Some(definition) = attachment.inline_definition() {
            blueprint_editor::behavior::validate_behavior_parts(
                definition,
                &attachment.slot,
                &host,
            )?;
        } else {
            // Source declarations require the Project's authorized relation/query resolver.
            for resource in attachment.slot.resources.values() {
                host.validate_resource(resource)?;
            }
            for target in attachment.slot.targets.values() {
                host.validate_local(target)?;
            }
        }
    }
    Ok(())
}

/// New spatial assets start with their own editable, node-free event graph.
pub(crate) fn initial_attachment(asset: AssetId) -> cell_3d::document::SceneBehaviorAttachment {
    let owner = asset.into_raw();
    let ids = cell_id::NamespacedIdGenerator::new(owner);
    blueprint_editor::BehaviorAttachment::from_inline(
        ids.derive("behavior/default-slot"),
        blueprint_editor::behavior::deterministic_initial_behavior(owner),
    )
}
