//! Read-only catalog entries and shared author helpers for library call nodes.
pub use blueprint_definition::function_library::*;
use blueprint_definition::{
    BlueprintDefinition, GraphId, LibraryCallProperty, LibraryImport, NodeData, NodeProperty,
    NodeTemplate,
};
use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SystemIdGenerator};
use cell_project::{ProjectCommandError, ProjectErrorCode};
use cell_semantics::{SemanticActionRequest, SemanticValue};
use std::{collections::BTreeMap, sync::Arc};

/// The composition root supplies this catalog from verified implementations.
/// An author snapshot alone cannot populate the executable catalog.
#[derive(Clone, Debug, PartialEq)]
pub struct LibraryCatalogEntry {
    pub library: Arc<LibrarySpec>,
    pub reference: ExactCallableRef,
}

impl LibraryCatalogEntry {
    /// Structural consistency only. The composition root verifies the actual
    /// implementation and digest before publishing an executable catalog.
    pub fn validate(&self) -> Result<(), String> {
        self.reference
            .validate_against_library(
                &self.library,
                &self.reference.identity.contract_digest,
                Default::default(),
            )
            .map_err(|error| error.to_string())
    }
}

fn fail(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}

pub(crate) fn create_from_request(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    request: &SemanticActionRequest,
) -> Result<(), ProjectCommandError> {
    let text = |name: &str| -> Result<&str, ProjectCommandError> {
        match request.arguments.get(&name.parse().unwrap()) {
            Some(SemanticValue::Text(value)) => Ok(value),
            _ => Err(fail(format!("{name} must be text"))),
        }
    };
    let library_json = text("blueprint.library_spec")?;
    let reference_json = text("blueprint.callable_ref")?;
    if library_json.len() > 1024 * 1024 || reference_json.len() > 4096 {
        return Err(fail("library creation request exceeds byte budget"));
    }
    let entry = LibraryCatalogEntry {
        library: Arc::new(
            serde_json::from_str(library_json)
                .map_err(|error| fail(format!("invalid library contract: {error}")))?,
        ),
        reference: serde_json::from_str(reference_json)
            .map_err(|error| fail(format!("invalid callable reference: {error}")))?,
    };
    entry.validate().map_err(fail)?;
    let position = ["blueprint.position_x", "blueprint.position_y"].map(|key| {
        match request.arguments.get(&key.parse().unwrap()) {
            Some(SemanticValue::Number(value))
                if value.is_finite() && value.abs() <= 10_000_000.0 =>
            {
                Ok(*value as f32)
            }
            _ => Err(fail("library node requires finite layout coordinates")),
        }
    });
    let [x, y] = position;
    create_call(definition, graph, entry, [x?, y?])?;
    Ok(())
}

/// Structural creation is atomic and can preserve an unavailable implementation.
/// Execution always requires a separately resolved catalog.
pub fn create_call(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    entry: LibraryCatalogEntry,
    position: [f32; 2],
) -> Result<crate::NodeId, ProjectCommandError> {
    entry.validate().map_err(fail)?;
    if position
        .iter()
        .any(|value| !value.is_finite() || value.abs() > 10_000_000.)
    {
        return Err(fail("invalid library node position"));
    }
    let mut candidate = definition.clone();
    if candidate.graph(graph).is_none() {
        return Err(fail("library node graph is absent"));
    }
    let import_id = if let Some(import) = candidate.library_imports.iter_mut().find(|import| {
        import.library.id == entry.library.id && import.library.version == entry.library.version
    }) {
        if import.library != *entry.library {
            return Err(fail(
                "library release differs from retained snapshot; explicitly rebind first",
            ));
        }
        if let Some(reference) = import.callables.iter().find(|reference| {
            reference.identity.function_id == entry.reference.identity.function_id
        }) {
            if reference != &entry.reference {
                return Err(fail(
                    "function implementation changed; explicitly rebind first",
                ));
            }
        } else {
            import.callables.push(entry.reference.clone());
        }
        import.id
    } else {
        let id = SystemIdGenerator.generate();
        candidate.library_imports.push(LibraryImport {
            id,
            library: entry.library.as_ref().clone(),
            callables: vec![entry.reference.clone()],
        });
        id
    };
    let id = SystemIdGenerator.generate();
    let mut node = NodeData::new(id, NodeTemplate::LibraryCall);
    node.property = NodeProperty::LibraryCall(LibraryCallProperty {
        import: Some(import_id),
        function_id: entry.reference.identity.function_id.clone(),
        input_overrides: BTreeMap::new(),
        parameter_overrides: BTreeMap::new(),
    });
    node.title = entry
        .library
        .functions
        .iter()
        .find(|function| function.id == entry.reference.identity.function_id)
        .ok_or_else(|| fail("function absent"))?
        .name
        .clone();
    node.dynamic_pins = blueprint_definition::node_signature(&candidate, graph, &node, &[])
        .map_err(|error| fail(error.to_string()))?;
    let ids = NamespacedIdGenerator::new(*id.as_raw());
    node.pins = node
        .dynamic_pins
        .iter()
        .map(|pin| ids.derive(format!("pin/{}", pin.id)))
        .collect();
    let presentation = crate::NodePresentation::for_node(&node, position);
    let data = &mut candidate
        .graphs
        .iter_mut()
        .find(|value| value.id == graph)
        .unwrap()
        .data;
    data.nodes.push(node);
    data.presentation.nodes.insert(id, presentation);
    candidate
        .validate(Default::default())
        .map_err(|error| fail(error.to_string()))?;
    *definition = candidate;
    Ok(id)
}

