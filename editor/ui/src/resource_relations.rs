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
        if let Some(definition) = a.source.inline_definition() {
            for reference in
                blueprint_editor::public_interface::definition_referenced_assets(definition)
            {
                if !refs.contains(&reference) {
                    refs.push(reference);
                }
            }
        }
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
        if descriptors.project() != Some(d.project) {
            return Err(invalid("UI author source belongs to a different Project"));
        }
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
        if let Ok(signature) = blueprint_definition::public_interface_signature_with_source(
            definition,
            q,
            source
                .ok_or_else(|| invalid("constructor exports require actual declaration source"))?,
        ) {
            exports.push(serde_json::json!({"name":export.name,"reference":blueprint_editor::behavior::member_ref(asset.into_raw(),definition.id,"interfaces",export.id),"signature":signature}));
        }
    }
    layout_adapter::json_semantic(serde_json::to_value(exports).map_err(adapter_error)?)
}
fn constructor_signature(
    definition: &blueprint_definition::BlueprintDefinition,
    project: db::ProjectId,
    endpoint: AssetId,
    source: blueprint_definition::DeclarationSource,
    export: blueprint_definition::ExportId,
) -> Result<blueprint_definition::PublicInterfaceSignature, ProjectCommandError> {
    let declaration = definition
        .interfaces
        .iter()
        .find(|e| e.id == export)
        .ok_or_else(|| invalid("constructor Property export no longer exists"))?;
    if declaration.kind != InterfaceKind::Property
        || declaration.inputs.len() != 1
        || declaration.variable.is_none()
    {
        return Err(invalid(
            "constructor override requires a writable public Property",
        ));
    }
    let signature = blueprint_definition::public_interface_signature_with_source(
        definition,
        blueprint_definition::QualifiedInterface {
            project: project.into_raw(),
            owner_asset: endpoint.into_raw(),
            definition: definition.id,
            export,
        },
        source,
    )
    .map_err(adapter_error)?;
    Ok(signature)
}
fn constructor_type(
    definition: &blueprint_definition::BlueprintDefinition,
    project: db::ProjectId,
    endpoint: AssetId,
    source: blueprint_definition::DeclarationSource,
    export: blueprint_definition::ExportId,
    property: &crate::resource_instance::UiConstructorProperty,
) -> Result<blueprint_definition::PinType, ProjectCommandError> {
    let signature = constructor_signature(definition, project, endpoint, source, export)?;
    if signature != property.signature {
        return Err(invalid(
            "constructor cached ABI differs from actual definition source",
        ));
    }
    Ok(signature.inputs[0].data_type)
}
fn validate_constructor_value(
    definition: &blueprint_definition::BlueprintDefinition,
    ty: blueprint_definition::PinType,
    value: &blueprint_definition::AuthorValue,
) -> Result<(), ProjectCommandError> {
    match ty {
        blueprint_definition::PinType::LibraryType { type_id, .. }
        | blueprint_definition::PinType::ImportedLibraryType { type_id, .. } => {
            blueprint_definition::function_library::validate_library_author_field(
                value,
                ty,
                blueprint_definition::function_library::ScalarType::Named(type_id),
                &blueprint_definition::function_library::ScalarConstraints::None,
                blueprint_definition::AuthorTypeContext::Definition(definition),
                Default::default(),
            )
            .map_err(adapter_error)?;
            blueprint_definition::validate_normalized_author_value_with_context(
                value,
                ty,
                DefinitionLimits {
                    ports: 16384,
                    text_bytes: 1024 * 1024,
                    ..Default::default()
                },
                blueprint_definition::AuthorTypeContext::Definition(definition),
            )
            .map_err(adapter_error)?;
            Ok(())
        }
        _ => definition
            .validate_author_value(value, ty, DefinitionLimits::default())
            .map_err(adapter_error),
    }
}
fn with_constructor_definition<T>(
    adapter: &UiProjectAdapter,
    resource: &Ref,
    sources: &ProjectDomainDescriptors,
    f: impl FnOnce(
        &blueprint_definition::BlueprintDefinition,
        db::ProjectId,
        blueprint_definition::DeclarationSource,
    ) -> Result<T, ProjectCommandError>,
) -> Result<T, ProjectCommandError> {
    let project = sources
        .project()
        .ok_or_else(|| invalid("constructor write requires real Project identity"))?;
    let body = descriptor_bytes(resource, sources)?
        .ok_or_else(|| invalid("constructor actual UI source is unavailable"))?;
    let document = adapter.decode_layout(body)?;
    let attachment = document
        .attachment
        .as_ref()
        .ok_or_else(|| invalid("constructor source has no definition"))?;
    let shared = if matches!(attachment.source, BehaviorSource::Shared { .. }) {
        Some(
            blueprint_editor::attachment_resolution::resolve_attachment_definition(
                attachment,
                sources,
                Clone::clone,
            )?,
        )
    } else {
        None
    };
    let definition = attachment
        .source
        .inline_definition()
        .or_else(|| shared.as_ref().map(|s| &s.definition))
        .ok_or_else(|| invalid("constructor actual definition is unavailable"))?;
    let source = match &shared {
        Some(shared) => shared
            .declaration_source
            .ok_or_else(|| invalid("Shared constructor code owner is unavailable"))?,
        None => blueprint_definition::DeclarationSource {
            project: project.into_raw(),
            asset: resource.asset.into_raw(),
            definition: definition.id,
            pinned_revision: resource.pinned_revision.map(|r| r.into_raw()),
        },
    };
    f(definition, project, source)
}
pub(super) fn normalize_constructor_property(
    adapter: &UiProjectAdapter,
    resource: &Ref,
    export: blueprint_definition::ExportId,
    property: &mut crate::resource_instance::UiConstructorProperty,
    sources: &ProjectDomainDescriptors,
) -> Result<(), ProjectCommandError> {
    with_constructor_definition(adapter, resource, sources, |definition, project, source| {
        let ty = constructor_type(
            definition,
            project,
            resource.asset,
            source,
            export,
            property,
        )?;
        match ty {
            blueprint_definition::PinType::LibraryType { type_id, .. }
            | blueprint_definition::PinType::ImportedLibraryType { type_id, .. } => {
                blueprint_definition::function_library::normalize_library_author_field(
                    &mut property.value,
                    ty,
                    blueprint_definition::function_library::ScalarType::Named(type_id),
                    &blueprint_definition::function_library::ScalarConstraints::None,
                    blueprint_definition::AuthorTypeContext::Definition(definition),
                    Default::default(),
                )
                .map_err(adapter_error)?;
                Ok(())
            }
            _ => definition
                .normalize_author_value(&mut property.value, ty, Default::default())
                .map_err(adapter_error),
        }
    })
}
pub(super) fn validate_constructor_reset(
    adapter: &UiProjectAdapter,
    resource: &Ref,
    export: blueprint_definition::ExportId,
    existing: Option<&crate::resource_instance::UiConstructorProperty>,
    reference: &SemanticRef,
    sources: Option<&ProjectDomainDescriptors>,
) -> Result<(), ProjectCommandError> {
    let definition = if let Some(existing) = existing {
        // An orphan override may still be removed, but only through its exact
        // previously confirmed member identity. No source is inferred from UUID.
        if existing.signature.qualified.owner_asset != resource.asset.into_raw()
            || existing.signature.qualified.export != export
        {
            return Err(invalid("constructor reset cached endpoint differs"));
        }
        existing.signature.qualified.definition
    } else {
        with_constructor_definition(
            adapter,
            resource,
            sources.ok_or_else(|| {
                invalid("absent constructor reset requires actual declaration source")
            })?,
            |definition, project, source| {
                constructor_signature(definition, project, resource.asset, source, export)?;
                Ok(definition.id)
            },
        )?
    };
    let expected = blueprint_editor::behavior::member_ref(
        resource.asset.into_raw(),
        definition,
        "interfaces",
        export,
    );
    if reference != &expected {
        return Err(invalid(
            "constructor reset requires complete original member identity",
        ));
    }
    Ok(())
}

