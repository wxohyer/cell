//! Serializable author presentation. References logical identities; never owns execution.
use crate::{
    ConnectionData, DefinitionError, DefinitionLimits, GraphData, NodeData, NodeId, PresentationId,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodePresentation {
    pub position: [f32; 2],
    pub size: [f32; 2],
}
impl NodePresentation {
    pub fn for_node(node: &NodeData, position: [f32; 2]) -> Self {
        let mut size = node.template.default_size_array();
        if !node.dynamic_pins.is_empty() {
            let inputs = node
                .dynamic_pins
                .iter()
                .filter(|p| p.direction == crate::PinDirection::Input)
                .count();
            size[1] = size[1].max(70. + inputs.max(node.dynamic_pins.len() - inputs) as f32 * 26.);
        }
        if node.template == crate::NodeTemplate::FormatText {
            size[1] += node.format_text_arguments.saturating_sub(1) as f32 * 28.;
        }
        Self { position, size }
    }
    pub fn validate(&self) -> bool {
        self.position
            .into_iter()
            .chain(self.size)
            .all(|v| v.is_finite() && v.abs() <= 10_000_000.)
            && self.size.iter().all(|v| *v > 0.)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommentBox {
    pub id: PresentationId,
    pub title: String,
    pub position: [f32; 2],
    pub size: [f32; 2],
    pub color: [f32; 4],
    pub members: Vec<NodeId>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollapsedGroup {
    pub id: PresentationId,
    pub title: String,
    pub members: Vec<NodeId>,
    pub parent: Option<PresentationId>,
    pub position: [f32; 2],
    pub size: [f32; 2],
}
/// A collapsed interface exposes an existing logical Pin, not a second connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupPin {
    pub node: NodeId,
    pub pin: crate::BlueprintPinId,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireRoute {
    pub id: PresentationId,
    pub connection: ConnectionData,
    pub points: Vec<[f32; 2]>,
    pub name: Option<String>,
}
impl WireRoute {
    /// The same bounded geometry rule used by the owning graph validator.
    pub fn validate_geometry(&self) -> bool {
        self.points.len() <= 256
            && self
                .points
                .iter()
                .flatten()
                .all(|v| v.is_finite() && v.abs() <= 10_000_000.)
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphPresentation {
    #[serde(default, deserialize_with = "crate::data::deserialize_unique_map")]
    pub nodes: BTreeMap<NodeId, NodePresentation>,
    #[serde(default, deserialize_with = "crate::data::deserialize_unique_map")]
    pub comments: BTreeMap<PresentationId, CommentBox>,
    #[serde(default, deserialize_with = "crate::data::deserialize_unique_map")]
    pub groups: BTreeMap<PresentationId, CollapsedGroup>,
    #[serde(default, deserialize_with = "crate::data::deserialize_unique_map")]
    pub group_pins: BTreeMap<PresentationId, Vec<GroupPin>>,
    #[serde(default, deserialize_with = "crate::data::deserialize_unique_map")]
    pub routes: BTreeMap<PresentationId, WireRoute>,
}
impl GraphPresentation {
    /// Explicitly exposed Pins must retain complete membership and Pin identity.
    pub fn validate_group_pins(&self, graph: &GraphData, budget: usize) -> bool {
        let mut total = 0usize;
        for (id, pins) in &self.group_pins {
            total = total.saturating_add(pins.len());
            let Some(group) = self.groups.get(id) else {
                return false;
            };
            let mut seen = BTreeSet::new();
            if total > budget
                || pins.iter().any(|pin| {
                    !seen.insert(*pin)
                        || !group.members.contains(&pin.node)
                        || !graph
                            .nodes
                            .iter()
                            .any(|node| node.id == pin.node && node.pin_index(pin.pin).is_some())
                })
            {
                return false;
            }
        }
        true
    }
    pub fn validate(
        &self,
        graph: &GraphData,
        limits: DefinitionLimits,
    ) -> Result<(), DefinitionError> {
        let invalid = || DefinitionError::InvalidDeclaration("invalid graph presentation".into());
        if !self.validate_group_pins(graph, limits.connections) {
            return Err(invalid());
        }
        if self.nodes.len() > limits.nodes
            || self.comments.len() > limits.nodes
            || self.groups.len() > limits.nodes
            || self.routes.len() > limits.connections
        {
            return Err(DefinitionError::Budget);
        }
        let nodes = graph.nodes.iter().map(|n| n.id).collect::<BTreeSet<_>>();
        let members_valid = |members: &[NodeId]| {
            members.len() <= limits.nodes
                && members.iter().all(|id| nodes.contains(id))
                && members.iter().collect::<BTreeSet<_>>().len() == members.len()
        };
        if self
            .nodes
            .iter()
            .any(|(id, p)| !nodes.contains(id) || !p.validate())
        {
            return Err(invalid());
        }
        let mut identities = BTreeSet::new();
        let mut bytes = 0usize;
        for (id, comment) in &self.comments {
            bytes = bytes.saturating_add(comment.title.len());
            if *id != comment.id
                || !identities.insert(*id)
                || !members_valid(&comment.members)
                || !(NodePresentation {
                    position: comment.position,
                    size: comment.size,
                })
                .validate()
                || comment
                    .color
                    .iter()
                    .any(|v| !v.is_finite() || !(0. ..=1.).contains(v))
            {
                return Err(invalid());
            }
        }
        for (id, group) in &self.groups {
            bytes = bytes.saturating_add(group.title.len());
            if *id != group.id
                || !identities.insert(*id)
                || !members_valid(&group.members)
                || group.members.is_empty()
                || !(NodePresentation {
                    position: group.position,
                    size: group.size,
                })
                .validate()
            {
                return Err(invalid());
            }
            let mut seen = BTreeSet::from([*id]);
            let mut parent = group.parent;
            while let Some(parent_id) = parent {
                if !seen.insert(parent_id) {
                    return Err(invalid());
                }
                let owner = self.groups.get(&parent_id).ok_or_else(invalid)?;
                if !group.members.iter().all(|n| owner.members.contains(n)) {
                    return Err(invalid());
                }
                parent = owner.parent;
            }
        }
        let groups = self.groups.values().collect::<Vec<_>>();
        for (index, left) in groups.iter().enumerate() {
            for right in &groups[index + 1..] {
                let overlap = left.members.iter().any(|n| right.members.contains(n));
                let ancestor = |child: &CollapsedGroup, wanted: PresentationId| {
                    let mut parent = child.parent;
                    while let Some(id) = parent {
                        if id == wanted {
                            return true;
                        }
                        parent = self.groups.get(&id).and_then(|group| group.parent);
                    }
                    false
                };
                if overlap && !ancestor(left, right.id) && !ancestor(right, left.id) {
                    return Err(invalid());
                }
            }
        }
        let mut routed = BTreeSet::new();
        let mut total_points = 0usize;
        for (id, route) in &self.routes {
            bytes = bytes.saturating_add(route.name.as_ref().map_or(0, String::len));
            total_points = total_points.saturating_add(route.points.len());
            let edge = &route.connection;
            if *id != route.id
                || !identities.insert(*id)
                || !graph.connections.contains(edge)
                || !routed.insert((edge.from_node, edge.from_pin, edge.to_node, edge.to_pin))
                || !route.validate_geometry()
                || total_points > limits.connections.saturating_mul(4)
            {
                return Err(invalid());
            }
        }
        if bytes > limits.text_bytes {
            return Err(DefinitionError::Budget);
        }
        Ok(())
    }
    pub fn retain_graph(&mut self, nodes: &[NodeData], connections: &[ConnectionData]) {
        let ids = nodes.iter().map(|n| n.id).collect::<BTreeSet<_>>();
        self.nodes.retain(|id, _| ids.contains(id));
        self.comments
            .values_mut()
            .for_each(|c| c.members.retain(|id| ids.contains(id)));
        self.groups
            .values_mut()
            .for_each(|g| g.members.retain(|id| ids.contains(id)));
        self.groups.retain(|_, g| !g.members.is_empty());
        let groups = self.groups.keys().copied().collect::<BTreeSet<_>>();
        self.groups.values_mut().for_each(|g| {
            if g.parent.is_some_and(|id| !groups.contains(&id)) {
                g.parent = None;
            }
        });
        self.group_pins.retain(|id, pins| {
            let Some(group) = self.groups.get(id) else {
                return false;
            };
            pins.retain(|pin| {
                group.members.contains(&pin.node)
                    && nodes
                        .iter()
                        .any(|node| node.id == pin.node && node.pin_index(pin.pin).is_some())
            });
            !pins.is_empty()
        });
        self.routes
            .retain(|_, r| connections.contains(&r.connection));
    }
}
