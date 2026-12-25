//! A shared source never contains a second copy of its definition. Hosts resolve
//! the resource with their authorized exact-version reader before validating a slot.
use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum BehaviorSource<R> {
    Inline {
        definition: Box<BlueprintDefinition>,
    },
    Shared {
        resource: R,
        definition: DefinitionId,
    },
}

impl<R> BehaviorSource<R> {
    pub fn definition_id(&self) -> DefinitionId {
        match self {
            Self::Inline { definition } => definition.id,
            Self::Shared { definition, .. } => *definition,
        }
    }
    pub fn inline_definition(&self) -> Option<&BlueprintDefinition> {
        match self {
            Self::Inline { definition } => Some(definition),
            Self::Shared { .. } => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    deny_unknown_fields,
    bound(deserialize = "R: Deserialize<'de>, L: Deserialize<'de>")
)]
pub struct BehaviorAttachment<R, L> {
    pub slot_id: BehaviorSlotId,
    pub source: BehaviorSource<R>,
    pub slot: BehaviorSlot<R, L>,
}

impl<R, L> BehaviorAttachment<R, L> {
    /// Construct an Inline attachment from a pure Definition/Slot author bundle.
    pub fn from_inline(slot_id: BehaviorSlotId, inline: EmbeddedBehavior<R, L>) -> Self {
        Self {
            slot_id,
            source: BehaviorSource::Inline {
                definition: Box::new(inline.definition),
            },
            slot: inline.slot,
        }
    }

