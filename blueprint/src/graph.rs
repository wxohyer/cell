use std::collections::HashMap;

use crate::value::Value;

pub type NodeId = String;

/// Simplified node types used in the MVP blueprint interpreter.
#[derive(Clone, Debug, PartialEq)]
pub enum NodeKind {
    Input { name: String },
    Const { value: Value },
    Add,
    Mul,
    Output { name: String },
}

/// Node definition stored in a graph.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: NodeId,
    pub label: Option<String>,
    pub kind: NodeKind,
    pub inputs: HashMap<String, (NodeId, String)>,
    pub outputs: Vec<String>,
}

impl Node {
    pub fn new(id: impl Into<String>, kind: NodeKind) -> Self {
        let outputs = match &kind {
            NodeKind::Output { .. } => vec![],
            NodeKind::Input { .. } => vec!["out".into()],
            NodeKind::Const { .. } => vec!["out".into()],
            NodeKind::Add => vec!["sum".into()],
            NodeKind::Mul => vec!["prod".into()],
        };
        Self {
            id: id.into(),
            label: None,
            kind,
            inputs: HashMap::new(),
            outputs,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Graph {
    pub nodes: HashMap<NodeId, Node>,
}

impl Graph {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_node(&mut self, node: Node) {
        self.nodes.insert(node.id.clone(), node);
    }

    pub fn connect(&mut self, from_node: &str, from_pin: &str, to_node: &str, to_pin: &str) {
        if let Some(n) = self.nodes.get_mut(to_node) {
            n.inputs
                .insert(to_pin.into(), (from_node.into(), from_pin.into()));
        }
    }
}
