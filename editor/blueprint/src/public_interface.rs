//! Public imports use the same candidate relation validation as every other author edit.
use crate::*;
use cell_id::CellId;
use cell_project::{
    ProjectCommandError, ProjectDocumentIdentityMap, ProjectDomainAssetReference,
    ProjectDomainDescriptors, ProjectDomainRelationCheck, ProjectErrorCode,
};
use std::collections::BTreeMap;
fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}
/// Bounded read projection, not a domain writer. The Project verified the descriptor's own domain before making it available.
pub fn definition_from_owner_bytes(
    bytes: &[u8],
) -> Result<BlueprintDefinition, ProjectCommandError> {
    if bytes.len() > 32 * 1024 * 1024 {
        return Err(invalid("public interface source exceeds document budget"));
    }
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| invalid(e.to_string()))?;
    let definition = value
        .pointer("/attachment/source/definition")
        .or_else(|| value.pointer("/scene/attachment/source/definition"))
        .or_else(|| value.pointer("/definition"))
        .or_else(|| value.pointer("/behavior/definition"))
        .or_else(|| value.pointer("/scene/behavior/definition"))
        .ok_or_else(|| invalid("source has no embedded definition"))?;
    let definition: BlueprintDefinition =
        serde_json::from_value(definition.clone()).map_err(|e| invalid(e.to_string()))?;
    definition
        .validate(Default::default())
        .map_err(|e| invalid(e.to_string()))?;
    Ok(definition)
}
/// Pins request immutable saved bytes. Floating references request this transaction's current-author image without a saved fallback.
pub fn validate_interface_imports<R, L>(
    behavior: &EmbeddedBehavior<R, L>,
    descriptors: &ProjectDomainDescriptors,
    reference: impl Fn(&R) -> ProjectDomainAssetReference,
) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
    validate_interface_imports_parts(&behavior.definition, &behavior.slot, descriptors, reference)
}
pub fn validate_interface_imports_parts<R, L>(
    definition: &BlueprintDefinition,
    slot: &BehaviorSlot<R, L>,
    descriptors: &ProjectDomainDescriptors,
    reference: impl Fn(&R) -> ProjectDomainAssetReference,
) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
    validate_interface_imports_parts_checked(definition, slot, descriptors, reference, false)
}
/// Only a real resolved Shared attachment uses declaration-source templates.
/// Concrete imports require complete endpoint equality.
pub fn validate_interface_imports_template_parts<R, L>(
    definition: &BlueprintDefinition,
    slot: &BehaviorSlot<R, L>,
    descriptors: &ProjectDomainDescriptors,
    reference: impl Fn(&R) -> ProjectDomainAssetReference,
) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
    validate_interface_imports_parts_checked(definition, slot, descriptors, reference, true)
}
fn validate_interface_imports_parts_checked<R, L>(
    definition: &BlueprintDefinition,
    slot: &BehaviorSlot<R, L>,
    descriptors: &ProjectDomainDescriptors,
    reference: impl Fn(&R) -> ProjectDomainAssetReference,
    template: bool,
) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
    let libraries =
        crate::function_library::definition_source_requirements(definition, descriptors)?;
    let mut saved = match libraries {
        ProjectDomainRelationCheck::Require(refs) => refs,
        _ => Vec::new(),
    };
    let mut author = Vec::new();
    for import in &definition.imports {
        let resource = slot
            .resources
            .get(&import.binding)
            .ok_or_else(|| invalid("public import resource binding missing"))?;
        let resource = reference(resource);
        if resource.asset.into_raw() != import.signature.qualified.owner_asset
            && (!template || import.signature.declaration_source.is_none())
        {
            return Err(invalid("public import resource/qualified asset mismatch"));
        }
        if descriptors.project().map(|p| p.into_raw()) != Some(import.signature.qualified.project) {
            return Err(invalid("public import qualified project mismatch"));
        }
        let bytes = if let Some(pin) = resource.pinned_revision {
            let Some(descriptor) = descriptors.get(resource.asset, Some(pin)) else {
                saved.push(resource);
                continue;
            };
            if resource
                .expected_kind
                .as_ref()
                .is_some_and(|k| k != &descriptor.kind)
            {
                return Err(invalid("public import resource kind mismatch"));
            }
            descriptor.bytes.as_ref()
        } else {
            let Some(descriptor) = descriptors.get_author(resource.asset) else {
                author.push(resource);
                continue;
            };
            if descriptor.project.into_raw() != import.signature.qualified.project
                || resource
                    .expected_kind
                    .as_ref()
                    .is_some_and(|k| k != &descriptor.kind)
            {
                return Err(invalid("public import author project/kind mismatch"));
            }
            descriptor.bytes.as_ref()
        };
        let source = resolve_endpoint_definition(
            bytes,
            import.signature.qualified.project,
            resource.asset,
            descriptors,
        )?;
        let (source, mut origin) = match source {
            Ok(value) => value,
            Err(check) => {
                match check {
                    ProjectDomainRelationCheck::Require(r) => saved.extend(r),
                    ProjectDomainRelationCheck::RequireAuthor(r) => author.extend(r),
                    ProjectDomainRelationCheck::Complete => {}
                }
                continue;
            }
        };
        if origin.asset == resource.asset.into_raw() {
            origin.pinned_revision = resource.pinned_revision.map(|r| r.into_raw());
        }
        let mut qualified = import.signature.qualified;
        qualified.owner_asset = resource.asset.into_raw();
        let mut actual = public_interface_signature_with_source(&source, qualified, origin)
            .map_err(|e| invalid(e.to_string()))?;
        if import.signature.declaration_source.is_some() {
            actual.declaration_source = Some(origin);
        }
        let mut expected = import.signature.clone();
        if template && let Some(declaration) = expected.declaration_source {
            if actual.declaration_source != Some(declaration) {
                return Err(invalid(
                    "template requires the same exact declaration source",
                ));
            }
            actual.qualified.owner_asset = declaration.asset;
            expected.qualified.owner_asset = declaration.asset;
        }
        if actual != expected {
            return Err(invalid("NeedsRebind: public interface signature changed"));
        }
    }
    if !saved.is_empty() {
        Ok(ProjectDomainRelationCheck::Require(saved))
    } else if !author.is_empty() {
        Ok(ProjectDomainRelationCheck::RequireAuthor(author))
    } else {
        Ok(ProjectDomainRelationCheck::Complete)
    }
}
/// Foreign identities are remapped only when the complete target asset is in this copy closure.
pub fn remap_interface_imports(
    definition: &mut BlueprintDefinition,
    identities: &ProjectDocumentIdentityMap,
) -> Result<(), ProjectCommandError> {
    crate::function_library::remap_package_sources(definition, identities);
    remap_imported_definition_symbols(definition, identities)?;
    for import in &mut definition.imports {
        remap_public_signature(&mut import.signature, identities)?;
    }
    // Signature-derived foreign port keys must follow the target, while persistent pin IDs remain caller-local.
    let snapshot = definition.clone();
    for graph in &mut definition.graphs {
        for node in &mut graph.data.nodes {
            if matches!(node.property, NodeProperty::PublicInterface(_)) {
                node.dynamic_pins =
                    blueprint_definition::node_signature(&snapshot, graph.id, node, &[])
                        .map_err(|e| invalid(e.to_string()))?;
            }
        }
    }
    definition
        .validate(Default::default())
        .map_err(|e| invalid(e.to_string()))
}
pub type PublicInterfaceCatalog = BTreeMap<QualifiedInterface, PublicInterfaceSignature>;
pub fn public_interface_catalog(
    project: CellId,
    asset: CellId,
    definition: &BlueprintDefinition,
) -> PublicInterfaceCatalog {
    definition
        .interfaces
        .iter()
        .filter_map(|export| {
            let qualified = QualifiedInterface {
                project,
                owner_asset: asset,
                definition: definition.id,
                export: export.id,
            };
            public_interface_signature_with_source(
                definition,
                qualified,
                DeclarationSource {
                    project,
                    asset,
                    definition: definition.id,
                    pinned_revision: None,
                },
            )
            .ok()
            .map(|s| (qualified, s))
        })
        .collect()
}

