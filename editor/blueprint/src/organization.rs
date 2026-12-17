//! Pure presentation edits. Logic, Pin identity and connections remain authoritative.
use std::collections::{BTreeMap, BTreeSet};

use cell_id::{IdGeneratorExt, SystemIdGenerator};
use serde::{Deserialize, Serialize};

use crate::{
    CollapsedGroup, CommentBox, GraphData, GraphPresentation, NodeId, NodePresentation,
    PresentationId, WireRoute,
};

pub const ORGANIZATION_OPERATION: &str = "blueprint.organize";
pub const ORGANIZATION_ARGUMENT: &str = "blueprint.organization";
pub const MAX_ORGANIZATION_TEXT: usize = 1024;
pub const MAX_ROUTE_POINTS: usize = 256;
const MAX_ITEMS: usize = 4096;
const MAX_COORDINATE: f32 = 10_000_000.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Alignment {
    Left,
    Center,
    Right,
    Top,
    Middle,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrganizationAxis {
    Horizontal,
    Vertical,
}

/// IDs are allocated by the caller before dispatch, never while reducing/retrying.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum OrganizationOperation {
    AutoArrange {
        nodes: Vec<NodeId>,
        axis: OrganizationAxis,
        spacing: [f32; 2],
    },
    TranslateComment {
        id: PresentationId,
        delta: [f32; 2],
        move_members: bool,
    },
    Align {
        nodes: Vec<NodeId>,
        alignment: Alignment,
    },
    Distribute {
        nodes: Vec<NodeId>,
        axis: OrganizationAxis,
    },
    PutComment {
        comment: CommentBox,
    },
    RemoveComment {
        id: PresentationId,
    },
    Collapse {
        group: CollapsedGroup,
    },
    Expand {
        id: PresentationId,
    },
    SetGroupPin {
        group: PresentationId,
        pin: crate::GroupPin,
        exposed: bool,
    },
    PutRoute {
        route: WireRoute,
    },
    RemoveRoute {
        id: PresentationId,
    },
}

/// The paged Program layout producer handles these operations on graphs
/// without collapsed groups. The command rechecks the current graph.
pub fn is_layout_operation(operation: &OrganizationOperation) -> bool {
    layout_nodes(operation).is_some()
}