pub(super) fn instance_contract(
    adapter: &UiProjectAdapter,
    instance: &crate::resource_instance::UiResourceInstance,
    descriptors: &ProjectDomainDescriptors,
) -> Result<SemanticValue, ProjectCommandError> {
    let body = descriptor_bytes(&instance.resource, descriptors)?
        .ok_or_else(|| invalid("UI instance source descriptor not loaded"))?;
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
pub(super) fn action_source_requirements(
    adapter: &UiProjectAdapter,
    asset: AssetId,
    bytes: &[u8],
    request: &SemanticActionRequest,
    descriptors: &ProjectDomainDescriptors,
) -> Result<Check, ProjectCommandError> {
    if matches!(
        request.operation.as_str(),
        "ui.constructor_property_set" | "ui.resource_instance_rebind"
    ) {
        let mut document = adapter.decode_layout(bytes)?;
        layout_adapter::project_resource_sources(adapter, asset, &mut document, request)?;
        validate_layout_relations(adapter, asset, document, descriptors)
    } else {
        validate(adapter, asset, bytes, descriptors)
    }
}
pub(super) fn validate(
    adapter: &UiProjectAdapter,
    asset: AssetId,
    bytes: &[u8],
    descriptors: &ProjectDomainDescriptors,
) -> Result<Check, ProjectCommandError> {
    validate_layout_relations(adapter, asset, adapter.decode_layout(bytes)?, descriptors)
}
fn validate_layout_relations(
    adapter: &UiProjectAdapter,
    asset: AssetId,
    document: LayoutDocument,
    descriptors: &ProjectDomainDescriptors,
) -> Result<Check, ProjectCommandError> {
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
            let child = adapter.decode_layout(body)?;
            queue.extend(references(&child));
            resolved.insert(key, child);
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
        if let Some(a) = &doc.attachment
            && let Some(definition) = a.source.inline_definition()
        {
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
        if let Some(attachment) = &doc.attachment
            && let BehaviorSource::Shared { .. } = &attachment.source
        {
            let source = blueprint_editor::attachment_resolution::resolve_attachment_definition(
                attachment,
                descriptors,
                Clone::clone,
            )?;
            for curve in &doc.plot_curves {
                curve
                    .validate_definition(&source.definition)
                    .map_err(invalid)?;
            }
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
        for node in doc.nodes.values() {
            let Some(instance) = &node.resource_instance else {
                continue;
            };
            let child = resolved.get(&(instance.resource.asset, instance.resource.pinned_revision));
            if child.is_none() && (!instance.properties.is_empty() || !node.children.is_empty()) {
                return Err(invalid(
                    "UI resource source is missing the authorized current document",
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
                        .or_else(|| shared.as_ref().map(|s| &s.definition))
                        .ok_or_else(|| {
                            invalid("constructor properties require a resolved definition source")
                        })?;
                    for (export_id, property) in &instance.properties {
                        let project = descriptors.project().ok_or_else(|| {
                            invalid("constructor signature requires real Project identity")
                        })?;
                        let source = match &shared {
                            Some(shared) => shared.declaration_source.ok_or_else(|| {
                                invalid("Shared constructor code owner is unavailable")
                            })?,
                            None => blueprint_definition::DeclarationSource {
                                project: project.into_raw(),
                                asset: instance.resource.asset.into_raw(),
                                definition: def.id,
                                pinned_revision: instance
                                    .resource
                                    .pinned_revision
                                    .map(|r| r.into_raw()),
                            },
                        };
                        let ty = constructor_type(
                            def,
                            project,
                            instance.resource.asset,
                            source,
                            *export_id,
                            property,
                        )?;
                        validate_constructor_value(def, ty, &property.value)?;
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
                            &cell_ui_eui::author_registry(),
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
