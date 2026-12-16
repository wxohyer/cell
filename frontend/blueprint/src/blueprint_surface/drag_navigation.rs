//! 画布拖动期间的视野跟随和对齐参考。只更新手势草稿及相机。
use super::*;

#[derive(Clone, Copy)]
pub(super) struct NodeAlignment {
    guides: bool,
    pub(super) snapping: bool,
}

impl Default for NodeAlignment {
    fn default() -> Self {
        Self {
            guides: true,
            snapping: false,
        }
    }
}

impl BlueprintViews {
    /// 设置节点拖动时的参考线和吸附，仅作用于视图。
    pub fn set_node_alignment(&self, guides: bool, snapping: bool) {
        self.state.borrow_mut().node_alignment = NodeAlignment { guides, snapping };
    }
}

#[derive(Clone, Copy)]
struct Guide {
    correction: f32,
    at: f32,
    lo: f32,
    hi: f32,
}

fn speed(at: f32, min: f32, max: f32) -> f32 {
    let zone = ((max - min) * 0.15).min(36.);
    if !at.is_finite() || zone <= 0. || at < min - zone || at > max + zone {
        return 0.;
    }
    let pressure = |distance: f32| (1. - distance / zone).clamp(0., 1.).powi(2);
    480. * (pressure(at - min) - pressure(max - at))
}

impl View {
    pub(super) fn edge_velocity(&self) -> Vec2 {
        let Some(p) = self.interaction.edge_pointer else {
            return Vec2::ZERO;
        };
        let moving = matches!(
            self.interaction.gesture,
            Some(Gesture::Node { dragging: true, .. } | Gesture::Wire { .. })
        );
        if !moving
            && !self
                .interaction
                .marquee
                .as_ref()
                .is_some_and(|m| m.rect().size().length_squared() >= 16.)
        {
            return Vec2::ZERO;
        }
        let b = self.bounds;
        Vec2::new(speed(p.x, b.min.x, b.max.x), speed(p.y, b.min.y, b.max.y))
    }

    pub(super) fn tick_edge_pan(&mut self, dt: f32) -> bool {
        let delta = self.edge_velocity() * dt.min(0.05);
        if delta == Vec2::ZERO {
            return false;
        }
        if self.interaction.marquee.is_some() {
            let Some(document) = self.state.borrow().author.document.clone() else {
                return false;
            };
            self.camera.pan += delta;
            let (origin, _) = self.transform(&document);
            self.interaction.marquee.as_mut().unwrap().pan_to(origin);
            return true;
        } else {
            if !self.gesture_at_presented_bounds() {
                return false;
            }
            let Some(g) = self.interaction.gesture_geometry.as_mut() else {
                return false;
            };
            // 到下一帧发布前，屏幕仍显示刚才验证过的原点。只容许本次内部平移的交接。
            self.interaction.previous_edge_origin.set(
                self.state
                    .borrow()
                    .viewport
                    .painted_canvas
                    .map(|p| p.origin),
            );
            g.origin += delta;
            match self.interaction.gesture.as_mut() {
                Some(Gesture::Node {
                    pointer,
                    origin,
                    position,
                    scale,
                    ..
                }) => {
                    *pointer += delta;
                    *position -= delta / *scale;
                    *origin = g.origin;
                }
                Some(Gesture::Wire { origin, .. }) => *origin = g.origin,
                _ => unreachable!(),
            }
        }
        self.camera.pan += delta;
        if self.state.borrow().node_alignment.snapping {
            let document = self.state.borrow().author.document.clone();
            if let (Some(d), Some(point)) = (document, self.interaction.edge_pointer) {
                self.update_node_drag_position(&d, point);
            }
        }
        true
    }

    // 每次从原始指针位移重算，避免吸附误差随移动或边缘滚动累积。
    pub(super) fn update_node_drag_position(&mut self, d: &BlueprintEditor, point: Vec2) {
        let Some(Gesture::Node {
            start,
            pointer,
            origin,
            scale,
            position,
            dragging,
            ..
        }) = &mut self.interaction.gesture
        else {
            return;
        };
        let delta = point - *pointer;
        if !*dragging && delta.length_squared() < 16. {
            return;
        }
        let (origin, scale) = (*origin, *scale);
        *position = *start + delta / scale;
        if delta == Vec2::ZERO || !self.state.borrow().node_alignment.snapping {
            return;
        }
        let guides = self.alignment_guides(d, origin, scale);
        if let Some(Gesture::Node { position, .. }) = &mut self.interaction.gesture {
            for (axis, guide) in guides.into_iter().enumerate() {
                if let Some(g) = guide {
                    position[axis] += g.correction / scale;
                }
            }
        }
    }

