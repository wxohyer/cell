//! Effect author capabilities, semantic references, and shared attachment helpers.
use blueprint_definition::{
    BehaviorSource, BindingRequirement, EventParameterSpec, LibraryHostKind, ObjectKind,
};
use blueprint_editor::behavior::BehaviorHost;
use cell_3d::asset::LocalId;
use cell_3d::effects::{
    EffectAsset, EffectBehaviorAttachment, EffectBehaviorResource, EffectBehaviorTarget,
};
use cell_project::{
    ProjectCommandError, ProjectDomainAssetReference, ProjectDomainDescriptors,
    ProjectDomainRelationCheck, ProjectErrorCode,
};
use cell_semantics::{SemanticName, SemanticPath, SemanticRef, SemanticSnapshot, SemanticValue};
use db::{AssetId, AssetKind};

fn n(s: &str) -> SemanticName {
    s.parse().expect("valid effect semantic name")
}

fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidTarget, message)
}

pub fn effect_anchor_ref(asset: AssetId, id: &LocalId) -> SemanticRef {
    SemanticRef::document_path(
        n("effect.anchor"),
        asset.into_raw(),
        SemanticPath::new(format!("effect/anchor/{}", id.as_str())).expect("valid anchor path"),
    )
}

pub fn effect_emitter_ref(asset: AssetId, id: &LocalId) -> SemanticRef {
    SemanticRef::document_path(
        n("effect.emitter"),
        asset.into_raw(),
        SemanticPath::new(format!("effect/emitter/{}", id.as_str())).expect("valid emitter path"),
    )
}

pub fn effect_sound_ref(asset: AssetId, id: &LocalId) -> SemanticRef {
    SemanticRef::document_path(
        n("effect.sound"),
        asset.into_raw(),
        SemanticPath::new(format!("effect/sound/{}", id.as_str())).expect("valid sound path"),
    )
}

pub fn effect_particle_system_ref(asset: AssetId, id: &LocalId) -> SemanticRef {
    SemanticRef::document_path(
        n("effect.particle_system"),
        asset.into_raw(),
        SemanticPath::new(format!("effect/particle_system/{}", id.as_str()))
            .expect("valid particle system path"),
    )
}

pub fn effect_fire_simulation_ref(asset: AssetId, id: &LocalId) -> SemanticRef {
    SemanticRef::document_path(
        n("effect.fire_simulation"),
        asset.into_raw(),
        SemanticPath::new(format!("effect/fire_simulation/{}", id.as_str()))
            .expect("valid fire simulation path"),
    )
}

pub fn effect_fire_emitter_ref(asset: AssetId, system: &LocalId, object: &LocalId) -> SemanticRef {
    SemanticRef::document_path(
        n("effect.fire_emitter"),
        asset.into_raw(),
        SemanticPath::new(format!(
            "effect/fire_emitter/{}/{}",
            system.as_str(),
            object.as_str()
        ))
        .expect("valid fire emitter path"),
    )
}

pub(crate) struct EffectBehaviorHost<'a> {
    pub asset: Option<AssetId>,
    pub effect: &'a EffectAsset,
}

impl EffectBehaviorHost<'_> {
    pub(crate) fn owner_events(&self) -> &'static [&'static str] {
        &["effect.ready", "effect.closed", "effect.completed"]
    }

    pub(crate) fn event_catalog(&self) -> SemanticValue {
        let events = self
            .owner_events()
            .iter()
            .map(|event| event_descriptor(event, "owner", false, Vec::new()))
            .collect();
        SemanticValue::List(events)
    }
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

pub(crate) fn local_kind(
    effect: &EffectAsset,
    target: &EffectBehaviorTarget,
) -> Result<ObjectKind, ProjectCommandError> {
    effect
        .validate_behavior_target(target)
        .map_err(|e| invalid(e.to_string()))?;
    Ok(target.object_kind())
}

