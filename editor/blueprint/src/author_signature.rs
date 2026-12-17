//! Typed declaration selection and atomic signature rebinding shared by GUI and Project adapters.
use crate::*;

use cell_project::{ProjectCommandError, ProjectErrorCode};
use cell_semantics::{SemanticIdentity, SemanticValue};
#[path = "author_signature/pin_type_argument.rs"]
mod pin_type_argument;
mod flow_outputs;
mod flow_output_shape;
pub(crate) use flow_output_shape::{LocalSignatureSummary, local_wire_shapes};
pub(crate) use flow_outputs::edit_graph_outputs;

/// Existing signatures remain valid for inspection, deletion and rebinding only.
pub(crate) fn validate_new_host_operation(
    operation: blueprint::HostOperation,
) -> Result<(), ProjectCommandError> {
    if operation.is_legacy_effect_audio() {
        return Err(failure(
            "旧版隐式声音操作已停用，请从声音绑定创建带目标的声音节点",
        ));
    }
    Ok(())
}

/// Resolve an optional declaration before generating the new node's typed signature.
/// The caller supplies the current graph owner, never an identity inferred from the name.
pub(crate) fn creation_binding(
    document: cell_id::CellId,
    target: GraphTarget,
    template: NodeTemplate,
    request: &cell_semantics::SemanticActionRequest,
) -> Result<Option<NodeProperty>, ProjectCommandError> {
    use crate::author_commands::{
        NODE_CREATE_HOST_OPERATION_ARGUMENT, NODE_CREATE_INTERFACE_ARGUMENT,
        NODE_CREATE_VARIABLE_ARGUMENT,
    };
    let GraphTarget::Definition { definition, graph } = target;
    let variable = request.arguments.get(NODE_CREATE_VARIABLE_ARGUMENT);
    if let Some(host_op) = request.arguments.get(NODE_CREATE_HOST_OPERATION_ARGUMENT) {
        let SemanticValue::Text(identifier) = host_op else {
            return Err(failure("typed host operation identifier required"));
        };
        if variable.is_some()
            || request.arguments.contains_key(NODE_CREATE_INTERFACE_ARGUMENT)
        {
            return Err(failure("host operation binding cannot be combined with variable/interface binding"));
        }
        let op: blueprint::HostOperation = identifier
            .parse()
            .map_err(|_| failure("unknown typed host operation"))?;
        validate_new_host_operation(op)?;
        let expected_template = match op.kind() {
            blueprint::HostOperationKind::Query => NodeTemplate::HostQuery,
            blueprint::HostOperationKind::Command => NodeTemplate::HostCommand,
            blueprint::HostOperationKind::Task => NodeTemplate::HostTask,
        };
        if template != expected_template {
            return Err(failure("host operation kind does not match node template"));
        }
        return Ok(Some(NodeProperty::HostCall(HostCallProperty {
            operation: Some(op),
            version: 1,
        })));
    }
    if let Some(interface) = request.arguments.get(NODE_CREATE_INTERFACE_ARGUMENT) {
        let SemanticValue::Reference(reference) = interface else {
            return Err(failure("complete interface reference required"));
        };
        if variable.is_some()
            || !matches!(
                template,
                NodeTemplate::CallFunction | NodeTemplate::CallTask
            )
        {
            return Err(failure("interface binding requires a single call target"));
        }
        return Ok(Some(NodeProperty::Export(Some(behavior::member_id(
            reference,
            document,
            definition,
            "interfaces",
        )?))));
    }
    let Some(variable) = variable else {
        return Ok(None);
    };
    let SemanticValue::Reference(variable) = variable else {
        return Err(failure("complete variable reference required"));
    };
    Ok(Some(match template {
        NodeTemplate::GetVariable | NodeTemplate::SetVariable => NodeProperty::Variable(Some(
            behavior::member_id(variable, document, definition, "variables")?,
        )),
        NodeTemplate::GetLocal | NodeTemplate::SetLocal => {
            let (owner, local) =
                crate::local_authoring::local_target(document, definition, variable)?;
            if owner != graph {
                return Err(failure("local variable belongs to a different graph"));
            }
            NodeProperty::Local(Some(local))
        }
        _ => return Err(failure("variable access requires a variable node template")),
    }))
}

/// Preview the wires retired by a draft, matching the identity and type rules in
/// `configured_target`. Pin positions and displayed output names can both change.
pub fn math_expression_disconnected_wires(
    document: &BlueprintEditor,
    node: NodeId,
    expression: &MathExpression,
) -> usize {
    let Some(current) = document
        .node(node)
        .filter(|n| n.template == NodeTemplate::MathExpression)
    else {
        return 0;
    };
    let expected = expression.pin_definitions();
    let removed = (0..current.pin_count())
        .map(|index| {
            current.pin(index).is_some_and(|pin| {
                !expected.iter().any(|new| {
                    (pin.direction, &pin.id, pin.port, pin.data_type)
                        == (new.direction, &new.id, new.port, new.data_type)
                })
            })
        })
        .collect::<Vec<_>>();
    if !removed.contains(&true) {
        return 0;
    }
    document
        .connections
        .iter()
        .filter(|edge| {
            (edge.from_node == node && removed.get(edge.from_pin) == Some(&true))
                || (edge.to_node == node && removed.get(edge.to_pin) == Some(&true))
        })
        .count()
}