use cell_semantics::{SemanticName, SemanticValue};
fn name(key: &str) -> SemanticName {
    key.parse().unwrap()
}
pub fn signature_value(signature: &PublicInterfaceSignature) -> SemanticValue {
    let ports = |values: &[PortDeclaration]| {
        SemanticValue::List(
            values
                .iter()
                .map(|p| {
                    SemanticValue::Object(
                        [
                            (name("behavior.id"), SemanticValue::Text(p.id.to_string())),
                            (name("behavior.name"), SemanticValue::Text(p.name.clone())),
                            (name("behavior.type"), pin_type_semantic(p.data_type)),
                        ]
                        .into(),
                    )
                })
                .collect(),
        )
    };
    let mut object: BTreeMap<_, _> = [
        (
            name("behavior.project"),
            SemanticValue::Text(db::ProjectId::from_raw(signature.qualified.project).to_string()),
        ),
        (
            name("behavior.asset"),
            SemanticValue::Text(db::AssetId::from_raw(signature.qualified.owner_asset).to_string()),
        ),
        (
            name("behavior.definition"),
            SemanticValue::Text(signature.qualified.definition.to_string()),
        ),
        (
            name("behavior.export"),
            SemanticValue::Text(signature.qualified.export.to_string()),
        ),
        (
            name("behavior.kind"),
            SemanticValue::Text(
                match signature.kind {
                    InterfaceKind::Property => "property",
                    InterfaceKind::Command => "command",
                    InterfaceKind::Function => "function",
                    InterfaceKind::Event => "event",
                    InterfaceKind::Task => "task",
                }
                .into(),
            ),
        ),
        (name("behavior.inputs"), ports(&signature.inputs)),
        (name("behavior.outputs"), ports(&signature.outputs)),
    ]
    .into();
    if let Some(source) = signature.declaration_source {
        object.insert(
            name("behavior.declaration_source"),
            SemanticValue::Object(
                [
                    (
                        name("behavior.project"),
                        SemanticValue::Text(db::ProjectId::from_raw(source.project).to_string()),
                    ),
                    (
                        name("behavior.asset"),
                        SemanticValue::Text(db::AssetId::from_raw(source.asset).to_string()),
                    ),
                    (
                        name("behavior.definition"),
                        SemanticValue::Text(source.definition.to_string()),
                    ),
                    (
                        name("behavior.pinned_revision"),
                        source
                            .pinned_revision
                            .map(|id| {
                                SemanticValue::Text(db::AssetRevisionId::from_raw(id).to_string())
                            })
                            .unwrap_or(SemanticValue::Null),
                    ),
                ]
                .into(),
            ),
        );
    }
    if !signature.required_library_types.is_empty() {
        object.insert(
            name("behavior.required_library_types"),
            semantic_json(
                &serde_json::to_value(&signature.required_library_types)
                    .expect("library contracts"),
            ),
        );
    }
    if !signature.required_import_types.is_empty() {
        object.insert(
            name("behavior.required_import_types"),
            semantic_json(
                &serde_json::to_value(&signature.required_import_types)
                    .expect("imported contracts"),
            ),
        );
    }
    if !signature.required_types.is_empty() {
        object.insert(
            name("behavior.required_types"),
            semantic_json(
                &serde_json::to_value(&signature.required_types).expect("typed contract"),
            ),
        );
    }
    SemanticValue::Object(object)
}
pub fn parse_signature_value(
    value: &SemanticValue,
) -> Result<PublicInterfaceSignature, ProjectCommandError> {
    let SemanticValue::Object(fields) = value else {
        return Err(invalid("typed signature Object required"));
    };
    let keys = [
        "behavior.project",
        "behavior.asset",
        "behavior.definition",
        "behavior.export",
        "behavior.kind",
        "behavior.inputs",
        "behavior.outputs",
    ];
    if keys.iter().any(|key| !fields.contains_key(&name(key)))
        || fields.keys().any(|k| {
            !keys.contains(&k.as_str())
                && ![
                    "behavior.declaration_source",
                    "behavior.required_types",
                    "behavior.required_import_types",
                    "behavior.required_library_types",
                ]
                .contains(&k.as_str())
        })
    {
        return Err(invalid("public signature fields missing/unknown"));
    }
    let text = |key: &str| -> Result<&str, ProjectCommandError> {
        match fields.get(&name(key)) {
            Some(SemanticValue::Text(v)) => Ok(v),
            _ => Err(invalid("public signature typed text required")),
        }
    };
    let parse_ports = |key: &str| -> Result<Vec<PortDeclaration>, ProjectCommandError> {
        let Some(SemanticValue::List(values)) = fields.get(&name(key)) else {
            return Err(invalid("public signature ports List required"));
        };
        if values.len() > 256 {
            return Err(invalid("public port budget exceeds 256"));
        }
        values
            .iter()
            .map(|value| {
                let SemanticValue::Object(p) = value else {
                    return Err(invalid("port Object required"));
                };
                if p.len() != 3
                    || p.keys().any(|k| {
                        !["behavior.id", "behavior.name", "behavior.type"].contains(&k.as_str())
                    })
                {
                    return Err(invalid("public port fields missing/unknown"));
                }
                let get = |key: &str| -> Result<&str, ProjectCommandError> {
                    match p.get(&name(key)) {
                        Some(SemanticValue::Text(s)) => Ok(s),
                        _ => Err(invalid("port typed text required")),
                    }
                };
                Ok(PortDeclaration {
                    id: get("behavior.id")?
                        .parse()
                        .map_err(|_| invalid("invalid typed PortId"))?,
                    name: get("behavior.name")?.into(),
                    data_type: parse_pin_type_semantic(
                        p.get(&name("behavior.type"))
                            .ok_or_else(|| invalid("port type required"))?,
                    )?,
                })
            })
            .collect()
    };
    let signature = PublicInterfaceSignature {
        required_library_types: fields
            .get(&name("behavior.required_library_types"))
            .map(|v| {
                serde_json::from_value(semantic_to_json(v)?).map_err(|e| invalid(e.to_string()))
            })
            .transpose()?
            .unwrap_or_default(),
        required_import_types: fields
            .get(&name("behavior.required_import_types"))
            .map(|v| {
                serde_json::from_value(semantic_to_json(v)?).map_err(|e| invalid(e.to_string()))
            })
            .transpose()?
            .unwrap_or_default(),
        declaration_source: fields
            .get(&name("behavior.declaration_source"))
            .map(parse_declaration_source)
            .transpose()?,
        required_types: fields
            .get(&name("behavior.required_types"))
            .map(|v| {
                serde_json::from_value::<Vec<TypeDeclaration>>(semantic_to_json(v)?)
                    .map_err(|e| invalid(e.to_string()))
            })
            .transpose()?
            .unwrap_or_default(),
        qualified: QualifiedInterface {
            project: text("behavior.project")?
                .parse::<db::ProjectId>()
                .map_err(|_| invalid("typed ProjectId required"))?
                .into_raw(),
            owner_asset: text("behavior.asset")?
                .parse::<db::AssetId>()
                .map_err(|_| invalid("typed AssetId required"))?
                .into_raw(),
            definition: text("behavior.definition")?
                .parse()
                .map_err(|_| invalid("typed DefinitionId required"))?,
            export: text("behavior.export")?
                .parse()
                .map_err(|_| invalid("typed ExportId required"))?,
        },
        kind: match text("behavior.kind")? {
            "property" => InterfaceKind::Property,
            "command" => InterfaceKind::Command,
            "function" => InterfaceKind::Function,
            "event" => InterfaceKind::Event,
            "task" => InterfaceKind::Task,
            _ => return Err(invalid("unsupported M5 public kind")),
        },
        inputs: parse_ports("behavior.inputs")?,
        outputs: parse_ports("behavior.outputs")?,
    };
    signature.validate().map_err(|e| invalid(e.to_string()))?;
    Ok(signature)
}