impl BehaviorHost<EffectBehaviorResource, EffectBehaviorTarget> for EffectBehaviorHost<'_> {
    fn library_host_kind(&self) -> Option<LibraryHostKind> {
        Some(LibraryHostKind::Effect)
    }

    fn local_object_kind(
        &self,
        target: &EffectBehaviorTarget,
    ) -> Result<ObjectKind, ProjectCommandError> {
        local_kind(self.effect, target)
    }

    fn share_local_reference(
        &self,
        existing: &EffectBehaviorTarget,
        incoming: &EffectBehaviorTarget,
    ) -> bool {
        existing == incoming
    }

    fn local_from_reference(
        &self,
        reference: &SemanticRef,
    ) -> Result<EffectBehaviorTarget, ProjectCommandError> {
        let asset = self
            .asset
            .ok_or_else(|| invalid("local reference resolution requires the owning asset"))?;
        let target = if let Some(anchor) = self
            .effect
            .anchors
            .iter()
            .find(|anchor| effect_anchor_ref(asset, &anchor.id) == *reference)
        {
            EffectBehaviorTarget::Anchor {
                id: anchor.id.clone(),
            }
        } else if let Some(emitter) = self
            .effect
            .emitters()
            .find(|emitter| effect_emitter_ref(asset, &emitter.id) == *reference)
        {
            EffectBehaviorTarget::Emitter {
                id: emitter.id.clone(),
            }
        } else if let Some(sound) = self
            .effect
            .sound_objects()
            .find(|sound| effect_sound_ref(asset, &sound.id) == *reference)
        {
            EffectBehaviorTarget::Sound { id: sound.id }
        } else if let Some(system) = self.effect.systems.iter().find(|system| {
            system.particles().is_some()
                && effect_particle_system_ref(asset, &system.id) == *reference
        }) {
            EffectBehaviorTarget::ParticleSystem {
                id: system.id.clone(),
            }
        } else if let Some(system) = self.effect.systems.iter().find(|system| {
            system.fire().is_some()
                && effect_fire_simulation_ref(asset, &system.id) == *reference
        }) {
            EffectBehaviorTarget::FireSimulation {
                id: system.id.clone(),
            }
        } else if let Some((system_id, object_id)) = self.effect.systems.iter().find_map(|s| {
            let fire = s.fire()?;
            fire.objects.iter().find_map(|obj| {
                (matches!(obj.kind, cell_3d::effects::FireObjectKind::Emitter(_))
                    && effect_fire_emitter_ref(asset, &s.id, &obj.id) == *reference)
                    .then(|| (s.id.clone(), obj.id.clone()))
            })
        }) {
            EffectBehaviorTarget::FireEmitter {
                system: system_id,
                object: object_id,
            }
        } else {
            return Err(invalid(
                "behavior local target must be a complete current anchor/emitter/system/sound reference in the owning Effect",
            ));
        };
        self.validate_local(&target)?;
        Ok(target)
    }

    fn event_schema(
        &self,
        event: &str,
        target: Option<&EffectBehaviorTarget>,
    ) -> Result<Vec<EventParameterSpec>, ProjectCommandError> {
        if !self.owner_events().contains(&event) || target.is_some() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "only declared Effect lifecycle events are supported",
            ));
        }
        Ok(Vec::new())
    }

    fn validate_unbound_event(
        &self,
        _event: &str,
        _parameters: &[blueprint_definition::PortDeclaration],
    ) -> Result<(), ProjectCommandError> {
        Err(invalid(
            "unbound Effect event has an unsupported name or parameter schema",
        ))
    }

    fn is_ui_resource_binding(
        &self,
        _: blueprint_definition::BindingId,
        resource: Option<&EffectBehaviorResource>,
    ) -> bool {
        resource.is_some_and(
            |resource| matches!(&resource.kind, AssetKind::Custom(kind) if kind == "ui"),
        )
    }

    fn resource_from_value(
        &self,
        value: &SemanticValue,
    ) -> Result<EffectBehaviorResource, ProjectCommandError> {
        let reference = blueprint_editor::behavior::parse_resource_reference(value)?;
        let kind = reference
            .expected_kind
            .ok_or_else(|| invalid("Effect resource binding requires an explicit expected_kind"))?;
        let resource = EffectBehaviorResource {
            asset: reference.asset,
            revision: reference.pinned_revision,
            kind,
        };
        self.validate_resource(&resource)?;
        Ok(resource)
    }

    fn validate_resource(
        &self,
        resource: &EffectBehaviorResource,
    ) -> Result<(), ProjectCommandError> {
        if matches!(&resource.kind, AssetKind::Custom(name) if name.is_empty() || name.len() > 128)
        {
            return Err(invalid("invalid resource binding kind"));
        }
        Ok(())
    }

    fn validate_local(&self, target: &EffectBehaviorTarget) -> Result<(), ProjectCommandError> {
        self.effect
            .validate_behavior_target(target)
            .map_err(|error| invalid(error.to_string()))
    }
}

pub(crate) fn project_reference(
    resource: &EffectBehaviorResource,
) -> ProjectDomainAssetReference {
    ProjectDomainAssetReference {
        asset: resource.asset,
        pinned_revision: resource.revision,
        expected_kind: Some(resource.kind.clone()),
    }
}

