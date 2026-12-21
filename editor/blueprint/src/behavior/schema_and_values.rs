//! 行为作者 Schema 环境准备、参数读取、类型与字面量值转换及初始行为构造。

use super::*;

/// Prepare the same immutable author schemas through the owning Project pool.
/// Cache hits still reserve their retained cost; no utility getter is a free
/// initialization path for a formal behavior producer.
pub fn prepare_authoring_environment(
    budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
) -> Result<(), ProjectCommandError> {
    crate::schema_environment::prepare(budget)?;
    crate::schema_environment::require(crate::action_schema_source::ActionSchemaFlavor::Behavior)?;
    crate::schema_environment::require(
        crate::action_schema_source::ActionSchemaFlavor::Attachment,
    )?;
    Ok(())
}

pub fn behavior_operation_schema() -> ProjectDomainSchema {
    // Owned protocol discovery callers may customize their copy. Warm projection and
    // validation borrow the immutable catalog instead of cloning this entire schema.
    behavior_operation_schema_ref().clone()
}

pub(crate) fn behavior_operation_schema_ref() -> &'static ProjectDomainSchema {
    crate::schema_environment::schema(crate::action_schema_source::ActionSchemaFlavor::Behavior)
}
#[cfg(test)]
pub(crate) fn behavior_operation_schema_base_ref() -> &'static ProjectDomainSchema {
    crate::schema_environment::schema(crate::action_schema_source::ActionSchemaFlavor::BehaviorBase)
}

pub(crate) fn optional_text<'a>(
    request: &'a SemanticActionRequest,
    key: &str,
) -> Result<Option<&'a str>, ProjectCommandError> {
    match request.arguments.get(&name(key)) {
        None => Ok(None),
        Some(SemanticValue::Text(value)) if !value.trim().is_empty() && value.len() <= 1024 => {
            Ok(Some(value))
        }
        _ => Err(failure(format!(
            "{key} must be nonempty text up to 1024 bytes"
        ))),
    }
}
pub(crate) fn required_text<'a>(
    request: &'a SemanticActionRequest,
    key: &str,
) -> Result<&'a str, ProjectCommandError> {
    optional_text(request, key)?.ok_or_else(|| failure(format!("{key} is required")))
}
pub(crate) fn argument<'a>(
    request: &'a SemanticActionRequest,
    key: &str,
) -> Result<&'a SemanticValue, ProjectCommandError> {
    request
        .arguments
        .get(&name(key))
        .ok_or_else(|| failure(format!("{key} is required")))
}
pub fn parse_data_type(value: &str) -> Result<PinType, ProjectCommandError> {
    Ok(match value {
        "boolean" => PinType::Boolean,
        "integer" => PinType::Integer,
        "number" => PinType::Number,
        "string" => PinType::String,
        "text" => PinType::Text,
        "name" => PinType::Name,
        "color" => PinType::Color,
        "vector" => PinType::Vector,
        "object" => PinType::Object,
        "handle" => PinType::Handle,
        "resource" => PinType::Resource,
        "bytes" => PinType::Bytes,
        "any" => PinType::Any,
        _ => return Err(failure("invalid behavior data type")),
    })
}