/// Resolve saved requirements first, then current-author requirements on the next bounded validation round.
/// No variant is treated as Complete just because another domain helper returned it.
pub fn merge_relation_checks(
    checks: impl IntoIterator<Item = ProjectDomainRelationCheck>,
) -> ProjectDomainRelationCheck {
    let mut saved = Vec::new();
    let mut author = Vec::new();
    for check in checks {
        match check {
            ProjectDomainRelationCheck::Complete => {}
            ProjectDomainRelationCheck::Require(r) => saved.extend(r),
            ProjectDomainRelationCheck::RequireAuthor(r) => author.extend(r),
        }
    }
    if !saved.is_empty() {
        ProjectDomainRelationCheck::Require(saved)
    } else if !author.is_empty() {
        ProjectDomainRelationCheck::RequireAuthor(author)
    } else {
        ProjectDomainRelationCheck::Complete
    }
}

/// Project supplies the real project identity at the authorized query boundary.
/// Query decoration is excluded from persistent Diff and never mutates declarations.
pub fn enrich_public_interface_query(
    snapshot: &mut cell_semantics::SemanticSnapshot,
    project: CellId,
    asset: CellId,
    definition: &BlueprintDefinition,
) {
    use cell_semantics::{SemanticProperty, SemanticValue};
    let readonly = |value| SemanticProperty {
        value,
        mutable: false,
        sensitive: false,
    };
    for export in &definition.interfaces {
        let reference = crate::behavior::member_ref(asset, definition.id, "interfaces", export.id);
        let Some(node) = snapshot.nodes.iter_mut().find(|n| n.reference == reference) else {
            continue;
        };
        let qualified = QualifiedInterface {
            project,
            owner_asset: asset,
            definition: definition.id,
            export: export.id,
        };
        match public_interface_signature_with_source(
            definition,
            qualified,
            DeclarationSource {
                project,
                asset,
                definition: definition.id,
                pinned_revision: None,
            },
        ) {
            Ok(signature) => {
                node.properties.insert(
                    name("behavior.public_state"),
                    readonly(SemanticValue::Text("ready".into())),
                );
                node.properties.insert(
                    name("behavior.public_signature"),
                    readonly(signature_value(&signature)),
                );
                node.properties.insert(
                    name("behavior.public_reason"),
                    readonly(SemanticValue::Null),
                );
                if signature.kind == InterfaceKind::Property {
                    node.properties.insert(
                        name("behavior.public_mode"),
                        readonly(SemanticValue::Text(
                            if signature.inputs.is_empty() {
                                "read_only"
                            } else {
                                "read_write"
                            }
                            .into(),
                        )),
                    );
                }
            }
            Err(reason) => {
                node.properties.insert(
                    name("behavior.public_state"),
                    readonly(SemanticValue::Text("not_ready".into())),
                );
                node.properties.insert(
                    name("behavior.public_signature"),
                    readonly(SemanticValue::Null),
                );
                node.properties.insert(
                    name("behavior.public_reason"),
                    readonly(SemanticValue::Text(reason.to_string())),
                );
            }
        }
    }
}

/// Read-only endpoint projection. Code declarations remain owned by their Library;
/// this node describes the callable endpoint, not a mutable copy of that body.
pub fn enrich_attachment_public_interface_query<R, L>(
    snapshot: &mut cell_semantics::SemanticSnapshot,
    project: CellId,
    endpoint: CellId,
    attachment: &crate::BehaviorAttachment<R, L>,
    definition: &BlueprintDefinition,
    declaration_source: crate::DeclarationSource,
) {
    use cell_semantics::*;
    if attachment.source.definition_id() != definition.id
        || declaration_source.project != project
        || declaration_source.definition != definition.id
    {
        return;
    }
    crate::attachment_authoring::enrich_attachment_slot_types(
        snapshot,
        endpoint,
        attachment.slot_id,
        definition,
    );
    let parent = crate::attachment_authoring::attachment_ref(endpoint, attachment.slot_id);
    for export in &definition.interfaces {
        let reference =
            crate::behavior::member_ref(endpoint, definition.id, "interfaces", export.id);
        if !snapshot
            .nodes
            .iter()
            .any(|node| node.reference == reference)
        {
            snapshot.nodes.push(SemanticNode {
                reference: reference.clone(),
                kind: reference.kind.clone(),
                label: export.name.clone(),
                description: None,
                state: SemanticState {
                    enabled: true,
                    ..Default::default()
                },
                properties: Default::default(),
                relations: vec![SemanticRelation {
                    kind: name("semantic.contained_by"),
                    source: reference.clone(),
                    target: parent.clone(),
                    label: None,
                }],
                origin: None,
                affordances: Vec::new(),
            });
        }
    }
    enrich_public_interface_query(snapshot, project, endpoint, definition);
    for export in &definition.interfaces {
        let reference =
            crate::behavior::member_ref(endpoint, definition.id, "interfaces", export.id);
        let Some(node) = snapshot
            .nodes
            .iter_mut()
            .find(|node| node.reference == reference)
        else {
            continue;
        };
        let qualified = QualifiedInterface {
            project,
            owner_asset: endpoint,
            definition: definition.id,
            export: export.id,
        };
        if let Ok(mut signature) =
            public_interface_signature_with_source(definition, qualified, declaration_source)
        {
            signature.declaration_source = Some(declaration_source);
            node.properties.insert(
                name("behavior.public_state"),
                SemanticProperty {
                    value: SemanticValue::Text("ready".into()),
                    mutable: false,
                    sensitive: false,
                },
            );
            node.properties.insert(
                name("behavior.public_reason"),
                SemanticProperty {
                    value: SemanticValue::Null,
                    mutable: false,
                    sensitive: false,
                },
            );
            node.properties.insert(
                name("behavior.public_signature"),
                SemanticProperty {
                    value: signature_value(&signature),
                    mutable: false,
                    sensitive: false,
                },
            );
        }
        // Endpoint declarations are read-only even when the code is currently Inline.
        // Inline edits still use the actual declaration affordances already present.
    }
    snapshot.canonicalize();
}

