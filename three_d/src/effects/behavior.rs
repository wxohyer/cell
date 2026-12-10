//! Typed owner-local author bindings for Effect assets.
use super::EffectAsset;
use crate::asset::{AssetError, AssetResult, LocalId};
use db::{AssetId, AssetKind, AssetRevisionId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectBehaviorResource {
    pub asset: AssetId,
    pub revision: Option<AssetRevisionId>,
    pub kind: AssetKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum EffectBehaviorTarget {
    Anchor { id: LocalId },
    Emitter { id: LocalId },
}

pub fn effect_anchor_object_id(owner: cell_id::CellId, id: &LocalId) -> cell_id::CellId {
    cell_id::NamespacedIdGenerator::new(owner).derive_raw(format!("effect/anchor/{}", id.as_str()))
}

pub fn effect_emitter_object_id(owner: cell_id::CellId, id: &LocalId) -> cell_id::CellId {
    cell_id::NamespacedIdGenerator::new(owner)
        .derive_raw(format!("effect/emitter/{}", id.as_str()))
}

impl EffectBehaviorTarget {
    pub fn runtime_object_id(&self, owner: cell_id::CellId) -> cell_id::CellId {
        match self {
            Self::Anchor { id } => effect_anchor_object_id(owner, id),
            Self::Emitter { id } => effect_emitter_object_id(owner, id),
        }
    }
}

pub type EffectBehaviorAttachment =
    blueprint_definition::BehaviorAttachment<EffectBehaviorResource, EffectBehaviorTarget>;

impl EffectAsset {
    pub(crate) fn validate_behavior(&self) -> AssetResult<()> {
        if let Some(attachment) = &self.attachment {
            blueprint_definition::validate_unresolved_attachment(attachment, Default::default())
                .map_err(|_| AssetError::Invalid("invalid effect behavior attachment"))?;
            if let Some(definition) = attachment.inline_definition() {
                attachment
                    .validate_resolved(definition, Default::default())
                    .map_err(|_| AssetError::Invalid("invalid inline effect behavior"))?;
            } else if let blueprint_definition::BehaviorSource::Shared { resource, .. } =
                &attachment.source
                && resource.kind != AssetKind::Custom("blueprint_library".into())
            {
                return Err(AssetError::Invalid(
                    "shared effect behavior source requires blueprint_library kind",
                ));
            }
            let budget = blueprint_definition::DefinitionLimits::default();
            if attachment
                .slot
                .resources
                .len()
                .saturating_add(attachment.slot.targets.len())
                .saturating_add(attachment.slot.initial_values.len())
                > budget.declarations
            {
                return Err(AssetError::Budget);
            }
            for resource in attachment.slot.resources.values() {
                if matches!(
                    &resource.kind,
                    AssetKind::Custom(value) if value.is_empty() || value.len() > 128
                ) {
                    return Err(AssetError::Invalid("invalid effect behavior resource kind"));
                }
            }
            for target in attachment.slot.targets.values() {
                self.validate_behavior_target(target)?;
            }
        }
        Ok(())
    }

    pub fn validate_behavior_target(&self, target: &EffectBehaviorTarget) -> AssetResult<()> {
        match target {
            EffectBehaviorTarget::Anchor { id } => {
                if !self.anchors.iter().any(|anchor| &anchor.id == id) {
                    return Err(AssetError::Invalid("effect behavior target anchor is absent"));
                }
            }
            EffectBehaviorTarget::Emitter { id } => {
                if !self.emitters.iter().any(|emitter| &emitter.id == id) {
                    return Err(AssetError::Invalid(
                        "effect behavior target emitter is absent",
                    ));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        asset::{AssetData, AssetDocument},
        effects::ops::ParticlePreset,
    };
    use blueprint_definition::{
        BehaviorAttachment, BehaviorSource, BindingDeclaration, BindingKind, BlueprintDefinition,
        EmbeddedBehavior,
    };
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use std::collections::BTreeMap;

    #[test]
    fn effect_inline_attachment_roundtrips_and_strips_on_freeze() {
        let mut ids = SequenceIdGenerator::new(81_000_000);
        let mut effect = ParticlePreset::Fountain.build("Blueprint FX");
        let anchor_id = effect.anchors[0].id.clone();
        let binding_id = ids.generate();
        let mut definition = BlueprintDefinition::new(ids.generate());
        definition.bindings.push(BindingDeclaration {
            id: binding_id,
            name: "root_anchor".into(),
            kind: BindingKind::LocalTarget,
        });
        let mut attachment = BehaviorAttachment::from_inline(
            ids.generate(),
            EmbeddedBehavior {
                definition,
                slot: Default::default(),
            },
        );
        attachment
            .slot
            .targets
            .insert(binding_id, EffectBehaviorTarget::Anchor { id: anchor_id });
        effect.attachment = Some(attachment);

        let document = AssetDocument::new(AssetData::Effect(effect));
        let encoded = document.encode().unwrap();
        let decoded = AssetDocument::decode(&encoded).unwrap();
        assert_eq!(decoded, document);

        let frozen = document
            .freeze_runtime_references(&BTreeMap::new())
            .unwrap();
        let AssetData::Effect(frozen_effect) = frozen.data else {
            panic!("expected effect");
        };
        assert!(frozen_effect.attachment.is_none());
    }

    #[test]
    fn effect_behavior_rejects_missing_target_and_wrong_shared_kind() {
        let mut ids = SequenceIdGenerator::new(82_000_000);
        let mut effect = ParticlePreset::Fountain.build("Invalid FX");
        let binding_id = ids.generate();
        let mut definition = BlueprintDefinition::new(ids.generate());
        definition.bindings.push(BindingDeclaration {
            id: binding_id,
            name: "missing_emitter".into(),
            kind: BindingKind::LocalTarget,
        });
        let mut attachment = BehaviorAttachment::from_inline(
            ids.generate(),
            EmbeddedBehavior {
                definition,
                slot: Default::default(),
            },
        );
        attachment.slot.targets.insert(
            binding_id,
            EffectBehaviorTarget::Emitter {
                id: LocalId::new("does_not_exist").unwrap(),
            },
        );
        effect.attachment = Some(attachment);
        assert!(effect.validate().is_err());

        effect.attachment = Some(BehaviorAttachment {
            slot_id: ids.generate(),
            source: BehaviorSource::Shared {
                resource: EffectBehaviorResource {
                    asset: ids.generate(),
                    revision: None,
                    kind: AssetKind::Blueprint,
                },
                definition: ids.generate(),
            },
            slot: Default::default(),
        });
        assert!(effect.validate().is_err());
    }

    #[test]
    fn effect_behavior_references_and_remap_work() {
        let mut ids = SequenceIdGenerator::new(83_000_000);
        let lib_old = ids.generate();
        let lib_new = ids.generate();
        let mut effect = ParticlePreset::Fountain.build("Shared FX");
        effect.attachment = Some(BehaviorAttachment {
            slot_id: ids.generate(),
            source: BehaviorSource::Shared {
                resource: EffectBehaviorResource {
                    asset: lib_old,
                    revision: None,
                    kind: AssetKind::Custom("blueprint_library".into()),
                },
                definition: ids.generate(),
            },
            slot: Default::default(),
        });

        let mut doc = AssetDocument::new(AssetData::Effect(effect));
        let refs = doc.references();
        assert!(refs.iter().any(|(r, k)| {
            r.asset == lib_old && *k == AssetKind::Custom("blueprint_library".into())
        }));

        doc.remap_assets(&BTreeMap::from([(lib_old, lib_new)]))
            .unwrap();
        let refs = doc.references();
        assert!(refs.iter().any(|(r, _)| r.asset == lib_new));
    }
}