/// 独立图编辑会话与含声明的 Project 共用数学表达式签名、引脚保留与连线清理规则。
pub(crate) fn edit_graph_math_expression(
    editor: &mut BlueprintEditor,
    node: NodeId,
    value: &SemanticValue,
    fresh: &mut dyn FnMut(usize) -> Result<BlueprintPinId, ProjectCommandError>,
) -> Result<(), ProjectCommandError> {
    let mut data = editor.to_graph_data().map_err(|e| failure(e.to_string()))?;
    let original = data
        .nodes
        .iter()
        .find(|n| n.id == node)
        .ok_or_else(|| failure("找不到数学表达式节点"))?;
    if original.template != NodeTemplate::MathExpression {
        return Err(failure("数学表达式属性仅适用于 Math Expression 节点"));
    }
    let SemanticValue::Text(source) = value else {
        return Err(failure("数学表达式必须为文本"));
    };
    blueprint_definition::MathExpression::parse(source).map_err(failure)?;
    let expected = blueprint_definition::math_expression_signature(source)
        .and_then(|recipe| recipe.emit())
        .map_err(|e| failure(e.to_string()))?;
    let (next, presentation) = configured_target(
        original,
        data.presentation.nodes.get(&node),
        NodeProperty::Text(source.clone()),
        expected,
        None,
        &|node, pin| {
            data.connections.iter().any(|edge| {
                (edge.from_node == node && edge.from_pin == pin)
                    || (edge.to_node == node && edge.to_pin == pin)
            })
        },
        fresh,
    )?;
    install_configured_node(&mut data, node, next, presentation);
    let mut next = BlueprintEditor::from_graph_data(&data).map_err(|e| failure(e.to_string()))?;
    next.view = editor.view;
    next.selected_node = editor.selected_node;
    *editor = next;
    Ok(())
}