/// Author copy uses declaration ownership, never the host endpoint namespace for Shared code.
pub fn remap_public_signature(
    signature: &mut PublicInterfaceSignature,
    identities: &ProjectDocumentIdentityMap,
) -> Result<(), ProjectCommandError> {
    let original_decl = signature.declaration_source;
    let original_signature = signature.clone();
    for retained in &mut signature.required_library_types {
        let owner = retained
            .reference_owner
            .ok_or_else(|| invalid("library reference copy needs verified declaration owner"))?;
        let asset = db::AssetId::from_raw(owner.asset);
        if let Some(destination) = identities.assets.get(&asset) {
            retained.id = blueprint_definition::copied_behavior_identity(
                destination.into_raw(),
                "library_import",
                retained.id,
            );
            let mapped = identities.remap(cell_project::ImportAssetIdentity {
                asset,
                revision: owner.pinned_revision.map(db::AssetRevisionId::from_raw),
            })?;
            retained.reference_owner = Some(DeclarationSource {
                project: identities
                    .destination_project
                    .map(|p| p.into_raw())
                    .unwrap_or(owner.project),
                asset: mapped.asset.into_raw(),
                definition: blueprint_definition::copied_behavior_identity(
                    destination.into_raw(),
                    "definition",
                    owner.definition,
                ),
                pinned_revision: mapped.revision.map(|r| r.into_raw()),
            });
        } else if identities
            .destination_project
            .is_some_and(|p| p.into_raw() != owner.project)
        {
            return Err(invalid(
                "foreign library reference owner is outside copy closure",
            ));
        }
        if let Some(source) = retained.package_source {
            let mapped = identities.remap(cell_project::ImportAssetIdentity {
                asset: db::AssetId::from_raw(source.asset),
                revision: Some(db::AssetRevisionId::from_raw(source.revision)),
            })?;
            retained.package_source = Some(crate::LibraryPackageSource {
                project: identities
                    .destination_project
                    .map(|p| p.into_raw())
                    .unwrap_or(source.project),
                asset: mapped.asset.into_raw(),
                revision: mapped
                    .revision
                    .ok_or_else(|| invalid("library package copy lost exact revision"))?
                    .into_raw(),
            });
        }
    }

    for port in signature.inputs.iter_mut().chain(&mut signature.outputs) {
        match &mut port.data_type {
            PinType::LibraryType { import, type_id } => {
                *import =
                    remap_public_library_id(&original_signature, *import, *type_id, identities)?
            }
            PinType::ImportedLibraryType {
                library, type_id, ..
            } => {
                *library =
                    remap_public_library_id(&original_signature, *library, *type_id, identities)?
            }
            _ => {}
        }
    }
    for contract in &mut signature.required_import_types {
        if let Some(namespace) = original_decl
            .and_then(|d| identities.assets.get(&db::AssetId::from_raw(d.asset)))
            .map(|a| a.into_raw())
        {
            contract.import = blueprint_definition::copied_behavior_identity(
                namespace,
                "import",
                contract.import,
            );
        }
        let original = db::AssetId::from_raw(contract.source.asset);
        let identity = identities.remap(cell_project::ImportAssetIdentity {
            asset: original,
            revision: contract
                .source
                .pinned_revision
                .map(db::AssetRevisionId::from_raw),
        })?;
        if let Some(destination) = identities.assets.get(&original) {
            blueprint_definition::remap_type_declarations(
                &mut contract.types,
                destination.into_raw(),
            );
            contract.source.asset = identity.asset.into_raw();
            contract.source.definition = blueprint_definition::copied_behavior_identity(
                destination.into_raw(),
                "definition",
                contract.source.definition,
            );
            contract.source.pinned_revision = identity.revision.map(|r| r.into_raw());
            if let Some(project) = identities.destination_project {
                contract.source.project = project.into_raw();
            }
        } else if identities
            .destination_project
            .is_some_and(|p| p.into_raw() != contract.source.project)
        {
            return Err(invalid(
                "imported type source missing from cross-project closure",
            ));
        }
    }
    let endpoint = db::AssetId::from_raw(signature.qualified.owner_asset);
    if let Some(asset) = identities.assets.get(&endpoint) {
        signature.qualified.owner_asset = asset.into_raw();
    }
    let declaration = signature.declaration_source.unwrap_or(DeclarationSource {
        project: signature.qualified.project,
        asset: endpoint.into_raw(),
        definition: signature.qualified.definition,
        pinned_revision: None,
    });
    let source = db::AssetId::from_raw(declaration.asset);
    if let Some(destination) = identities.assets.get(&source) {
        let namespace = destination.into_raw();
        let map_type = |ty: PinType| -> Result<PinType, ProjectCommandError> {
            Ok(match ty {
                PinType::NamedType(id) => PinType::NamedType(
                    blueprint_definition::copied_behavior_identity(namespace, "type", id),
                ),
                PinType::ImportedType { import, type_id } => PinType::ImportedType {
                    import: blueprint_definition::copied_behavior_identity(
                        namespace, "import", import,
                    ),
                    type_id: identities
                        .assets
                        .get(&db::AssetId::from_raw(
                            definition_type_contract(&original_signature, type_id)?
                                .0
                                .asset,
                        ))
                        .map(|asset| {
                            blueprint_definition::copied_behavior_identity(
                                asset.into_raw(),
                                "type",
                                type_id,
                            )
                        })
                        .unwrap_or(type_id),
                },
                PinType::ImportedLibraryType {
                    import,
                    library,
                    type_id,
                } => PinType::ImportedLibraryType {
                    import: blueprint_definition::copied_behavior_identity(
                        namespace, "import", import,
                    ),
                    library,
                    type_id,
                },
                _ => ty,
            })
        };
        signature.qualified.definition = blueprint_definition::copied_behavior_identity(
            namespace,
            "definition",
            signature.qualified.definition,
        );
        signature.qualified.export = blueprint_definition::copied_behavior_identity(
            namespace,
            "export",
            signature.qualified.export,
        );
        for p in signature.inputs.iter_mut().chain(&mut signature.outputs) {
            p.id = blueprint_definition::copied_behavior_identity(namespace, "port", p.id);
            p.data_type = map_type(p.data_type)?;
        }
        for t in &mut signature.required_types {
            t.id = blueprint_definition::copied_behavior_identity(namespace, "type", t.id);
            match &mut t.body {
                TypeDeclarationKind::Array { element, .. } => *element = map_type(*element)?,
                TypeDeclarationKind::Struct { fields } => {
                    for f in fields {
                        f.id = blueprint_definition::copied_behavior_identity(
                            namespace, "field", f.id,
                        );
                        f.data_type = map_type(f.data_type)?;
                    }
                }
                TypeDeclarationKind::Enum { variants } => {
                    for v in variants {
                        v.id = blueprint_definition::copied_behavior_identity(
                            namespace, "variant", v.id,
                        );
                    }
                }
            }
        }
        if let Some(source_ref) = &mut signature.declaration_source {
            let remap = identities.remap(cell_project::ImportAssetIdentity {
                asset: source,
                revision: source_ref
                    .pinned_revision
                    .map(db::AssetRevisionId::from_raw),
            })?;
            source_ref.asset = remap.asset.into_raw();
            source_ref.pinned_revision = remap.revision.map(|r| r.into_raw());
            source_ref.definition = signature.qualified.definition;
        }
    } else if identities
        .destination_project
        .is_some_and(|p| p.into_raw() != declaration.project)
    {
        return Err(invalid(
            "cross-project declaration source is outside package closure",
        ));
    }
    if let Some(project) = identities.destination_project {
        signature.qualified.project = project.into_raw();
        if let Some(source) = &mut signature.declaration_source {
            source.project = project.into_raw();
        }
    }
    Ok(())
}