pub fn data_type_name(ty: PinType) -> &'static str {
    match ty {
        PinType::Boolean => "boolean",
        PinType::Integer => "integer",
        PinType::Number => "number",
        PinType::String => "string",
        PinType::Text => "text",
        PinType::Name => "name",
        PinType::Color => "color",
        PinType::Vector => "vector",
        PinType::Object => "object",
        PinType::Handle => "handle",
        PinType::Resource => "resource",
        PinType::Bytes => "bytes",
        PinType::Any => "any",
        PinType::Flow => "flow",
        PinType::NamedType(_) => "named",
        PinType::ImportedType { .. } => "imported",
        PinType::LibraryType { .. } => "library",
        PinType::ImportedLibraryType { .. } => "imported_library",
    }
}
pub fn author_value_semantic(value: &AuthorValue) -> SemanticValue {
    let (kind, value) = match value {
        AuthorValue::Integer(v) => ("integer", SemanticValue::Integer(*v)),
        AuthorValue::Number(v) => ("number", SemanticValue::Number(*v)),
        AuthorValue::Boolean(v) => ("boolean", SemanticValue::Bool(*v)),
        AuthorValue::String(v) => ("string", SemanticValue::Text(v.clone())),
        AuthorValue::Text(v) => ("text", SemanticValue::Text(v.clone())),
        AuthorValue::Name(v) => ("name", SemanticValue::Text(v.clone())),
        AuthorValue::Color(v) => (
            "color",
            SemanticValue::List(
                v.iter()
                    .map(|v| SemanticValue::Number(f64::from(*v)))
                    .collect(),
            ),
        ),
        AuthorValue::Vector(v) => (
            "vector",
            SemanticValue::List(v.iter().copied().map(SemanticValue::Number).collect()),
        ),
        AuthorValue::Binding(v) => ("binding", SemanticValue::Text(v.to_string())),
        AuthorValue::None => ("none", SemanticValue::Null),
        AuthorValue::Array { ty, items } => (
            "array",
            SemanticValue::Object(BTreeMap::from([
                (
                    name("behavior.type"),
                    crate::public_interface::pin_type_semantic(*ty),
                ),
                (
                    name("behavior.items"),
                    SemanticValue::List(items.iter().map(author_value_semantic).collect()),
                ),
            ])),
        ),
        AuthorValue::Struct { ty, fields } => (
            "struct",
            SemanticValue::Object(BTreeMap::from([
                (
                    name("behavior.type"),
                    crate::public_interface::pin_type_semantic(*ty),
                ),
                (
                    name("behavior.fields"),
                    SemanticValue::List(
                        fields
                            .iter()
                            .map(|(id, value)| {
                                SemanticValue::Object(BTreeMap::from([
                                    (name("behavior.id"), SemanticValue::Text(id.to_string())),
                                    (name("behavior.value"), author_value_semantic(value)),
                                ]))
                            })
                            .collect(),
                    ),
                ),
            ])),
        ),
        AuthorValue::Enum { ty, variant } => (
            "enum",
            SemanticValue::Object(BTreeMap::from([
                (
                    name("behavior.type"),
                    crate::public_interface::pin_type_semantic(*ty),
                ),
                (
                    name("behavior.variant"),
                    SemanticValue::Text(variant.to_string()),
                ),
            ])),
        ),
    };
    SemanticValue::Object(
        [
            (name("behavior.kind"), SemanticValue::Text(kind.into())),
            (name("behavior.value"), value),
        ]
        .into(),
    )
}
pub fn parse_author_value(value: &SemanticValue) -> Result<AuthorValue, ProjectCommandError> {
    let mut budget = 0usize;
    parse_author_value_at(value, 0, &mut budget)
}
pub(super) fn parse_author_value_at(
    value: &SemanticValue,
    depth: usize,
    budget: &mut usize,
) -> Result<AuthorValue, ProjectCommandError> {
    *budget = budget.saturating_add(1);
    if depth > 32 || *budget > 16384 {
        return Err(failure("author literal budget exceeded"));
    }
    let SemanticValue::Object(values) = value else {
        return Err(failure(
            "author value must be an object (expected {\"behavior.kind\": \"number\", \"behavior.value\": 1})",
        ));
    };
    if values
        .keys()
        .any(|key| !["behavior.kind", "behavior.value"].contains(&key.as_str()))
    {
        return Err(failure(
            "unknown author value field (only behavior.kind and behavior.value are allowed)",
        ));
    }
    let Some(SemanticValue::Text(kind)) = values.get(&name("behavior.kind")) else {
        return Err(failure(
            "author value kind is required (expected {\"behavior.kind\": \"number|integer|boolean|string|text|...\", \"behavior.value\": ...})",
        ));
    };
    let value = values
        .get(&name("behavior.value"))
        .unwrap_or(&SemanticValue::Null);
    if matches!(kind.as_str(), "array" | "struct" | "enum") {
        let SemanticValue::Object(body) = value else {
            return Err(failure("compound body must be typed object"));
        };
        let key = match kind.as_str() {
            "array" => "behavior.items",
            "struct" => "behavior.fields",
            _ => "behavior.variant",
        };
        if body.len() != 2
            || !body.contains_key(&name("behavior.type"))
            || !body.contains_key(&name(key))
        {
            return Err(failure("unknown or missing compound field"));
        }
        let ty = crate::public_interface::parse_pin_type_semantic(&body[&name("behavior.type")])?;
        if !matches!(
            ty,
            PinType::NamedType(_)
                | PinType::ImportedType { .. }
                | PinType::LibraryType { .. }
                | PinType::ImportedLibraryType { .. }
        ) {
            return Err(failure("compound requires nominal type"));
        }
        return Ok(match kind.as_str() {
            "array" => {
                let SemanticValue::List(items) = &body[&name(key)] else {
                    return Err(failure("array items list required"));
                };
                if items.len() > 4096 {
                    return Err(failure("array item budget"));
                }
                AuthorValue::Array {
                    ty,
                    items: items
                        .iter()
                        .map(|v| parse_author_value_at(v, depth + 1, budget))
                        .collect::<Result<_, _>>()?,
                }
            }
            "struct" => {
                let SemanticValue::List(items) = &body[&name(key)] else {
                    return Err(failure("struct fields list required"));
                };
                if items.len() > 256 {
                    return Err(failure("struct field budget"));
                }
                let mut fields = BTreeMap::new();
                for item in items {
                    let SemanticValue::Object(field) = item else {
                        return Err(failure("field object required"));
                    };
                    if field.len() != 2 {
                        return Err(failure("field has unknown keys"));
                    }
                    let Some(SemanticValue::Text(id)) = field.get(&name("behavior.id")) else {
                        return Err(failure("typed FieldId required"));
                    };
                    let id = id
                        .parse::<FieldId>()
                        .map_err(|_| failure("invalid FieldId"))?;
                    let v = parse_author_value_at(
                        field
                            .get(&name("behavior.value"))
                            .ok_or_else(|| failure("field value required"))?,
                        depth + 1,
                        budget,
                    )?;
                    if fields.insert(id, v).is_some() {
                        return Err(failure("duplicate literal field"));
                    }
                }
                AuthorValue::Struct { ty, fields }
            }
            _ => {
                let SemanticValue::Text(id) = &body[&name(key)] else {
                    return Err(failure("typed VariantId required"));
                };
                AuthorValue::Enum {
                    ty,
                    variant: id.parse().map_err(|_| failure("invalid VariantId"))?,
                }
            }
        });
    }
    let array = |count: usize| -> Result<Vec<f64>, ProjectCommandError> {
        let SemanticValue::List(items) = value else {
            return Err(failure("color/vector must be a numeric list"));
        };
        if items.len() != count {
            return Err(failure("invalid color/vector length"));
        }
        items
            .iter()
            .map(|item| match item {
                SemanticValue::Number(v) if v.is_finite() => Ok(*v),
                _ => Err(failure("color/vector component is invalid")),
            })
            .collect()
    };
    Ok(match (kind.as_str(), value) {
        ("integer", SemanticValue::Integer(v)) => AuthorValue::Integer(*v),
        ("number", SemanticValue::Number(v)) if v.is_finite() => AuthorValue::Number(*v),
        ("boolean", SemanticValue::Bool(v)) => AuthorValue::Boolean(*v),
        ("string", SemanticValue::Text(v)) => AuthorValue::String(v.clone()),
        ("text", SemanticValue::Text(v)) => AuthorValue::Text(v.clone()),
        ("name", SemanticValue::Text(v)) => AuthorValue::Name(v.clone()),
        ("color", _) => {
            let a = array(4)?;
            let color = [a[0] as f32, a[1] as f32, a[2] as f32, a[3] as f32];
            if color.iter().any(|v| !v.is_finite()) {
                return Err(failure("color component exceeds finite f32 range"));
            }
            AuthorValue::Color(color)
        }
        ("vector", _) => {
            let a = array(3)?;
            AuthorValue::Vector([a[0], a[1], a[2]])
        }
        ("binding", SemanticValue::Text(v)) => {
            AuthorValue::Binding(v.parse().map_err(|_| failure("invalid typed BindingId"))?)
        }
        ("none", SemanticValue::Null) => AuthorValue::None,
        _ => {
            return Err(failure(format!(
                "author value does not match its declared kind '{kind}' (e.g. number expects SemanticValue::Number, integer expects Integer, boolean expects Bool, string/text expects Text)"
            )));
        }
    })
}
pub(super) fn default_value(ty: PinType) -> AuthorValue {
    match ty {
        PinType::Boolean => AuthorValue::Boolean(false),
        PinType::Integer => AuthorValue::Integer(0),
        PinType::Number => AuthorValue::Number(0.),
        PinType::String => AuthorValue::String(String::new()),
        PinType::Text => AuthorValue::Text(String::new()),
        PinType::Name => AuthorValue::Name(String::new()),
        PinType::Color => AuthorValue::Color([0.; 4]),
        PinType::Vector => AuthorValue::Vector([0.; 3]),
        _ => AuthorValue::None,
    }
}
/// A type edit may carry an existing author literal only when its value is
/// represented exactly by the destination type. Project commands use this for
/// declaration defaults and instance overrides before touching any signatures.
pub(crate) fn convert_author_default(
    value: &AuthorValue,
    from: PinType,
    to: PinType,
) -> Result<AuthorValue, ProjectCommandError> {
    if from == to {
        return Ok(value.clone());
    }
    let converted = match (value, from, to) {
        (AuthorValue::Integer(value), PinType::Integer, PinType::Number) => {
            let number = *value as f64;
            (number as i128 == i128::from(*value)).then_some(AuthorValue::Number(number))
        }
        (AuthorValue::Number(value), PinType::Number, PinType::Integer)
            if value.is_finite()
                && value.fract() == 0.
                && *value >= i64::MIN as f64
                && *value < -(i64::MIN as f64) =>
        {
            Some(AuthorValue::Integer(*value as i64))
        }
        (
            AuthorValue::String(text) | AuthorValue::Text(text) | AuthorValue::Name(text),
            PinType::String | PinType::Text | PinType::Name,
            PinType::String | PinType::Text | PinType::Name,
        ) => Some(match to {
            PinType::String => AuthorValue::String(text.clone()),
            PinType::Text => AuthorValue::Text(text.clone()),
            PinType::Name => AuthorValue::Name(text.clone()),
            _ => unreachable!(),
        }),
        (
            AuthorValue::None,
            _,
            PinType::Any | PinType::Object | PinType::Handle | PinType::Resource,
        ) => Some(AuthorValue::None),
        _ => None,
    };
    converted.ok_or_else(|| failure("NeedsRebind: existing author value cannot be converted exactly to the requested type; declaration and overrides remain unchanged"))
}
pub(crate) fn ports(
    request: &SemanticActionRequest,
    key: &str,
    old: &[PortDeclaration],
) -> Result<Vec<PortDeclaration>, ProjectCommandError> {
    let Some(value) = request.arguments.get(&name(key)) else {
        return Ok(old.to_vec());
    };
    let SemanticValue::List(values) = value else {
        return Err(failure("ports must be a list"));
    };
    if values.len() > 256 {
        return Err(failure("port count exceeds 256"));
    }
    values
        .iter()
        .map(|value| {
            let SemanticValue::Object(fields) = value else {
                return Err(failure("port must be an object"));
            };
            if fields.keys().any(|key| {
                !["behavior.name", "behavior.type", "behavior.port"].contains(&key.as_str())
            }) {
                return Err(failure("unknown port field"));
            }
            let Some(SemanticValue::Text(port_name)) = fields.get(&name("behavior.name")) else {
                return Err(failure("port name required"));
            };
            if port_name.trim().is_empty() || port_name.len() > 1024 {
                return Err(failure("invalid port name"));
            }
            let ty = fields
                .get(&name("behavior.type"))
                .ok_or_else(|| failure("port type required"))?;
            let id = match fields.get(&name("behavior.port")) {
                Some(SemanticValue::Reference(reference)) => {
                    let SemanticIdentity::DocumentPath { document, path } =
                        &request.target.identity
                    else {
                        return Err(failure("port owner path required"));
                    };
                    old.iter()
                        .find(|port| {
                            **reference
                                == SemanticRef::document_path(
                                    name("blueprint.interface_port"),
                                    *document,
                                    SemanticPath::new(format!(
                                        "{}/ports/{}",
                                        path.as_str(),
                                        port.id
                                    ))
                                    .unwrap(),
                                )
                        })
                        .map(|port| port.id)
                        .ok_or_else(|| failure("foreign/stale port"))?
                }
                Some(SemanticValue::Null) => author_identity::fresh("behavior"),
                Some(_) => return Err(failure("complete port Ref or explicit Null required")),
                None => old
                    .iter()
                    .find(|port| port.name == *port_name)
                    .map(|port| port.id)
                    .unwrap_or_else(|| author_identity::fresh("behavior")),
            };
            Ok(PortDeclaration {
                id,
                name: port_name.clone(),
                data_type: crate::public_interface::parse_pin_type_semantic(ty)?,
            })
        })
        .collect()
}
pub(crate) fn member_id<T: std::str::FromStr + Copy + std::fmt::Display>(
    reference: &SemanticRef,
    document: CellId,
    definition: DefinitionId,
    group: &str,
) -> Result<T, ProjectCommandError> {
    let SemanticIdentity::DocumentPath {
        document: owner,
        path,
    } = &reference.identity
    else {
        return Err(failure("member must use a complete document path"));
    };
    let prefix = format!("behavior/{definition}/{group}/");
    let id = path
        .as_str()
        .strip_prefix(&prefix)
        .ok_or_else(|| failure("member belongs to another definition"))?
        .parse::<T>()
        .map_err(|_| failure("invalid typed declaration identity"))?;
    if *owner != document || member_ref(document, definition, group, id) != *reference {
        return Err(failure("member belongs to another owner or kind"));
    }
    Ok(id)
}
pub(crate) fn reference_argument<'a>(
    request: &'a SemanticActionRequest,
    key: &str,
) -> Result<Option<&'a SemanticRef>, ProjectCommandError> {
    match request.arguments.get(&name(key)) {
        None | Some(SemanticValue::Null) => Ok(None),
        Some(SemanticValue::Reference(reference)) => Ok(Some(reference)),
        _ => Err(failure("complete reference required")),
    }
}
pub fn deterministic_initial_behavior<R, L>(document: CellId) -> EmbeddedBehavior<R, L> {
    let ids = NamespacedIdGenerator::new(document);
    let id = ids.derive("behavior/definition");
    let graph = ids.derive("behavior/main");
    let mut definition = BlueprintDefinition::new(id);
    definition.graphs.push(GraphDefinition {
        locals: Vec::new(),
        id: graph,
        name: "main".into(),
        data: GraphData::default(),
    });
    definition.main_event_graph = Some(definition.graphs[0].id);
    EmbeddedBehavior {
        definition,
        slot: BehaviorSlot::default(),
    }
}
pub fn fresh_author_behavior<R, L>() -> EmbeddedBehavior<R, L> {
    let mut definition = BlueprintDefinition::new(author_identity::fresh("behavior"));
    definition.graphs.push(GraphDefinition {
        locals: Vec::new(),
        id: author_identity::fresh("behavior"),
        name: "main".into(),
        data: GraphData::default(),
    });
    definition.main_event_graph = Some(definition.graphs[0].id);
    EmbeddedBehavior {
        definition,
        slot: BehaviorSlot::default(),
    }
}