pub(crate) fn attachment_references(effect: &EffectAsset) -> Vec<ProjectDomainAssetReference> {
    let mut result = Vec::new();
    for definition in effect
        .attachment
        .iter()
        .filter_map(|a| a.inline_definition())
    {
        result.extend(
            blueprint_editor::public_interface::definition_referenced_assets(definition),
        );
    }
    result
}

pub(crate) fn validate_host(
    asset: Option<AssetId>,
    effect: &EffectAsset,
) -> Result<(), ProjectCommandError> {
    let host = EffectBehaviorHost { asset, effect };
    if let Some(attachment) = &effect.attachment {
        if let Some(definition) = attachment.inline_definition() {
            blueprint_editor::behavior::validate_behavior_parts(
                definition,
                &attachment.slot,
                &host,
            )?;
        } else {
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

pub(crate) fn source_requirements(
    effect: &EffectAsset,
    descriptors: &ProjectDomainDescriptors,
) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
    effect
        .attachment
        .as_ref()
        .map_or(Ok(ProjectDomainRelationCheck::Complete), |attachment| {
            blueprint_editor::attachment_resolution::attachment_source_requirements(
                attachment,
                descriptors,
                project_reference,
            )
        })
}

/// Read-only categories from the owning Effect's actual complete local targets.
pub fn effect_library_binding_context(
    effect: &EffectAsset,
) -> Result<blueprint_editor::inspector_schema::LibraryBindingContext, ProjectCommandError> {
    let bindings = effect
        .attachment
        .as_ref()
        .map(|attachment| {
            attachment
                .slot
                .targets
                .iter()
                .map(|(binding, target)| Ok((*binding, local_kind(effect, target)?)))
                .collect::<Result<std::collections::BTreeMap<_, _>, ProjectCommandError>>()
        })
        .transpose()?
        .unwrap_or_default();
    Ok(blueprint_editor::inspector_schema::LibraryBindingContext {
        host_kind: LibraryHostKind::Effect,
        public_ui_imports: effect
            .attachment
            .as_ref()
            .and_then(|attachment| {
                attachment
                    .inline_definition()
                    .map(|definition| (attachment, definition))
            })
            .map(|(attachment, definition)| {
                definition
                    .imports
                    .iter()
                    .filter(|import| {
                        attachment
                            .slot
                            .resources
                            .get(&import.binding)
                            .is_some_and(|resource| {
                                matches!(&resource.kind, AssetKind::Custom(kind) if kind == "ui")
                            })
                    })
                    .map(|import| import.id)
                    .collect()
            })
            .unwrap_or_default(),
        bindings,
    })
}

pub(crate) fn validate_resolved(
    asset: AssetId,
    effect: &EffectAsset,
    descriptors: &ProjectDomainDescriptors,
) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
    let Some(attachment) = &effect.attachment else {
        return Ok(ProjectDomainRelationCheck::Complete);
    };
    let requirement = source_requirements(effect, descriptors)?;
    if !matches!(requirement, ProjectDomainRelationCheck::Complete) {
        return Ok(requirement);
    }
    let imports = match &attachment.source {
        BehaviorSource::Inline { definition } => {
            blueprint_editor::behavior::validate_behavior_parts(
                definition,
                &attachment.slot,
                &EffectBehaviorHost {
                    asset: Some(asset),
                    effect,
                },
            )?;
            blueprint_editor::public_interface::validate_interface_imports_parts(
                definition,
                &attachment.slot,
                descriptors,
                project_reference,
            )?
        }
        BehaviorSource::Shared { .. } => {
            let source = blueprint_editor::attachment_resolution::resolve_attachment_definition(
                attachment,
                descriptors,
                project_reference,
            )?;
            let requirements = source
                .requirements
                .as_ref()
                .ok_or_else(|| invalid("Shared source has no host requirements"))?;
            let binding_check =
                blueprint_editor::attachment_authoring::validate_attachment_binding_requirements(
                    attachment,
                    requirements,
                    descriptors,
                    &EffectBehaviorHost {
                        asset: Some(asset),
                        effect,
                    },
                    project_reference,
                )?;
            if !matches!(binding_check, ProjectDomainRelationCheck::Complete) {
                return Ok(binding_check);
            }
            if requirements.host_kind != LibraryHostKind::Utility
                && requirements.host_kind != LibraryHostKind::Effect
            {
                return Err(invalid("Library host kind does not match the actual owner"));
            }
            for (id, requirement) in &requirements.bindings {
                match requirement {
                    BindingRequirement::Local { object_kind } => {
                        let target = attachment.slot.targets.get(id).ok_or_else(|| {
                            invalid("required owner-local binding is missing")
                        })?;
                        if local_kind(effect, target)? != *object_kind {
                            return Err(invalid(
                                "owner-local target kind does not satisfy Library requirement",
                            ));
                        }
                    }
                    BindingRequirement::Resource {
                        resource_kind: expected,
                        default,
                    } => {
                        let kind = attachment
                            .slot
                            .resources
                            .get(id)
                            .map(|r| &r.kind)
                            .or_else(|| default.as_ref().and_then(|r| r.expected_kind.as_ref()))
                            .ok_or_else(|| {
                                invalid("required resource binding has no typed value or default")
                            })?;
                        if crate::attachment::resource_kind(kind)? != *expected {
                            return Err(invalid(
                                "resource binding does not satisfy Library kind requirement",
                            ));
                        }
                    }
                }
            }
            let mut effective = attachment.slot.clone();
            for (id, requirement) in &requirements.bindings {
                if let BindingRequirement::Resource {
                    default: Some(resource),
                    ..
                } = requirement
                    && let Some(kind) = resource.expected_kind.as_ref()
                {
                    effective.resources.entry(*id).or_insert(
                        EffectBehaviorResource {
                            asset: resource.asset,
                            revision: resource.pinned_revision,
                            kind: kind.clone(),
                        },
                    );
                }
            }
            blueprint_editor::behavior::validate_behavior_parts(
                &source.definition,
                &effective,
                &EffectBehaviorHost {
                    asset: Some(asset),
                    effect,
                },
            )?;
            blueprint_editor::public_interface::validate_interface_imports_template_parts(
                &source.definition,
                &effective,
                descriptors,
                project_reference,
            )?
        }
    };
    Ok(imports)
}

pub(crate) fn resolved_source(
    effect: &EffectAsset,
    descriptors: &ProjectDomainDescriptors,
) -> Result<
    Option<blueprint_editor::attachment_resolution::ResolvedAttachment>,
    ProjectCommandError,
> {
    effect
        .attachment
        .as_ref()
        .filter(|a| matches!(a.source, BehaviorSource::Shared { .. }))
        .map(|a| {
            blueprint_editor::attachment_resolution::resolve_attachment_definition(
                a,
                descriptors,
                project_reference,
            )
        })
        .transpose()
}

pub(crate) fn borrowed_source(
    source: Option<&blueprint_editor::attachment_resolution::ResolvedAttachment>,
) -> Option<blueprint_editor::attachment_authoring::ResolvedAttachmentDefinition<'_>> {
    source.map(
        |s| blueprint_editor::attachment_authoring::ResolvedAttachmentDefinition {
            document: s.document,
            definition: &s.definition,
        },
    )
}