pub fn scalar_semantic(value: &ScalarValue) -> SemanticValue {
    match value {
        ScalarValue::Boolean(value) => SemanticValue::Bool(*value),
        ScalarValue::Integer(value) => SemanticValue::Integer(*value),
        ScalarValue::Number(value) => SemanticValue::Number(*value),
        ScalarValue::String(value) => SemanticValue::Text(value.clone()),
    }
}
fn semantic_scalar(value: &SemanticValue) -> Result<ScalarValue, ProjectCommandError> {
    Ok(match value {
        SemanticValue::Bool(value) => ScalarValue::Boolean(*value),
        SemanticValue::Integer(value) => ScalarValue::Integer(*value),
        SemanticValue::Number(value) => ScalarValue::Number(*value),
        SemanticValue::Text(value) if value.len() <= 64 * 1024 => {
            ScalarValue::String(value.clone())
        }
        _ => return Err(fail("library field requires a bounded exact scalar")),
    })
}

/// Updates only one node property. The import snapshot is borrowed and is never
/// cloned, hashed or rewritten by a small parameter edit.
pub fn apply_override(
    definition: &BlueprintDefinition,
    property: &mut NodeProperty,
    name: &str,
    value: &SemanticValue,
) -> Result<(), ProjectCommandError> {
    apply_override_from_imports(&definition.library_imports, property, name, value)
}

/// Shared reducer for confirmed view projection and author deltas. Its borrowed
/// catalog comes from a frozen author snapshot, never from the view itself.
pub(crate) fn apply_override_from_imports(
    imports: &[LibraryImport],
    property: &mut NodeProperty,
    name: &str,
    value: &SemanticValue,
) -> Result<(), ProjectCommandError> {
    let NodeProperty::LibraryCall(call) = property else {
        return Err(fail("library property requires a library node"));
    };
    let import = call
        .import
        .and_then(|id| imports.iter().find(|import| import.id == id))
        .ok_or_else(|| fail("library import is missing"))?;
    let (spec, _) = import
        .callable(&call.function_id)
        .map_err(|error| fail(error.to_string()))?;
    let SemanticValue::Object(values) = value else {
        return Err(fail(
            "library field edit requires a typed field/value object",
        ));
    };
    if values.len() != 2 {
        return Err(fail("library field edit requires exactly field and value"));
    }
    let Some(SemanticValue::Text(field)) = values.get(&"library.field".parse().unwrap()) else {
        return Err(fail("stable library field ID required"));
    };
    let value = values
        .get(&"library.value".parse().unwrap())
        .ok_or_else(|| fail("library field value required"))?;
    match name {
        "blueprint.library_input" => {
            let id = field.parse().map_err(|_| fail("input requires PortId"))?;
            let port = spec
                .inputs
                .iter()
                .find(|port| {
                    derive_port_id(
                        import.library.namespace,
                        &spec.id,
                        CallablePortRole::Input,
                        &port.key,
                    )
                    .ok()
                        == Some(id)
                })
                .ok_or_else(|| fail("foreign or retired library input"))?;
            if matches!(value, SemanticValue::Null) {
                call.input_overrides.remove(&id);
            } else {
                let value = port
                    .constraints
                    .validate_value(port.value_type, &semantic_scalar(value)?)
                    .map_err(|error| fail(error.to_string()))?;
                call.input_overrides.insert(id, value);
            }
        }
        "blueprint.library_parameter" => {
            let id = field
                .parse()
                .map_err(|_| fail("parameter requires FieldId"))?;
            let parameter = spec
                .parameters
                .iter()
                .find(|parameter| {
                    derive_parameter_id(import.library.namespace, &spec.id, &parameter.key).ok()
                        == Some(id)
                })
                .ok_or_else(|| fail("foreign or retired library parameter"))?;
            if matches!(value, SemanticValue::Null) {
                call.parameter_overrides.remove(&id);
            } else {
                let value = parameter
                    .constraints
                    .validate_value(parameter.value_type, &semantic_scalar(value)?)
                    .map_err(|error| fail(error.to_string()))?;
                call.parameter_overrides.insert(id, value);
            }
        }
        _ => return Err(fail("unsupported library field operation")),
    }
    Ok(())
}

