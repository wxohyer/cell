//! Scene/Prefab author capabilities for one owner-level embedded definition.
use blueprint_definition::EventParameterSpec;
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
        SemanticValue::List(
            self.owner_events()
                .iter()
                .map(|event| {
                    SemanticValue::Object(std::collections::BTreeMap::from([
                        (
                            "behavior.event".parse().unwrap(),
                            SemanticValue::Text((*event).into()),
                        ),
                        (
                            "behavior.target_kind".parse().unwrap(),
                            SemanticValue::Text("owner".into()),
                        ),
                        (
                            "behavior.target_required".parse().unwrap(),
                            SemanticValue::Bool(false),
                        ),
                        (
                            "behavior.target_allowed".parse().unwrap(),
                            SemanticValue::Bool(false),
                        ),
                        (
                            "behavior.parameters".parse().unwrap(),
                            SemanticValue::List(Vec::new()),
                        ),
                    ]))
                })
                .collect(),
        )
    }
}

fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidTarget, message)
}
impl BehaviorHost<SceneBehaviorResource, SceneBehaviorTarget> for SceneBehaviorHost<'_> {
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
        let supported = self.owner_events().contains(&event);
        if !supported || target.is_some() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "only declared owner lifecycle events are supported; entity/component event capabilities are not implemented",
            ));
        }
        Ok(Vec::new())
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
pub(crate) fn migration_slot(
    asset: AssetId,
    scene: &SceneDocument,
) -> blueprint_definition::BehaviorSlotId {
    let definition = scene
        .behavior
        .as_ref()
        .map(|b| b.definition.id.to_string())
        .unwrap_or_else(|| "empty".into());
    cell_id::NamespacedIdGenerator::new(*asset.as_raw())
        .derive(format!("scene/migration/v7/slot/{definition}"))
}
pub(crate) fn references(scene: &SceneDocument) -> Vec<ProjectDomainAssetReference> {
    let mut result: Vec<_> = scene
        .behavior
        .iter()
        .flat_map(|b| b.slot.resources.values())
        .chain(
            scene
                .attachment
                .iter()
                .flat_map(|a| a.slot.resources.values()),
        )
        .map(project_reference)
        .collect();
    if let Some(blueprint_definition::BehaviorSource::Shared { resource, .. }) =
        scene.attachment.as_ref().map(|a| &a.source)
    {
        result.push(project_reference(resource));
    }
    for definition in scene.behavior.iter().map(|b| &b.definition).chain(
        scene
            .attachment
            .iter()
            .filter_map(|a| a.inline_definition()),
    ) {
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
    if let Some(behavior) = &scene.behavior {
        blueprint_editor::behavior::validate_behavior_content(behavior, &host)?;
    }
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
