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
        && a.presentation.group_pins == b.presentation.group_pins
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

/// Explicit exposures and actual crossings share the same stable logical Pin identity.
pub fn group_pins(
    document: &BlueprintEditor,
    group: &CollapsedGroup,
    output: bool,
) -> Vec<(NodeId, usize)> {
    let mut pins = Vec::new();
    if let Some(exposed) = document.presentation.group_pins.get(&group.id) {
        for pin in exposed {
            if let Some(node) = document.node(pin.node)
                && let Some(index) = node.pin_index(pin.pin)
                && node.pin(index).is_some_and(|p| {
                    (p.direction == blueprint_editor::PinDirection::Output) == output
                })
            {
                pins.push((pin.node, index));
            }
        }
    }
    let mut crossing = document
        .connections
        .iter()
        .filter_map(|edge| {
            let (inside, outside, pin) = if output {
                (edge.from_node, edge.to_node, edge.from_pin)
            } else {
                (edge.to_node, edge.from_node, edge.to_pin)
            };
            (group.members.contains(&inside) && !group.members.contains(&outside))
                .then_some((inside, pin))
        })
        .collect::<Vec<_>>();
    crossing.sort_unstable();
    crossing.dedup();
    for pin in crossing {
        if !pins.contains(&pin) {
            pins.push(pin);
        }
    }
    pins
}

pub fn group_socket(
    document: &BlueprintEditor,
    group: &CollapsedGroup,
    output: bool,
    node: NodeId,
    pin: usize,
    position: [f32; 2],
    size: [f32; 2],
    origin: Vec2,
    scale: f32,
) -> Option<Vec2> {
    let pins = group_pins(document, group, output);
    let index = pins.iter().position(|target| *target == (node, pin))?;
    let min = origin + Vec2::new(position[0], position[1]) * scale;
    Some(Vec2::new(
        min.x + if output { size[0] * scale } else { 0. },
        min.y + size[1] * scale * (index + 1) as f32 / (pins.len() + 1) as f32,
    ))
}

/// Two view-only boundary nodes are always present, including a zero-Pin output.
pub fn interface_rect(
    document: &BlueprintEditor,
    group: &CollapsedGroup,
    output: bool,
    origin: Vec2,
    scale: f32,
) -> Rect {
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    for node in document
        .nodes
        .iter()
        .filter(|n| group.members.contains(&n.id))
    {
        min.x = min.x.min(node.position.x);
        min.y = min.y.min(node.position.y);
        max.x = max.x.max(node.position.x + node.size.x);
        max.y = max.y.max(node.position.y + node.size.y);
    }
    if !min.x.is_finite() {
        min = Vec2::ZERO;
        max = Vec2::new(240., 110.);
    }
    let p = Vec2::new(if output { max.x + 100. } else { min.x - 340. }, min.y);
    let size = Vec2::new(
        240.,
        (78. + group_pins(document, group, output).len() as f32 * 28.).max(100.),
    );
    Rect::from_min_max(origin + p * scale, origin + (p + size) * scale)
}

pub fn interface_socket(
    document: &BlueprintEditor,
    group: &CollapsedGroup,
    output: bool,
    node: NodeId,
    pin: usize,
    origin: Vec2,
    scale: f32,
) -> Option<Vec2> {
    let pins = group_pins(document, group, output);
    let index = pins.iter().position(|target| *target == (node, pin))?;
    let rect = interface_rect(document, group, output, origin, scale);
    Some(Vec2::new(
        if output { rect.min.x } else { rect.max.x },
        rect.min.y + (64. + index as f32 * 28.) * scale,
    ))
}

/// Parent-card sockets resolve to real Pins and use the existing Connect Command.
pub fn projected_pin(
    document: &BlueprintEditor,
    scope: Option<PresentationId>,
    node: NodeId,
    pin: usize,
    origin: Vec2,
    scale: f32,
) -> Option<Vec2> {
    if let Some(group) = group_for_node(document, scope, node) {
        let output =
            document.node(node)?.pin(pin)?.direction == blueprint_editor::PinDirection::Output;
        return group_socket(
            document,
            group,
            output,
            node,
            pin,
            group.position,
            group.size,
            origin,
            scale,
        );
    }
    let group = document.presentation.groups.get(&scope?)?;
    if group.members.contains(&node) {
        return None;
    }
    let edge = document.connections.iter().find(|edge| {
        (edge.from_node == node && edge.from_pin == pin && group.members.contains(&edge.to_node))
            || (edge.to_node == node
                && edge.to_pin == pin
                && group.members.contains(&edge.from_node))
    })?;
    let output = group.members.contains(&edge.from_node);
    let (inside, index) = if output {
        (edge.from_node, edge.from_pin)
    } else {
        (edge.to_node, edge.to_pin)
    };
    interface_socket(document, group, output, inside, index, origin, scale)
}

pub fn edge_inside_scope(
    document: &BlueprintEditor,
    scope: Option<PresentationId>,
    edge: &BlueprintConnection,
) -> bool {
    scope.is_none_or(|id| {
        document.presentation.groups.get(&id).is_some_and(|group| {
            group.members.contains(&edge.from_node) && group.members.contains(&edge.to_node)
        })
    })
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
    let mut boundary_start = None;
    let mut boundary_end = None;
    if let Some(scope) = scope {
        let group = document.presentation.groups.get(&scope)?;
        let from_inside = group.members.contains(&edge.from_node);
        let to_inside = group.members.contains(&edge.to_node);
        if !from_inside && !to_inside {
            return None;
        }
        if !from_inside {
            boundary_start = interface_socket(
                document,
                group,
                false,
                edge.to_node,
                edge.to_pin,
                origin,
                scale,
            );
        }
        if !to_inside {
            boundary_end = interface_socket(
                document,
                group,
                true,
                edge.from_node,
                edge.from_pin,
                origin,
                scale,
            );
        }
    }
    let from = group_for_node(document, scope, edge.from_node);
    let to = group_for_node(document, scope, edge.to_node);
    if from.is_some() && from.map(|g| g.id) == to.map(|g| g.id) {
        return None;
    }
    let socket = |group: &CollapsedGroup, output: bool, node: NodeId, pin: usize| {
        group_socket(
            document,
            group,
            output,
            node,
            pin,
            positions.get(&group.id).copied().unwrap_or(group.position),
            sizes.get(&group.id).copied().unwrap_or(group.size),
            origin,
            scale,
        )
        .unwrap_or(if output { start } else { end })
    };
    Some((
        boundary_start.unwrap_or_else(|| {
            from.map_or(start, |g| socket(g, true, edge.from_node, edge.from_pin))
        }),
        boundary_end
            .unwrap_or_else(|| to.map_or(end, |g| socket(g, false, edge.to_node, edge.to_pin))),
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