pub fn remap_public_value(
    value: &mut AuthorValue,
    signature: &PublicInterfaceSignature,
    identities: &ProjectDocumentIdentityMap,
) -> Result<(), ProjectCommandError> {
    let source = signature
        .declaration_source
        .map(|s| s.asset)
        .unwrap_or(signature.qualified.owner_asset);
    let destination = identities
        .assets
        .get(&db::AssetId::from_raw(source))
        .map(|a| a.into_raw());
    if matches!(value, AuthorValue::Binding(_)) {
        return Err(invalid(
            "constructor binding requires its actual caller binding owner map",
        ));
    }
    remap_public_literal_value(value, signature, destination, identities)
}

fn remap_public_literal_value(
    value: &mut AuthorValue,
    signature: &PublicInterfaceSignature,
    namespace: Option<CellId>,
    identities: &ProjectDocumentIdentityMap,
) -> Result<(), ProjectCommandError> {
    let mut work = vec![value];
    let mut count = 0usize;
    while let Some(value) = work.pop() {
        count += 1;
        if count > 16384 {
            return Err(invalid("literal copy budget"));
        }
        let type_namespace = match value.data_type() {
            Some(PinType::ImportedType { type_id, .. }) => {
                let (source, _) = definition_type_contract(signature, type_id)?;
                identities
                    .assets
                    .get(&db::AssetId::from_raw(source.asset))
                    .map(|a| a.into_raw())
            }
            Some(PinType::NamedType(_)) => namespace,
            _ => None,
        };
        let map = |ty: &mut PinType| -> Result<(), ProjectCommandError> {
            match ty {
                PinType::NamedType(id) => {
                    if let Some(namespace) = namespace {
                        *id =
                            blueprint_definition::copied_behavior_identity(namespace, "type", *id);
                    }
                }
                PinType::ImportedType { import, type_id } => {
                    if let Some(namespace) = namespace {
                        *import = blueprint_definition::copied_behavior_identity(
                            namespace, "import", *import,
                        );
                    }
                    if let Some(n) = type_namespace {
                        *type_id =
                            blueprint_definition::copied_behavior_identity(n, "type", *type_id);
                    }
                }
                PinType::LibraryType { import, type_id } => {
                    *import = remap_public_library_id(signature, *import, *type_id, identities)?
                }
                PinType::ImportedLibraryType {
                    import,
                    library,
                    type_id,
                } => {
                    *library = remap_public_library_id(signature, *library, *type_id, identities)?;
                    if let Some(namespace) = namespace {
                        *import = blueprint_definition::copied_behavior_identity(
                            namespace, "import", *import,
                        );
                    }
                }
                _ => {}
            }
            Ok(())
        };
        match value {
            AuthorValue::Array { ty, items } => {
                map(ty)?;
                work.extend(items.iter_mut());
            }
            AuthorValue::Struct { ty, fields } => {
                map(ty)?;
                if let Some(n) = type_namespace {
                    *fields = std::mem::take(fields)
                        .into_iter()
                        .map(|(id, value)| {
                            (
                                blueprint_definition::copied_behavior_identity(n, "field", id),
                                value,
                            )
                        })
                        .collect();
                }
                work.extend(fields.values_mut());
            }
            AuthorValue::Enum { ty, variant } => {
                map(ty)?;
                if let Some(n) = type_namespace {
                    *variant =
                        blueprint_definition::copied_behavior_identity(n, "variant", *variant);
                }
            }
            AuthorValue::Binding(_) => {
                return Err(invalid("constructor literal cannot hold binding"));
            }
            _ => {}
        }
    }
    Ok(())
}

/// Read-only projection from a verified endpoint image and separately authorized
/// library descriptor. It never changes the endpoint body into an Inline copy.
pub fn resolve_endpoint_definition(
    bytes: &[u8],
    project: CellId,
    endpoint: db::AssetId,
    descriptors: &ProjectDomainDescriptors,
) -> Result<
    Result<(BlueprintDefinition, DeclarationSource), ProjectDomainRelationCheck>,
    ProjectCommandError,