pub(crate) fn layout_nodes(operation: &OrganizationOperation) -> Option<&[NodeId]> {
    match operation {
        OrganizationOperation::AutoArrange { nodes, .. }
        | OrganizationOperation::Align { nodes, .. }
        | OrganizationOperation::Distribute { nodes, .. } => Some(nodes),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrganizationError(pub &'static str);
impl std::fmt::Display for OrganizationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for OrganizationError {}
type Result<T> = std::result::Result<T, OrganizationError>;
fn require(valid: bool, message: &'static str) -> Result<()> {
    if valid {
        Ok(())
    } else {
        Err(OrganizationError(message))
    }
}

/// Convenience for a newly confirmed intent. Do not call while replaying a Command.
pub fn new_presentation_id() -> PresentationId {
    SystemIdGenerator.generate()
}

impl OrganizationOperation {
    pub fn to_semantic_value(&self) -> Result<cell_semantics::SemanticValue> {
        serde_json::to_string(self)
            .map(cell_semantics::SemanticValue::Text)
            .map_err(|_| OrganizationError("organization operation cannot be encoded"))
    }
    pub fn from_semantic_value(value: &cell_semantics::SemanticValue) -> Result<Self> {
        let cell_semantics::SemanticValue::Text(text) = value else {
            return Err(OrganizationError(
                "blueprint.organization must be JSON text",
            ));
        };
        require(
            text.len() <= 1024 * 1024,
            "organization request budget exceeded",
        )?;
        serde_json::from_str(text).map_err(|_| OrganizationError("invalid organization operation"))
    }
}

fn point_valid(p: [f32; 2]) -> bool {
    p.iter().all(|v| v.is_finite() && v.abs() <= MAX_COORDINATE)
}
pub(crate) fn geometry_valid(position: [f32; 2], size: [f32; 2]) -> bool {
    point_valid(position)
        && size
            .iter()
            .all(|v| v.is_finite() && *v > 0. && *v <= MAX_COORDINATE)
        && point_valid([position[0] + size[0], position[1] + size[1]])
}
fn text_valid(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= MAX_ORGANIZATION_TEXT
}
fn members_valid(members: &[NodeId], nodes: &BTreeSet<NodeId>, nonempty: bool) -> bool {
    members.len() <= MAX_ITEMS
        && (!nonempty || !members.is_empty())
        && members.iter().all(|id| nodes.contains(id))
        && members.iter().copied().collect::<BTreeSet<_>>().len() == members.len()
}

/// Also useful at the owner codec/Command boundary. No editor or runtime state is read.
pub fn validate_organization(graph: &GraphData, presentation: &GraphPresentation) -> Result<()> {
    require(
        presentation.validate_group_pins(graph, 16384),
        "invalid collapsed interface Pin reference or budget",
    )?;
    require(
        graph.nodes.len() <= MAX_ITEMS && graph.connections.len() <= 16384,
        "graph budget exceeded",
    )?;
    require(
        presentation.comments.len() + presentation.groups.len() + presentation.routes.len()
            <= MAX_ITEMS,
        "organization item budget exceeded",
    )?;
    let nodes: BTreeSet<_> = graph.nodes.iter().map(|node| node.id).collect();
    require(
        nodes.len() == graph.nodes.len(),
        "duplicate real node identity",
    )?;
    require(
        presentation.nodes.len() <= nodes.len(),
        "node presentation exceeds the real graph",
    )?;
    for (id, node) in &presentation.nodes {
        require(
            nodes.contains(id) && geometry_valid(node.position, node.size),
            "invalid node presentation",
        )?;
    }
    let mut ids = BTreeSet::new();
    for (id, comment) in &presentation.comments {
        require(
            *id == comment.id && ids.insert(*id),
            "duplicate presentation identity",
        )?;
        require(
            text_valid(&comment.title)
                && geometry_valid(comment.position, comment.size)
                && comment
                    .color
                    .iter()
                    .all(|v| v.is_finite() && (0. ..=1.).contains(v))
                && members_valid(&comment.members, &nodes, false),
            "invalid comment",
        )?;
    }
    for (id, group) in &presentation.groups {
        require(
            *id == group.id && ids.insert(*id),
            "duplicate presentation identity",
        )?;
        require(
            text_valid(&group.title)
                && geometry_valid(group.position, group.size)
                && members_valid(&group.members, &nodes, true),
            "invalid collapsed group",
        )?;
        if let Some(parent) = group.parent {
            let ancestor = presentation
                .groups
                .get(&parent)
                .ok_or(OrganizationError("group parent missing"))?;
            require(
                group
                    .members
                    .iter()
                    .all(|node| ancestor.members.contains(node)),
                "child group exceeds parent",
            )?;
        }
        let mut seen = BTreeSet::new();
        let mut cursor = Some(*id);
        while let Some(next) = cursor {
            require(
                seen.len() < 64 && seen.insert(next),
                "group hierarchy cycle or depth budget exceeded",
            )?;
            cursor = presentation
                .groups
                .get(&next)
                .ok_or(OrganizationError("group parent missing"))?
                .parent;
        }
    }
    // Peers cannot hide the same real node twice. Ancestor overlap is required.
    let mut peer_nodes = BTreeSet::new();
    for group in presentation.groups.values() {
        for node in &group.members {
            require(
                peer_nodes.insert((group.parent, *node)),
                "overlapping sibling groups",
            )?;
        }
    }
    let mut edges = BTreeSet::new();
    for (id, route) in &presentation.routes {
        require(
            *id == route.id && ids.insert(*id),
            "duplicate presentation identity",
        )?;
        let edge = &route.connection;
        require(
            graph.connections.contains(edge)
                && edges.insert((edge.from_node, edge.from_pin, edge.to_node, edge.to_pin)),
            "route must reference one real connection",
        )?;
        require(
            route.points.len() <= MAX_ROUTE_POINTS
                && route.points.iter().all(|p| point_valid(*p))
                && route.name.as_ref().is_none_or(|name| text_valid(name)),
            "invalid route geometry or name",
        )?;
    }
    Ok(())
}

fn selected(
    presentation: &GraphPresentation,
    nodes: &[NodeId],
    minimum: usize,
) -> Result<Vec<(NodeId, NodePresentation)>> {
    require(
        nodes.len() >= minimum && nodes.len() <= MAX_ITEMS,
        "selection size is invalid",
    )?;
    require(
        nodes.iter().copied().collect::<BTreeSet<_>>().len() == nodes.len(),
        "duplicate selection member",
    )?;
    nodes
        .iter()
        .map(|id| {
            presentation
                .nodes
                .get(id)
                .cloned()
                .map(|node| (*id, node))
                .ok_or(OrganizationError("selection node missing"))
        })
        .collect()
}

/// Return a fully validated candidate. Failure cannot partially change the source.
pub fn reduce_organization(
    graph: &GraphData,
    operation: &OrganizationOperation,
) -> Result<GraphPresentation> {
    validate_organization(graph, &graph.presentation)?;
    let mut next = graph.presentation.clone();
    for node in &graph.nodes {
        next.nodes
            .entry(node.id)
            .or_insert_with(|| graph.node_presentation(node));
    }
    let next = reduce_presentation(next, graph.connections.iter(), operation)?;
    validate_organization(graph, &next)?;
    Ok(next)
}

/// The paged producer supplies only selected geometry and current edges for
/// layout. The full editor also uses this reducer for presentation metadata.
pub(crate) fn reduce_presentation<'a>(
    mut next: GraphPresentation,
    connections: impl Iterator<Item = &'a crate::ConnectionData>,
    operation: &OrganizationOperation,
) -> Result<GraphPresentation> {
    match operation {
        OrganizationOperation::AutoArrange {
            nodes,
            axis,
            spacing,
        } => {
            let original_nodes = next.nodes.clone();
            require(
                spacing
                    .iter()
                    .all(|v| v.is_finite() && (16. ..=4096.).contains(v)),
                "invalid layout spacing",
            )?;
            let nodes = if nodes.is_empty() {
                next.nodes.keys().copied().collect::<Vec<_>>()
            } else {
                nodes.clone()
            };
            let chosen = selected(&next, &nodes, 1)?;
            let ids: BTreeSet<_> = nodes.iter().copied().collect();
            let edges: BTreeSet<_> = connections
                .filter(|edge| ids.contains(&edge.from_node) && ids.contains(&edge.to_node))
                .map(|edge| (edge.from_node, edge.to_node))
                .collect();
            let mut incoming: BTreeMap<_, usize> = nodes.iter().map(|id| (*id, 0)).collect();
            let mut outgoing: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
            for (from, to) in edges {
                *incoming.get_mut(&to).unwrap() += 1;
                outgoing.entry(from).or_default().push(to);
            }
            let mut ready: BTreeSet<_> = incoming
                .iter()
                .filter(|(_, count)| **count == 0)
                .map(|(id, _)| *id)
                .collect();
            let mut layer: BTreeMap<NodeId, usize> = nodes.iter().map(|id| (*id, 0)).collect();
            let mut visited = BTreeSet::new();
            while let Some(id) = ready.pop_first() {
                visited.insert(id);
                for to in outgoing.get(&id).into_iter().flatten() {
                    let rank = layer[&id] + 1;
                    let target = layer.get_mut(to).unwrap();
                    *target = (*target).max(rank);
                    let count = incoming.get_mut(to).unwrap();
                    *count -= 1;
                    if *count == 0 {
                        ready.insert(*to);
                    }
                }
            }
            // Cycles are legal author drafts; keep them in one deterministic trailing column.
            let last =
                layer.values().copied().max().unwrap_or(0) + usize::from(!visited.is_empty());
            for id in nodes.iter().filter(|id| !visited.contains(id)) {
                layer.insert(*id, last);
            }
            let primary = usize::from(*axis == OrganizationAxis::Vertical);
            let cross = 1 - primary;
            let anchor = [
                chosen
                    .iter()
                    .map(|(_, n)| n.position[0])
                    .fold(f32::INFINITY, f32::min),
                chosen
                    .iter()
                    .map(|(_, n)| n.position[1])
                    .fold(f32::INFINITY, f32::min),
            ];
            let mut columns: BTreeMap<usize, Vec<(NodeId, NodePresentation)>> = BTreeMap::new();
            for (id, n) in chosen {
                columns.entry(layer[&id]).or_default().push((id, n));
            }
            let mut cursor = anchor[primary];
            for column in columns.values_mut() {
                column.sort_by_key(|(id, _)| *id);
                let width = column
                    .iter()
                    .map(|(_, n)| n.size[primary])
                    .fold(0., f32::max);
                let mut offset = anchor[cross];
                for (id, node) in column {
                    node.position[primary] = cursor;
                    node.position[cross] = offset;
                    offset += node.size[cross] + spacing[cross];
                    next.nodes.insert(*id, node.clone());
                }
                cursor += width + spacing[primary];
            }
            for group in next.groups.values_mut() {
                if group.members.iter().all(|id| ids.contains(id)) {
                    let min = |map: &BTreeMap<NodeId, NodePresentation>, axis| {
                        group
                            .members
                            .iter()
                            .filter_map(|id| map.get(id))
                            .map(|n| n.position[axis])
                            .fold(f32::INFINITY, f32::min)
                    };
                    for axis in 0..2 {
                        group.position[axis] += min(&next.nodes, axis) - min(&original_nodes, axis);
                    }
                }
            }
        }
        OrganizationOperation::TranslateComment {
            id,
            delta,
            move_members,
        } => {
            require(point_valid(*delta), "invalid comment translation")?;
            let comment = next
                .comments
                .get_mut(id)
                .ok_or(OrganizationError("comment missing"))?;
            for (position, change) in comment.position.iter_mut().zip(delta.iter()) {
                *position += *change;
            }
            if *move_members {
                let members: BTreeSet<_> = comment.members.iter().copied().collect();
                for member in &members {
                    let node = next.nodes.get_mut(member).unwrap();
                    for (position, change) in node.position.iter_mut().zip(delta.iter()) {
                        *position += *change;
                    }
                }
                translate_complete_groups(&mut next, &members, *delta);
                // Route points are in canvas space. Membership is determined by
                // both endpoints, not by where a bend happens to lie.
                for route in next.routes.values_mut() {
                    let edge = &route.connection;
                    if members.contains(&edge.from_node) && members.contains(&edge.to_node) {
                        for point in &mut route.points {
                            point[0] += delta[0];
                            point[1] += delta[1];
                        }
                    }
                }
            }
        }
        OrganizationOperation::Align { nodes, alignment } => {
            let chosen = selected(&next, nodes, 2)?;
            let axis = usize::from(matches!(
                alignment,
                Alignment::Top | Alignment::Middle | Alignment::Bottom
            ));
            let min = chosen
                .iter()
                .map(|(_, n)| n.position[axis])
                .fold(f32::INFINITY, f32::min);
            let max = chosen
                .iter()
                .map(|(_, n)| n.position[axis] + n.size[axis])
                .fold(f32::NEG_INFINITY, f32::max);
            for (id, mut node) in chosen {
                node.position[axis] = match alignment {
                    Alignment::Left | Alignment::Top => min,
                    Alignment::Right | Alignment::Bottom => max - node.size[axis],
                    Alignment::Center | Alignment::Middle => (min + max - node.size[axis]) * 0.5,
                };
                next.nodes.insert(id, node);
            }
        }
        OrganizationOperation::Distribute { nodes, axis } => {
            let mut chosen = selected(&next, nodes, 3)?;
            let axis = usize::from(*axis == OrganizationAxis::Vertical);
            chosen.sort_by(|a, b| {
                a.1.position[axis]
                    .total_cmp(&b.1.position[axis])
                    .then(a.0.cmp(&b.0))
            });
            let start = chosen[0].1.position[axis];
            let last = &chosen[chosen.len() - 1].1;
            let end = last.position[axis] + last.size[axis];
            let extent: f32 = chosen.iter().map(|(_, n)| n.size[axis]).sum();
            let gap = (end - start - extent) / (chosen.len() - 1) as f32;
            require(
                gap >= 0.,
                "selection is too narrow for equal nonoverlapping gaps",
            )?;
            let mut cursor = start;
            let last_index = chosen.len() - 1;
            for (index, (id, mut node)) in chosen.into_iter().enumerate() {
                if index != last_index {
                    node.position[axis] = cursor;
                }
                cursor += node.size[axis] + gap;
                next.nodes.insert(id, node);
            }
        }
        OrganizationOperation::PutComment { comment } => {
            next.comments.insert(comment.id, comment.clone());
        }
        OrganizationOperation::RemoveComment { id } => {
            require(next.comments.remove(id).is_some(), "comment missing")?;
        }
        OrganizationOperation::Collapse { group } => {
            // Encapsulate complete peers; partial peer overlap is rejected by validation.
            for child in next.groups.values_mut() {
                if child.id != group.id
                    && child.parent == group.parent
                    && child.members.iter().all(|id| group.members.contains(id))
                {
                    child.parent = Some(group.id);
                }
            }
            next.groups.insert(group.id, group.clone());
        }
        OrganizationOperation::Expand { id } => {
            let removed = next
                .groups
                .remove(id)
                .ok_or(OrganizationError("collapsed group missing"))?;
            next.group_pins.remove(id);
            for child in next
                .groups
                .values_mut()
                .filter(|child| child.parent == Some(*id))
            {
                child.parent = removed.parent;
            }
        }
        OrganizationOperation::SetGroupPin {
            group,
            pin,
            exposed,
        } => {
            require(next.groups.contains_key(group), "collapsed group missing")?;
            if *exposed {
                let pins = next.group_pins.entry(*group).or_default();
                if !pins.contains(pin) {
                    pins.push(*pin);
                }
            } else if let Some(pins) = next.group_pins.get_mut(group) {
                pins.retain(|value| value != pin);
                if pins.is_empty() {
                    next.group_pins.remove(group);
                }
            }
        }
        OrganizationOperation::PutRoute { route } => {
            next.routes.insert(route.id, route.clone());
        }
        OrganizationOperation::RemoveRoute { id } => {
            require(next.routes.remove(id).is_some(), "route missing")?;
        }
    }
    Ok(next)
}

fn translate_complete_groups(
    presentation: &mut GraphPresentation,
    members: &BTreeSet<NodeId>,
    delta: [f32; 2],
) {
    for group in presentation
        .groups
        .values_mut()
        .filter(|g| g.members.iter().all(|id| members.contains(id)))
    {
        for (position, change) in group.position.iter_mut().zip(delta.iter()) {
            *position += *change;
        }
    }
}

/// Shared MoveMany implementation: a whole-group translation also moves its card.
/// The caller owns the one Project Command/Transaction and complete semantic Diff.
pub(crate) fn moved_group_position(
    group: &CollapsedGroup,
    deltas: &BTreeMap<NodeId, [f32; 2]>,
) -> [f32; 2] {
    let Some(delta) = group.members.first().and_then(|id| deltas.get(id)).copied() else {
        return group.position;
    };
    if group.members.iter().all(|id| {
        deltas
            .get(id)
            .is_some_and(|d| (d[0] - delta[0]).abs() <= 0.01 && (d[1] - delta[1]).abs() <= 0.01)
    }) {
        [group.position[0] + delta[0], group.position[1] + delta[1]]
    } else {
        group.position
    }
}
pub(crate) fn moved_group_valid(group: &CollapsedGroup, new_position: [f32; 2]) -> bool {
    text_valid(&group.title) && geometry_valid(new_position, group.size)
}
pub fn apply_member_move(
    editor: &mut crate::BlueprintEditor,
    positions: &[(NodeId, math::Vec2)],
) -> std::result::Result<(), String> {
    let mut graph = editor
        .to_graph_data()
        .map_err(|error| format!("invalid author graph: {error:?}"))?;
    let mut deltas = BTreeMap::new();
    for (id, position) in positions {
        require(
            point_valid([position.x, position.y]) && !deltas.contains_key(id),
            "invalid member move",
        )
        .map_err(|e| e.to_string())?;
        let mut appearance = match graph.presentation.nodes.get(id) {
            Some(appearance) => appearance.clone(),
            None => {
                let node = graph
                    .nodes
                    .iter()
                    .find(|node| node.id == *id)
                    .ok_or("move member missing")?;
                graph.node_presentation(node)
            }
        };
        deltas.insert(
            *id,
            [
                position.x - appearance.position[0],
                position.y - appearance.position[1],
            ],
        );
        let next_position = [position.x, position.y];
        if appearance.position.map(f32::to_bits) != next_position.map(f32::to_bits) {
            appearance.position = next_position;
            graph.presentation.nodes.insert(*id, appearance);
        }
    }
    for group in graph.presentation.groups.values_mut() {
        group.position = moved_group_position(group, &deltas);
    }
    validate_organization(&graph, &graph.presentation).map_err(|error| error.to_string())?;
    install_presentation(editor, graph.presentation);
    Ok(())
}

fn install_presentation(editor: &mut crate::BlueprintEditor, next: GraphPresentation) {
    for node in &mut editor.nodes {
        if let Some(presentation) = next.nodes.get(&node.id) {
            node.position = math::Vec2::new(presentation.position[0], presentation.position[1]);
            node.size = math::Vec2::new(presentation.size[0], presentation.size[1]);
        }
    }
    editor.presentation = next;
}

/// Owner reducer wrapper. GUI must queue an intent instead of calling this on its projection.
pub fn apply_organization(
    editor: &mut crate::BlueprintEditor,
    operation: &OrganizationOperation,
) -> std::result::Result<(), String> {
    let graph = editor
        .to_graph_data()
        .map_err(|error| format!("invalid author graph: {error:?}"))?;
    let next = reduce_organization(&graph, operation).map_err(|error| error.to_string())?;
    // Everything has been checked before either presentation or projected geometry changes.
    install_presentation(editor, next);
    Ok(())
}

#[cfg(test)]
#[path = "organization_tests.rs"]
mod tests;
