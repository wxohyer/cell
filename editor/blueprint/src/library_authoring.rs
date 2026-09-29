//! Abstract Library contracts are authored by the same semantic command pipeline.
use crate::*;
use cell_id::{CellId, IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::*;
fn name(value: &str) -> SemanticName {
    value.parse().unwrap()
}
fn fail(value: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, value)
}
fn parameter(
    key: &str,
    required: bool,
    kind: SemanticValueKind,
    values: &[&str],
) -> SemanticParameter {
    SemanticParameter {
        name: name(key),
        label: key.into(),
        description: None,
        schema: SemanticValueSchema {
            required,
            kind: Some(kind),
            allowed: values
                .iter()
                .map(|v| SemanticValue::Text((*v).into()))
                .collect(),
            ..Default::default()
        },
    }
}
pub fn schema() -> ProjectDomainSchema {
    let mut schema = crate::behavior::behavior_operation_schema();
    schema.operations.clear();
    schema.domain = name("cell.blueprint_library");
    for (op, target, parameters) in [
        (
            "behavior.library_host_set",
            "blueprint.definition",
            vec![parameter(
                "behavior.kind",
                true,
                SemanticValueKind::Text,
                &["utility", "blueprint", "ui", "scene", "prefab"],
            )],
        ),
        (
            "behavior.library_requirement_create",
            "blueprint.definition",
            vec![
                parameter("behavior.name", true, SemanticValueKind::Text, &[]),
                parameter(
                    "behavior.kind",
                    true,
                    SemanticValueKind::Text,
                    &["resource", "local_target"],
                ),
                parameter(
                    "behavior.category",
                    true,
                    SemanticValueKind::Text,
                    &[
                        "ui_instance",
                        "ui_widget",
                        "scene_instance",
                        "prefab_instance",
                        "entity",
                        "component",
                        "animator",
                        "blueprint",
                        "blueprint_library",
                        "ui",
                        "scene",
                        "prefab",
                        "model",
                        "material",
                        "texture",
                        "animation",
                        "effect",
                        "gaussian",
                    ],
                ),
                parameter("behavior.resource", false, SemanticValueKind::Object, &[]),
            ],
        ),
        (
            "behavior.library_requirement_remove",
            "blueprint.binding",
            vec![],
        ),
    ] {
        schema.operations.push(ProjectDomainOperation{target_kinds:[name(target)].into_iter().collect(),action:SemanticActionDescriptor{operation:name(op),label:op.into(),description:Some("One author transaction for abstract typed categories; no actual Widget/entity is owned by a Library. Removing referenced contracts is rejected.".into()),parameters,permission:None,risk:ActionRisk::Reversible,reversible:true}});
    }
    schema
}
pub fn append_snapshot(
    snapshot: &mut SemanticSnapshot,
    document: CellId,
    library: &crate::library_document::LibraryDocument,
) -> Result<(), ProjectCommandError> {
    let ops = schema().operations;
    if let Some(root) = snapshot
        .nodes
        .iter_mut()
        .find(|n| n.reference == crate::behavior::definition_ref(document, library.definition.id))
    {
        root.properties.insert(
            name("behavior.requirements_record"),
            SemanticProperty {
                value: SemanticValue::Text(
                    serde_json::to_string(&library.requirements)
                        .map_err(|e| fail(e.to_string()))?,
                ),
                mutable: false,
                sensitive: false,
            },
        );
        root.properties.insert(
            name("behavior.host_kind"),
            SemanticProperty {
                value: SemanticValue::Text(
                    serde_json::to_value(library.requirements.host_kind)
                        .unwrap()
                        .as_str()
                        .unwrap()
                        .into(),
                ),
                mutable: false,
                sensitive: false,
            },
        );
        root.affordances.extend(
            ops.iter()
                .filter(|o| o.target_kinds.contains(&name("blueprint.definition")))
                .map(|o| o.action.clone()),
        );
    }
    for (id, requirement) in &library.requirements.bindings {
        if let Some(node) = snapshot.nodes.iter_mut().find(|n| {
            n.reference
                == crate::behavior::member_ref(document, library.definition.id, "bindings", id)
        }) {
            node.properties.insert(
                name("behavior.requirement"),
                SemanticProperty {
                    value: crate::public_interface::semantic_json(
                        &serde_json::to_value(requirement).map_err(|e| fail(e.to_string()))?,
                    ),
                    mutable: false,
                    sensitive: false,
                },
            );
            node.affordances.extend(
                ops.iter()
                    .filter(|o| {
                        o.action.operation.as_str() == "behavior.library_requirement_remove"
                    })
                    .map(|o| o.action.clone()),
            );
        }
    }
    Ok(())
}
pub fn apply(
    document: CellId,
    library: &mut crate::library_document::LibraryDocument,
    request: &SemanticActionRequest,
) -> Result<(), ProjectCommandError> {
    cell_project::validate_domain_request(&schema(), request)?;
    let get = |key: &str| {
        request
            .arguments
            .get(&name(key))
            .ok_or_else(|| fail(format!("{key} required")))
    };
    let text = |key: &str| -> Result<&str, ProjectCommandError> {
        if let SemanticValue::Text(value) = get(key)? {
            Ok(value)
        } else {
            Err(fail("text required"))
        }
    };
    if request.operation.as_str() == "behavior.library_requirement_remove" {
        let id = library
            .definition
            .bindings
            .iter()
            .find(|b| {
                crate::behavior::member_ref(document, library.definition.id, "bindings", b.id)
                    == request.target
            })
            .map(|b| b.id)
            .ok_or_else(|| fail("stale binding contract"))?;
        library.definition.bindings.retain(|b| b.id != id);
        library.requirements.bindings.remove(&id);
    } else {
        if request.target != crate::behavior::definition_ref(document, library.definition.id) {
            return Err(fail("foreign Library definition"));
        }
        if request.operation.as_str() == "behavior.library_host_set" {
            library.requirements.host_kind =
                serde_json::from_value(serde_json::Value::String(text("behavior.kind")?.into()))
                    .map_err(|e| fail(e.to_string()))?;
        } else {
            let id = SystemIdGenerator.generate();
            let kind = text("behavior.kind")?;
            let category = text("behavior.category")?;
            let (kind, requirement) = if kind == "local_target" {
                if request.arguments.contains_key(&name("behavior.resource")) {
                    return Err(fail("local contract has no resource default"));
                }
                (
                    BindingKind::LocalTarget,
                    BindingRequirement::Local {
                        object_kind: serde_json::from_value(serde_json::Value::String(
                            category.into(),
                        ))
                        .map_err(|e| fail(e.to_string()))?,
                    },
                )
            } else {
                (
                    BindingKind::Resource,
                    BindingRequirement::Resource {
                        resource_kind: serde_json::from_value(serde_json::Value::String(
                            category.into(),
                        ))
                        .map_err(|e| fail(e.to_string()))?,
                        default: request
                            .arguments
                            .get(&name("behavior.resource"))
                            .map(crate::behavior::parse_resource_reference)
                            .transpose()?,
                    },
                )
            };
            library.definition.bindings.push(BindingDeclaration {
                id,
                name: text("behavior.name")?.into(),
                kind,
            });
            library.requirements.bindings.insert(id, requirement);
        }
    }
    library
        .validate(Default::default())
        .map_err(|e| fail(e.to_string()))
}