    fn alignment_guides(
        &self,
        d: &BlueprintEditor,
        origin: Vec2,
        scale: f32,
    ) -> [Option<Guide>; 2] {
        let mut best: [Option<Guide>; 2] = [None; 2];
        let Some(Gesture::Node {
            node,
            others,
            start,
            position,
            duplicate,
            ..
        }) = &self.interaction.gesture
        else {
            return best;
        };
        let Some(n) = d.node(*node) else { return best };
        let offset = if *duplicate {
            (*position - *start) * scale
        } else {
            Vec2::ZERO
        };
        let moving = self.node_rect(n, origin + offset, scale);

        for other in &d.nodes {
            if !*duplicate && (other.id == *node || others.contains_key(&other.id)) {
                continue;
            }
            let fixed = self.node_rect(other, origin, scale);
            if fixed.min.x > self.bounds.max.x
                || fixed.max.x < self.bounds.min.x
                || fixed.min.y > self.bounds.max.y
                || fixed.max.y < self.bounds.min.y
            {
                continue;
            }
            for axis in 0..2 {
                let peer = 1 - axis;
                let span = (
                    moving.min[peer].min(fixed.min[peer]),
                    moving.max[peer].max(fixed.max[peer]),
                );
                for at in anchors(moving, axis) {
                    for target in anchors(fixed, axis) {
                        let distance = (at - target).abs();
                        if distance <= 3.
                            && best[axis].is_none_or(|g| {
                                (distance, span.1 - span.0) < (g.correction.abs(), g.hi - g.lo)
                            })
                        {
                            best[axis] = Some(Guide {
                                correction: target - at,
                                at: target,
                                lo: span.0,
                                hi: span.1,
                            });
                        }
                    }
                }
            }
        }
        // 同一根线两端接近水平时，优先提示实际引脚高度。
        if !*duplicate {
            for edge in &d.connections {
                let (peer, local_index, remote_index) = if edge.from_node == *node {
                    (edge.to_node, edge.from_pin, edge.to_pin)
                } else if edge.to_node == *node {
                    (edge.from_node, edge.to_pin, edge.from_pin)
                } else {
                    continue;
                };
                if others.contains_key(&peer) {
                    continue;
                }
                let Some(fixed) = d.node(peer) else { continue };
                if self.hidden_pin(n, local_index) || self.hidden_pin(fixed, remote_index) {
                    continue;
                }
                let a = self.pin_position(n, local_index, origin, scale);
                let b = self.pin_position(fixed, remote_index, origin, scale);
                let distance = (a.y - b.y).abs();
                if distance <= 3.
                    && contains(self.bounds, b)
                    && best[1].is_none_or(|g| distance <= g.correction.abs())
                {
                    best[1] = Some(Guide {
                        correction: b.y - a.y,
                        at: b.y,
                        lo: a.x.min(b.x),
                        hi: a.x.max(b.x),
                    });
                }
            }
        }
        best
    }

    pub(super) fn paint_alignment_guides(
        &self,
        r: &mut Renderer,
        d: &BlueprintEditor,
        origin: Vec2,
        scale: f32,
    ) {
        if !self.state.borrow().node_alignment.guides
            || !matches!(
                self.interaction.gesture,
                Some(Gesture::Node { dragging: true, .. })
            )
        {
            return;
        }
        let best = self.alignment_guides(d, origin, scale);
        for (axis, guide) in best.into_iter().enumerate() {
            let Some(Guide { at, lo, hi, .. }) = guide else {
                continue;
            };
            let point = |u, v| {
                if axis == 0 {
                    Vec2::new(u, v)
                } else {
                    Vec2::new(v, u)
                }
            };
            let rect =
                Rect::from_min_max(point(at.round(), lo - 6.), point(at.round() + 1., hi + 6.));
            r.draw_rect(
                rect,
                Some(self.colors().palette.accent.with_alpha(220)),
                None,
            );
        }
    }
}

fn anchors(rect: Rect, axis: usize) -> [f32; 3] {
    let (a, b) = (rect.min[axis], rect.max[axis]);
    [a, (a + b) * 0.5, b]
}

#[test]
fn edge_speed_is_symmetric_bounded_and_zero_in_the_middle() {
    assert_eq!(speed(100., 0., 200.), 0.);
    assert_eq!(speed(0., 0., 200.), 480.);
    assert_eq!(speed(5., 0., 200.), -speed(195., 0., 200.));
    assert_eq!(speed(-40., 0., 200.), 0.);
}