/// 独立图编辑会话与含声明的 Project 共用时间轴轨道签名、引脚保留与连线清理规则。
pub(crate) fn edit_graph_timeline(
    editor: &mut BlueprintEditor,
    node: NodeId,
    value: &SemanticValue,
    fresh: &mut dyn FnMut(usize) -> Result<BlueprintPinId, ProjectCommandError>,
) -> Result<(), ProjectCommandError> {
    let mut data = editor.to_graph_data().map_err(|e| failure(e.to_string()))?;
    let original = data
        .nodes
        .iter()
        .find(|n| n.id == node)
        .ok_or_else(|| failure("找不到时间轴节点"))?;
    if original.template != NodeTemplate::Timeline {
        return Err(failure("时间轴属性仅适用于 Timeline 节点"));
    }
    let SemanticValue::Text(source) = value else {
        return Err(failure("时间轴定义必须为文本"));
    };
    blueprint_definition::TimelineDefinition::parse(source).map_err(failure)?;
    let expected = blueprint_definition::timeline_signature(source)
        .and_then(|recipe| recipe.emit())
        .map_err(|e| failure(e.to_string()))?;
    let (next, presentation) = configured_target(
        original,
        data.presentation.nodes.get(&node),
        NodeProperty::Text(source.clone()),
        expected,
        None,
        &|node, pin| {
            data.connections.iter().any(|edge| {
                (edge.from_node == node && edge.from_pin == pin)
                    || (edge.to_node == node && edge.to_pin == pin)
            })
        },
        fresh,
    )?;
    install_configured_node(&mut data, node, next, presentation);
    let mut next = BlueprintEditor::from_graph_data(&data).map_err(|e| failure(e.to_string()))?;
    next.view = editor.view;
    next.selected_node = editor.selected_node;
    *editor = next;
    Ok(())
}
#[path = "author_signature/raw_signature_projection.rs"]
mod raw_signature_projection;
#[path = "author_signature/signature_argument.rs"]
mod signature_argument;
use signature_argument::SignatureArgument;
fn failure(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}
/// One target-only signature reducer shared by complete author candidates and
/// sparse Project PinShape. The caller supplies the actual validated recipe and
/// current adjacency; this kernel owns identity retention and geometry rules.
pub(crate) fn configured_target(
    original: &NodeData,
    presentation: Option<&NodePresentation>,
    property: NodeProperty,
    expected: Vec<PinDefinition>,
    owning_function: Option<ExportId>,
    has_connection: &dyn Fn(NodeId, BlueprintPinId) -> bool,
    fresh_pin: &mut dyn FnMut(usize) -> Result<BlueprintPinId, ProjectCommandError>,
) -> Result<(NodeData, Option<NodePresentation>), ProjectCommandError> {
    let mut next = original.clone();
    next.property = property;
    if let Some(export) = owning_function
        && matches!(
            next.template,
            NodeTemplate::FunctionEntry | NodeTemplate::Return
        )
        && (!next.enabled || next.property != NodeProperty::Export(Some(export)))
    {
        return Err(failure(
            "function endpoints must retain their owning enabled declaration",
        ));
    }
    if next.property == original.property && expected == original.dynamic_pins {
        return Ok((original.clone(), presentation.cloned()));
    }
    if original.template == NodeTemplate::BeginPlay
        && original.dynamic_pins.is_empty()
        && next.property == NodeProperty::None
        && !expected.iter().any(|pin| pin.port.is_some())
    {
        return Ok((original.clone(), presentation.cloned()));
    }
    let mut old_indices = std::collections::BTreeMap::new();
    for index in 0..original.pin_count() {
        let pin = original
            .pin(index)
            .ok_or_else(|| failure("current signature Pin missing"))?;
        old_indices.insert(
            (pin.direction, pin.id.clone(), pin.port),
            original.pins[index],
        );
    }
    // Declaration edits retire incompatible caller and implementation Pins
    // together. A task reads its input through an EventParameter node.
    let retire_incompatible = matches!(
        next.template,
        NodeTemplate::FunctionEntry
            | NodeTemplate::Return
            | NodeTemplate::CallFunction
            | NodeTemplate::CallTask
            | NodeTemplate::MathExpression
            | NodeTemplate::Timeline
    ) || (next.template == NodeTemplate::EventParameter
        && next.property == original.property);
    let mut ids = Vec::with_capacity(expected.len());
    for (index, pin) in expected.iter().enumerate() {
        let retained = old_indices
            .get(&(pin.direction, pin.id.clone(), pin.port))
            .filter(|id| {
                !retire_incompatible
                    || original
                        .pin_index(**id)
                        .and_then(|index| original.pin(index))
                        .is_some_and(|old| old.data_type == pin.data_type)
            })
            .copied();
        ids.push(match retained {
            Some(id) => id,
            None => fresh_pin(index)?,
        });
    }
    if original
        .pins
        .iter()
        .any(|pin| !ids.contains(pin) && has_connection(original.id, *pin))
        && !next.template.has_editable_flow_outputs()
        && !retire_incompatible
    {
        return Err(failure(
            "NeedsRebind: remove affected connections before changing the declaration signature",
        ));
    }
    next.dynamic_pins = expected;
    next.pins = ids;
    let rows = next
        .dynamic_pins
        .iter()
        .filter(|p| p.direction == PinDirection::Input)
        .count()
        .max(
            next.dynamic_pins
                .iter()
                .filter(|p| p.direction == PinDirection::Output)
                .count(),
        );
    let row_gap = if matches!(
        next.template,
        NodeTemplate::FunctionEntry | NodeTemplate::Return
    ) {
        28.
    } else {
        26.
    };
    let minimum_height = if next.template == NodeTemplate::MathExpression {
        NodePresentation::for_node(&next, [0., 0.]).size[1]
    } else {
        next.template.default_size_array()[1].max(70. + rows as f32 * row_gap)
    };
    next.validate().map_err(|e| failure(e.to_string()))?;
    let mut appearance = presentation
        .cloned()
        .unwrap_or_else(|| NodePresentation::for_node(&next, [0., 0.]));
    appearance.size[1] = appearance.size[1].max(minimum_height);
    Ok((next, Some(appearance)))
}
pub(crate) fn validate_configured_types(
    definition: &BlueprintDefinition,
    node: &NodeData,
) -> Result<(), ProjectCommandError> {
    for pin in &node.dynamic_pins {
        definition
            .validate_type_reference(pin.data_type)
            .map_err(|e| failure(e.to_string()))?;
    }
    Ok(())
}
pub(crate) fn configure_node_in_candidate(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    node: NodeId,
    property: NodeProperty,
    specs: &[blueprint::HostOperationSpec],
) -> Result<(), ProjectCommandError> {
    let signatures = crate::program_compiler::host_signatures_for_definition(definition, specs)
        .map_err(|e| failure(e.to_string()))?;
    let data = definition
        .graph(graph)
        .ok_or_else(|| failure("graph missing"))?;
    let original = data
        .nodes
        .iter()
        .find(|n| n.id == node)
        .ok_or_else(|| failure("node missing"))?;
    let mut view = blueprint_definition::SignatureNodeView::from(original);
    view.property = &property;
    let expected =
        blueprint_definition::node_signature_recipe(definition, graph, view, signatures.as_slice())
            .and_then(|recipe| recipe.emit())
            .map_err(|e| failure(e.to_string()))?;
    let owning_function = if data
        .nodes
        .iter()
        .any(|n| n.template == NodeTemplate::FunctionEntry)
    {
        Some(
            definition
                .interfaces
                .iter()
                .find(|export| {
                    export.graph == Some(graph) && export.kind == InterfaceKind::Function
                })
                .ok_or_else(|| failure("function graph declaration missing"))?
                .id,
        )
    } else {
        None
    };
    let (next, appearance) = configured_target(
        original,
        data.presentation.nodes.get(&node),
        property,
        expected,
        owning_function,
        &|node, pin| {
            data.connections.iter().any(|e| {
                (e.from_node == node && e.from_pin == pin) || (e.to_node == node && e.to_pin == pin)
            })
        },
        &mut |_| Ok(crate::behavior::author_identity::fresh("signature-pin")),
    )?;
    validate_configured_types(definition, &next)?;
    let data = &mut definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
    install_configured_node(data, node, next, appearance);
    Ok(())
}

fn install_configured_node(
    data: &mut GraphData,
    node: NodeId,
    next: NodeData,
    appearance: Option<NodePresentation>,
) {
    data.connections.retain(|edge| {
        (edge.from_node != node || next.pins.contains(&edge.from_pin))
            && (edge.to_node != node || next.pins.contains(&edge.to_pin))
    });
    data.presentation
        .routes
        .retain(|_, route| data.connections.contains(&route.connection));
    match appearance {
        Some(p) => {
            data.presentation.nodes.insert(node, p);
        }
        None => {
            data.presentation.nodes.remove(&node);
        }
    }
    cleanup_retired_group_pins(data, node, &next.pins, &mut |_, _| {});
    *data.nodes.iter_mut().find(|n| n.id == node).unwrap() = next;
}

