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
            let rows = inputs.max(node.dynamic_pins.len() - inputs) as f32;
            // Formula nodes reserve a separate area for typesetting and inline editing.
            let height = match node.template {
                crate::NodeTemplate::MathExpression => 132. + rows * 24.,
                _ => 70. + rows * 26.,
            };
            size[1] = size[1].max(height);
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
    #[serde(deserialize_with = "crate::data::deserialize_unique_map")]
    pub nodes: BTreeMap<NodeId, NodePresentation>,
    #[serde(deserialize_with = "crate::data::deserialize_unique_map")]
    pub comments: BTreeMap<PresentationId, CommentBox>,
    #[serde(deserialize_with = "crate::data::deserialize_unique_map")]
    pub groups: BTreeMap<PresentationId, CollapsedGroup>,
    #[serde(deserialize_with = "crate::data::deserialize_unique_map")]
    pub group_pins: BTreeMap<PresentationId, Vec<GroupPin>>,
    #[serde(deserialize_with = "crate::data::deserialize_unique_map")]
    pub routes: BTreeMap<PresentationId, WireRoute>,
}
impl GraphPresentation {
    /// The same borrowed row rule serves full author validation and a prepared
    /// local structural candidate. Callers own source identity and visit budgets.
    pub fn validate_comment_row(
        id: PresentationId,
        comment: &CommentBox,
        limits: DefinitionLimits,
        node_exists: impl Fn(NodeId) -> bool,
    ) -> bool {
        id == comment.id
            && comment.members.len() <= limits.nodes
            && comment.members.iter().all(|id| node_exists(*id))
            && comment.members.iter().collect::<BTreeSet<_>>().len() == comment.members.len()
            && (NodePresentation {
                position: comment.position,
                size: comment.size,
            })
            .validate()
            && comment
                .color
                .iter()
                .all(|v| v.is_finite() && (0. ..=1.).contains(v))
    }
    pub fn validate_group_row<'a>(
        id: PresentationId,
        group: &CollapsedGroup,
        limits: DefinitionLimits,
        node_exists: impl Fn(NodeId) -> bool,
        group_lookup: impl Fn(PresentationId) -> Option<&'a CollapsedGroup>,
    ) -> bool {
        if id != group.id
            || group.members.is_empty()
            || group.members.len() > limits.nodes
            || !group.members.iter().all(|id| node_exists(*id))
            || group.members.iter().collect::<BTreeSet<_>>().len() != group.members.len()
            || !(NodePresentation {
                position: group.position,
                size: group.size,
            })
            .validate()
        {
            return false;
        }
        let mut seen = BTreeSet::from([id]);
        let mut parent = group.parent;
        while let Some(id) = parent {
            if !seen.insert(id) || seen.len() > limits.nodes {
                return false;
            }
            let Some(owner) = group_lookup(id) else {
                return false;
            };
            if !group.members.iter().all(|id| owner.members.contains(id)) {
                return false;
            }
            parent = owner.parent;
        }
        true
    }
    pub fn validate_group_pin_row(
        pins: &[GroupPin],
        group: Option<&CollapsedGroup>,
        budget: usize,
        pin_exists: impl Fn(NodeId, crate::BlueprintPinId) -> bool,
    ) -> bool {
        let Some(group) = group else {
            return false;
        };
        let mut seen = BTreeSet::new();
        pins.len() <= budget
            && pins.iter().all(|p| {
                seen.insert(*p) && group.members.contains(&p.node) && pin_exists(p.node, p.pin)
            })
    }
    pub fn groups_overlap_compatible<'a>(
        left_id: PresentationId,
        left: &CollapsedGroup,
        right_id: PresentationId,
        right: &CollapsedGroup,
        limit: usize,
        lookup: impl Fn(PresentationId) -> Option<&'a CollapsedGroup>,
    ) -> bool {
        if left_id == right_id || !left.members.iter().any(|id| right.members.contains(id)) {
            return true;
        }
        let ancestor = |child: &CollapsedGroup, wanted: PresentationId| {
            let mut parent = child.parent;
            let mut depth = 0;
            while let Some(id) = parent {
                if id == wanted {
                    return true;
                }
                depth += 1;
                if depth > limit {
                    return false;
                }
                let Some(group) = lookup(id) else {
                    return false;
                };
                parent = group.parent;
            }
            false
        };
        ancestor(left, right_id) || ancestor(right, left_id)
    }
    /// Explicitly exposed Pins must retain complete membership and Pin identity.
    pub fn validate_group_pins(&self, graph: &GraphData, budget: usize) -> bool {
        let mut total = 0usize;
        for (id, pins) in &self.group_pins {
            total = total.saturating_add(pins.len());
            if total > budget
                || !Self::validate_group_pin_row(pins, self.groups.get(id), budget, |id, pin| {
                    graph
                        .nodes
                        .iter()
                        .any(|node| node.id == id && node.pin_index(pin).is_some())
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
            if !identities.insert(*id)
                || !Self::validate_comment_row(*id, comment, limits, |id| nodes.contains(&id))
            {
                return Err(invalid());
            }
        }
        for (id, group) in &self.groups {
            bytes = bytes.saturating_add(group.title.len());
            if !identities.insert(*id)
                || !Self::validate_group_row(
                    *id,
                    group,
                    limits,
                    |id| nodes.contains(&id),
                    |id| self.groups.get(&id),
                )
            {
                return Err(invalid());
            }
        }
        let groups = self.groups.values().collect::<Vec<_>>();
        for (index, left) in groups.iter().enumerate() {
            for right in &groups[index + 1..] {
                if !Self::groups_overlap_compatible(
                    left.id,
                    left,
                    right.id,
                    right,
                    limits.nodes,
                    |id| self.groups.get(&id),
                ) {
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
