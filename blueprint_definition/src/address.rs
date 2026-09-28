use crate::{BlueprintPinId, DefinitionId, GraphId, NodeId};
use serde::{Deserialize, Serialize};

/// LegacyMain is an explicit schema-2 compatibility target, never a new graph alias.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
pub enum GraphTarget {
    LegacyMain,
    Definition {
        definition: DefinitionId,
        graph: GraphId,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
pub struct GraphAddress<P, A> {
    pub project: P,
    pub owner: A,
    pub target: GraphTarget,
}

impl GraphTarget {
    pub fn graph_path(self) -> String {
        match self {
            Self::LegacyMain => "graph/main".into(),
            Self::Definition { definition, graph } => {
                format!("behavior/{definition}/graphs/{graph}")
            }
        }
    }
    pub fn node_path(self, node: NodeId) -> String {
        let segment = if self == Self::LegacyMain {
            "node"
        } else {
            "nodes"
        };
        format!("{}/{segment}/{node}", self.graph_path())
    }
    pub fn pin_path(self, node: NodeId, pin: BlueprintPinId) -> String {
        format!("{}/pin/{pin}", self.node_path(node))
    }
    pub fn parse_graph_path(path: &str) -> Option<Self> {
        let result = match path.split('/').collect::<Vec<_>>().as_slice() {
            ["graph", "main"] => Self::LegacyMain,
            ["behavior", definition, "graphs", graph] => Self::Definition {
                definition: definition.parse().ok()?,
                graph: graph.parse().ok()?,
            },
            _ => return None,
        };
        (result.graph_path() == path).then_some(result)
    }
    pub fn parse_node_path(path: &str) -> Option<(Self, NodeId)> {
        let (prefix, id) = path.rsplit_once('/')?;
        let node = id.parse().ok()?;
        let (graph, segment) = prefix.rsplit_once('/')?;
        let target = Self::parse_graph_path(graph)?;
        let expected = if target == Self::LegacyMain {
            "node"
        } else {
            "nodes"
        };
        (segment == expected && target.node_path(node) == path).then_some((target, node))
    }
    pub fn parse_pin_path(path: &str) -> Option<(Self, NodeId, BlueprintPinId)> {
        let (prefix, id) = path.rsplit_once('/')?;
        let pin = id.parse().ok()?;
        let node_path = prefix.strip_suffix("/pin")?;
        let (target, node) = Self::parse_node_path(node_path)?;
        (target.pin_path(node, pin) == path).then_some((target, node, pin))
    }
}