> {
    if bytes.len() > 32 * 1024 * 1024 {
        return Err(invalid("endpoint byte budget exceeded"));
    }
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| invalid(e.to_string()))?;
    let attachment = value
        .pointer("/attachment")
        .or_else(|| value.pointer("/scene/attachment"));
    let source = attachment.and_then(|a| a.get("source"));
    if let Some(source) =
        source.filter(|s| s.get("kind").and_then(|v| v.as_str()) == Some("shared"))
    {
        let resource = source
            .get("resource")
            .ok_or_else(|| invalid("Shared endpoint resource missing"))?;
        let asset: db::AssetId = serde_json::from_value(
            resource
                .get("asset")
                .cloned()
                .ok_or_else(|| invalid("Shared resource asset missing"))?,
        )
        .map_err(|e| invalid(e.to_string()))?;
        let pin_value = resource
            .get("pinned_revision")
            .or_else(|| resource.get("revision"));
        let pin: Option<db::AssetRevisionId> = pin_value
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()
            .map_err(|e| invalid(e.to_string()))?
            .flatten();
        let reference = ProjectDomainAssetReference {
            asset,
            pinned_revision: pin,
            expected_kind: Some(crate::library_document::library_asset_kind()),
        };
        let (kind, body) = if let Some(pin) = pin {
            let Some(d) = descriptors.get(asset, Some(pin)) else {
                return Ok(Err(ProjectDomainRelationCheck::Require(vec![reference])));
            };
            (&d.kind, d.bytes.as_ref())
        } else {
            let Some(d) = descriptors.get_author(asset) else {
                return Ok(Err(ProjectDomainRelationCheck::RequireAuthor(vec![
                    reference,
                ])));
            };
            if d.project.into_raw() != project {
                return Err(invalid("Shared declaration Project mismatch"));
            }
            (&d.kind, d.bytes.as_ref())
        };
        if *kind != crate::library_document::library_asset_kind() {
            return Err(invalid("Shared declaration must be Blueprint Library"));
        }
        let library = crate::library_document::decode_library(body)?;
        let expected: DefinitionId = serde_json::from_value(
            source
                .get("definition")
                .cloned()
                .ok_or_else(|| invalid("Shared DefinitionId missing"))?,
        )
        .map_err(|e| invalid(e.to_string()))?;
        if expected != library.definition.id {
            return Err(invalid("Shared declaration DefinitionId stale"));
        }
        return Ok(Ok((
            library.definition,
            DeclarationSource {
                project,
                asset: asset.into_raw(),
                definition: expected,
                pinned_revision: pin.map(|p| p.into_raw()),
            },
        )));
    }
    let definition = definition_from_owner_bytes(bytes)?;
    let origin = DeclarationSource {
        project,
        asset: endpoint.into_raw(),
        definition: definition.id,
        pinned_revision: None,
    };
    Ok(Ok((definition, origin)))
}

pub fn pin_type_semantic(ty: PinType) -> SemanticValue {
    semantic_json(&serde_json::to_value(ty).expect("PinType"))
}
pub fn parse_pin_type_semantic(value: &SemanticValue) -> Result<PinType, ProjectCommandError> {
    serde_json::from_value(semantic_to_json(value)?).map_err(|e| invalid(e.to_string()))
}
// JSON map keys include typed IDs (':'/'-'), Unicode and empty strings. Keep
// ordinary metadata names readable, reserving one injective escape namespace.
// This is a query/argument projection; persistent author JSON is unchanged.
const JSON_KEY_ESCAPE: &str = "json_";
fn semantic_json_key(key: &str) -> SemanticName {
    let ordinary = format!("behavior.{key}");
    if !key.starts_with(JSON_KEY_ESCAPE)
        && let Ok(name) = ordinary.parse()
    {
        return name;
    }
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::from("behavior.json_");
    for byte in key.as_bytes() {
        encoded.push(char::from(HEX[usize::from(byte >> 4)]));
        encoded.push(char::from(HEX[usize::from(byte & 15)]));
    }
    encoded
        .parse()
        .expect("ASCII JSON key escape is a SemanticName")
}
fn semantic_json_key_decode(name: &SemanticName) -> Result<String, ProjectCommandError> {
    let key = name
        .as_str()
        .strip_prefix("behavior.")
        .ok_or_else(|| invalid("typed contract object namespace required"))?;
    let decoded = if let Some(hex) = key.strip_prefix(JSON_KEY_ESCAPE) {
        if hex.len() % 2 != 0 {
            return Err(invalid("typed contract key escape requires whole bytes"));
        }
        let nibble = |byte| match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            _ => None,
        };
        let mut bytes = Vec::with_capacity(hex.len() / 2);
        for pair in hex.as_bytes().chunks_exact(2) {
            let high =
                nibble(pair[0]).ok_or_else(|| invalid("invalid typed contract key escape"))?;
            let low =
                nibble(pair[1]).ok_or_else(|| invalid("invalid typed contract key escape"))?;
            bytes.push(high * 16 + low);
        }
        String::from_utf8(bytes).map_err(|_| invalid("typed contract key escape must be UTF-8"))?
    } else {
        key.to_owned()
    };
    if semantic_json_key(&decoded) != *name {
        return Err(invalid("typed contract key escape is not canonical"));
    }
    Ok(decoded)
}

pub(crate) fn semantic_json(value: &serde_json::Value) -> SemanticValue {
    match value {
        serde_json::Value::Null => SemanticValue::Null,
        serde_json::Value::Bool(v) => SemanticValue::Bool(*v),
        serde_json::Value::Number(v) => v
            .as_i64()
            .map(SemanticValue::Integer)
            .unwrap_or_else(|| SemanticValue::Number(v.as_f64().unwrap())),
        serde_json::Value::String(v) => SemanticValue::Text(v.clone()),
        serde_json::Value::Array(v) => SemanticValue::List(v.iter().map(semantic_json).collect()),
        serde_json::Value::Object(v) => SemanticValue::Object(
            v.iter()
                .map(|(key, value)| (semantic_json_key(key), semantic_json(value)))
                .collect(),
        ),
    }
}
pub(crate) fn semantic_to_json(
    value: &SemanticValue,
) -> Result<serde_json::Value, ProjectCommandError> {
    Ok(match value {
        SemanticValue::Null => serde_json::Value::Null,
        SemanticValue::Bool(v) => (*v).into(),
        SemanticValue::Integer(v) => (*v).into(),
        SemanticValue::Number(v) => serde_json::Number::from_f64(*v)
            .ok_or_else(|| invalid("finite number required"))?
            .into(),
        SemanticValue::Text(v) => v.clone().into(),
        SemanticValue::List(v) => {
            serde_json::Value::Array(v.iter().map(semantic_to_json).collect::<Result<_, _>>()?)
        }
        SemanticValue::Object(v) => {
            let mut object = serde_json::Map::new();
            for (key, value) in v {
                let key = semantic_json_key_decode(key)?;
                if object.insert(key, semantic_to_json(value)?).is_some() {
                    return Err(invalid("typed contract object has duplicate decoded keys"));
                }
            }
            serde_json::Value::Object(object)
        }
        _ => return Err(invalid("typed contract value kind unsupported")),
    })
}
fn parse_declaration_source(
    value: &SemanticValue,
) -> Result<DeclarationSource, ProjectCommandError> {
    let SemanticValue::Object(fields) = value else {
        return Err(invalid("declaration_source Object required"));
    };
    if fields.len() != 4 {
        return Err(invalid("declaration_source fields missing/unknown"));
    }
    let get = |key: &str| -> Result<&str, ProjectCommandError> {
        match fields.get(&name(key)) {
            Some(SemanticValue::Text(v)) => Ok(v),
            _ => Err(invalid("declaration source typed Text required")),
        }
    };
    Ok(DeclarationSource {
        project: get("behavior.project")?
            .parse::<db::ProjectId>()
            .map_err(|_| invalid("typed ProjectId required"))?
            .into_raw(),
        asset: get("behavior.asset")?
            .parse::<db::AssetId>()
            .map_err(|_| invalid("typed AssetId required"))?
            .into_raw(),
        definition: get("behavior.definition")?
            .parse()
            .map_err(|_| invalid("typed DefinitionId required"))?,
        pinned_revision: match fields.get(&name("behavior.pinned_revision")) {
            Some(SemanticValue::Null) => None,
            Some(SemanticValue::Text(v)) => Some(
                v.parse::<db::AssetRevisionId>()
                    .map_err(|_| invalid("typed pin required"))?
                    .into_raw(),
            ),
            _ => return Err(invalid("pin Text or Null required")),
        },
    })
}

