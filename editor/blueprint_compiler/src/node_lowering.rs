//! Ordinary author node semantics, independent of canvas/editor state.
use blueprint::{NodeKind as RuntimeNodeKind, Value};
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
        NodeTemplate::PrintString => match &node.property {
            NodeProperty::PrintString(settings)
                if blueprint::execution::checked_duration(settings.duration).is_ok() =>
            {
                RuntimeNodeKind::PrintString
            }
            _ => return Err(CompileError::InvalidProperty(node.id)),
        },
        NodeTemplate::FormatText => RuntimeNodeKind::FormatText {
            arguments: node.format_text_arguments,
        },
        NodeTemplate::Append => RuntimeNodeKind::Append,
        _ => return Err(CompileError::InvalidProperty(node.id)),
    };

    Ok(runtime_kind)
}