pub fn configure_node(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    node: NodeId,
    property: NodeProperty,
    specs: &[blueprint::HostOperationSpec],
) -> Result<(), ProjectCommandError> {
    configure_nodes(definition, &[(graph, node, property)], specs)
}
pub fn configure_nodes(
    definition: &mut BlueprintDefinition,
    nodes: &[(GraphId, NodeId, NodeProperty)],
    specs: &[blueprint::HostOperationSpec],
) -> Result<(), ProjectCommandError> {
    let mut candidate = definition.clone();
    configure_nodes_in_candidate(&mut candidate, nodes, specs)?;
    *definition = candidate;
    Ok(())
}
/// Original signature/whole-definition validation on an already disposable
/// transaction candidate, without a second full author-body clone.
pub(crate) fn configure_nodes_in_candidate(
    definition: &mut BlueprintDefinition,
    nodes: &[(GraphId, NodeId, NodeProperty)],
    specs: &[blueprint::HostOperationSpec],
) -> Result<(), ProjectCommandError> {
    for (graph, node, property) in nodes {
        configure_node_in_candidate(definition, *graph, *node, property.clone(), specs)?;
    }
    definition
        .validate(Default::default())
        .map_err(|e| failure(e.to_string()))
}
pub(crate) fn configure_node_checked_in_candidate(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    node: NodeId,
    property: NodeProperty,
    specs: &[blueprint::HostOperationSpec],
) -> Result<(), ProjectCommandError> {
    configure_nodes_in_candidate(definition, &[(graph, node, property)], specs)
}
pub fn apply_typed_node_property(
    document: cell_id::CellId,
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    node: NodeId,
    name: &str,
    value: &SemanticValue,
    specs: &[blueprint::HostOperationSpec],
) -> Result<(), ProjectCommandError> {
    if matches!(
        name,
        "blueprint.library_input" | "blueprint.library_parameter" | "blueprint.library_context"
    ) {
        return apply_typed_node_property_in_candidate(
            document, definition, graph, node, name, value, specs,
        );
    }
    let mut candidate = definition.clone();
    apply_typed_node_property_in_candidate(
        document,
        &mut candidate,
        graph,
        node,
        name,
        value,
        specs,
    )?;
    *definition = candidate;
    Ok(())
}

pub(crate) fn apply_typed_node_property_in_candidate(
    document: cell_id::CellId,
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    node: NodeId,
    name: &str,
    value: &SemanticValue,
    specs: &[blueprint::HostOperationSpec],
) -> Result<(), ProjectCommandError> {
    use crate::inspector_schema::signature_choices;
    let current = definition
        .graph(graph)
        .and_then(|g| g.nodes.iter().find(|n| n.id == node))
        .ok_or_else(|| failure("node missing"))?;
    if matches!(
        name,
        "blueprint.library_input" | "blueprint.library_parameter" | "blueprint.library_context"
    ) {
        let (next, _) = configured_library_field_target(definition, current, None, name, value)?;
        *definition
            .graphs
            .iter_mut()
            .find(|g| g.id == graph)
            .unwrap()
            .data
            .nodes
            .iter_mut()
            .find(|n| n.id == node)
            .unwrap() = next;
        return Ok(());
    }
    let editor = target_editor(current, None);
    let field = typed_signature_field(name)?;
    if !field.accepts_free_signature_value()
        && !signature_choices(
            &editor.nodes[0],
            field,
            document,
            GraphTarget::Definition {
                definition: definition.id,
                graph,
            },
            definition,
            specs,
        )
        .iter()
        .any(|c| &c.value == value)
    {
        return Err(failure(
            "typed selection is stale, unavailable or belongs to another owner",
        ));
    }
    let projected = project_signature_property(current, name, value)?;
    let ProjectedSignatureProperty::OwnedInline(property) = projected else {
        return Err(failure("typed selector requires an inline signature field"));
    };
    if current.template.has_dynamic_signature() {
        configure_node_in_candidate(definition, graph, node, property, specs)?;
    } else {
        let (next, _) = configured_static_target(current, None, property)?;
        *definition
            .graphs
            .iter_mut()
            .find(|g| g.id == graph)
            .unwrap()
            .data
            .nodes
            .iter_mut()
            .find(|n| n.id == node)
            .unwrap() = next;
    }
    // Keep the original complete declaration/type/inventory validation after
    // each signature mutation; only redundant author-body copying was removed.
    definition
        .validate(Default::default())
        .map_err(|e| failure(e.to_string()))
}

/// A borrowed unchanged property or a bounded inline field projection. No
/// candidate NodeData, author values, library overrides or declaration Vec is
/// cloned to discover the same recipe consumed by the actual reducer.
pub(crate) enum ProjectedSignatureProperty<'a> {
    BorrowedUnchanged(&'a NodeProperty),
    OwnedInline(NodeProperty),
    FormatCount {
        property: &'a NodeProperty,
        arguments: usize,
    },
}
impl ProjectedSignatureProperty<'_> {
    pub(crate) fn view<'a>(
        &'a self,
        current: blueprint_definition::SignatureNodeView<'_>,
    ) -> blueprint_definition::SignatureNodeView<'a> {
        let property = match self {
            Self::BorrowedUnchanged(property) | Self::FormatCount { property, .. } => *property,
            Self::OwnedInline(property) => property,
        };
        blueprint_definition::SignatureNodeView {
            id: current.id,
            template: current.template,
            property,
            format_text_arguments: match self {
                Self::FormatCount { arguments, .. } => *arguments,
                _ => current.format_text_arguments,
            },
        }
    }
}
pub(crate) fn validate_flow_edit(
    node: &BlueprintNode,
    value: &SemanticValue,
) -> Result<(), ProjectCommandError> {
    flow_outputs::project(node.template, &node.property, SignatureArgument::Typed(value)).map(|_| ())
}

pub(crate) fn local_signature_value(name: &str) -> bool {
    name == "blueprint.arguments"
        || signature_field(name).is_some_and(crate::inspector_schema::Field::accepts_free_signature_value)
}

pub(crate) fn typed_signature_field(
    name: &str,
) -> Result<crate::inspector_schema::Field, ProjectCommandError> {
    signature_field(name).ok_or_else(|| failure("unsupported typed node property"))
}

