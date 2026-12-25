//! Ordinary author node semantics, independent of canvas/editor state.
use blueprint::{FlowControl, NodeKind as RuntimeNodeKind, Value};
use blueprint_definition::{NodeData, NodeId, NodeProperty, NodeTemplate};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CompileError {
    NoExecutableNode,
    MultipleBeginPlay,
    InvalidProperty(NodeId),
    InvalidConnection(String),
    InvalidControlFlow(String),
}

pub fn runtime_kind_for_node(node: &NodeData) -> Result<RuntimeNodeKind, CompileError> {
    let runtime_kind = match node.template {
        NodeTemplate::BeginPlay | NodeTemplate::FunctionEntry => RuntimeNodeKind::BeginPlay,
        NodeTemplate::Branch => RuntimeNodeKind::Branch,
        NodeTemplate::SwitchOnInt
        | NodeTemplate::SwitchOnString
        | NodeTemplate::Sequence
        | NodeTemplate::MultiGate => {
            let NodeProperty::FlowOutputs(layout) = &node.property else {
                return Err(CompileError::InvalidProperty(node.id));
            };
            let roles = || {
                layout
                    .outputs
                    .iter()
                    .map(|pin| pin.role(node.template))
                    .collect()
            };
            RuntimeNodeKind::FlowControl(match node.template {
                NodeTemplate::SwitchOnInt => FlowControl::SwitchOnInt {
                    start_index: layout.start_index,
                    has_default: layout.has_default,
                    cases: roles(),
                },
                NodeTemplate::SwitchOnString => FlowControl::SwitchOnString {
                    has_default: layout.has_default,
                    case_sensitive: layout.case_sensitive,
                    cases: layout
                        .outputs
                        .iter()
                        .map(|pin| (pin.role(node.template), pin.label.clone()))
                        .collect(),
                },
                NodeTemplate::Sequence => FlowControl::Sequence { outputs: roles() },
                NodeTemplate::MultiGate => FlowControl::MultiGate { outputs: roles() },
                _ => unreachable!(),
            })
        }
        NodeTemplate::DoN => RuntimeNodeKind::FlowControl(FlowControl::DoN),
        NodeTemplate::DoOnce => RuntimeNodeKind::FlowControl(FlowControl::DoOnce),
        NodeTemplate::FlipFlop => RuntimeNodeKind::FlowControl(FlowControl::FlipFlop),
        NodeTemplate::ForLoop => RuntimeNodeKind::FlowControl(FlowControl::ForLoop),
        NodeTemplate::ForLoopWithBreak => {
            RuntimeNodeKind::FlowControl(FlowControl::ForLoopWithBreak)
        }
        NodeTemplate::Gate => RuntimeNodeKind::FlowControl(FlowControl::Gate),
        NodeTemplate::WhileLoop => RuntimeNodeKind::FlowControl(FlowControl::WhileLoop),
        NodeTemplate::Delay => RuntimeNodeKind::Delay,
        NodeTemplate::Float => match node.property {
            NodeProperty::Float(value) => RuntimeNodeKind::Const {
                value: Value::Float(value),
            },
            _ => return Err(CompileError::InvalidProperty(node.id)),
        },
        NodeTemplate::Integer => match node.property {
            NodeProperty::Integer(value) => RuntimeNodeKind::Const {
                value: Value::Int(value),
            },
            _ => return Err(CompileError::InvalidProperty(node.id)),
        },
        NodeTemplate::Boolean => match node.property {
            NodeProperty::Boolean(value) => RuntimeNodeKind::Const {
                value: Value::Bool(value),
            },
            _ => return Err(CompileError::InvalidProperty(node.id)),
        },
        NodeTemplate::String => match &node.property {
            NodeProperty::Text(value) => RuntimeNodeKind::Const {
                value: Value::Str(value.clone()),
            },
            _ => return Err(CompileError::InvalidProperty(node.id)),
        },
        NodeTemplate::Text => match &node.property {
            NodeProperty::Text(value) => RuntimeNodeKind::Const {
                value: Value::Text(value.clone()),
            },
            _ => return Err(CompileError::InvalidProperty(node.id)),
        },
        NodeTemplate::Name => match &node.property {
            NodeProperty::Text(value) => RuntimeNodeKind::Const {
                value: Value::Name(value.clone()),
            },
            _ => return Err(CompileError::InvalidProperty(node.id)),
        },
        NodeTemplate::Color => match node.property {
            NodeProperty::Color(value) => RuntimeNodeKind::Const {
                value: Value::Color(value),
            },
            _ => return Err(CompileError::InvalidProperty(node.id)),
        },
        NodeTemplate::Vector => match node.property {
            NodeProperty::Vector(value) => RuntimeNodeKind::Const {
                value: Value::Vector(value),
            },
            _ => return Err(CompileError::InvalidProperty(node.id)),
        },
        NodeTemplate::Object => match &node.property {
            NodeProperty::Object(value) => RuntimeNodeKind::Const {
                value: Value::Object(value.clone()),
            },
            _ => return Err(CompileError::InvalidProperty(node.id)),
        },
        NodeTemplate::Add => RuntimeNodeKind::Add,
        NodeTemplate::Multiply => RuntimeNodeKind::Mul,
        NodeTemplate::And => RuntimeNodeKind::And,
        NodeTemplate::Or => RuntimeNodeKind::Or,
        NodeTemplate::NearlyEqual => RuntimeNodeKind::NearlyEqual,
        NodeTemplate::Clamp => RuntimeNodeKind::Clamp,
        NodeTemplate::Select => RuntimeNodeKind::Select,
        NodeTemplate::SelectInt => RuntimeNodeKind::SelectInt,
        NodeTemplate::PrintString => match &node.property {
            NodeProperty::PrintString(settings)
                if blueprint::checked_duration(settings.duration).is_ok() =>
            {
                RuntimeNodeKind::PrintString
            }
            _ => return Err(CompileError::InvalidProperty(node.id)),
        },
        NodeTemplate::FormatText => RuntimeNodeKind::FormatText {
            arguments: node.format_text_arguments,
        },
        NodeTemplate::Append => RuntimeNodeKind::Append,
        NodeTemplate::Timeline => match &node.property {
            NodeProperty::Text(value) => RuntimeNodeKind::Timeline(std::sync::Arc::new(
                blueprint_definition::TimelineDefinition::parse(value)
                    .map_err(|_| CompileError::InvalidProperty(node.id))?,
            )),
            _ => return Err(CompileError::InvalidProperty(node.id)),
        },
        NodeTemplate::MathExpression => match &node.property {
            NodeProperty::Text(value) => RuntimeNodeKind::MathExpression(std::sync::Arc::new(
                blueprint_definition::MathExpression::parse(value)
                    .map_err(|_| CompileError::InvalidProperty(node.id))?,
            )),
            _ => return Err(CompileError::InvalidProperty(node.id)),
        },
        _ => return Err(CompileError::InvalidProperty(node.id)),
    };

    Ok(runtime_kind)
}
