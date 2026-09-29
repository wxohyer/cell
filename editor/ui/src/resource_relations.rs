//! Authorized composition relationships. Floating images are confirmed author descriptors;
//! exact pins only resolve their saved revision. A caller projection never defines an ABI.
use super::*;
use crate::layout_document::LayoutDocument;
use blueprint_definition::{BehaviorSource, DefinitionLimits, InterfaceKind};
use cell_project::{
    ProjectDomainAssetReference as Ref, ProjectDomainDescriptors,
    ProjectDomainRelationCheck as Check,
};

pub(super) fn references(doc: &LayoutDocument) -> Vec<Ref> {
    let mut refs: Vec<_> = doc
        .nodes
        .values()
        .filter_map(|n| n.resource_instance.as_ref().map(|r| r.resource.clone()))
        .collect();
    if let Some(a) = &doc.attachment {
        refs.extend(a.slot.resources.values().cloned());
        if let BehaviorSource::Shared { resource, .. } = &a.source {
            refs.push(resource.clone());
        }
    }
    if let Some(b) = &doc.behavior {
        refs.extend(b.slot.resources.values().cloned());
    }
    for signature in doc
        .nodes
        .values()
        .filter_map(|n| n.resource_instance.as_ref())
        .flat_map(|r| r.properties.values().map(|p| &p.signature))
        .chain(
            doc.attachment
                .as_ref()
                .and_then(|a| a.source.inline_definition())
                .into_iter()
                .flat_map(|d| d.imports.iter().map(|i| &i.signature)),
        )
        .chain(
            doc.behavior
                .as_ref()
                .into_iter()
                .flat_map(|b| b.definition.imports.iter().map(|i| &i.signature)),
        )
    {
        if let Some(source) = signature.declaration_source {
            refs.push(Ref {
                asset: AssetId::from_raw(source.asset),
                expected_kind: None,
                pinned_revision: source.pinned_revision.map(db::AssetRevisionId::from_raw),
            });
        }
    }
    refs
}
fn descriptor<'a>(
    reference: &Ref,
    descriptors: &'a ProjectDomainDescriptors,
) -> Result<Option<(&'a AssetKind, &'a [u8])>, ProjectCommandError> {
    let (kind, bytes) = if reference.pinned_revision.is_some() {
        let Some(d) = descriptors.get(reference.asset, reference.pinned_revision) else {
            return Ok(None);
        };
        (&d.kind, d.bytes.as_ref())
    } else {
        let Some(d) = descriptors.get_author(reference.asset) else {
            return Ok(None);
        };
        (&d.kind, d.bytes.as_ref())
    };
    if reference.expected_kind.as_ref().is_some_and(|k| k != kind) {
        return Err(invalid(
            "UI dependency exact source has incompatible asset kind",
        ));
    }
    Ok(Some((kind, bytes)))
}
fn descriptor_bytes<'a>(
    reference: &Ref,
    descriptors: &'a ProjectDomainDescriptors,
) -> Result<Option<&'a [u8]>, ProjectCommandError> {
    Ok(descriptor(reference, descriptors)?.map(|(_, bytes)| bytes))
}
pub(super) fn exports_value(
    project: db::ProjectId,
    asset: AssetId,
    definition: &blueprint_definition::BlueprintDefinition,
    source: Option<blueprint_definition::DeclarationSource>,
) -> Result<SemanticValue, ProjectCommandError> {
    let mut exports = Vec::new();
    for export in &definition.interfaces {
        let q = blueprint_definition::QualifiedInterface {
            project: project.into_raw(),
            owner_asset: asset.into_raw(),
            definition: definition.id,
            export: export.id,
        };
        if let Ok(mut signature) = blueprint_definition::public_interface_signature(definition, q) {
            signature.declaration_source = source;
            exports.push(serde_json::json!({"name":export.name,"reference":blueprint_editor::behavior::member_ref(asset.into_raw(),definition.id,"interfaces",export.id),"signature":signature}));
        }
    }
    layout_adapter::json_semantic(serde_json::to_value(exports).map_err(adapter_error)?)
}
pub(super) fn instance_contract(
    adapter: &UiProjectAdapter,
    instance: &crate::resource_instance::UiResourceInstance,
    descriptors: &ProjectDomainDescriptors,
) -> Result<SemanticValue, ProjectCommandError> {
    let body = descriptor_bytes(&instance.resource, descriptors)?
        .ok_or_else(|| invalid("UI instance source descriptor not loaded"))?;
    if !layout_adapter::is_layout(body)? {
        return layout_adapter::json_semantic(
            serde_json::json!({"schema_version":2,"public_slots":[],"constructor_exports":[]}),
        );
    }
    let doc = adapter.decode_layout(body)?;
    let project = descriptors
        .project()
        .ok_or_else(|| invalid("UI source contract requires Project identity"))?;
    let shared = if let Some(a) = doc
        .attachment
        .as_ref()
        .filter(|a| matches!(a.source, BehaviorSource::Shared { .. }))
    {
        Some(
            blueprint_editor::attachment_resolution::resolve_attachment_definition(
                a,
                descriptors,
                Clone::clone,
            )?,
        )
    } else {
        None
    };
    let definition = doc
        .attachment
        .as_ref()
        .and_then(|a| a.source.inline_definition())
        .or_else(|| doc.behavior.as_ref().map(|b| &b.definition))
        .or_else(|| shared.as_ref().map(|s| &s.definition));
    let source = definition.map(|d| {
        shared
            .as_ref()
            .and_then(|s| s.declaration_source)
            .unwrap_or(blueprint_definition::DeclarationSource {
                project: project.into_raw(),
                asset: instance.resource.asset.into_raw(),
                definition: d.id,
                pinned_revision: instance.resource.pinned_revision.map(|r| r.into_raw()),
            })
    });
    let slots:Vec<_>=doc.public_slots.values().map(|s|serde_json::json!({"reference":SemanticRef::document_path(name("ui.public_slot"),instance.resource.asset.into_raw(),SemanticPath::new(format!("ui/public-slot/{}",s.id)).unwrap()),"declaration":s})).collect();
    Ok(SemanticValue::Object(BTreeMap::from([
        (
            name("ui.schema_version"),
            SemanticValue::Integer(doc.schema_version.into()),
        ),
        (
            name("ui.public_slots"),
            layout_adapter::json_semantic(serde_json::to_value(slots).map_err(adapter_error)?)?,
        ),
        (
            name("ui.constructor_exports"),
            match definition {
                Some(d) => exports_value(project, instance.resource.asset, d, source)?,
                None => SemanticValue::List(Vec::new()),
            },
        ),
    ])))
}
pub(super) fn validate(
    adapter: &UiProjectAdapter,
    asset: AssetId,
    bytes: &[u8],
    descriptors: &ProjectDomainDescriptors,
) -> Result<Check, ProjectCommandError> {
    let document = adapter.decode_layout(bytes)?;
    let mut missing_saved = Vec::new();
    let mut missing_author = Vec::new();
    let mut queue = references(&document);
    let mut seen = BTreeSet::new();
    let mut resolved = BTreeMap::new();
    while let Some(reference) = queue.pop() {
        let key = (reference.asset, reference.pinned_revision);
        // Validate every reference's required kind before image traversal deduplication.
        // A broad declaration-source reference never grants a later stricter reference its kind.
        let source = descriptor(&reference, descriptors)?;
        if !seen.insert(key) {
            continue;
        }
        if seen.len() > 2048 {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "UI composition dependency budget exceeded",
            ));
        }
        let Some((actual_kind, body)) = source else {
            if reference.pinned_revision.is_some() {
                missing_saved.push(reference);
            } else {
                missing_author.push(reference);
            }
            continue;
        };
        if matches!(actual_kind, AssetKind::Custom(kind) if kind == "ui") {
            if layout_adapter::is_layout(body)? {
                let child = adapter.decode_layout(body)?;
                queue.extend(references(&child));
                resolved.insert(key, child);
            } else {
                adapter.decode(body)?;
            }
        } else if matches!(actual_kind, AssetKind::Custom(kind) if kind == "blueprint_library") {
            let library = blueprint_editor::library_document::decode_library(body)?;
            for requirement in library.requirements.bindings.values() {
                if let blueprint_definition::BindingRequirement::Resource {
                    default: Some(r), ..
                } = requirement
                {
                    queue.push(r.clone());
                }
            }
        }
    }
    if !missing_saved.is_empty() {
        return Ok(Check::Require(missing_saved));
    }
    if !missing_author.is_empty() {
        return Ok(Check::RequireAuthor(missing_author));
    }
    let root_key = (asset, None);
    resolved.insert(root_key, document);
    let mut visiting = BTreeSet::new();
    let mut done = BTreeSet::new();
    visit(root_key, &resolved, &mut visiting, &mut done, 0)?;
    for doc in resolved.values() {
        if let Some(behavior) = &doc.behavior {
            let check = blueprint_editor::public_interface::validate_interface_imports(
                behavior,
                descriptors,
                Clone::clone,
            )?;
            if check != Check::Complete {
                return Ok(check);
            }
        }
        if let Some(a) = &doc.attachment {
            if let Some(definition) = a.source.inline_definition() {
                let check = blueprint_editor::public_interface::validate_interface_imports_parts(
                    definition,
                    &a.slot,
                    descriptors,
                    Clone::clone,
                )?;
                if check != Check::Complete {
                    return Ok(check);
                }
            }
        }
        if let Some(attachment) = &doc.attachment {
            if let BehaviorSource::Shared { .. } = &attachment.source {
                let source =
                    blueprint_editor::attachment_resolution::resolve_attachment_definition(
                        attachment,
                        descriptors,
                        Clone::clone,
                    )?;
                blueprint_editor::behavior::validate_behavior_parts(
                    &source.definition,
                    &attachment.slot,
                    &crate::behavior::UiBehaviorHost {
                        asset: None,
                        document: doc,
                    },
                )?;
                let check =
                    blueprint_editor::public_interface::validate_interface_imports_template_parts(
                        &source.definition,
                        &attachment.slot,
                        descriptors,
                        Clone::clone,
                    )?;
                if check != Check::Complete {
                    return Ok(check);
                }
                if let Some(requirements) = &source.requirements {
                    let check=blueprint_editor::attachment_authoring::validate_attachment_binding_requirements(attachment,requirements,descriptors,&crate::behavior::UiBehaviorHost {asset:None,document:doc},Clone::clone)?;
                    if check != Check::Complete {
                        return Ok(check);
                    }
                    for (binding, requirement) in &requirements.bindings {
                        if let Some(target) = attachment.slot.targets.get(binding) {
                            match requirement {
                                blueprint_definition::BindingRequirement::Local {
                                    object_kind: blueprint_definition::ObjectKind::UiWidget,
                                } if doc
                                    .nodes
                                    .get(&target.node())
                                    .is_some_and(|n| n.resource_instance.is_none()) => {}
                                blueprint_definition::BindingRequirement::Local {
                                    object_kind: blueprint_definition::ObjectKind::UiInstance,
                                } => {
                                    return Err(ProjectCommandError::new(
                                        ProjectErrorCode::Unsupported,
                                        "UI-instance local requirement needs a typed owner binding; Widget IDs do not confer owner capabilities",
                                    ));
                                }
                                _ => {
                                    return Err(invalid(
                                        "shared local binding requirement does not match the actual UI target kind",
                                    ));
                                }
                            }
                        }
                    }
                }
                if source.requirements.as_ref().is_some_and(|r| {
                    !matches!(
                        r.host_kind,
                        blueprint_definition::LibraryHostKind::Ui
                            | blueprint_definition::LibraryHostKind::Utility
                    )
                }) {
                    return Err(invalid(
                        "shared definition host kind is incompatible with UI",
                    ));
                }
            }
        }
        for node in doc.nodes.values() {
            let Some(instance) = &node.resource_instance else {
                continue;
            };
            let child = resolved.get(&(instance.resource.asset, instance.resource.pinned_revision));
            if child.is_none() && (!instance.properties.is_empty() || !node.children.is_empty()) {
                return Err(invalid(
                    "legacy UI resource does not declare constructor properties or public slots",
                ));
            }
            if let Some(child) = child {
                if !instance.properties.is_empty() {
                    let shared = if let Some(attachment) = child
                        .attachment
                        .as_ref()
                        .filter(|a| matches!(a.source, BehaviorSource::Shared { .. }))
                    {
                        Some(
                            blueprint_editor::attachment_resolution::resolve_attachment_definition(
                                attachment,
                                descriptors,
                                Clone::clone,
                            )?,
                        )
                    } else {
                        None
                    };
                    let def = child
                        .attachment
                        .as_ref()
                        .and_then(|a| a.source.inline_definition())
                        .or_else(|| child.behavior.as_ref().map(|b| &b.definition))
                        .or_else(|| shared.as_ref().map(|s| &s.definition))
                        .ok_or_else(|| {
                            invalid("constructor properties require a resolved definition source")
                        })?;
                    for (export_id, property) in &instance.properties {
                        let export = def
                            .interfaces
                            .iter()
                            .find(|e| e.id == *export_id)
                            .ok_or_else(|| {
                                invalid("constructor Property export no longer exists")
                            })?;
                        if export.kind != InterfaceKind::Property
                            || export.inputs.len() != 1
                            || export.variable.is_none()
                        {
                            return Err(invalid(
                                "constructor override requires a writable public Property",
                            ));
                        }
                        let mut signature = blueprint_definition::public_interface_signature(
                            def,
                            property.signature.qualified,
                        )
                        .map_err(adapter_error)?;
                        let project = descriptors.project().ok_or_else(|| {
                            invalid("constructor signature requires real Project identity")
                        })?;
                        if signature.qualified.project != project.into_raw() {
                            return Err(invalid("constructor signature Project mismatch"));
                        }
                        signature.declaration_source = Some(
                            shared
                                .as_ref()
                                .and_then(|s| s.declaration_source.clone())
                                .unwrap_or(blueprint_definition::DeclarationSource {
                                    project: project.into_raw(),
                                    asset: instance.resource.asset.into_raw(),
                                    definition: def.id,
                                    pinned_revision: instance
                                        .resource
                                        .pinned_revision
                                        .map(|r| r.into_raw()),
                                }),
                        );
                        if signature != property.signature {
                            return Err(invalid(
                                "constructor cached ABI differs from actual definition source",
                            ));
                        }
                        def.validate_author_value(
                            &property.value,
                            export.inputs[0].data_type,
                            DefinitionLimits::default(),
                        )
                        .map_err(adapter_error)?;
                    }
                }
                let mut byslot: BTreeMap<_, Vec<_>> = BTreeMap::new();
                for link in &node.children {
                    byslot
                        .entry(
                            link.public_slot
                                .ok_or_else(|| invalid("caller content lacks public slot"))?,
                        )
                        .or_default()
                        .push((*link, &doc.nodes[&link.child]));
                }
                for (id, contents) in byslot {
                    child
                        .validate_public_slot_contents(
                            id,
                            &contents,
                            &eui::WidgetFactoryRegistry::default(),
                        )
                        .map_err(adapter_error)?;
                }
            }
        }
    }
    Ok(Check::Complete)
}
fn visit(
    key: (AssetId, Option<db::AssetRevisionId>),
    docs: &BTreeMap<(AssetId, Option<db::AssetRevisionId>), LayoutDocument>,
    visiting: &mut BTreeSet<(AssetId, Option<db::AssetRevisionId>)>,
    done: &mut BTreeSet<(AssetId, Option<db::AssetRevisionId>)>,
    depth: usize,
) -> Result<(), ProjectCommandError> {
    if depth > 32 {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::BudgetExceeded,
            "UI resource nesting exceeds 32 levels",
        ));
    }
    if done.contains(&key) {
        return Ok(());
    }
    if !visiting.insert(key) {
        return Err(invalid("cyclic UI resource composition"));
    }
    if let Some(doc) = docs.get(&key) {
        for instance in doc
            .nodes
            .values()
            .filter_map(|n| n.resource_instance.as_ref())
        {
            visit(
                (instance.resource.asset, instance.resource.pinned_revision),
                docs,
                visiting,
                done,
                depth + 1,
            )?;
        }
    }
    visiting.remove(&key);
    done.insert(key);
    Ok(())
}