pub fn override_value(field: impl ToString, value: SemanticValue) -> SemanticValue {
    SemanticValue::Object(BTreeMap::from([
        (
            "library.field".parse().unwrap(),
            SemanticValue::Text(field.to_string()),
        ),
        ("library.value".parse().unwrap(), value),
    ]))
}

/// Validate the exact reversible node payload without cloning its library or
/// traversing unrelated graphs. Delta application must not switch implementations.
pub(crate) fn validate_override_delta(
    definition: &BlueprintDefinition,
    before: &NodeProperty,
    after: &NodeProperty,
) -> Result<(), ProjectCommandError> {
    let (NodeProperty::LibraryCall(old), NodeProperty::LibraryCall(new)) = (before, after) else {
        return Err(fail("library delta requires library call properties"));
    };
    if old.import != new.import || old.function_id != new.function_id {
        return Err(fail("library field edit cannot rebind a function"));
    }
    let mut checked = NodeProperty::LibraryCall(LibraryCallProperty {
        import: new.import,
        function_id: new.function_id.clone(),
        input_overrides: BTreeMap::new(),
        parameter_overrides: BTreeMap::new(),
    });
    definition
        .library_callable(new)
        .map_err(|error| fail(error.to_string()))?;
    for (field, value) in &new.input_overrides {
        apply_override(
            definition,
            &mut checked,
            "blueprint.library_input",
            &override_value(field, scalar_semantic(value)),
        )?;
    }
    for (field, value) in &new.parameter_overrides {
        apply_override(
            definition,
            &mut checked,
            "blueprint.library_parameter",
            &override_value(field, scalar_semantic(value)),
        )?;
    }
    Ok(())
}

/// Compare executable facts, ignoring labels and declaration presentation order.
pub(crate) fn same_contract(left: &CallableSpec, right: &CallableSpec) -> bool {
    let ports = |fields: &[CallablePortSpec]| {
        fields
            .iter()
            .map(|field| {
                (
                    field.key.clone(),
                    (
                        field.value_type,
                        field.default.clone(),
                        field.constraints.clone(),
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>()
    };
    let parameters = |fields: &[CallableParameterSpec]| {
        fields
            .iter()
            .map(|field| {
                (
                    field.key.clone(),
                    (
                        field.value_type,
                        field.default.clone(),
                        field.constraints.clone(),
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>()
    };
    let errors = |fields: &[CallableErrorSpec]| {
        fields
            .iter()
            .map(|field| (field.code.clone(), field.retryable))
            .collect::<BTreeMap<_, _>>()
    };
    left.id == right.id
        && left.version == right.version
        && left.effect == right.effect
        && left.call_kind == right.call_kind
        && left.determinism == right.determinism
        && left.query_epoch == right.query_epoch
        && left.state_model == right.state_model
        && ports(&left.inputs) == ports(&right.inputs)
        && ports(&left.outputs) == ports(&right.outputs)
        && parameters(&left.parameters) == parameters(&right.parameters)
        && errors(&left.errors) == errors(&right.errors)
        && left
            .capabilities
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            == right.capabilities.iter().collect()
}

pub(crate) fn resolve_call(
    definition: &BlueprintDefinition,
    node: &NodeData,
    catalog: &[LibraryCatalogEntry],
) -> Result<Arc<blueprint::CompiledLibraryCall>, String> {
    let NodeProperty::LibraryCall(property) = &node.property else {
        return Err("library node property missing".into());
    };
    let (import, snapshot, reference) = definition
        .library_callable(property)
        .map_err(|error| error.to_string())?;
    let mut matches = catalog.iter().filter(|entry| &entry.reference == reference);
    let entry = matches.next().ok_or_else(|| {
        format!(
            "函数库 {} / {} 的精确实现不可用",
            import.library.id, property.function_id
        )
    })?;
    if matches.next().is_some() {
        return Err("ambiguous duplicate callable in frozen catalog".into());
    }
    entry.validate()?;
    let actual = entry
        .library
        .functions
        .iter()
        .find(|function| function.id == property.function_id)
        .ok_or("frozen callable is absent")?;
    if entry.library.identity() != import.library.identity() || !same_contract(snapshot, actual) {
        return Err("保留的函数契约与实际实现不一致，需要显式重新绑定".into());
    }
    let mut overrides = BTreeMap::new();
    for (id, value) in &property.parameter_overrides {
        let parameter = actual
            .parameters
            .iter()
            .find(|parameter| {
                derive_parameter_id(entry.library.namespace, &actual.id, &parameter.key).ok()
                    == Some(*id)
            })
            .ok_or("parameter identity differs from frozen callable")?;
        overrides.insert(parameter.key.clone(), value.clone());
    }
    blueprint::CompiledLibraryCall::new(
        reference.clone(),
        &entry.library,
        &entry.reference.identity.contract_digest,
        overrides,
    )
    .map(Arc::new)
    .map_err(|error| error.to_string())
}