pub(crate) fn enrich_query(
    snapshot: &mut SemanticSnapshot,
    project: db::ProjectId,
    asset: AssetId,
    effect: &EffectAsset,
    source: Option<&blueprint_editor::attachment_resolution::ResolvedAttachment>,
) {
    if let Some(attachment) = &effect.attachment {
        let definition = attachment
            .inline_definition()
            .or_else(|| source.map(|s| &s.definition));
        if let Some(definition) = definition {
            blueprint_editor::attachment_authoring::enrich_attachment_slot_types(
                snapshot,
                asset.into_raw(),
                attachment.slot_id,
                definition,
            );
            if let Some(requirements) = source.and_then(|s| s.requirements.as_ref()) {
                blueprint_editor::attachment_authoring::enrich_attachment_slot_requirements(
                    snapshot,
                    asset.into_raw(),
                    attachment.slot_id,
                    requirements,
                );
            }
            let declaration = source.and_then(|s| s.declaration_source).unwrap_or(
                blueprint_definition::DeclarationSource {
                    project: project.into_raw(),
                    asset: asset.into_raw(),
                    definition: definition.id,
                    pinned_revision: None,
                },
            );
            blueprint_editor::public_interface::enrich_attachment_public_interface_query(
                snapshot,
                project.into_raw(),
                asset.into_raw(),
                attachment,
                definition,
                declaration,
            );
        }
    }
    for node in &mut snapshot.nodes {
        node.properties
            .retain(|key, _| key.as_str() != "effect.attachment");
    }
    blueprint_editor::behavior::prune_behavior_snapshot_for_query(snapshot);
    snapshot.canonicalize();
}

