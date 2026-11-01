//! Typed declaration selection and atomic signature rebinding shared by GUI and Project adapters.
use crate::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{ProjectCommandError, ProjectErrorCode};
use cell_semantics::{SemanticIdentity, SemanticValue};
#[path = "author_signature/pin_type_argument.rs"]
mod pin_type_argument;
#[path = "author_signature/raw_signature_projection.rs"]
mod raw_signature_projection;
#[path = "author_signature/signature_argument.rs"]
mod signature_argument;
use signature_argument::SignatureArgument;
fn failure(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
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
    let original = definition
        .graph(graph)
        .and_then(|g| g.nodes.iter().find(|n| n.id == node))
        .ok_or_else(|| failure("node missing"))?;
    let mut next = original.clone();
    next.property = property;
    let expected = blueprint_definition::node_signature_recipe(
        definition,
        graph,
        blueprint_definition::SignatureNodeView::from(&next),
        signatures.as_slice(),
    )
    .and_then(|recipe| recipe.emit())
    .map_err(|e| failure(e.to_string()))?;
    if next.property == original.property && expected == original.dynamic_pins {
        return Ok(());
    }
    // A parameterless start uses its current static pin inventory.
    if original.template == NodeTemplate::BeginPlay
        && original.dynamic_pins.is_empty()
        && next.property == NodeProperty::None
        && !expected.iter().any(|pin| pin.port.is_some())
    {
        return Ok(());
    }
    let mut ids = Vec::new();
    let mut old_indices = std::collections::BTreeMap::new();
    for index in 0..original.pin_count() {
        let pin = original.pin(index).unwrap();
        old_indices.insert(
            (pin.direction, pin.id.clone(), pin.port),
            original.pins[index],
        );
    }
    for pin in &expected {
        ids.push(
            old_indices
                .get(&(pin.direction, pin.id.clone(), pin.port))
                .filter(|id| {
                    !matches!(
                        next.template,
                        NodeTemplate::FunctionEntry
                            | NodeTemplate::Return
                            | NodeTemplate::CallFunction
                    ) || original
                        .pin_index(**id)
                        .and_then(|index| original.pin(index))
                        .is_some_and(|old| old.data_type == pin.data_type)
                })
                .copied()
                .unwrap_or_else(|| SystemIdGenerator.generate()),
        );
    }
    let data = definition.graph(graph).unwrap();
    if data.connections.iter().any(|edge| {
        (edge.from_node == node && !ids.contains(&edge.from_pin))
            || (edge.to_node == node && !ids.contains(&edge.to_pin))
    }) && !matches!(
        next.template,
        NodeTemplate::FunctionEntry | NodeTemplate::Return | NodeTemplate::CallFunction
    ) {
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
    let minimum_height = next.template.default_size_array()[1].max(70. + rows as f32 * row_gap);
    next.validate().map_err(|e| failure(e.to_string()))?;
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
        .retain(|_, route| data.connections.contains(&route.connection));
    let appearance = data
        .presentation
        .nodes
        .entry(node)
        .or_insert_with(|| NodePresentation::for_node(&next, [0., 0.]));
    appearance.size[1] = appearance.size[1].max(minimum_height);
    *data.nodes.iter_mut().find(|n| n.id == node).unwrap() = next;
    Ok(())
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
    for (graph, node, property) in nodes {
        configure_node_in_candidate(&mut candidate, *graph, *node, property.clone(), specs)?;
    }
    candidate
        .validate(Default::default())
        .map_err(|e| failure(e.to_string()))?;
    *definition = candidate;
    Ok(())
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
    use crate::inspector_schema::{Field, InspectorContext, choices};
    let current = definition
        .graph(graph)
        .and_then(|g| g.nodes.iter().find(|n| n.id == node))
        .ok_or_else(|| failure("node missing"))?;
    if matches!(
        name,
        "blueprint.library_input" | "blueprint.library_parameter" | "blueprint.library_context"
    ) {
        let mut property = current.property.clone();
        if name == "blueprint.library_context" {
            crate::function_library::apply_context(definition, &mut property, value)?;
        } else {
            crate::function_library::apply_override(definition, &mut property, name, value)?;
        }
        definition
            .graphs
            .iter_mut()
            .find(|value| value.id == graph)
            .unwrap()
            .data
            .nodes
            .iter_mut()
            .find(|value| value.id == node)
            .unwrap()
            .property = property;
        return Ok(());
    }
    let editor = BlueprintEditor::from_graph_data(&GraphData {
        presentation: Default::default(),
        nodes: vec![current.clone()],
        connections: Vec::new(),
    })
    .map_err(|e| failure(e.to_string()))?;
    let field = typed_signature_field(name)?;
    let ctx = InspectorContext {
        document,
        graph: GraphTarget::Definition {
            definition: definition.id,
            graph,
        },
        definition: std::sync::Arc::new(definition.clone()),
        host_specs: specs.to_vec(),
        library_bindings: None,
    };
    if field != Field::CollectionCount
        && !choices(&editor.nodes[0], field, &ctx)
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
        configure_node(definition, graph, node, property, specs)
    } else {
        let mut candidate = definition.clone();
        candidate
            .graphs
            .iter_mut()
            .find(|g| g.id == graph)
            .unwrap()
            .data
            .nodes
            .iter_mut()
            .find(|n| n.id == node)
            .unwrap()
            .property = property;
        candidate
            .validate(Default::default())
            .map_err(|e| failure(e.to_string()))?;
        *definition = candidate;
        Ok(())
    }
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
fn typed_signature_field(
    name: &str,
) -> Result<crate::inspector_schema::Field, ProjectCommandError> {
    use crate::inspector_schema::Field;
    Ok(match name {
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
        _ => return Err(failure("unsupported typed node property")),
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
    use crate::inspector_schema::Field;
    // These are field effects of the author protocol. They are also used by
    // the owning reducer; they do not select fees by a node or library name.
    if signature_preserving_property(name) {
        return Ok(ProjectedSignatureProperty::BorrowedUnchanged(
            current.property,
        ));
    }
    if name == "blueprint.arguments" {
        let count = format_argument(value)?;
        if current.template != NodeTemplate::FormatText {
            return Err(failure("arguments require a Format Text node"));
        }
        return Ok(ProjectedSignatureProperty::FormatCount {
            property: current.property,
            arguments: count,
        });
    }
    let field = typed_signature_field(name)?;
    let last = || -> Result<&str, ProjectCommandError> {
        value
            .reference_path()
            .and_then(|path| path.rsplit('/').next())
            .ok_or_else(|| failure("typed author document reference required"))
    };
    if let NodeProperty::Collection(original) = current.property {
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
                if current.template != NodeTemplate::ArrayMake || !(0..=256).contains(&count) {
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
        match current.property {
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
        match (current.property, field) {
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

fn signature_preserving_property(name: &str) -> bool {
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
pub(crate) fn with_wire_signature_projection<T>(
    node: &serde_json::Value,
    name: &str,
    value: &serde_json::Value,
    fold: impl FnOnce(blueprint_definition::SignatureNodeView<'_>) -> Result<T, ProjectCommandError>,
) -> Result<Option<T>, ProjectCommandError> {
    raw_signature_projection::with_projection(node, name, value, fold)
}