    /// `resolved` must come from the host's trusted source resolver. This pure
    /// check does not confer authorization on the generic resource reference.
    pub fn validate_resolved(
        &self,
        resolved: &BlueprintDefinition,
        limits: DefinitionLimits,
    ) -> Result<(), DefinitionError> {
        if self.source.definition_id() != resolved.id
            || self
                .source
                .inline_definition()
                .is_some_and(|inline| inline != resolved)
        {
            return Err(DefinitionError::InvalidDeclaration(
                "attachment definition source mismatch".into(),
            ));
        }
        validate_behavior_slot(resolved, &self.slot, limits)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LibraryHostKind {
    Utility,
    Blueprint,
    Ui,
    Scene,
    Prefab,
    Effect,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum BindingRequirement<R> {
    Local {
        object_kind: ObjectKind,
    },
    Resource {
        resource_kind: ResourceKind,
        default: Option<R>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, bound(deserialize = "R: Deserialize<'de>"))]
pub struct LibraryRequirements<R> {
    pub host_kind: LibraryHostKind,
    #[serde(deserialize_with = "crate::data::deserialize_unique_map")]
    pub bindings: BTreeMap<BindingId, BindingRequirement<R>>,
}

impl<R> LibraryRequirements<R> {
    /// Validate abstract categories and declaration ownership. Concrete Widget
    /// methods, protected input and resource rights are checked by the host.
    pub fn validate(
        &self,
        definition: &BlueprintDefinition,
        limits: DefinitionLimits,
    ) -> Result<(), DefinitionError> {
        definition.validate(limits)?;
        if self.bindings.len() > limits.declarations {
            return Err(DefinitionError::Budget);
        }
        if self.bindings.len() != definition.bindings.len() {
            return Err(DefinitionError::InvalidBinding);
        }
        for binding in &definition.bindings {
            let requirement = self
                .bindings
                .get(&binding.id)
                .ok_or(DefinitionError::InvalidBinding)?;
            match (binding.kind, requirement) {
                (BindingKind::Resource, BindingRequirement::Resource { .. }) => {}
                (BindingKind::LocalTarget, BindingRequirement::Local { object_kind }) => {
                    let valid = match self.host_kind {
                        LibraryHostKind::Utility | LibraryHostKind::Blueprint => false,
                        LibraryHostKind::Ui => {
                            matches!(object_kind, ObjectKind::UiInstance | ObjectKind::UiWidget)
                        }
                        LibraryHostKind::Scene => matches!(
                            object_kind,
                            ObjectKind::SceneInstance
                                | ObjectKind::PrefabInstance
                                | ObjectKind::Entity
                                | ObjectKind::Component
                                | ObjectKind::Animator
                                | ObjectKind::AudioSource
                        ),
                        LibraryHostKind::Prefab => matches!(
                            object_kind,
                            ObjectKind::PrefabInstance
                                | ObjectKind::Entity
                                | ObjectKind::Component
                                | ObjectKind::Animator
                                | ObjectKind::AudioSource
                        ),
                        LibraryHostKind::Effect => matches!(
                            object_kind,
                            ObjectKind::EffectInstance
                                | ObjectKind::EffectAnchor
                                | ObjectKind::EffectEmitter
                                | ObjectKind::EffectParticleSystem
                                | ObjectKind::EffectFireSimulation
                                | ObjectKind::EffectFireEmitter
                                | ObjectKind::EffectSound
                        ),
                    };
                    if !valid {
                        return Err(DefinitionError::InvalidBinding);
                    }
                }
                _ => return Err(DefinitionError::InvalidBinding),
            }
        }
        for node in definition.graphs.iter().flat_map(|graph| &graph.data.nodes) {
            let NodeProperty::LibraryCall(property) = &node.property else {
                continue;
            };
            if property.is_unselected() {
                continue;
            }
            let (_, function, _) = definition.library_callable(property)?;
            let Some(context) = function.host_context else {
                continue;
            };
            if let Some(LibraryContextTarget::PublicInterface { import }) = property.context_target
            {
                let imported = definition
                    .imports
                    .iter()
                    .find(|i| i.id == import)
                    .ok_or(DefinitionError::InvalidBinding)?;
                if !matches!(
                    self.bindings.get(&imported.binding),
                    Some(BindingRequirement::Resource {
                        resource_kind: ResourceKind::Ui,
                        ..
                    })
                ) {
                    return Err(DefinitionError::InvalidBinding);
                }
            }
            // B2b opens only a Scene receiver. A Prefab's ordinary Animator
            // requirements do not make its bound library contexts executable.
            if context.bound_object_kind() == Some(ObjectKind::Animator)
                && self.host_kind != LibraryHostKind::Scene
            {
                return Err(DefinitionError::InvalidBinding);
            }
            if let Some(LibraryContextTarget::Binding { binding }) = property.context_target
                && !matches!(
                    self.bindings.get(&binding),
                    Some(BindingRequirement::Local { object_kind })
                        if Some(*object_kind) == context.bound_object_kind()
                )
            {
                return Err(DefinitionError::InvalidBinding);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn explicit_inline_conversion_preserves_definition_slot_and_allocated_identity() {
        let mut ids = SequenceIdGenerator::new(92_000_000);
        let definition = BlueprintDefinition::new(ids.generate());
        let slot_id = ids.generate();
        let attachment: BehaviorAttachment<u64, u64> = BehaviorAttachment::from_inline(
            slot_id,
            EmbeddedBehavior {
                definition: definition.clone(),
                slot: Default::default(),
            },
        );
        assert_eq!(attachment.slot_id, slot_id);
        assert_eq!(attachment.source.inline_definition(), Some(&definition));
        attachment
            .validate_resolved(&definition, Default::default())
            .unwrap();
        let mut conflicting = definition.clone();
        conflicting.id = ids.generate();
        assert!(
            attachment
                .validate_resolved(&conflicting, Default::default())
                .is_err()
        );
        conflicting.id = definition.id;
        conflicting.variables.push(VariableDeclaration {
            id: ids.generate(),
            name: "another body".into(),
            data_type: PinType::Number,
            default: AuthorValue::Number(0.),
        });
        assert!(
            attachment
                .validate_resolved(&conflicting, Default::default())
                .is_err()
        );
    }

    #[test]
    fn shared_source_checks_exact_definition_and_host_slot_symbols() {
        let mut ids = SequenceIdGenerator::new(93_000_000);
        let definition = BlueprintDefinition::new(ids.generate());
        let mut attachment: BehaviorAttachment<u64, u64> = BehaviorAttachment {
            slot_id: ids.generate(),
            source: BehaviorSource::Shared {
                resource: 11,
                definition: definition.id,
            },
            slot: Default::default(),
        };
        assert!(attachment.source.inline_definition().is_none());
        attachment
            .validate_resolved(&definition, Default::default())
            .unwrap();
        attachment.slot.targets.insert(ids.generate(), 12);
        assert!(
            attachment
                .validate_resolved(&definition, Default::default())
                .is_err()
        );
    }

    #[test]
    fn library_local_contracts_use_the_declared_host_family_and_exact_binding_set() {
        let mut ids = SequenceIdGenerator::new(94_000_000);
        let mut definition = BlueprintDefinition::new(ids.generate());
        let binding = ids.generate();
        definition.bindings.push(BindingDeclaration {
            id: binding,
            name: "target".into(),
            kind: BindingKind::LocalTarget,
        });
        let mut requirements: LibraryRequirements<u64> = LibraryRequirements {
            host_kind: LibraryHostKind::Ui,
            bindings: [(
                binding,
                BindingRequirement::Local {
                    object_kind: ObjectKind::UiWidget,
                },
            )]
            .into(),
        };
        requirements
            .validate(&definition, Default::default())
            .unwrap();
        requirements.host_kind = LibraryHostKind::Scene;
        assert!(
            requirements
                .validate(&definition, Default::default())
                .is_err()
        );
        requirements.host_kind = LibraryHostKind::Ui;
        requirements.bindings.insert(
            ids.generate(),
            BindingRequirement::Local {
                object_kind: ObjectKind::UiWidget,
            },
        );
        assert!(
            requirements
                .validate(&definition, Default::default())
                .is_err()
        );
    }
}

/// A library owns code and abstract binding contracts, never a host object tree or Slot.
pub const BLUEPRINT_LIBRARY_SCHEMA_ID: &str = "cell.blueprint_library";
pub const BLUEPRINT_LIBRARY_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, bound(deserialize = "R:Deserialize<'de>"))]
pub struct BlueprintLibraryDocument<R> {
    pub schema_id: String,
    pub schema_version: u32,
    pub definition: BlueprintDefinition,
    pub requirements: LibraryRequirements<R>,
}
impl<R> BlueprintLibraryDocument<R> {
    pub fn new(definition: BlueprintDefinition, requirements: LibraryRequirements<R>) -> Self {
        Self {
            schema_id: BLUEPRINT_LIBRARY_SCHEMA_ID.into(),
            schema_version: BLUEPRINT_LIBRARY_SCHEMA_VERSION,
            definition,
            requirements,
        }
    }
    pub fn validate(&self, limits: DefinitionLimits) -> Result<(), DefinitionError> {
        if self.schema_id != BLUEPRINT_LIBRARY_SCHEMA_ID
            || self.schema_version != BLUEPRINT_LIBRARY_SCHEMA_VERSION
        {
            return Err(DefinitionError::InvalidDeclaration(
                "unsupported Blueprint Library schema".into(),
            ));
        }
        self.requirements.validate(&self.definition, limits)?;
        if self.requirements.host_kind == LibraryHostKind::Utility
            && self
                .definition
                .graphs
                .iter()
                .flat_map(|g| &g.data.nodes)
                .any(|node| {
                    matches!(
                        node.template,
                        NodeTemplate::HostQuery
                            | NodeTemplate::HostCommand
                            | NodeTemplate::HostTask
                            | NodeTemplate::SelfValue
                            | NodeTemplate::OwnerValue
                    ) || match &node.property {
                        NodeProperty::LibraryCall(property) => self
                            .definition
                            .library_callable(property)
                            .is_ok_and(|(_, spec, _)| {
                                spec.effect != function_library::CallableEffect::Compute
                                    || !spec.capabilities.is_empty()
                            }),
                        _ => false,
                    }
                })
        {
            return Err(DefinitionError::InvalidDeclaration("Utility Library is host-free; choose an explicit host family for host operations or Self/Owner".into()));
        }
        for handler in &self.definition.handlers {
            if handler.host_event == "behavior.custom" {
                continue;
            }
            let allowed = match self.requirements.host_kind {
                LibraryHostKind::Utility => &[][..],
                LibraryHostKind::Blueprint => &["blueprint.ready", "blueprint.closed"][..],
                LibraryHostKind::Ui => &[
                    "ui.mount",
                    "ui.unmount",
                    "ui.activate",
                    "ui.value_changed",
                    "ui.edit_confirmed",
                    "ui.submitted",
                ][..],
                LibraryHostKind::Scene => &["scene.ready", "scene.closed", "audio.ended"][..],
                LibraryHostKind::Prefab => &["prefab.ready", "prefab.closed", "audio.ended"][..],
                LibraryHostKind::Effect => &["effect.ready", "effect.closed", "effect.completed"][..],
            };
            if !allowed.contains(&handler.host_event.as_str()) {
                return Err(DefinitionError::InvalidDeclaration(
                    "library host event is not a registered family capability".into(),
                ));
            }
            let local = matches!(
                handler.host_event.as_str(),
                "ui.activate"
                    | "ui.value_changed"
                    | "ui.edit_confirmed"
                    | "ui.submitted"
                    | "audio.ended"
            );
            if local != handler.target.is_some() {
                return Err(DefinitionError::InvalidDeclaration(
                    "library event target requirement mismatch".into(),
                ));
            }
            if handler.host_event == "audio.ended" {
                let target = handler.target.ok_or(DefinitionError::InvalidBinding)?;
                if !matches!(
                    self.requirements.bindings.get(&target),
                    Some(BindingRequirement::Local {
                        object_kind: ObjectKind::AudioSource
                    })
                ) {
                    return Err(DefinitionError::InvalidBinding);
                }
                let event = self
                    .definition
                    .events
                    .iter()
                    .find(|event| event.id == handler.event)
                    .ok_or(DefinitionError::InvalidBinding)?;
                if event.parameters.len() != 2
                    || event.parameters[0].name != "serial"
                    || event.parameters[0].data_type != crate::PinType::Integer
                    || event.parameters[1].name != "reason"
                    || event.parameters[1].data_type != crate::PinType::Text
                {
                    return Err(DefinitionError::InvalidDeclaration(
                        "audio.ended requires serial: Integer and reason: Text".into(),
                    ));
                }
            }
        }
        Ok(())
    }
}
pub struct ExtractedBehavior<R, L, LibraryR = R> {
    pub owner: BehaviorAttachment<R, L>,
    pub library: BlueprintLibraryDocument<LibraryR>,
}
/// Moving extraction keeps the actual Slot identity, moves declaration ownership,
/// and leaves only a resource pointer in the host current image.
pub fn extract_inline_attachment<R: Clone, L: Clone, LibraryR>(
    attachment: &BehaviorAttachment<R, L>,
    shared_resource: R,
    requirements: LibraryRequirements<LibraryR>,
) -> Result<ExtractedBehavior<R, L, LibraryR>, DefinitionError> {
    let BehaviorSource::Inline { definition } = &attachment.source else {
        return Err(DefinitionError::InvalidDeclaration(
            "only an owned Inline definition can be extracted".into(),
        ));
    };
    attachment.validate_resolved(definition, Default::default())?;
    let library = BlueprintLibraryDocument {
        schema_id: BLUEPRINT_LIBRARY_SCHEMA_ID.into(),
        schema_version: BLUEPRINT_LIBRARY_SCHEMA_VERSION,
        definition: definition.as_ref().clone(),
        requirements,
    };
    library.validate(Default::default())?;
    let owner = BehaviorAttachment {
        slot_id: attachment.slot_id,
        source: BehaviorSource::Shared {
            resource: shared_resource,
            definition: definition.id,
        },
        slot: attachment.slot.clone(),
    };
    Ok(ExtractedBehavior { owner, library })
}
impl<R> BehaviorSource<R> {
    pub fn inline_definition_mut(&mut self) -> Option<&mut BlueprintDefinition> {
        match self {
            Self::Inline { definition } => Some(definition),
            Self::Shared { .. } => None,
        }
    }
}
impl<R, L> BehaviorAttachment<R, L> {
    pub fn definition_id(&self) -> DefinitionId {
        self.source.definition_id()
    }
    pub fn inline_definition(&self) -> Option<&BlueprintDefinition> {
        self.source.inline_definition()
    }
    pub fn inline_definition_mut(&mut self) -> Option<&mut BlueprintDefinition> {
        self.source.inline_definition_mut()
    }
}

/// Pure codec boundary for an unresolved Shared reference. It checks bounded
/// slot literal shape without fabricating a source definition or granting rights.
pub fn validate_unresolved_attachment<R, L>(
    attachment: &BehaviorAttachment<R, L>,
    limits: DefinitionLimits,
) -> Result<(), DefinitionError> {
    if let Some(definition) = attachment.inline_definition() {
        return attachment.validate_resolved(definition, limits);
    }
    validate_unresolved_slot(&attachment.slot, limits)
}
pub fn validate_unresolved_slot<R, L>(
    slot: &BehaviorSlot<R, L>,
    limits: DefinitionLimits,
) -> Result<(), DefinitionError> {
    if slot
        .initial_values
        .len()
        .saturating_add(slot.resources.len())
        .saturating_add(slot.targets.len())
        > limits.declarations
    {
        return Err(DefinitionError::Budget);
    }
    let mut bytes = 0usize;
    let mut nodes = 0usize;
    let mut work: Vec<_> = slot
        .initial_values
        .values()
        .map(|v| (v, 0usize, false))
        .collect();
    while let Some((value, depth, nested)) = work.pop() {
        nodes = nodes.saturating_add(1);
        if depth > MAX_TYPE_DEPTH || nodes > limits.ports {
            return Err(DefinitionError::Budget);
        }
        match value {
            AuthorValue::Array { ty, items } => {
                value.validate_type(*ty)?;
                if items.len() > MAX_ARRAY_ITEMS {
                    return Err(DefinitionError::Budget);
                }
                work.extend(items.iter().map(|v| (v, depth + 1, true)));
            }
            AuthorValue::Struct { ty, fields } => {
                value.validate_type(*ty)?;
                if fields.len() > MAX_TYPE_MEMBERS {
                    return Err(DefinitionError::Budget);
                }
                work.extend(fields.values().map(|v| (v, depth + 1, true)));
            }
            AuthorValue::Enum { ty, .. } => value.validate_type(*ty)?,
            AuthorValue::Binding(_) if nested => return Err(DefinitionError::InvalidBinding),
            AuthorValue::None => {}
            _ => {
                value.validate_type(value.data_type().unwrap_or(PinType::Any))?;
                bytes = bytes.saturating_add(value.text_bytes());
            }
        }
        if bytes > limits.text_bytes {
            return Err(DefinitionError::Budget);
        }
    }
    Ok(())
}
