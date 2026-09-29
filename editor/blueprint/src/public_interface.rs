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
        .pointer("/behavior/definition")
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
    let mut saved = Vec::new();
    let mut author = Vec::new();
    for import in &behavior.definition.imports {
        let resource = behavior
            .slot
            .resources
            .get(&import.binding)
            .ok_or_else(|| invalid("public import resource binding missing"))?;
        let resource = reference(resource);
        if resource.asset.into_raw() != import.signature.qualified.owner_asset {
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
        let source = definition_from_owner_bytes(bytes)?;
        let actual = public_interface_signature(&source, import.signature.qualified)
            .map_err(|e| invalid(e.to_string()))?;
        if actual != import.signature {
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
    for import in &mut definition.imports {
        let source = db::AssetId::from_raw(import.signature.qualified.owner_asset);
        if let Some(destination) = identities.assets.get(&source) {
            let namespace = destination.into_raw();
            let q = &mut import.signature.qualified;
            q.owner_asset = namespace;
            q.definition = blueprint_definition::copied_behavior_identity(
                namespace,
                "definition",
                q.definition,
            );
            q.export =
                blueprint_definition::copied_behavior_identity(namespace, "export", q.export);
            for port in import
                .signature
                .inputs
                .iter_mut()
                .chain(&mut import.signature.outputs)
            {
                port.id =
                    blueprint_definition::copied_behavior_identity(namespace, "port", port.id);
            }
        } else if identities
            .destination_project
            .is_some_and(|p| p.into_raw() != import.signature.qualified.project)
        {
            return Err(invalid(
                "cross-project public import target is outside the package closure",
            ));
        }
        if let Some(project) = identities.destination_project {
            import.signature.qualified.project = project.into_raw();
        }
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
            public_interface_signature(definition, qualified)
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
                            (
                                name("behavior.type"),
                                SemanticValue::Text(
                                    crate::behavior::data_type_name(p.data_type).into(),
                                ),
                            ),
                        ]
                        .into(),
                    )
                })
                .collect(),
        )
    };
    SemanticValue::Object(
        [
            (
                name("behavior.project"),
                SemanticValue::Text(
                    db::ProjectId::from_raw(signature.qualified.project).to_string(),
                ),
            ),
            (
                name("behavior.asset"),
                SemanticValue::Text(
                    db::AssetId::from_raw(signature.qualified.owner_asset).to_string(),
                ),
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
        .into(),
    )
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
    if fields.len() != keys.len() || fields.keys().any(|k| !keys.contains(&k.as_str())) {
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
        if values.len() > 1 {
            return Err(invalid("M5 public ports limited to one"));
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
                    data_type: crate::behavior::parse_data_type(get("behavior.type")?)?,
                })
            })
            .collect()
    };
    let signature = PublicInterfaceSignature {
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
        match public_interface_signature(definition, qualified) {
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