/// Declaration provenance is a real source dependency, separate from a callable endpoint.
pub fn definition_referenced_assets(
    definition: &BlueprintDefinition,
) -> Vec<cell_project::ProjectDomainAssetReference> {
    let mut refs = Vec::new();
    for source in definition
        .library_imports
        .iter()
        .filter_map(|import| import.package_source)
    {
        let reference = crate::function_library::package_source_reference(source);
        if !refs.contains(&reference) {
            refs.push(reference);
        }
    }
    for import in &definition.imports {
        if let Some(source) = import.signature.declaration_source {
            let reference = cell_project::ProjectDomainAssetReference {
                asset: db::AssetId::from_raw(source.asset),
                pinned_revision: source.pinned_revision.map(db::AssetRevisionId::from_raw),
                expected_kind: None,
            };
            if !refs.contains(&reference) {
                refs.push(reference);
            }
        }
    }
    for source in definition
        .imports
        .iter()
        .flat_map(|i| i.signature.required_import_types.iter().map(|c| c.source))
    {
        let reference = cell_project::ProjectDomainAssetReference {
            asset: db::AssetId::from_raw(source.asset),
            pinned_revision: source.pinned_revision.map(db::AssetRevisionId::from_raw),
            expected_kind: None,
        };
        if !refs.contains(&reference) {
            refs.push(reference);
        }
    }
    for import in definition
        .imports
        .iter()
        .flat_map(|i| &i.signature.required_library_types)
    {
        if let Some(source) = import.package_source {
            let reference = crate::function_library::package_source_reference(source);
            if !refs.contains(&reference) {
                refs.push(reference);
            }
        }
        if let Some(source) = import.reference_owner {
            let reference = cell_project::ProjectDomainAssetReference {
                asset: db::AssetId::from_raw(source.asset),
                pinned_revision: source.pinned_revision.map(db::AssetRevisionId::from_raw),
                expected_kind: None,
            };
            if !refs.contains(&reference) {
                refs.push(reference);
            }
        }
    }
    refs
}

/// Host copy has already mapped its own IDs. This second pass maps only foreign
/// nominal symbols using the still-original trusted import declaration contracts.
pub fn remap_imported_literal(
    value: &mut AuthorValue,
    definition: &BlueprintDefinition,
    identities: &ProjectDocumentIdentityMap,
) -> Result<(), ProjectCommandError> {
    let mut work = vec![value];
    let mut count = 0usize;
    while let Some(value) = work.pop() {
        count += 1;
        if count > 16384 {
            return Err(invalid("imported literal copy budget"));
        }
        let namespace = if let Some(PinType::ImportedType { import, type_id }) = value.data_type() {
            let signature = &definition
                .imports
                .iter()
                .find(|i| i.id == import)
                .ok_or_else(|| invalid("copied import context missing"))?
                .signature;
            let (source, _) = definition_type_contract(signature, type_id)?;
            identities
                .assets
                .get(&db::AssetId::from_raw(source.asset))
                .map(|a| a.into_raw())
        } else {
            None
        };
        let map_type = |ty: &mut PinType| -> Result<(), ProjectCommandError> {
            if let PinType::ImportedLibraryType {
                import,
                library,
                type_id,
            } = ty
            {
                let signature = &definition
                    .imports
                    .iter()
                    .find(|i| i.id == *import)
                    .ok_or_else(|| invalid("copied outer library context missing"))?
                    .signature;
                *library = remap_public_library_id(signature, *library, *type_id, identities)?;
                return Ok(());
            }
            if let (Some(n), PinType::ImportedType { type_id, .. }) = (namespace, ty) {
                *type_id = blueprint_definition::copied_behavior_identity(n, "type", *type_id);
            }
            Ok(())
        };
        match value {
            AuthorValue::Array { ty, items } => {
                map_type(ty)?;
                work.extend(items.iter_mut());
            }
            AuthorValue::Struct { ty, fields } => {
                map_type(ty)?;
                if let Some(n) = namespace {
                    *fields = std::mem::take(fields)
                        .into_iter()
                        .map(|(id, value)| {
                            (
                                blueprint_definition::copied_behavior_identity(n, "field", id),
                                value,
                            )
                        })
                        .collect();
                }
                work.extend(fields.values_mut());
            }
            AuthorValue::Enum { ty, variant } => {
                map_type(ty)?;
                if let Some(n) = namespace {
                    *variant =
                        blueprint_definition::copied_behavior_identity(n, "variant", *variant);
                }
            }
            _ => {}
        }
    }
    Ok(())
}
fn remap_imported_definition_symbols(
    definition: &mut BlueprintDefinition,
    identities: &ProjectDocumentIdentityMap,
) -> Result<(), ProjectCommandError> {
    let original = definition.clone();
    let namespace = |ty: PinType| -> Result<Option<CellId>, ProjectCommandError> {
        if let PinType::ImportedType { import, type_id } = ty {
            let signature = &original
                .imports
                .iter()
                .find(|i| i.id == import)
                .ok_or_else(|| invalid("copied import context missing"))?
                .signature;
            let (source, _) = definition_type_contract(signature, type_id)?;
            Ok(identities
                .assets
                .get(&db::AssetId::from_raw(source.asset))
                .map(|a| a.into_raw()))
        } else {
            Ok(None)
        }
    };
    let map_type = |ty: &mut PinType| -> Result<(), ProjectCommandError> {
        if let PinType::ImportedLibraryType {
            import,
            library,
            type_id,
        } = ty
        {
            let signature = &original
                .imports
                .iter()
                .find(|i| i.id == *import)
                .ok_or_else(|| invalid("copied outer library context missing"))?
                .signature;
            *library = remap_public_library_id(signature, *library, *type_id, identities)?;
            return Ok(());
        }
        if let Some(n) = namespace(*ty)?
            && let PinType::ImportedType { type_id, .. } = ty
        {
            *type_id = blueprint_definition::copied_behavior_identity(n, "type", *type_id);
        }
        Ok(())
    };
    for variable in &mut definition.variables {
        map_type(&mut variable.data_type)?;
        remap_imported_literal(&mut variable.default, &original, identities)?;
    }
    for graph in &mut definition.graphs {
        for local in &mut graph.locals {
            map_type(&mut local.data_type)?;
            remap_imported_literal(&mut local.default, &original, identities)?;
        }
        for node in &mut graph.data.nodes {
            if let NodeProperty::Collection(p) = &mut node.property
                && let Some(ty) = p.ty
            {
                if let Some(n) = namespace(ty)? {
                    if let Some(id) = p.field {
                        p.field = Some(blueprint_definition::copied_behavior_identity(
                            n, "field", id,
                        ));
                    }
                    if let Some(id) = p.variant {
                        p.variant = Some(blueprint_definition::copied_behavior_identity(
                            n, "variant", id,
                        ));
                    }
                }
                let mut next = ty;
                map_type(&mut next)?;
                p.ty = Some(next);
            }
            for pin in &mut node.dynamic_pins {
                if !matches!(node.property, NodeProperty::PublicInterface(_)) {
                    map_type(&mut pin.data_type)?;
                }
            }
        }
    }
    for event in &mut definition.events {
        for port in &mut event.parameters {
            map_type(&mut port.data_type)?;
        }
    }
    for export in &mut definition.interfaces {
        for port in export.inputs.iter_mut().chain(&mut export.outputs) {
            map_type(&mut port.data_type)?;
        }
    }
    Ok(())
}

