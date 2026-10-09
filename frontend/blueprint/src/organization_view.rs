//! Read-only organization projection shared by paint and hit geometry.
use crate::blueprint_paint::BlueprintPaint;
use blueprint_editor::{
    BlueprintConnection, BlueprintEditor, CollapsedGroup, ConnectionData, NodeId, PresentationId,
    WireRoute,
};
use math::{Rect, Vec2};

pub fn same_node_geometry(
    a: &blueprint_editor::BlueprintNode,
    b: &blueprint_editor::BlueprintNode,
) -> bool {
    a.id == b.id
        && a.template == b.template
        && a.position == b.position
        && a.size == b.size
        && a.format_text_arguments == b.format_text_arguments
        && a.dynamic_pins == b.dynamic_pins
}
pub fn same_node_paint(
    a: &blueprint_editor::BlueprintNode,
    b: &blueprint_editor::BlueprintNode,
) -> bool {
    same_node_geometry(a, b)
        && a.title == b.title
        && a.property == b.property
        && a.enabled == b.enabled
}
/// Author revisions and Arc replacement are not geometry invalidations.
pub fn same_geometry(a: &BlueprintEditor, b: &BlueprintEditor) -> bool {
    a.nodes.len() == b.nodes.len()
        && a.nodes
            .iter()
            .zip(&b.nodes)
            .all(|(a, b)| same_node_geometry(a, b))
        && a.connections == b.connections
        && a.presentation.groups.len() == b.presentation.groups.len()
        && a.presentation.groups.iter().all(|(id, a)| {
            b.presentation.groups.get(id).is_some_and(|b| {
                a.members == b.members
                    && a.parent == b.parent
                    && a.position == b.position
                    && a.size == b.size
            })
        })
        && a.presentation.routes.len() == b.presentation.routes.len()
        && a.presentation.routes.iter().all(|(id, a)| {
            b.presentation.routes.get(id).is_some_and(|b| {
                a.connection == b.connection
                    && a.points == b.points
                    && a.name.is_some() == b.name.is_some()
            })
        })
}

/// Resolve a presentation container to its existing logical NodeIDs. Empty,
/// duplicate or dangling members must never become an implicit whole-graph scope.
pub fn group_members(document: &BlueprintEditor, id: PresentationId) -> Option<Vec<NodeId>> {
    let group = document.presentation.groups.get(&id)?;
    if group.members.is_empty() || group.members.len() > document.nodes.len() {
        return None;
    }
    let members: std::collections::BTreeSet<_> = group.members.iter().copied().collect();
    if members.len() != group.members.len() || members.iter().any(|id| document.node(*id).is_none())
    {
        return None;
    }
    Some(group.members.clone())
}

pub fn extraction_nodes(
    document: &BlueprintEditor,
    scope: Option<PresentationId>,
    selected: &[NodeId],
    presentation: Option<PresentationId>,
) -> Option<Vec<NodeId>> {
    let nodes =
        if let Some(id) = presentation.filter(|id| document.presentation.groups.contains_key(id)) {
            let group = document.presentation.groups.get(&id)?;
            if group.parent != scope {
                return None;
            }
            group_members(document, id)?
        } else {
            selected.to_vec()
        };
    if nodes.is_empty() || nodes.iter().any(|id| document.node(*id).is_none()) {
        return None;
    }
    if let Some(scope) = scope {
        let allowed = group_members(document, scope)?;
        if nodes.iter().any(|id| !allowed.contains(id)) {
            return None;
        }
    }
    Some(nodes)
}

pub fn group_for_node(
    document: &BlueprintEditor,
    scope: Option<PresentationId>,
    node: NodeId,
) -> Option<&CollapsedGroup> {
    document
        .presentation
        .groups
        .values()
        .find(|group| group.parent == scope && group.members.contains(&node))
}
pub fn node_visible(
    document: &BlueprintEditor,
    scope: Option<PresentationId>,
    node: NodeId,
) -> bool {
    scope.is_none_or(|id| {
        document
            .presentation
            .groups
            .get(&id)
            .is_some_and(|g| g.members.contains(&node))
    }) && group_for_node(document, scope, node).is_none()
}
pub fn group_rect(group: &CollapsedGroup, origin: Vec2, scale: f32) -> Rect {
    let p = Vec2::new(group.position[0], group.position[1]);
    let size = Vec2::new(group.size[0], group.size[1]);
    Rect::from_min_max(origin + p * scale, origin + (p + size) * scale)
}
pub fn connection_data(
    document: &BlueprintEditor,
    edge: &BlueprintConnection,
) -> Option<ConnectionData> {
    Some(ConnectionData {
        from_node: edge.from_node,
        from_pin: document.node(edge.from_node)?.pin_id(edge.from_pin)?,
        to_node: edge.to_node,
        to_pin: document.node(edge.to_node)?.pin_id(edge.to_pin)?,
    })
}
pub fn route_for_edge<'a>(
    document: &'a BlueprintEditor,
    edge: &BlueprintConnection,
) -> Option<&'a WireRoute> {
    let connection = connection_data(document, edge)?;
    document
        .presentation
        .routes
        .values()
        .find(|route| route.connection == connection)
}
pub fn organization_active(document: &BlueprintEditor) -> bool {
    !document.presentation.groups.is_empty()
        || !document.presentation.routes.is_empty()
        || !document.presentation.comments.is_empty()
}

