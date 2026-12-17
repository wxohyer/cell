//! 绘制与命中几何共用的只读组织投影。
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
        && BlueprintPaint::headerless_formula(a) == BlueprintPaint::headerless_formula(b)
        && BlueprintPaint::projected_size(a) == BlueprintPaint::projected_size(b)
        && BlueprintPaint::constant_size(a) == BlueprintPaint::constant_size(b)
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
/// 作者修订或 Arc 替换不等于几何失效。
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

/// 将展示容器解析为已有逻辑 NodeId；空、重复或悬空成员不能隐式扩大为整图作用域。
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

/// 当前画布层级的真实节点，包含视口之外的节点。
pub fn visible_node_ids(
    document: &BlueprintEditor,
    scope: Option<PresentationId>,
) -> impl Iterator<Item = NodeId> + '_ {
    document
        .nodes
        .iter()
        .map(|node| node.id)
        .filter(move |&id| node_visible(document, scope, id))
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

/// 显式接口和真实跨边界连接共用稳定逻辑 Pin 身份。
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
    (node, pin): (NodeId, usize),
    position: [f32; 2],
    size: [f32; 2],
    (origin, scale): (Vec2, f32),
) -> Option<Vec2> {
    let pins = group_pins(document, group, output);
    let index = pins.iter().position(|target| *target == (node, pin))?;
    let min = origin + Vec2::new(position[0], position[1]) * scale;
    Some(Vec2::new(
        min.x + if output { size[0] * scale } else { 0. },
        min.y + size[1] * scale * (index + 1) as f32 / (pins.len() + 1) as f32,
    ))
}

/// 始终保留两个仅展示边界节点，包括无 Pin 的输出节点。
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
        let size = BlueprintPaint::projected_size(node);
        max.x = max.x.max(node.position.x + size.x);
        max.y = max.y.max(node.position.y + size.y);
    }
    if !min.x.is_finite() {
        min = Vec2::ZERO;
        max = Vec2::new(240., 110.);
    }
    let p = Vec2::new(if output { max.x + 100. } else { min.x - 340. }, min.y);
    let size = Vec2::new(
        252.,
        (104.
            + group_pins(document, group, output).len() as f32 * BlueprintPaint::INTERFACE_PIN_GAP)
            .max(124.),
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
        rect.min.y
            + BlueprintPaint::interface_pin_y(rect.height() / scale, pins.len(), index) * scale,
    ))
}

/// 父卡片 socket 解析为真实 Pin，并沿用已有 Connect Command。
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
            (node, pin),
            group.position,
            group.size,
            (origin, scale),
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

/// 组 socket 是真实边界 Pin 的稳定显示投影，不是新增 Pin。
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
        (start, end),
        (origin, scale),
        &std::collections::BTreeMap::new(),
    )
}
pub fn wire_endpoints_with_positions(
    document: &BlueprintEditor,
    scope: Option<PresentationId>,
    edge: &BlueprintConnection,
    endpoints: (Vec2, Vec2),
    transform: (Vec2, f32),
    positions: &std::collections::BTreeMap<PresentationId, [f32; 2]>,
) -> Option<(Vec2, Vec2)> {
    wire_endpoints_with_geometry(
        document,
        scope,
        edge,
        endpoints,
        transform,
        positions,
        &std::collections::BTreeMap::new(),
    )
}

