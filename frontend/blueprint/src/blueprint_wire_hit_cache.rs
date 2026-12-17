//! 保留按屏幕缩放采样的连线命中几何；平移只变换查询，不逐条移动曲线。
use super::*;
use std::collections::BTreeMap;

type WireHitQuery = (Vec2, Option<WirePreview>, Option<BlueprintConnection>);

/// 一条连线的屏幕尺度采样、边身份和保守命中包围盒。
struct HitWire {
    start: Vec2,
    end: Vec2,
    scale: f32,
    route_points: Vec<[f32; 2]>,
    named: bool,
    part: usize,
    edge: blueprint_editor::BlueprintConnection,
    bounds: Rect,
    points: Vec<Vec2>,
}
/// 有界连线命中缓存及最后查询结果，以弱图来源和几何证明判断是否复用。
#[derive(Default)]
pub(super) struct WireHitCache {
    document: Option<std::sync::Weak<BlueprintEditor>>,
    geometry: Option<crate::geometry_snapshot::GeometrySnapshot>,
    scale: f32,
    scope: Option<blueprint_editor::PresentationId>,
    moving: Vec<(NodeId, Vec2)>,
    pending_route: Option<blueprint_editor::WireRoute>,
    nodes: Vec<Rect>,
    wires: Vec<HitWire>,
    last_query: Option<WireHitQuery>,
    #[cfg(test)]
    pub queries: usize,
    pub builds: usize,
    pub curves_rebuilt: usize,
}
impl WireHitCache {
    #[cfg(test)]
    pub(super) fn prepare(
        &mut self,
        document: &Arc<BlueprintEditor>,
        scale: f32,
        moving: Option<(NodeId, Vec2)>,
    ) -> bool {
        self.prepare_many(document, scale, moving.as_slice())
    }
    #[cfg(test)]
    pub(super) fn prepare_many(
        &mut self,
        document: &Arc<BlueprintEditor>,
        scale: f32,
        moving: &[(NodeId, Vec2)],
    ) -> bool {
        self.prepare_many_scope(document, scale, moving, None, None)
    }
    pub(super) fn prepare_scope(
        &mut self,
        document: &Arc<BlueprintEditor>,
        scale: f32,
        moving: Option<(NodeId, Vec2)>,
        scope: Option<blueprint_editor::PresentationId>,
    ) -> bool {
        self.prepare_many_scope(document, scale, moving.as_slice(), scope, None)
    }
    pub(super) fn prepare_many_scope(
        &mut self,
        document: &Arc<BlueprintEditor>,
        scale: f32,
        moving: &[(NodeId, Vec2)],
        scope: Option<blueprint_editor::PresentationId>,
        pending_route: Option<&blueprint_editor::WireRoute>,
    ) -> bool {
        // 沿用 BlueprintController 的有界作者展示预算，不分配无界命中缓存。
        if !scale.is_finite()
            || scale <= 0.
            || document.nodes.len() > 4096
            || document.connections.len() > 16384
        {
            return false;
        }
        let same_route = self.pending_route.as_ref() == pending_route;
        if same_route
            && self
                .document
                .as_ref()
                .is_some_and(|d| std::sync::Weak::ptr_eq(d, &Arc::downgrade(document)))
            && self.scale == scale
            && self.scope == scope
            && self.moving == moving
        {
            return true;
        }
        if same_route
            && self.scale == scale
            && self.scope == scope
            && self.moving == moving
            && self
                .geometry
                .as_ref()
                .is_some_and(|old| old.matches(document))
        {
            self.document = Some(Arc::downgrade(document));
            return true;
        }
        let position = |n: &BlueprintNode| {
            moving
                .iter()
                .find(|(id, _)| *id == n.id)
                .map_or(n.position, |(_, p)| *p)
        };
        let nodes: BTreeMap<_, _> = document.nodes.iter().map(|n| (n.id, n)).collect();
        self.nodes = document
            .nodes
            .iter()
            .filter(|n| crate::organization_view::node_visible(document, scope, n.id))
            .map(|n| {
                let min = position(n) * scale;
                let size = BlueprintPaint::compact_size(n).unwrap_or_else(|| BlueprintPaint::projected_size(n));
                Rect::from_min_max(min, min + size * scale)
            })
            .collect();
        self.nodes.extend(
            document
                .presentation
                .groups
                .values()
                .filter(|g| g.parent == scope)
                .map(|g| crate::organization_view::group_rect(g, Vec2::ZERO, scale)),
        );
        if let Some(group) = scope.and_then(|id| document.presentation.groups.get(&id)) {
            self.nodes.extend([false, true].into_iter().map(|output| {
                crate::organization_view::interface_rect(document, group, output, Vec2::ZERO, scale)
            }));
        }
        let mut previous: BTreeMap<_, _> = std::mem::take(&mut self.wires)
            .into_iter()
            .map(|wire| {
                (
                    (
                        wire.edge.from_node,
                        wire.edge.from_pin,
                        wire.edge.to_node,
                        wire.edge.to_pin,
                        wire.part,
                    ),
                    wire,
                )
            })
            .collect();
        self.last_query = None;
        for &edge in &document.connections {
            let (Some(from), Some(to)) = (nodes.get(&edge.from_node), nodes.get(&edge.to_node))
            else {
                continue;
            };
            let (Some(start), Some(end)) = (
                BlueprintPaint::pin_screen_position(
                    from,
                    position(from),
                    edge.from_pin,
                    Vec2::ZERO,
                    scale,
                ),
                BlueprintPaint::pin_screen_position(
                    to,
                    position(to),
                    edge.to_pin,
                    Vec2::ZERO,
                    scale,
                ),
            ) else {
                continue;
            };
            let Some((start, end)) = crate::organization_view::wire_endpoints(
                document,
                scope,
                &edge,
                start,
                end,
                Vec2::ZERO,
                scale,
            ) else {
                continue;
            };
            let route = crate::organization_view::route_for_edge(document, &edge).map(|original| {
                pending_route
                    .filter(|p| p.id == original.id && p.connection == original.connection)
                    .unwrap_or(original)
            });
            let route = route
                .filter(|_| crate::organization_view::edge_inside_scope(document, scope, &edge));
            let route_points = route.map_or(&[][..], |route| route.points.as_slice());
            let named = route.is_some_and(|route| route.name.is_some());
            let mut paths = None;
            for part in 0..if named { 2 } else { 1 } {
                let key = (
                    edge.from_node,
                    edge.from_pin,
                    edge.to_node,
                    edge.to_pin,
                    part,
                );
                if let Some(mut wire) = previous.remove(&key).filter(|wire| {
                    wire.start == start
                        && wire.end == end
                        && wire.scale == scale
                        && wire.named == named
                        && wire.route_points == route_points
                }) {
                    wire.edge = edge;
                    self.wires.push(wire);
                    continue;
                }
                let paths = paths.get_or_insert_with(|| {
                    crate::organization_view::wire_paths(start, end, route, Vec2::ZERO, scale)
                });
                let points = std::mem::take(&mut paths[part]);
                self.curves_rebuilt += 1;
                let mut min = Vec2::splat(f32::INFINITY);
                let mut max = Vec2::splat(f32::NEG_INFINITY);
                for point in &points {
                    min.x = min.x.min(point.x);
                    min.y = min.y.min(point.y);
                    max.x = max.x.max(point.x);
                    max.y = max.y.max(point.y);
                }
                self.wires.push(HitWire {
                    start,
                    end,
                    scale,
                    route_points: route_points.to_vec(),
                    named,
                    part,
                    edge,
                    bounds: Rect::from_min_max(min - Vec2::splat(6.), max + Vec2::splat(6.)),
                    points,
                });
            }
        }
        self.document = Some(Arc::downgrade(document));
        self.geometry = crate::geometry_snapshot::GeometrySnapshot::capture(document);
        self.scale = scale;
        self.scope = scope;
        self.moving = moving.to_vec();
        self.pending_route = pending_route.cloned();
        self.builds += 1;
        true
    }
    pub(super) fn hit(
        &mut self,
        point: Vec2,
        preview: Option<WirePreview>,
    ) -> Option<BlueprintConnection> {
        // Hover、Down、Up 常查询同一像素；同时复用查询与曲线，投影或指针变化即使其失效。
        if let Some((previous, basis, result)) = self.last_query
            && previous == point
            && basis == preview
        {
            return result;
        }
        #[cfg(test)]
        {
            self.queries += 1;
        }
        let result = self.query(point, preview);
        self.last_query = Some((point, preview, result));
        result
    }
    fn query(&self, point: Vec2, preview: Option<WirePreview>) -> Option<BlueprintConnection> {
        if self.nodes.iter().any(|&rect| contains(rect, point)) {
            return None;
        }
        self.wires
            .iter()
            .rev()
            .filter(|wire| {
                contains(wire.bounds, point) && !preview.is_some_and(|p| p.hides(&wire.edge))
            })
            .filter_map(|wire| {
                let distance_squared = wire
                    .points
                    .windows(2)
                    .map(|s| {
                        let delta = s[1] - s[0];
                        let t = ((point - s[0]).dot(delta) / delta.length_squared().max(0.0001))
                            .clamp(0., 1.);
                        (point - (s[0] + delta * t)).length_squared()
                    })
                    .fold(f32::INFINITY, f32::min);
                (distance_squared <= 36.).then_some((distance_squared, wire.edge))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, edge)| edge)
    }
}

