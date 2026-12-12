//! Collect default values in authored pin order before connected inputs are excluded.
use super::*;

pub(super) fn input_defaults(
    graph: &GraphDefinition,
    node: &NodeData,
    definition: &BlueprintDefinition,
    context: &crate::typed_compiler::ResolvedTypeContext<'_>,
    types: &blueprint::TypeTable,
    library_call: Option<&blueprint::CompiledLibraryCall>,
) -> Result<Vec<(String, Value)>, ProgramCompileError> {
    Ok(match (&node.template, &node.property) {
        (NodeTemplate::LibraryCall, NodeProperty::LibraryCall(property)) => {
            let call = library_call
                .ok_or_else(|| node_error(graph.id, node.id, "library binding unresolved"))?;
            let import = property
                .import
                .ok_or_else(|| node_error(graph.id, node.id, "library import unselected"))?;
            let mut defaults = Vec::new();
            for (id, field) in call.inputs() {
                let value = if let Some(value) = property.input_overrides.get(id) {
                    Some(
                        definition
                            .library_call_value_local(
                                import,
                                field.value_type,
                                &field.constraints,
                                value,
                            )
                            .map_err(|e| error(e.to_string()))?,
                    )
                } else {
                    None
                };
                if let Some(value) = value.as_ref().or(field.default.as_ref()) {
                    defaults.push((
                        id.to_string(),
                        call.project_input_default(types, id, value, Default::default())
                            .map_err(|e| error(e.to_string()))?,
                    ));
                }
            }
            defaults
        }
        (NodeTemplate::Branch, NodeProperty::Boolean(v)) => {
            vec![("condition".into(), Value::Bool(*v))]
        }
        (NodeTemplate::Delay, NodeProperty::Duration(v)) => {
            vec![("duration".into(), Value::Float(*v))]
        }
        (NodeTemplate::PrintString, NodeProperty::PrintString(v)) => vec![
            ("in".into(), Value::Str(v.text.clone())),
            ("print_to_screen".into(), Value::Bool(v.print_to_screen)),
            ("print_to_log".into(), Value::Bool(v.print_to_log)),
            ("text_color".into(), Value::Color(v.color.rgba())),
            ("duration".into(), Value::Float(v.duration)),
            ("key".into(), Value::Name(v.key.clone())),
        ],
        (NodeTemplate::FormatText, NodeProperty::Text(v)) => {
            std::iter::once(("format".into(), Value::Str(v.clone())))
                .chain(
                    (0..node.format_text_arguments)
                        .map(|i| (format!("arg{i}"), Value::Str(String::new()))),
                )
                .collect()
        }
        (NodeTemplate::Timeline, _) => vec![("new_time".into(), Value::Float(0.0))],
        (NodeTemplate::MathExpression, NodeProperty::Text(source)) => {
            let parsed = blueprint_definition::MathExpression::parse(source).map_err(error)?;
            parsed
                .inputs()
                .iter()
                .map(|input| {
                    let default_val = match input.data_type {
                        blueprint_definition::MathExprType::Number => Value::Float(0.0),
                        blueprint_definition::MathExprType::Boolean => Value::Bool(false),
                        blueprint_definition::MathExprType::Vector => {
                            Value::Vector([0.0, 0.0, 0.0])
                        }
                    };
                    (input.name.clone(), default_val)
                })
                .collect()
        }
        (NodeTemplate::Append, _) => vec![
            ("a".into(), Value::Str(String::new())),
            ("b".into(), Value::Str(String::new())),
        ],
        _ => {
            let mut defaults = Vec::new();
            for index in 0..node.pin_count() {
                let pin = node
                    .pin(index)
                    .ok_or_else(|| node_error(graph.id, node.id, "node pin index out of bounds"))?;
                if pin.direction == PinDirection::Input
                    && let Some(value) = node.template.flow_input_default(&pin.id)
                {
                    let value = crate::typed_compiler::compile_author_value_with_context(
                        definition,
                        context,
                        types,
                        &value,
                        pin.data_type,
                    )?;
                    defaults.push((pin.id.to_string(), value));
                }
            }
            defaults
        }
    })
}