/// Compatibility discovery is reserved for the old Definition-only address.
/// Every Library caller must supply its actual import identity instead.
pub(crate) fn definition_type_contract(
    signature: &PublicInterfaceSignature,
    id: crate::TypeId,
) -> Result<(DeclarationSource, &[TypeDeclaration]), ProjectCommandError> {
    let address = signature
        .unique_definition_type_address(id)
        .map_err(|e| invalid(e.to_string()))?;
    match signature
        .type_contract(address)
        .map_err(|e| invalid(e.to_string()))?
    {
        blueprint_definition::PublicTypeContract::Definition {
            source,
            declarations,
        } => Ok((source, declarations)),
        _ => Err(invalid(
            "Definition-only discovery resolved a library contract",
        )),
    }
}

pub(crate) fn remap_public_library_id(
    signature: &PublicInterfaceSignature,
    id: crate::LibraryImportId,
    type_id: crate::TypeId,
    identities: &ProjectDocumentIdentityMap,
) -> Result<crate::LibraryImportId, ProjectCommandError> {
    let blueprint_definition::PublicTypeContract::Library { import } = signature
        .type_contract(blueprint_definition::PublicTypeAddress::Library {
            import: id,
            type_id,
        })
        .map_err(|e| invalid(e.to_string()))?
    else {
        return Err(invalid("library copy requires exact library address"));
    };
    let owner = import
        .reference_owner
        .ok_or_else(|| invalid("library copy requires verified reference owner"))?;
    if let Some(asset) = identities.assets.get(&db::AssetId::from_raw(owner.asset)) {
        Ok(blueprint_definition::copied_behavior_identity(
            asset.into_raw(),
            "library_import",
            id,
        ))
    } else if identities
        .destination_project
        .is_some_and(|p| p.into_raw() != owner.project)
    {
        Err(invalid("library owner outside cross-project copy closure"))
    } else {
        Ok(id)
    }
}

/// Serialize before building the readonly semantic tree. An oversized complete
/// contract is omitted as Null; a partial type source is never published.
pub(crate) fn bounded_readonly_metadata(value: &impl serde::Serialize) -> SemanticValue {
    struct Writer(Vec<u8>);
    impl std::io::Write for Writer {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if bytes.len() > (16 * 1024usize).saturating_sub(self.0.len()) {
                return Err(std::io::Error::other(
                    "readonly metadata exceeds query budget",
                ));
            }
            self.0.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut writer = Writer(Vec::new());
    if serde_json::to_writer(&mut writer, value).is_err() {
        return SemanticValue::Null;
    }
    serde_json::from_slice(&writer.0)
        .map(|json| semantic_json(&json))
        .unwrap_or(SemanticValue::Null)
}
pub(crate) fn readonly_import_type_metadata(definition: &BlueprintDefinition) -> SemanticValue {
    #[derive(serde::Serialize)]
    struct Projection<'a> {
        import: ImportId,
        signature: &'a PublicInterfaceSignature,
    }
    let imports: Vec<_> = definition
        .imports
        .iter()
        .filter(|i| {
            !i.signature.required_types.is_empty()
                || !i.signature.required_import_types.is_empty()
                || !i.signature.required_library_types.is_empty()
        })
        .map(|i| Projection {
            import: i.id,
            signature: &i.signature,
        })
        .collect();
    if matches!(bounded_readonly_metadata(&imports), SemanticValue::Null) {
        return SemanticValue::Null;
    }
    SemanticValue::List(
        imports
            .iter()
            .map(|i| {
                SemanticValue::Object(BTreeMap::from([
                    (
                        name("behavior.import"),
                        SemanticValue::Text(i.import.to_string()),
                    ),
                    (name("behavior.signature"), signature_value(i.signature)),
                ]))
            })
            .collect(),
    )
}

#[cfg(test)]
mod query_json_key_tests {
    use super::*;
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    fn json_projection_preserves_typed_id_unicode_empty_and_reserved_keys_without_collision() {
        let value = serde_json::json!({"kind":"struct", "fields":{
            "bpfield:2f2d610c-6cdc-5474-b8ef-eff5a3633e95":{"kind":"integer","value": "9223372036854775807"},
            "json_62706669656c64": 1, "json_": 2, "": 3, "颜色.值": 4,
            "field.name": 5, "f0": 6, "json_6b696e64":7
        }});
        let projected = semantic_json(&value);
        assert_eq!(semantic_to_json(&projected).unwrap(), value);
        let SemanticValue::Object(fields) = projected else {
            panic!()
        };
        assert!(fields.contains_key(&name("behavior.kind")));
        assert!(fields.contains_key(&name("behavior.fields")));
    }
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    fn json_projection_rejects_noncanonical_aliases_malformed_hex_and_invalid_utf8() {
        for key in [
            "behavior.json_6b696e64",
            "behavior.json_f",
            "behavior.json_gg",
            "behavior.json_ff",
            "foreign.kind",
        ] {
            let projected = SemanticValue::Object([(name(key), SemanticValue::Null)].into());
            assert!(semantic_to_json(&projected).is_err(), "{key}");
        }
        let alias = SemanticValue::Object(
            [
                (name("behavior.kind"), SemanticValue::Text("number".into())),
                (
                    name("behavior.json_6b696e64"),
                    SemanticValue::Text("string".into()),
                ),
            ]
            .into(),
        );
        assert!(semantic_to_json(&alias).is_err());
    }
}
