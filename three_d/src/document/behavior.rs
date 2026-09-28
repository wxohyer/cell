//! Typed owner-local author bindings. Project references retain their existing db identities.
use super::{SceneComponentId, SceneDocument, SceneDocumentError, SceneEntityId};
use blueprint_definition::EmbeddedBehavior;
use db::{AssetId, AssetKind, AssetRevisionId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneBehaviorResource {
    pub asset: AssetId,
    pub revision: Option<AssetRevisionId>,
    pub kind: AssetKind,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SceneBehaviorTarget {
    Entity {
        entity: SceneEntityId,
    },
    Component {
        entity: SceneEntityId,
        component: SceneComponentId,
    },
}
pub type SceneEmbeddedBehavior = EmbeddedBehavior<SceneBehaviorResource, SceneBehaviorTarget>;

impl SceneDocument {
    pub(crate) fn validate_behavior(&self) -> Result<(), SceneDocumentError> {
        let Some(behavior) = &self.behavior else {
            return Ok(());
        };
        if self.schema_version < super::SCENE_BEHAVIOR_SCHEMA_VERSION {
            return Err(SceneDocumentError::InvalidBehavior(
                "behavior requires Scene schema 6".into(),
            ));
        }
        // Definition structure and budgets are validated by the shared pure definition.
        behavior
            .validate(blueprint_definition::DefinitionLimits::default())
            .map_err(|error| SceneDocumentError::InvalidBehavior(error.to_string()))?;
        for resource in behavior.slot.resources.values() {
            if matches!(&resource.kind, AssetKind::Custom(value) if value.is_empty() || value.len() > 128)
            {
                return Err(SceneDocumentError::InvalidBehavior(
                    "invalid resource kind declaration".into(),
                ));
            }
        }
        for target in behavior.slot.targets.values() {
            self.validate_behavior_target(target)?;
        }
        Ok(())
    }

    pub fn validate_behavior_target(
        &self,
        target: &SceneBehaviorTarget,
    ) -> Result<(), SceneDocumentError> {
        let (entity, component) = match target {
            SceneBehaviorTarget::Entity { entity } => (*entity, None),
            SceneBehaviorTarget::Component { entity, component } => (*entity, Some(*component)),
        };
        let owner = self.entities.get(&entity).ok_or_else(|| {
            SceneDocumentError::InvalidBehavior("behavior target entity is absent".into())
        })?;
        if let Some(id) = component {
            if !owner.components.contains(&id)
                || self
                    .components
                    .get(&id)
                    .is_none_or(|value| value.entity != entity)
            {
                return Err(SceneDocumentError::InvalidBehavior(
                    "behavior target component owner mismatch".into(),
                ));
            }
        }
        Ok(())
    }
}
