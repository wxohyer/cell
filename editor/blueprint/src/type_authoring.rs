//! Controlled type declaration edits, routed through the shared author reducer.
use crate::*;
use cell_id::{CellId, IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::*;
use std::collections::BTreeMap;
use std::sync::OnceLock;
fn name(s: &str) -> SemanticName {
    s.parse().unwrap()
}
fn fail(s: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, s)
}
pub fn type_ref(document: CellId, definition: DefinitionId, id: TypeId) -> SemanticRef {
    crate::behavior::member_ref(document, definition, "types", id)
}
fn parameter(
    key: &str,
    required: bool,
    kind: Option<SemanticValueKind>,
    description: &str,
) -> SemanticParameter {
    SemanticParameter {
        name: name(key),
        label: key.into(),
        description: Some(description.into()),
        schema: SemanticValueSchema {
            required,
            kind,
            ..Default::default()
        },
    }
}
pub fn schema() -> ProjectDomainSchema {
    schema_ref().clone()
}
pub(crate) fn schema_ref() -> &'static ProjectDomainSchema {
    static SCHEMA: OnceLock<ProjectDomainSchema> = OnceLock::new();
    SCHEMA.get_or_init(build_schema)
}
fn build_schema() -> ProjectDomainSchema {
    let mut schema = ProjectDomainSchema {
        schema_version: SEMANTIC_SCHEMA_VERSION,
        domain: name("cell.blueprint"),
        operations: Vec::with_capacity(3),
    };
    for (op, target) in [
        ("behavior.type_create", "blueprint.definition"),
        ("behavior.type_set", "blueprint.type"),
        ("behavior.type_delete", "blueprint.type"),
    ] {
        let parameters = if op.ends_with("delete") {
            vec![]
        } else {
            vec![
                parameter(
                    "behavior.name",
                    true,
                    Some(SemanticValueKind::Text),
                    "Bounded unique type name",
                ),
                parameter(
                    "behavior.kind",
                    true,
                    Some(SemanticValueKind::Text),
                    "array, struct, or enum",
                ),
                parameter(
                    "behavior.element",
                    false,
                    None,
                    "Array element: scalar protocol name or named type value from trusted query; only local references in a type table",
                ),
                parameter(
                    "behavior.max_items",
                    false,
                    Some(SemanticValueKind::Integer),
                    "Array capacity 1..4096",
                ),
                parameter(
                    "behavior.fields",
                    false,
                    Some(SemanticValueKind::List),
                    "Struct fields <=256. Object {behavior.name,behavior.type,behavior.field?:complete field Ref}. Existing field references preserve ID; omitted field allocates a fresh object.",
                ),
                parameter(
                    "behavior.variants",
                    false,
                    Some(SemanticValueKind::List),
                    "Enum tags <=256. Object {behavior.name,behavior.variant?:complete variant Ref}; no payload.",
                ),
            ]
        };
        schema.operations.push(ProjectDomainOperation{target_kinds:[name(target)].into_iter().collect(),action:SemanticActionDescriptor{operation:name(op),label:op.into(),description:Some("Project transaction; recursive types, foreign table fields and stale references are rejected. Changing used signatures requires explicit rebind.".into()),parameters,permission:None,risk:ActionRisk::Reversible,reversible:true}});
    }
    schema
}
pub fn append_snapshot(
    snapshot: &mut SemanticSnapshot,
    document: CellId,
    definition: &BlueprintDefinition,
) -> Result<(), ProjectCommandError> {
    let ops = &schema_ref().operations;
    let parent = crate::behavior::definition_ref(document, definition.id);
    if let Some(root) = snapshot.nodes.iter_mut().find(|n| n.reference == parent) {
        root.affordances.extend(
            ops.iter()
                .filter(|o| o.action.operation.as_str() == "behavior.type_create")
                .map(|o| o.action.clone()),
        );
    }
    for declaration in &definition.types {
        let reference = type_ref(document, definition.id, declaration.id);
        let readonly = |value| SemanticProperty {
            value,
            mutable: false,
            sensitive: false,
        };
        snapshot.nodes.push(SemanticNode {
            kind: reference.kind.clone(),
            reference: reference.clone(),
            label: declaration.name.clone(),
            description: None,
            origin: None,
            state: SemanticState {
                enabled: true,
                ..Default::default()
            },
            properties: BTreeMap::from([
                (
                    name("behavior.type"),
                    readonly(crate::public_interface::pin_type_semantic(
                        PinType::NamedType(declaration.id),
                    )),
                ),
                (
                    name("behavior.declaration"),
                    readonly(crate::public_interface::semantic_json(
                        &serde_json::to_value(declaration).map_err(|e| fail(e.to_string()))?,
                    )),
                ),
            ]),
            relations: vec![SemanticRelation {
                kind: name("semantic.contained_by"),
                source: reference.clone(),
                target: parent.clone(),
                label: None,
            }],
            affordances: ops
                .iter()
                .filter(|o| o.action.operation.as_str() != "behavior.type_create")
                .map(|o| o.action.clone())
                .collect(),
        });
        let members: Vec<(&str, String, String)> = match &declaration.body {
            TypeDeclarationKind::Struct { fields } => fields
                .iter()
                .map(|f| ("fields", f.id.to_string(), f.name.clone()))
                .collect(),
            TypeDeclarationKind::Enum { variants } => variants
                .iter()
                .map(|f| ("variants", f.id.to_string(), f.name.clone()))
                .collect(),
            _ => vec![],
        };
        for (group, id, label) in members {
            let member = member_ref(document, definition.id, declaration.id, group, &id);
            snapshot.nodes.push(SemanticNode {
                kind: member.kind.clone(),
                reference: member.clone(),
                label,
                description: None,
                origin: None,
                state: Default::default(),
                properties: Default::default(),
                affordances: vec![],
                relations: vec![SemanticRelation {
                    kind: name("semantic.contained_by"),
                    source: member,
                    target: reference.clone(),
                    label: None,
                }],
            });
        }
    }
    Ok(())
}
pub fn member_ref(
    document: CellId,
    definition: DefinitionId,
    ty: TypeId,
    group: &str,
    id: impl std::fmt::Display,
) -> SemanticRef {
    SemanticRef::document_path(
        name(if group == "fields" {
            "blueprint.type_field"
        } else {
            "blueprint.type_variant"
        }),
        document,
        SemanticPath::new(format!("behavior/{definition}/types/{ty}/{group}/{id}")).unwrap(),
    )
}
pub fn apply(
    document: CellId,
    definition: &mut BlueprintDefinition,
    request: &SemanticActionRequest,
) -> Result<(), ProjectCommandError> {
    let old = definition
        .types
        .iter()
        .find(|d| type_ref(document, definition.id, d.id) == request.target)
        .cloned();
    if request.operation.as_str() == "behavior.type_delete" {
        let old = old.ok_or_else(|| fail("stale type"))?;
        definition.types.retain(|d| d.id != old.id);
        return definition
            .validate(Default::default())
            .map_err(|e| fail(e.to_string()));
    }
    let create = request.operation.as_str() == "behavior.type_create";
    if create && request.target != crate::behavior::definition_ref(document, definition.id) {
        return Err(fail("foreign definition"));
    }
    if !create && old.is_none() {
        return Err(fail("stale type"));
    }
    let id = old
        .as_ref()
        .map(|d| d.id)
        .unwrap_or_else(|| SystemIdGenerator.generate());
    let get = |key: &str| {
        request
            .arguments
            .get(&name(key))
            .ok_or_else(|| fail(format!("{key} required")))
    };
    let text = |key: &str| -> Result<&str, ProjectCommandError> {
        match get(key)? {
            SemanticValue::Text(v) if !v.trim().is_empty() && v.len() <= 1024 => Ok(v),
            _ => Err(fail("bounded text required")),
        }
    };
    let body = match text("behavior.kind")? {
        "array" => {
            let element =
                crate::public_interface::parse_pin_type_semantic(get("behavior.element")?)?;
            let SemanticValue::Integer(max) = get("behavior.max_items")? else {
                return Err(fail("array capacity required"));
            };
            if !(1..=4096).contains(max) {
                return Err(fail("array capacity out of range"));
            }
            let element_numeric = match old.as_ref().map(|d| &d.body) {
                Some(TypeDeclarationKind::Array {
                    element: prior,
                    element_numeric: Some(numeric),
                    ..
                }) => {
                    if *prior != element {
                        return Err(fail(
                            "NeedsRebind: explicitly constrained array element type cannot be changed implicitly",
                        ));
                    }
                    Some(numeric.clone())
                }
                _ => None,
            };
            TypeDeclarationKind::Array {
                element_numeric,
                element,
                max_items: *max as u32,
            }
        }
        kind @ ("struct" | "enum") => {
            let group = if kind == "struct" {
                "fields"
            } else {
                "variants"
            };
            let key = if kind == "struct" {
                "behavior.fields"
            } else {
                "behavior.variants"
            };
            let SemanticValue::List(items) = get(key)? else {
                return Err(fail("member list required"));
            };
            if items.len() > 256 {
                return Err(fail("member budget exceeded"));
            }
            let mut fields = vec![];
            let mut variants = vec![];
            for item in items {
                let SemanticValue::Object(values) = item else {
                    return Err(fail("member object required"));
                };
                let Some(SemanticValue::Text(label)) = values.get(&name("behavior.name")) else {
                    return Err(fail("member name required"));
                };
                if kind == "struct" {
                    if values.keys().any(|k| {
                        !["behavior.name", "behavior.type", "behavior.field"].contains(&k.as_str())
                    }) {
                        return Err(fail("unknown field argument"));
                    }
                    let field = if let Some(SemanticValue::Reference(reference)) =
                        values.get(&name("behavior.field"))
                    {
                        let Some(TypeDeclaration {
                            body: TypeDeclarationKind::Struct { fields },
                            ..
                        }) = &old
                        else {
                            return Err(fail("field reference requires existing struct"));
                        };
                        fields
                            .iter()
                            .find(|f| {
                                member_ref(document, definition.id, id, group, f.id) == **reference
                            })
                            .map(|f| f.id)
                            .ok_or_else(|| fail("foreign/stale field"))?
                    } else if values.contains_key(&name("behavior.field")) {
                        return Err(fail("complete field Ref required"));
                    } else {
                        SystemIdGenerator.generate()
                    };
                    let data_type = crate::public_interface::parse_pin_type_semantic(
                        values
                            .get(&name("behavior.type"))
                            .ok_or_else(|| fail("field type required"))?,
                    )?;
                    let numeric=match old.as_ref().map(|d| &d.body) {
                        Some(TypeDeclarationKind::Struct { fields }) => fields.iter().find(|f| f.id==field).map(|prior| {
                            if prior.numeric.is_some() && prior.data_type!=data_type {return Err(fail("NeedsRebind: explicitly constrained field type cannot be changed implicitly"));}
                            Ok(prior.numeric.clone())
                        }).transpose()?.flatten(),
                        _ => None,
                    };
                    fields.push(StructFieldDeclaration {
                        numeric,
                        id: field,
                        name: label.clone(),
                        data_type,
                    });
                } else {
                    if values
                        .keys()
                        .any(|k| !["behavior.name", "behavior.variant"].contains(&k.as_str()))
                    {
                        return Err(fail("unknown variant argument"));
                    }
                    let variant = if let Some(SemanticValue::Reference(reference)) =
                        values.get(&name("behavior.variant"))
                    {
                        let Some(TypeDeclaration {
                            body: TypeDeclarationKind::Enum { variants },
                            ..
                        }) = &old
                        else {
                            return Err(fail("variant requires existing enum"));
                        };
                        variants
                            .iter()
                            .find(|v| {
                                member_ref(document, definition.id, id, group, v.id) == **reference
                            })
                            .map(|v| v.id)
                            .ok_or_else(|| fail("foreign/stale variant"))?
                    } else if values.contains_key(&name("behavior.variant")) {
                        return Err(fail("complete variant Ref required"));
                    } else {
                        SystemIdGenerator.generate()
                    };
                    variants.push(EnumVariantDeclaration {
                        id: variant,
                        name: label.clone(),
                    });
                }
            }
            if kind == "struct" {
                TypeDeclarationKind::Struct { fields }
            } else {
                TypeDeclarationKind::Enum { variants }
            }
        }
        _ => return Err(fail("type kind must be array/struct/enum")),
    };
    definition.types.retain(|d| d.id != id);
    definition.types.push(TypeDeclaration {
        id,
        name: text("behavior.name")?.into(),
        body,
    });
    definition
        .validate(Default::default())
        .map_err(|e| fail(e.to_string()))
}

