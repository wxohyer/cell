//! Retained screen-scale wire hit geometry. Pan translates the query, not every curve.
use super::*;
use std::collections::BTreeMap;

type WireHitQuery = (Vec2, Option<WirePreview>, Option<(NodeId, usize)>);

struct HitWire {
    edge: blueprint_editor::BlueprintConnection,
    bounds: Rect,
    points: Vec<Vec2>,
}
#[derive(Default)]
pub(super) struct WireHitCache {
    document: Option<Arc<BlueprintEditor>>,
    scale: f32,
    moving: Vec<(NodeId, Vec2)>,
    nodes: Vec<Rect>,
    wires: Vec<HitWire>,
    last_query: Option<WireHitQuery>,
    #[cfg(test)]
    pub queries: usize,
    #[cfg(test)]
    pub builds: usize,
}
impl WireHitCache {
    pub(super) fn prepare(
        &mut self,
        document: &Arc<BlueprintEditor>,
        scale: f32,
        moving: Option<(NodeId, Vec2)>,
    ) -> bool {
        self.prepare_many(document, scale, moving.as_slice())
    }
    pub(super) fn prepare_many(
        &mut self,
        document: &Arc<BlueprintEditor>,
        scale: f32,
        moving: &[(NodeId, Vec2)],
    ) -> bool {
        // Same bounded author-display budget as BlueprintController. No unbounded hit allocation.
        if !scale.is_finite()
            || scale <= 0.
            || document.nodes.len() > 4096
            || document.connections.len() > 16384
        {
            return false;
        }
        if self
            .document
            .as_ref()
            .is_some_and(|d| Arc::ptr_eq(d, document))
            && self.scale == scale
            && self.moving == moving
        {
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
            .map(|n| Rect::from_min_max(position(n) * scale, (position(n) + n.size) * scale))
            .collect();
        self.wires.clear();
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
            let points = BlueprintPaint::wire_points(start, end);
            let mut min = Vec2::splat(f32::INFINITY);
            let mut max = Vec2::splat(f32::NEG_INFINITY);
            for point in &points {
                min.x = min.x.min(point.x);
                min.y = min.y.min(point.y);
                max.x = max.x.max(point.x);
                max.y = max.y.max(point.y);
            }
            self.wires.push(HitWire {
                edge,
                bounds: Rect::from_min_max(min - Vec2::splat(6.), max + Vec2::splat(6.)),
                points,
            });
        }
        self.document = Some(document.clone());
        self.scale = scale;
        self.moving = moving.to_vec();
        #[cfg(test)]
        {
            self.builds += 1;
        }
        true
    }
    pub(super) fn hit(
        &mut self,
        point: Vec2,
        preview: Option<WirePreview>,
    ) -> Option<(NodeId, usize)> {
        // Hover, Down and Up commonly ask about exactly the same pixel. Reuse the
        // query as well as its curves; a changed projection or pointer invalidates it.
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
    fn query(&self, point: Vec2, preview: Option<WirePreview>) -> Option<(NodeId, usize)> {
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
                (distance_squared <= 36.).then_some((
                    distance_squared,
                    wire.edge.to_node,
                    wire.edge.to_pin,
                ))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, node, pin)| (node, pin))
    }
}