#[cfg(test)]
mod expired_geometry_source_tests {
    use super::*;
    #[test]
    fn expired_display_scalar_replacement_preserves_hit_geometry_until_a_real_move() {
        let mut graph = BlueprintEditor::new();
        let source = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::ZERO);
        let target = graph.add_node(
            blueprint_editor::NodeTemplate::PrintString,
            Vec2::new(400., 50.),
        );
        graph.connect(source, 0, target, 1).unwrap();
        let original = Arc::new(graph);
        let weak = Arc::downgrade(&original);
        let mut cache = WireHitCache::default();
        assert!(cache.prepare(&original, 1., None));
        let builds = cache.builds;
        let curves = cache.curves_rebuilt;
        let mut replacement = (*original).clone();
        replacement.node_mut(source).unwrap().property = blueprint_editor::NodeProperty::Float(9.);
        drop(original);
        assert!(
            weak.upgrade().is_none(),
            "hit cache must not retain the source graph"
        );
        let replacement = Arc::new(replacement);
        assert!(cache.prepare(&replacement, 1., None));
        assert_eq!(cache.builds, builds);
        assert_eq!(cache.curves_rebuilt, curves);
        for _ in 0..8 {
            assert!(cache.prepare(&replacement, 1., None));
        }
        assert_eq!(cache.builds, builds);
        let mut moved = (*replacement).clone();
        moved.node_mut(source).unwrap().position.x += 20.;
        drop(replacement);
        assert!(cache.prepare(&Arc::new(moved), 1., None));
        assert_eq!(cache.builds, builds + 1);
        assert_eq!(cache.curves_rebuilt, curves + 1);
    }
}