pub(crate) fn extract(
    context: &cell_project::ProjectDomainExtractionContext,
    request: &cell_semantics::SemanticActionRequest,
    effect: &mut EffectAsset,
) -> Result<
    blueprint_definition::BlueprintLibraryDocument<ProjectDomainAssetReference>,
    ProjectCommandError,
> {
    let attachment = effect
        .attachment
        .as_ref()
        .ok_or_else(|| invalid("owner has no inline behavior"))?;
    if request.operation.as_str() != "behavior.extract_shared"
        || request.target
            != blueprint_editor::attachment_authoring::attachment_ref(
                context.owner.into_raw(),
                attachment.slot_id,
            )
        || request.expected_revision != Some(context.expected_owner_revision)
        || request.dry_run
        || !request.arguments.is_empty()
    {
        return Err(invalid(
            "extraction requires exact attachment, revision and empty arguments",
        ));
    }
    let definition = attachment
        .inline_definition()
        .ok_or_else(|| invalid("Shared source cannot be extracted again"))?;
    blueprint_editor::behavior::validate_behavior_parts(
        definition,
        &attachment.slot,
        &EffectBehaviorHost {
            asset: Some(context.owner),
            effect,
        },
    )?;
    let mut bindings = std::collections::BTreeMap::new();
    for binding in &definition.bindings {
        let requirement = match binding.kind {
            blueprint_definition::BindingKind::LocalTarget => {
                let target = attachment.slot.targets.get(&binding.id).ok_or_else(|| {
                    invalid("bind each local target before extracting its actual host kind")
                })?;
                BindingRequirement::Local {
                    object_kind: local_kind(effect, target)?,
                }
            }
            blueprint_definition::BindingKind::Resource => {
                let reference = attachment.slot.resources.get(&binding.id).ok_or_else(|| {
                    invalid("bind each resource before extracting its actual kind")
                })?;
                BindingRequirement::Resource {
                    resource_kind: crate::attachment::resource_kind(&reference.kind)?,
                    default: None,
                }
            }
        };
        bindings.insert(binding.id, requirement);
    }
    let extracted = blueprint_definition::extract_inline_attachment(
        attachment,
        EffectBehaviorResource {
            asset: context.new_asset,
            revision: context.pin_new_reference.then_some(context.new_revision),
            kind: blueprint_editor::library_document::library_asset_kind(),
        },
        blueprint_definition::LibraryRequirements::<ProjectDomainAssetReference> {
            host_kind: LibraryHostKind::Effect,
            bindings,
        },
    )
    .map_err(|e| invalid(e.to_string()))?;
    effect.attachment = Some(extracted.owner);
    Ok(extracted.library)
}

pub(crate) fn remap_with_definition(
    source: &EffectBehaviorAttachment,
    destination: AssetId,
    identities: &cell_project::ProjectDocumentIdentityMap,
    definition: Option<&blueprint_definition::BlueprintDefinition>,
    map_resource: impl Fn(&EffectBehaviorResource) -> Result<EffectBehaviorResource, ProjectCommandError>,
) -> Result<EffectBehaviorAttachment, ProjectCommandError> {
    let map_local = |target: &EffectBehaviorTarget| -> Result<EffectBehaviorTarget, ProjectCommandError> {
        Ok(target.clone())
    };
    match &source.source {
        BehaviorSource::Shared { .. } => {
            if let Some(definition) = definition {
                blueprint_editor::attachment_resolution::remap_shared_attachment_with_definition(
                    source,
                    definition,
                    destination.into_raw(),
                    identities,
                    |r| r.asset,
                    map_resource,
                    map_local,
                )
            } else {
                blueprint_editor::attachment_resolution::remap_shared_attachment(
                    source,
                    destination.into_raw(),
                    identities,
                    |r| r.asset,
                    map_resource,
                    map_local,
                )
            }
        }
        BehaviorSource::Inline { definition } => {
            let mapping = blueprint_definition::BehaviorIdentityMap::for_namespace(
                destination.into_raw(),
                definition,
            )
            .map_err(|e| invalid(e.to_string()))?;
            let mapped = blueprint_editor::behavior::remap_embedded_behavior_with_sources(
                &blueprint_definition::EmbeddedBehavior {
                    definition: definition.as_ref().clone(),
                    slot: source.slot.clone(),
                },
                &mapping,
                identities,
                map_resource,
                map_local,
            )?;
            Ok(blueprint_definition::BehaviorAttachment::from_inline(
                blueprint_definition::copied_behavior_identity(
                    destination.into_raw(),
                    "slot",
                    source.slot_id,
                ),
                mapped,
            ))
        }
    }
}