/// 仅用于视图的几何覆盖在尺寸草稿期间保持边界 socket 随动。
pub fn wire_endpoints_with_geometry(
    document: &BlueprintEditor,
    scope: Option<PresentationId>,
    edge: &BlueprintConnection,
    (start, end): (Vec2, Vec2),
    (origin, scale): (Vec2, f32),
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
            (node, pin),
            positions.get(&group.id).copied().unwrap_or(group.position),
            sizes.get(&group.id).copied().unwrap_or(group.size),
            (origin, scale),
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

pub(crate) fn nearest_route_point(
    route: &WireRoute,
    position: Vec2,
    origin: Vec2,
    scale: f32,
) -> Option<usize> {
    if route.name.is_some() {
        return None;
    }
    let radius = BlueprintPaint::route_hit_radius(scale);
    route
        .points
        .iter()
        .enumerate()
        .map(|(i, p)| (i, (origin + Vec2::from(*p) * scale).distance(position)))
        .filter(|(_, distance)| *distance <= radius)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// Explicit repair for a backwards connection between stacked nodes. Compute
/// in document units; camera position and zoom must not affect saved points.
pub(crate) fn return_lane(
    document: &BlueprintEditor,
    edge: &BlueprintConnection,
) -> Option<Vec<[f32; 2]>> {
    let from = document.node(edge.from_node)?;
    let to = document.node(edge.to_node)?;
    let a =
        BlueprintPaint::pin_screen_position(from, from.position, edge.from_pin, Vec2::ZERO, 1.)?;
    let b = BlueprintPaint::pin_screen_position(to, to.position, edge.to_pin, Vec2::ZERO, 1.)?;
    if a.x <= b.x {
        return None;
    }
    let (upper, lower) = if a.y <= b.y { (from, to) } else { (to, from) };
    let bottom = upper.position.y
        + BlueprintPaint::compact_size(upper)
            .unwrap_or_else(|| BlueprintPaint::projected_size(upper))
            .y;
    let gap = lower.position.y - bottom;
    if gap < 20. {
        return None;
    }
    let y = bottom + gap * 0.5;
    let right = a.x + 36.;
    let left = b.x - 36.;
    Some(vec![[right, a.y], [right, y], [left, y], [left, b.y]])
}

/// 绘制、命中和插点共用同一条穿过作者控制点的路径。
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
    for i in 0..anchors.len() - 1 {
        let points = BlueprintPaint::routed_span(&anchors, i, scale);
        result.extend(points.into_iter().skip(usize::from(!result.is_empty())));
    }
    result
}
/// 命名通道绘制两个带标签 socket，真实图仍保留直接边。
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

/// 在采样曲线经过点击的位置插入，保留作者点顺序。
pub fn insert_route_point(route: &WireRoute, start: Vec2, end: Vec2, point: Vec2) -> Vec<[f32; 2]> {
    let mut anchors = vec![start];
    anchors.extend(route.points.iter().map(|p| Vec2::new(p[0], p[1])));
    anchors.push(end);
    let index = (0..anchors.len() - 1)
        .map(|i| {
            let distance = BlueprintPaint::routed_span(&anchors, i, 1.)
                .windows(2)
                .map(|s| distance_to_segment(point, s[0], s[1]))
                .fold(f32::INFINITY, f32::min);
            (i, distance)
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(0, |(i, _)| i);
    let mut points = route.points.clone();
    points.insert(index, [point.x, point.y]);
    points
}

/// 注释标题的展示高度；命中与绘制共用，不改变作者数据格式。
pub(crate) const COMMENT_HEADER_HEIGHT: f32 = 42.0;

/// 注释在当前作用域是否可见，边缘命中不能选中绘制阶段隐藏的对象。
pub(crate) fn comment_visible(
    document: &BlueprintEditor,
    scope: Option<PresentationId>,
    comment: &blueprint_editor::CommentBox,
) -> bool {
    (comment.members.is_empty()
        || comment
            .members
            .iter()
            .any(|id| node_visible(document, scope, *id)))
        && scope.is_none_or(|id| {
            document.presentation.groups.get(&id).is_some_and(|group| {
                comment
                    .members
                    .iter()
                    .any(|node| group.members.contains(node))
            })
        })
}

pub(crate) fn comment_header_rect(rect: Rect, scale: f32) -> Rect {
    Rect::from_min_max(
        rect.min,
        Vec2::new(
            rect.max.x,
            (rect.min.y + COMMENT_HEADER_HEIGHT * scale).min(rect.max.y),
        ),
    )
}

/// 纯展示的窗口式缩放边；不创建八个 handle Widget 或作者对象。
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CommentResizeEdges {
    left: bool,
    right: bool,
    top: bool,
    bottom: bool,
}
impl CommentResizeEdges {
    pub(crate) fn hit(rect: Rect, point: Vec2) -> Option<Self> {
        // 感应带按屏幕逻辑像素保持可用，缩放画布时不扩大成整片命中区域。
        let band = 5.0;
        if point.x < rect.min.x - band
            || point.x > rect.max.x + band
            || point.y < rect.min.y - band
            || point.y > rect.max.y + band
        {
            return None;
        }
        let mut edges = Self {
            left: (point.x - rect.min.x).abs() <= band,
            right: (point.x - rect.max.x).abs() <= band,
            top: (point.y - rect.min.y).abs() <= band,
            bottom: (point.y - rect.max.y).abs() <= band,
        };
        if edges.left && edges.right {
            edges.right = point.x > (rect.min.x + rect.max.x) * 0.5;
            edges.left = !edges.right;
        }
        if edges.top && edges.bottom {
            edges.bottom = point.y > (rect.min.y + rect.max.y) * 0.5;
            edges.top = !edges.bottom;
        }
        (edges.left || edges.right || edges.top || edges.bottom).then_some(edges)
    }
    pub(crate) fn cursor(self) -> eui::CursorIcon {
        match (self.left || self.right, self.top || self.bottom) {
            (true, true) if (self.left && self.top) || (self.right && self.bottom) => {
                eui::CursorIcon::NwseResize
            }
            (true, true) => eui::CursorIcon::NeswResize,
            (true, false) => eui::CursorIcon::EwResize,
            _ => eui::CursorIcon::NsResize,
        }
    }
    /// 只计算 Draft 的位置和尺寸；相对边固定，越过最小尺寸时停止，不翻转方向。
    pub(crate) fn resized(
        self,
        position: [f32; 2],
        size: [f32; 2],
        delta: Vec2,
    ) -> Option<([f32; 2], [f32; 2])> {
        if !delta.x.is_finite() || !delta.y.is_finite() {
            return None;
        }
        let mut min = Vec2::new(position[0], position[1]);
        let mut max = min + Vec2::new(size[0], size[1]);
        let minimum = Vec2::new(size[0].min(160.0), size[1].min(96.0));
        if self.left {
            min.x = (min.x + delta.x).min(max.x - minimum.x);
        }
        if self.right {
            max.x = (max.x + delta.x).max(min.x + minimum.x);
        }
        if self.top {
            min.y = (min.y + delta.y).min(max.y - minimum.y);
        }
        if self.bottom {
            max.y = (max.y + delta.y).max(min.y + minimum.y);
        }
        let extent = max - min;
        (min.x.is_finite() && min.y.is_finite() && extent.x.is_finite() && extent.y.is_finite())
            .then_some(([min.x, min.y], [extent.x, extent.y]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blueprint_editor::NodeTemplate;
    use blueprint_editor::organization::{
        OrganizationOperation, apply_organization, new_presentation_id,
    };

    #[test]
    fn canvas_select_all_follows_the_current_collapsed_group_scope() {
        let mut document = BlueprintEditor::new();
        let root = document.add_node(NodeTemplate::Float, Vec2::ZERO);
        let outer_member = document.add_node(NodeTemplate::Float, Vec2::new(300., 100.));
        let inner_member = document.add_node(NodeTemplate::Float, Vec2::new(600., 100.));
        let distant = document.add_node(NodeTemplate::Float, Vec2::splat(100_000.));
        let inner = new_presentation_id();
        let outer = new_presentation_id();
        for (id, title, members) in [
            (inner, "Inner", vec![inner_member]),
            (outer, "Outer", vec![inner_member, outer_member]),
        ] {
            apply_organization(
                &mut document,
                &OrganizationOperation::Collapse {
                    group: CollapsedGroup {
                        id,
                        title: title.into(),
                        members,
                        parent: None,
                        position: [100., 100.],
                        size: [240., 100.],
                    },
                },
            )
            .unwrap();
        }
        for (scope, expected) in [
            (None, vec![root, distant]),
            (Some(outer), vec![outer_member]),
            (Some(inner), vec![inner_member]),
        ] {
            assert_eq!(
                visible_node_ids(&document, scope).collect::<Vec<_>>(),
                expected
            );
        }
    }
}
