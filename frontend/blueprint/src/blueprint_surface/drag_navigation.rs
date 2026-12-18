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

const EDGE_PAN_MAX_SPEED: f32 = 480.;
const NODE_EDGE_MARGIN: f32 = 48.;
const NODE_EDGE_MAX_RATIO: f32 = 0.18;
const WIRE_EDGE_MARGIN_X: f32 = 220.;
const WIRE_EDGE_MARGIN_Y: f32 = 140.;
const WIRE_EDGE_MAX_RATIO_X: f32 = 0.34;
const WIRE_EDGE_MAX_RATIO_Y: f32 = 0.30;
const MARQUEE_EDGE_MARGIN: f32 = 36.;
const MARQUEE_EDGE_MAX_RATIO: f32 = 0.15;

fn axis_edge_speed(
    target_min: f32,
    target_max: f32,
    pointer: f32,
    view_min: f32,
    view_max: f32,
    margin: f32,
    max_ratio: f32,
) -> f32 {
    let extent = view_max - view_min;
    let effective_margin = (extent * max_ratio).min(margin);
    if !pointer.is_finite()
        || !target_min.is_finite()
        || !target_max.is_finite()
        || effective_margin <= 0.
    {
        return 0.;
    }
    let near = (effective_margin - (target_min - view_min)).max(0.);
    let far = (effective_margin - (view_max - target_max)).max(0.);
    // 超大节点或宽多选组同时侵入两侧安全区时，改按指针位置决策，避免来回抖动。
    let (near, far) = if near > 0. && far > 0. {
        (
            (effective_margin - (pointer - view_min)).max(0.),
            (effective_margin - (view_max - pointer)).max(0.),
        )
    } else {
        (near, far)
    };
    let pressure = |intrusion: f32| (intrusion / effective_margin).clamp(0., 1.).powi(2);
    EDGE_PAN_MAX_SPEED * (pressure(near) - pressure(far))
}

impl View {
    fn dragged_node_bounds(&self) -> Option<Rect> {
        let Some(Gesture::Node {
            duplicate,
            node,
            start,
            position,
            others,
            origin,
            scale,
            dragging: true,
            ..
        }) = &self.interaction.gesture
        else {
            return None;
        };
        let document = self.state.borrow().author.document.clone()?;
        let offset = if *duplicate {
            (*position - *start) * *scale
        } else {
            Vec2::ZERO
        };
        let rect_origin = *origin + offset;
        let mut combined: Option<Rect> = None;
        for id in std::iter::once(*node).chain(others.keys().copied()) {
            let Some(n) = document.node(id) else {
                continue;
            };
            let rect = self.node_rect(n, rect_origin, *scale);
            if !rect.min.x.is_finite() || !rect.max.x.is_finite() || rect.min.x >= 1e19 {
                continue;
            }
            combined = Some(match combined {
                Some(acc) => Rect::from_min_max(
                    Vec2::new(acc.min.x.min(rect.min.x), acc.min.y.min(rect.min.y)),
                    Vec2::new(acc.max.x.max(rect.max.x), acc.max.y.max(rect.max.y)),
                ),
                None => rect,
            });
        }
        combined
    }