fn signature_field(name: &str) -> Option<crate::inspector_schema::Field> {
    use crate::inspector_schema::Field;
    Some(match name {
        "blueprint.symbol" => Field::Symbol,
        "blueprint.receiver_event" => Field::ReceiverEvent,
        "blueprint.host_signature" => Field::HostOperation,
        "blueprint.conversion_type" => Field::ConversionType,
        "blueprint.comparison" => Field::Comparison,
        "blueprint.collection_type" => Field::CollectionType,
        "blueprint.collection_field" => Field::CollectionField,
        "blueprint.collection_variant" => Field::CollectionVariant,
        "blueprint.collection_body" => Field::CollectionBody,
        "blueprint.collection_count" => Field::CollectionCount,
        "blueprint.flow_outputs" => Field::FlowAdd,
        "blueprint.math_expression" => Field::MathExpression,
        "blueprint.timeline" => Field::Timeline,
        _ => return None,
    })
}
pub(crate) fn project_signature_property<'a>(
    current: &'a NodeData,
    name: &str,
    value: &SemanticValue,
) -> Result<ProjectedSignatureProperty<'a>, ProjectCommandError> {
    project_signature_argument(
        blueprint_definition::SignatureNodeView::from(current),
        name,
        SignatureArgument::Typed(value),
    )
}
pub(crate) fn project_wire_signature_property<'a>(
    current: blueprint_definition::SignatureNodeView<'a>,
    name: &str,
    value: &serde_json::Value,
) -> Result<ProjectedSignatureProperty<'a>, ProjectCommandError> {
    project_signature_argument(current, name, SignatureArgument::Wire(value))
}
fn project_signature_argument<'a>(
    current: blueprint_definition::SignatureNodeView<'a>,
    name: &str,
    value: SignatureArgument<'_>,
) -> Result<ProjectedSignatureProperty<'a>, ProjectCommandError> {
    project_signature_fields(current.template, current.property, name, value)
}
pub(crate) fn project_symbolic_signature_property<'a>(
    template: NodeTemplate,
    property: &'a NodeProperty,
    _format_args: usize,
    name: &str,
    value: &SemanticValue,
) -> Result<ProjectedSignatureProperty<'a>, ProjectCommandError> {
    project_signature_fields(template, property, name, SignatureArgument::Typed(value))
}
fn project_signature_fields<'a>(
    template: NodeTemplate,
    source: &'a NodeProperty,
    name: &str,
    value: SignatureArgument<'_>,
) -> Result<ProjectedSignatureProperty<'a>, ProjectCommandError> {
    use crate::inspector_schema::Field;
    // These are field effects of the author protocol. They are also used by
    // the owning reducer; they do not select fees by a node or library name.
    if signature_preserving_property(name) {
        return Ok(ProjectedSignatureProperty::BorrowedUnchanged(source));
    }
    if name == "blueprint.arguments" {
        let count = format_argument(value)?;
        if template != NodeTemplate::FormatText {
            return Err(failure("arguments require a Format Text node"));
        }
        return Ok(ProjectedSignatureProperty::FormatCount {
            property: source,
            arguments: count,
        });
    }
    if name == "blueprint.flow_outputs" {
        return flow_outputs::project(template, source, value)
            .map(ProjectedSignatureProperty::OwnedInline);
    }
    if name == "blueprint.math_expression" {
        if template != NodeTemplate::MathExpression {
            return Err(failure("数学表达式属性仅适用于 Math Expression 节点"));
        }
        let text = value
            .text()
            .ok_or_else(|| failure("数学表达式必须为文本"))?;
        blueprint_definition::MathExpression::parse(text).map_err(failure)?;
        return Ok(ProjectedSignatureProperty::OwnedInline(NodeProperty::Text(
            text.to_owned(),
        )));
    }
    if name == "blueprint.timeline" {
        if template != NodeTemplate::Timeline {
            return Err(failure("时间轴属性仅适用于 Timeline 节点"));
        }
        let text = value
            .text()
            .ok_or_else(|| failure("时间轴定义必须为文本"))?;
        blueprint_definition::TimelineDefinition::parse(text).map_err(failure)?;
        return Ok(ProjectedSignatureProperty::OwnedInline(NodeProperty::Text(
            text.to_owned(),
        )));
    }
    let field = typed_signature_field(name)?;
    let last = || -> Result<&str, ProjectCommandError> {
        value
            .reference_path()
            .and_then(|path| path.rsplit('/').next())
            .ok_or_else(|| failure("typed author document reference required"))
    };
    if let NodeProperty::Collection(original) = source {
        let blueprint_definition::CollectionProperty {
            ty,
            field: selected_field,
            variant,
            body,
            count,
        } = original;
        let mut p = blueprint_definition::CollectionProperty {
            ty: *ty,
            field: *selected_field,
            variant: *variant,
            body: *body,
            count: *count,
        };
        match field {
            Field::CollectionType => {
                p.ty = if value.is_null() {
                    None
                } else {
                    Some(pin_type_argument::parse_argument(value)?)
                };
                p.field = None;
                p.variant = None;
                p.body = None;
            }
            Field::CollectionField => {
                p.field = if value.is_null() {
                    None
                } else {
                    Some(last()?.parse().map_err(|_| failure("invalid field"))?)
                }
            }
            Field::CollectionVariant => {
                p.variant = if value.is_null() {
                    None
                } else {
                    Some(last()?.parse().map_err(|_| failure("invalid variant"))?)
                }
            }
            Field::CollectionBody => {
                p.body = if value.is_null() {
                    None
                } else {
                    Some(last()?.parse().map_err(|_| failure("invalid body"))?)
                }
            }
            Field::CollectionCount => {
                let count = value
                    .integer()
                    .ok_or_else(|| failure("integer count required"))?;
                if template != NodeTemplate::ArrayMake || !(0..=256).contains(&count) {
                    return Err(failure("array count out of range"));
                }
                p.count = count as u32;
            }
            _ => return Err(failure("unsupported collection property")),
        }
        return Ok(ProjectedSignatureProperty::OwnedInline(
            NodeProperty::Collection(p),
        ));
    }
    let property = if value.is_null() {
        match source {
            NodeProperty::PublicInterface(p) => {
                let blueprint_definition::PublicInterfaceProperty { import, event } = p;
                let mut p = blueprint_definition::PublicInterfaceProperty {
                    import: *import,
                    event: *event,
                };
                if field == Field::ReceiverEvent {
                    p.event = None;
                } else {
                    p.import = None;
                    p.event = None;
                }
                NodeProperty::PublicInterface(p)
            }
            NodeProperty::Variable(_) => NodeProperty::Variable(None),
            NodeProperty::Local(_) => NodeProperty::Local(None),
            NodeProperty::Event(_) => NodeProperty::Event(None),
            NodeProperty::Parameter(_) => NodeProperty::Parameter(None),
            NodeProperty::Binding(_) => NodeProperty::Binding(None),
            NodeProperty::Export(_) => NodeProperty::Export(None),
            NodeProperty::HostCall(_) => NodeProperty::HostCall(HostCallProperty::default()),
            _ => return Err(failure("this property cannot be cleared")),
        }
    } else {
        match (source, field) {
            (NodeProperty::PublicInterface(p), Field::Symbol | Field::ReceiverEvent) => {
                let blueprint_definition::PublicInterfaceProperty { import, event } = p;
                let mut p = blueprint_definition::PublicInterfaceProperty {
                    import: *import,
                    event: *event,
                };
                if field == Field::ReceiverEvent {
                    p.event = Some(
                        last()?
                            .parse()
                            .map_err(|_| failure("invalid receiver event"))?,
                    );
                } else {
                    p.import = Some(
                        last()?
                            .parse()
                            .map_err(|_| failure("invalid import identity"))?,
                    );
                    p.event = None;
                }
                NodeProperty::PublicInterface(p)
            }
            (NodeProperty::Local(_), Field::Symbol) => NodeProperty::Local(Some(
                last()?
                    .parse()
                    .map_err(|_| failure("invalid local identity"))?,
            )),
            (NodeProperty::Variable(_), Field::Symbol) => NodeProperty::Variable(Some(
                last()?
                    .parse()
                    .map_err(|_| failure("invalid variable identity"))?,
            )),
            (NodeProperty::Event(_), Field::Symbol) => NodeProperty::Event(Some(
                last()?
                    .parse()
                    .map_err(|_| failure("invalid event identity"))?,
            )),
            (NodeProperty::Parameter(_), Field::Symbol) => NodeProperty::Parameter(Some(
                last()?
                    .parse()
                    .map_err(|_| failure("invalid parameter identity"))?,
            )),
            (NodeProperty::Binding(_), Field::Symbol) => NodeProperty::Binding(Some(
                last()?
                    .parse()
                    .map_err(|_| failure("invalid binding identity"))?,
            )),
            (NodeProperty::Export(_), Field::Symbol) => NodeProperty::Export(Some(
                last()?
                    .parse()
                    .map_err(|_| failure("invalid interface identity"))?,
            )),
            (_, Field::HostOperation) => {
                let op = value
                    .field("blueprint.host_operation")
                    .and_then(SignatureArgument::text)
                    .and_then(|text| text.parse().ok())
                    .ok_or_else(|| failure("typed host operation required"))?;
                validate_new_host_operation(op)?;
                let version = value
                    .field("blueprint.host_version")
                    .and_then(SignatureArgument::integer)
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or_else(|| failure("host signature version required"))?;
                NodeProperty::HostCall(HostCallProperty {
                    operation: Some(op),
                    version,
                })
            }
            (_, Field::ConversionType) => {
                let ty = value
                    .text()
                    .ok_or_else(|| failure("conversion type required"))?;
                NodeProperty::Type(crate::behavior::parse_data_type(ty)?)
            }
            (_, Field::Comparison) => {
                let mode = value
                    .text()
                    .ok_or_else(|| failure("comparison mode required"))?;
                NodeProperty::Comparison(pin_type_argument::comparison(mode)?)
            }
            _ => return Err(failure("wrong property for template")),
        }
    };
    Ok(ProjectedSignatureProperty::OwnedInline(property))
}