/// Group sockets are stable display projections of real boundary Pins, never new Pins.
pub fn wire_endpoints(
    document: &BlueprintEditor,
    scope: Option<PresentationId>,
    edge: &BlueprintConnection,
    start: Vec2,
    end: Vec2,
    origin: Vec2,
    scale: f32,
) -> Option<(Vec2, Vec2)> {
    wire_endpoints_with_positions(
        document,
        scope,
        edge,
        start,
        end,
        origin,
        scale,
        &std::collections::BTreeMap::new(),
    )
}
pub fn wire_endpoints_with_positions(
    document: &BlueprintEditor,
    scope: Option<PresentationId>,
    edge: &BlueprintConnection,
    start: Vec2,
    end: Vec2,
    origin: Vec2,
    scale: f32,
    positions: &std::collections::BTreeMap<PresentationId, [f32; 2]>,
) -> Option<(Vec2, Vec2)> {
    wire_endpoints_with_geometry(
        document,
        scope,
        edge,
        start,
        end,
        origin,
        scale,
        positions,
        &std::collections::BTreeMap::new(),
    )
}

/// View-only geometry overrides keep boundary sockets attached during a size Draft.
pub fn wire_endpoints_with_geometry(
    document: &BlueprintEditor,
    scope: Option<PresentationId>,
    edge: &BlueprintConnection,
    start: Vec2,
    end: Vec2,
    origin: Vec2,
    scale: f32,
    positions: &std::collections::BTreeMap<PresentationId, [f32; 2]>,
    sizes: &std::collections::BTreeMap<PresentationId, [f32; 2]>,
) -> Option<(Vec2, Vec2)> {
    if let Some(scope) = scope {
        let members = &document.presentation.groups.get(&scope)?.members;
        if !members.contains(&edge.from_node) || !members.contains(&edge.to_node) {
            return None;
        }
    }
    let from = group_for_node(document, scope, edge.from_node);
    let to = group_for_node(document, scope, edge.to_node);
    if from.is_some() && from.map(|g| g.id) == to.map(|g| g.id) {
        return None;
    }
    let socket = |group: &CollapsedGroup, output: bool, node: NodeId, pin: usize| {
        let position = positions.get(&group.id).copied().unwrap_or(group.position);
        let size = sizes.get(&group.id).copied().unwrap_or(group.size);
        let min = origin + Vec2::new(position[0], position[1]) * scale;
        let rect = Rect::from_min_max(min, min + Vec2::new(size[0], size[1]) * scale);
        let mut pins: Vec<_> = document
            .connections
            .iter()
            .filter_map(|connection| {
                let (inside, outside, p) = if output {
                    (
                        connection.from_node,
                        connection.to_node,
                        connection.from_pin,
                    )
                } else {
                    (connection.to_node, connection.from_node, connection.to_pin)
                };
                (group.members.contains(&inside) && !group.members.contains(&outside))
                    .then_some((inside, p))
            })
            .collect();
        pins.sort_unstable();
        pins.dedup();
        let index = pins
            .iter()
            .position(|target| *target == (node, pin))
            .unwrap_or(0);
        Vec2::new(
            if output { rect.max.x } else { rect.min.x },
            rect.min.y + rect.height() * (index + 1) as f32 / (pins.len() + 1) as f32,
        )
    };
    Some((
        from.map_or(start, |g| socket(g, true, edge.from_node, edge.from_pin)),
        to.map_or(end, |g| socket(g, false, edge.to_node, edge.to_pin)),
    ))
}

/// Ordinary wires use the existing curve; authored points use the same curved segments.
pub fn route_points(
    start: Vec2,
    end: Vec2,
    route: Option<&WireRoute>,
    origin: Vec2,
    scale: f32,
) -> Vec<Vec2> {
    let mut anchors = vec![start];
    if let Some(route) = route {
        anchors.extend(
            route
                .points
                .iter()
                .map(|p| origin + Vec2::new(p[0], p[1]) * scale),
        );
    }
    anchors.push(end);
    let mut result = Vec::new();
    for segment in anchors.windows(2) {
        let points = BlueprintPaint::wire_points_at_scale(segment[0], segment[1], scale);
        result.extend(points.into_iter().skip(usize::from(!result.is_empty())));
    }
    result
}
/// Named tunnels draw two labeled sockets; the real graph retains its direct edge.
pub fn wire_paths(
    start: Vec2,
    end: Vec2,
    route: Option<&WireRoute>,
    origin: Vec2,
    scale: f32,
) -> Vec<Vec<Vec2>> {
    if route.is_some_and(|route| route.name.is_some()) {
        let length = 54. * scale;
        vec![
            BlueprintPaint::wire_points_at_scale(start, start + Vec2::new(length, 0.), scale),
            BlueprintPaint::wire_points_at_scale(end - Vec2::new(length, 0.), end, scale),
        ]
    } else {
        vec![route_points(start, end, route, origin, scale)]
    }
}
pub fn distance_to_segment(point: Vec2, a: Vec2, b: Vec2) -> f32 {
    let delta = b - a;
    let t = ((point - a).dot(delta) / delta.length_squared().max(0.0001)).clamp(0., 1.);
    point.distance(a + delta * t)
}

/// Insert where the sampled curve passes the click, preserving authored point order.
pub fn insert_route_point(route: &WireRoute, start: Vec2, end: Vec2, point: Vec2) -> Vec<[f32; 2]> {
    let mut anchors = vec![start];
    anchors.extend(route.points.iter().map(|p| Vec2::new(p[0], p[1])));
    anchors.push(end);
    let index = anchors
        .windows(2)
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            let distance = |segment: &[Vec2]| {
                BlueprintPaint::wire_points(segment[0], segment[1])
                    .windows(2)
                    .map(|s| distance_to_segment(point, s[0], s[1]))
                    .fold(f32::INFINITY, f32::min)
            };
            distance(a).total_cmp(&distance(b))
        })
        .map_or(0, |(i, _)| i);
    let mut points = route.points.clone();
    points.insert(index, [point.x, point.y]);
    points
}