    pub(super) fn edge_velocity(&self) -> Vec2 {
        let Some(p) = self.interaction.edge_pointer else {
            return Vec2::ZERO;
        };
        let b = self.bounds;
        match &self.interaction.gesture {
            Some(Gesture::Node { dragging: true, .. }) => {
                let target = self
                    .dragged_node_bounds()
                    .unwrap_or_else(|| Rect::from_min_max(p, p));
                Vec2::new(
                    axis_edge_speed(
                        target.min.x,
                        target.max.x,
                        p.x,
                        b.min.x,
                        b.max.x,
                        NODE_EDGE_MARGIN,
                        NODE_EDGE_MAX_RATIO,
                    ),
                    axis_edge_speed(
                        target.min.y,
                        target.max.y,
                        p.y,
                        b.min.y,
                        b.max.y,
                        NODE_EDGE_MARGIN,
                        NODE_EDGE_MAX_RATIO,
                    ),
                )
            }
            Some(Gesture::Wire { .. }) => Vec2::new(
                axis_edge_speed(
                    p.x,
                    p.x,
                    p.x,
                    b.min.x,
                    b.max.x,
                    WIRE_EDGE_MARGIN_X,
                    WIRE_EDGE_MAX_RATIO_X,
                ),
                axis_edge_speed(
                    p.y,
                    p.y,
                    p.y,
                    b.min.y,
                    b.max.y,
                    WIRE_EDGE_MARGIN_Y,
                    WIRE_EDGE_MAX_RATIO_Y,
                ),
            ),
            _ if self
                .interaction
                .marquee
                .as_ref()
                .is_some_and(|m| m.rect().size().length_squared() >= 16.) =>
            {
                Vec2::new(
                    axis_edge_speed(
                        p.x,
                        p.x,
                        p.x,
                        b.min.x,
                        b.max.x,
                        MARQUEE_EDGE_MARGIN,
                        MARQUEE_EDGE_MAX_RATIO,
                    ),
                    axis_edge_speed(
                        p.y,
                        p.y,
                        p.y,
                        b.min.y,
                        b.max.y,
                        MARQUEE_EDGE_MARGIN,
                        MARQUEE_EDGE_MAX_RATIO,
                    ),
                )
            }
            _ => Vec2::ZERO,
        }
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
        self.camera.pan_anchor = None;
        self.camera.pan_bouncing = false;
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
    assert_eq!(
        axis_edge_speed(
            100.,
            100.,
            100.,
            0.,
            200.,
            MARQUEE_EDGE_MARGIN,
            MARQUEE_EDGE_MAX_RATIO
        ),
        0.
    );
    assert_eq!(
        axis_edge_speed(
            0.,
            0.,
            0.,
            0.,
            200.,
            MARQUEE_EDGE_MARGIN,
            MARQUEE_EDGE_MAX_RATIO
        ),
        EDGE_PAN_MAX_SPEED
    );
    assert_eq!(
        axis_edge_speed(
            5.,
            5.,
            5.,
            0.,
            200.,
            MARQUEE_EDGE_MARGIN,
            MARQUEE_EDGE_MAX_RATIO
        ),
        -axis_edge_speed(
            195.,
            195.,
            195.,
            0.,
            200.,
            MARQUEE_EDGE_MARGIN,
            MARQUEE_EDGE_MAX_RATIO
        )
    );
    // 越出画布边界外继续保持最大速度平滑移动，不突然停止。
    assert_eq!(
        axis_edge_speed(
            -40.,
            -40.,
            -40.,
            0.,
            200.,
            MARQUEE_EDGE_MARGIN,
            MARQUEE_EDGE_MAX_RATIO
        ),
        EDGE_PAN_MAX_SPEED
    );
}

#[test]
fn node_drag_keeps_margin_from_canvas_edges_and_handles_oversized_nodes() {
    // 视口 0..1000，NODE_EDGE_MARGIN = 48，安全区 48..952。
    // 节点宽 200（中心 800，外框 700..900）仍在安全区内，不平移。
    assert_eq!(
        axis_edge_speed(
            700.,
            900.,
            800.,
            0.,
            1000.,
            NODE_EDGE_MARGIN,
            NODE_EDGE_MAX_RATIO
        ),
        0.
    );
    // 节点右边缘进入 48px margin（外框 760..960，中心仍在 860），开始向左平移画布（负速度）。
    let v_margin = axis_edge_speed(
        760.,
        960.,
        860.,
        0.,
        1000.,
        NODE_EDGE_MARGIN,
        NODE_EDGE_MAX_RATIO,
    );
    assert!(v_margin < 0. && v_margin > -EDGE_PAN_MAX_SPEED);
    // 节点右边缘到达画布边界（外框 800..1000），达到最大速度。
    assert_eq!(
        axis_edge_speed(
            800.,
            1000.,
            900.,
            0.,
            1000.,
            NODE_EDGE_MARGIN,
            NODE_EDGE_MAX_RATIO
        ),
        -EDGE_PAN_MAX_SPEED
    );
    // 超宽多选组（外框 20..980 同时侵入两侧）退化为按指针位置决策：指针在中间静止，靠右向左平移。
    assert_eq!(
        axis_edge_speed(
            20.,
            980.,
            500.,
            0.,
            1000.,
            NODE_EDGE_MARGIN,
            NODE_EDGE_MAX_RATIO
        ),
        0.
    );
    assert!(
        axis_edge_speed(
            20.,
            980.,
            980.,
            0.,
            1000.,
            NODE_EDGE_MARGIN,
            NODE_EDGE_MAX_RATIO
        ) < 0.
    );
}

#[test]
fn wire_drag_uses_larger_margin_to_leave_room_for_new_node_creation() {
    // 视口 0..1200：节点 margin 仅 48px，pin 连线水平 margin 为 220px（安全区 220..980）。
    let pointer_x = 1040.; // 距右边缘 160px，容不下标准新节点宽度，但远大于节点拖动 margin
    assert_eq!(
        axis_edge_speed(
            pointer_x,
            pointer_x,
            pointer_x,
            0.,
            1200.,
            NODE_EDGE_MARGIN,
            NODE_EDGE_MAX_RATIO
        ),
        0.
    );
    let wire_vx = axis_edge_speed(
        pointer_x,
        pointer_x,
        pointer_x,
        0.,
        1200.,
        WIRE_EDGE_MARGIN_X,
        WIRE_EDGE_MAX_RATIO_X,
    );
    assert!(wire_vx < 0.);

    // 垂直方向：视口 0..800，距底边 90px（小于 140px 垂直留白）应触发向上平移（负速度）。
    let pointer_y = 710.;
    let wire_vy = axis_edge_speed(
        pointer_y,
        pointer_y,
        pointer_y,
        0.,
        800.,
        WIRE_EDGE_MARGIN_Y,
        WIRE_EDGE_MAX_RATIO_Y,
    );
    assert!(wire_vy < 0.);
}

#[test]
fn wire_release_opens_node_search_immediately_after_edge_pan() {
    use blueprint_editor::NodeTemplate;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use eui::{PointerButton, PointerEvent, PointerEventKind, UiEventKind, UiScene};

    let size = Vec2::new(1000., 600.);
    let mut graph = BlueprintEditor::new();
    let node = graph.add_node(NodeTemplate::BeginPlay, Vec2::new(120., 160.));
    let graph = Arc::new(graph);
    let context = BlueprintEditContext {
        project: SystemIdGenerator.generate(),
        asset: SystemIdGenerator.generate(),
        graph: GraphTarget::Definition {
            definition: SystemIdGenerator.generate(),
            graph: SystemIdGenerator.generate(),
        },
        project_revision: cell_project::ProjectRevision::new(1),
        document_revision: 1,
    };
    let views = BlueprintViews::new();
    views.set_edit_context(Some(context), false, false);
    views.sync_author_snapshot(graph.clone(), context, None, String::new());
    let mut scene = UiScene::new(View::new(Kind::Canvas, views.state.clone()));
    scene.update(size, Default::default());
    let id = scene.root().id();
    let pin_pos = scene
        .with_widget(id, |w| {
            let v = w.as_any().downcast_ref::<View>().unwrap();
            v.publish_geometry();
            let (origin, scale) = v.transform(&graph);
            v.pin_position(graph.node(node).unwrap(), 0, origin, scale)
        })
        .unwrap();
    // 1. 按下输出引脚
    scene.update_with_event(
        size,
        Default::default(),
        UiEventKind::Pointer(PointerEvent {
            kind: PointerEventKind::Down,
            button: PointerButton::Primary,
            position: pin_pos,
            pressed: true,
            modifiers: Default::default(),
        }),
    );
    // 2. 拖到右侧大 margin 区域（距右边缘 120px < 220px）
    let drop_pos = Vec2::new(880., pin_pos.y);
    scene.update_with_event(
        size,
        Default::default(),
        UiEventKind::Pointer(PointerEvent {
            kind: PointerEventKind::Move,
            button: PointerButton::Primary,
            position: drop_pos,
            pressed: true,
            modifiers: Default::default(),
        }),
    );
    // 3. 触发一帧边缘自动平移（此时尚未重新 paint 刷新 painted_canvas）
    let panned = scene
        .with_widget_mut(id, |w| {
            let v = w.as_any_mut().downcast_mut::<View>().unwrap();
            assert!(v.edge_velocity().x < 0.);
            v.tick_edge_pan(0.016)
        })
        .unwrap();
    assert!(panned);
    // 4. 在 paint 前直接松开鼠标：必须打开节点创建面板
    scene.update_with_event(
        size,
        Default::default(),
        UiEventKind::Pointer(PointerEvent {
            kind: PointerEventKind::Up,
            button: PointerButton::Primary,
            position: drop_pos,
            pressed: false,
            modifiers: Default::default(),
        }),
    );
    let opened = scene
        .with_widget(id, |w| {
            w.as_any()
                .downcast_ref::<View>()
                .unwrap()
                .node_search
                .visible()
        })
        .unwrap();
    assert!(opened, "pin 拖动触发边缘平移后松手应打开节点创建面板");
}