/// The actual Format Text reducer and the borrowed signature projection use
/// the same scalar argument rule; storage reads only the resulting recipe.
pub(crate) fn format_arguments(value: &SemanticValue) -> Result<usize, ProjectCommandError> {
    format_argument(SignatureArgument::Typed(value))
}
fn format_argument(value: SignatureArgument<'_>) -> Result<usize, ProjectCommandError> {
    if let Some(n) = value.integer() {
        if (1..=8).contains(&n) {
            return Ok(n as usize);
        }
    }
    if let Some(n) = value.number() {
        if n.is_finite() && n.fract() == 0. && (1.0..=8.0).contains(&n) {
            return Ok(n as usize);
        }
    }
    Err(failure(
        "Format Text arguments must be an integer from 1 to 8",
    ))
}

#[cfg(test)]
mod signature_projection_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn formula_preview_counts_only_wires_on_retired_pins() {
        let mut graph = BlueprintEditor::new();
        let input = graph.add_node(NodeTemplate::Float, math::Vec2::ZERO);
        let formula = graph.add_node(NodeTemplate::MathExpression, math::Vec2::ZERO);
        let output = graph.add_node(NodeTemplate::Add, math::Vec2::ZERO);
        graph.connect(input, 0, formula, 0).unwrap();
        graph.connect(input, 0, formula, 1).unwrap();
        graph.connect(formula, 2, output, 0).unwrap();
        let preview = |source| {
            let expr = MathExpression::parse(source).unwrap();
            math_expression_disconnected_wires(&graph, formula, &expr)
        };
        assert_eq!(preview("z=bx+a"), 0);
        assert_eq!(preview("y=a(x-h)^2+k"), 1);
        assert_eq!(preview("a > b"), 1);
        assert_eq!(preview("x && y"), 3);
        assert_eq!(graph.connections.len(), 3);
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn signature_projection_borrows_large_overrides_and_inlines_collection_scalars() {
        let mut ids = SequenceIdGenerator::new(994_810_000);
        let mut node = NodeData::new(ids.generate(), NodeTemplate::LibraryCall);
        let NodeProperty::LibraryCall(call) = &mut node.property else {
            unreachable!()
        };
        call.function_id = "a real immutable function key".into();
        call.input_overrides.insert(
            ids.generate(),
            AuthorValue::String("large preserved override".repeat(4096)),
        );
        let value = SemanticValue::Text("new public title".into());
        let (projected,peak,_)=crate::program_adapter::incremental::wire_patch::tests::noalloc_wire_hooks::measured_peak_bytes(||project_signature_property(&node,"blueprint.title",&value).unwrap());
        assert_eq!(
            peak, 0,
            "a public field must borrow the actual property source"
        );
        assert!(std::ptr::eq(
            projected
                .view(blueprint_definition::SignatureNodeView::from(&node))
                .property,
            &node.property
        ));
        let mut array = NodeData::new(ids.generate(), NodeTemplate::ArrayMake);
        array.property = NodeProperty::Collection(blueprint_definition::CollectionProperty {
            ty: Some(PinType::Number),
            count: 1,
            ..Default::default()
        });
        let (projected,peak,_)=crate::program_adapter::incremental::wire_patch::tests::noalloc_wire_hooks::measured_peak_bytes(||project_signature_property(&array,"blueprint.collection_count",&SemanticValue::Integer(256)).unwrap());
        assert_eq!(
            peak, 0,
            "typed selection projection must not clone author candidates"
        );
        let NodeProperty::Collection(property) = projected
            .view(blueprint_definition::SignatureNodeView::from(&array))
            .property
        else {
            panic!("collection projection")
        };
        assert_eq!(property.count, 256);
        assert_eq!(property.ty, Some(PinType::Number));
        let NodeProperty::Collection(before) = &array.property else {
            unreachable!()
        };
        assert_eq!(before.count, 1);
    }
}