/// A member choice carries the selected import address; library member IDs stay
/// immutable even when the containing author document is copied.
pub fn resolved_member_ref(
    document: CellId,
    definition: &BlueprintDefinition,
    ty: PinType,
    group: &str,
    id: impl std::fmt::Display,
) -> Result<SemanticRef, ProjectCommandError> {
    definition
        .type_declaration(ty)
        .map_err(|e| fail(e.to_string()))?;
    let path = match ty {
        PinType::LibraryType { import, type_id } => format!(
            "behavior/{}/library_imports/{import}/types/{type_id}/{group}/{id}",
            definition.id
        ),
        PinType::ImportedLibraryType {
            import,
            library,
            type_id,
        } => format!(
            "behavior/{}/imports/{import}/library_types/{library}/types/{type_id}/{group}/{id}",
            definition.id
        ),
        PinType::ImportedType { import, type_id } => {
            let signature = &definition
                .imports
                .iter()
                .find(|i| i.id == import)
                .ok_or_else(|| fail("type context missing"))?
                .signature;
            let (source, _) =
                crate::public_interface::definition_type_contract(signature, type_id)?;
            return Ok(member_ref(
                source.asset,
                source.definition,
                type_id,
                group,
                id,
            ));
        }
        PinType::NamedType(type_id) => {
            return Ok(member_ref(document, definition.id, type_id, group, id));
        }
        _ => return Err(fail("member selection requires nominal type")),
    };
    Ok(SemanticRef::document_path(
        name(if group == "fields" {
            "blueprint.type_field"
        } else {
            "blueprint.type_variant"
        }),
        document,
        SemanticPath::new(path).map_err(|e| fail(e.to_string()))?,
    ))
}