pub(crate) fn signature_preserving_property(name: &str) -> bool {
    matches!(
        name,
        "blueprint.title"
            | "blueprint.enabled"
            | "blueprint.value"
            | "blueprint.library_input"
            | "blueprint.library_parameter"
            | "blueprint.library_context"
            | "blueprint.print_to_screen"
            | "blueprint.print_to_log"
            | "blueprint.duration"
            | "blueprint.text_color"
            | "blueprint.key"
            | "blueprint.text"
    )
}
#[cfg(test)]
pub(crate) fn with_wire_signature_projection<T>(
    node: &serde_json::Value,
    name: &str,
    value: &serde_json::Value,
    fold: impl FnOnce(blueprint_definition::SignatureNodeView<'_>) -> Result<T, ProjectCommandError>,
) -> Result<Option<T>, ProjectCommandError> {
    raw_signature_projection::with_projection(node, name, value, fold)
}

/// The existing retain_graph retirement rule, restricted to the changed node.
/// The returned before rows are only needed by public mutable-candidate rollback.
pub(crate) fn retain_group_pin_row(
    pins: &mut Vec<blueprint_definition::GroupPin>,
    node: NodeId,
    live: &[BlueprintPinId],
) {
    pins.retain(|pin| pin.node != node || live.contains(&pin.pin));
}
pub(crate) fn cleanup_retired_group_pins(
    data: &mut GraphData,
    node: NodeId,
    live: &[BlueprintPinId],
    before: &mut dyn FnMut(PresentationId, &[blueprint_definition::GroupPin]),
) {
    data.presentation.group_pins.retain(|id, pins| {
        if !pins
            .iter()
            .any(|pin| pin.node == node && !live.contains(&pin.pin))
        {
            return true;
        }
        before(*id, pins);
        retain_group_pin_row(pins, node, live);
        !pins.is_empty()
    });
}
pub(crate) fn configured_format_target(
    current: &NodeData,
    presentation: Option<&NodePresentation>,
    arguments: usize,
    fresh: &mut dyn FnMut(usize) -> Result<BlueprintPinId, ProjectCommandError>,
) -> Result<(NodeData, Option<NodePresentation>), ProjectCommandError> {
    if current.template != NodeTemplate::FormatText {
        return Err(failure("arguments require a Format Text node"));
    }
    let pins = crate::model::format_text_pin_layout(
        &current.pins,
        current.format_text_arguments,
        arguments,
        fresh,
    )?
    .ok_or_else(|| failure("invalid Format Text argument layout"))?;
    if current.format_text_arguments == arguments {
        return Ok((current.clone(), presentation.cloned()));
    }
    let mut next = current.clone();
    next.pins = pins;
    next.format_text_arguments = arguments;
    next.validate().map_err(|e| failure(e.to_string()))?;
    let mut appearance = presentation
        .cloned()
        .unwrap_or_else(|| NodePresentation::for_node(current, [0., 0.]));
    appearance.size[1] = crate::model::format_text_height(
        appearance.size[1],
        current.format_text_arguments,
        arguments,
    );
    Ok((next, Some(appearance)))
}
pub(crate) fn configure_format_in_candidate(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    node: NodeId,
    arguments: usize,
    fresh: &mut dyn FnMut(usize) -> Result<BlueprintPinId, ProjectCommandError>,
) -> Result<(), ProjectCommandError> {
    let data = definition
        .graph(graph)
        .ok_or_else(|| failure("graph missing"))?;
    let current = data
        .nodes
        .iter()
        .find(|n| n.id == node)
        .ok_or_else(|| failure("node missing"))?;
    let (next, presentation) = configured_format_target(
        current,
        data.presentation.nodes.get(&node),
        arguments,
        fresh,
    )?;
    let data = &mut definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
    data.connections.retain(|edge| {
        (edge.from_node != node || next.pins.contains(&edge.from_pin))
            && (edge.to_node != node || next.pins.contains(&edge.to_pin))
    });
    data.presentation
        .routes
        .retain(|_, r| data.connections.contains(&r.connection));
    cleanup_retired_group_pins(data, node, &next.pins, &mut |_, _| {});
    match presentation {
        Some(p) => {
            data.presentation.nodes.insert(node, p);
        }
        None => {
            data.presentation.nodes.remove(&node);
        }
    }
    *data.nodes.iter_mut().find(|n| n.id == node).unwrap() = next;
    Ok(())
}

pub(crate) fn configured_static_target(
    current: &NodeData,
    presentation: Option<&NodePresentation>,
    property: NodeProperty,
) -> Result<(NodeData, Option<NodePresentation>), ProjectCommandError> {
    let mut next = current.clone();
    next.property = property;
    next.validate().map_err(|e| failure(e.to_string()))?;
    Ok((next, presentation.cloned()))
}

/// Shared local field reducer for the existing signature-preserving protocol.
/// Geometry is a view default unless an explicit presentation was already owned.
pub(crate) fn configured_scalar_target(
    current: &NodeData,
    presentation: Option<&NodePresentation>,
    document: cell_id::CellId,
    graph: GraphTarget,
    request: &cell_semantics::SemanticActionRequest,
    registry: &BlueprintNodeRegistry,
) -> Result<(NodeData, Option<NodePresentation>), ProjectCommandError> {
    let node = target_editor(current, presentation);
    let edited = crate::project_adapter::apply_semantic_request_to_owned_candidate(
        node, registry, document, graph, request,
    )?;
    let next = NodeData::from(&edited.nodes[0]);
    next.validate().map_err(|e| failure(e.to_string()))?;
    Ok((next, presentation.cloned()))
}

/// A disposable view of one owned record, never a graph/document reconstruction.
pub(crate) fn target_editor(
    node: &NodeData,
    presentation: Option<&NodePresentation>,
) -> BlueprintEditor {
    let p = presentation
        .cloned()
        .unwrap_or_else(|| NodePresentation::for_node(node, [0., 0.]));
    BlueprintEditor::from_document_parts(
        CanvasView::default(),
        vec![BlueprintNode {
            id: node.id,
            template: node.template,
            title: node.title.clone(),
            enabled: node.enabled,
            property: node.property.clone(),
            format_text_arguments: node.format_text_arguments,
            pin_ids: node.pins.clone(),
            dynamic_pins: node.dynamic_pins.clone(),
            position: math::Vec2::new(p.position[0], p.position[1]),
            size: math::Vec2::new(p.size[0], p.size[1]),
        }],
        Vec::new(),
    )
}

pub(crate) fn with_wire_signature_views<T>(
    node: &serde_json::Value,
    name: &str,
    value: &serde_json::Value,
    fold: impl FnOnce(
        blueprint_definition::SignatureNodeView<'_>,
        blueprint_definition::SignatureNodeView<'_>,
    ) -> Result<T, ProjectCommandError>,
) -> Result<Option<T>, ProjectCommandError> {
    raw_signature_projection::with_views(node, name, value, fold)
}

pub(crate) fn configured_library_field_target(
    definition: &BlueprintDefinition,
    current: &NodeData,
    presentation: Option<&NodePresentation>,
    name: &str,
    value: &SemanticValue,
) -> Result<(NodeData, Option<NodePresentation>), ProjectCommandError> {
    configured_library_field_target_with_bindings(
        definition,
        current,
        presentation,
        name,
        value,
        |id| {
            definition
                .bindings
                .iter()
                .find(|v| v.id == id)
                .map(|v| v.kind)
        },
    )
}
pub(crate) fn configured_library_field_target_with_bindings(
    definition: &BlueprintDefinition,
    current: &NodeData,
    presentation: Option<&NodePresentation>,
    name: &str,
    value: &SemanticValue,
    binding_kind: impl Fn(BindingId) -> Option<BindingKind>,
) -> Result<(NodeData, Option<NodePresentation>), ProjectCommandError> {
    let mut next = current.clone();
    if name == "blueprint.library_context" {
        crate::function_library::apply_context_with_bindings(
            definition,
            &mut next.property,
            value,
            binding_kind,
        )?;
    } else {
        crate::function_library::apply_override(definition, &mut next.property, name, value)?;
    }
    next.validate().map_err(|e| failure(e.to_string()))?;
    Ok((next, presentation.cloned()))
}
