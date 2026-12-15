//! 创建成功只移动相机。粘贴前用片段快照和目标投影确定一次命令的偏移。
use super::*;
use blueprint_editor::NodeTemplate;

const INSET: f32 = 16.;
const GAP: f32 = 24.;

pub(super) struct PendingReveal {
    submission: (cell_semantics::SemanticRequestId, u64, u64),
    pub(super) geometry: CanvasGeometry,
    first: usize,
    accepted: bool,
}

impl BlueprintViews {
    pub fn bind_creation_submission(
        &self,
        action: &BlueprintEditAction,
        request: cell_semantics::SemanticRequestId,
        binding: u64,
        generation: u64,
    ) {
        use BlueprintEditKind::*;
        if !matches!(
            action.kind,
            Create { .. }
                | CreateConnected { .. }
                | CreateVariableAccess { .. }
                | CreateInterfaceCall { .. }
                | CreateInputEvent { .. }
                | CreateKeyEvent { .. }
                | CreateLibraryCall { .. }
                | Clone { .. }
                | DuplicateMany { .. }
                | Paste { .. }
        ) {
            return;
        }
        let mut state = self.state.borrow_mut();
        let Some(geometry) = state
            .viewport
            .geometry
            .filter(|g| g.context == action.context)
        else {
            return;
        };
        let Some(document) = &state.author.document else {
            return;
        };
        state.viewport.pending_reveal = Some(PendingReveal {
            submission: (request, binding, generation),
            geometry,
            first: document.nodes.len(),
            accepted: false,
        });
    }

    pub fn creation_submission_result(
        &self,
        request: cell_semantics::SemanticRequestId,
        binding: u64,
        generation: u64,
        accepted: bool,
    ) {
        let mut state = self.state.borrow_mut();
        if let Some(pending) = &mut state.viewport.pending_reveal
            && pending.submission == (request, binding, generation)
        {
            if accepted {
                pending.accepted = true;
            } else {
                state.viewport.pending_reveal = None;
            }
            state.epoch = state.epoch.wrapping_add(1);
        }
    }

    /// 片段和同图副本都保留组内布局。没有活动画布时按作者尺寸避让。
    pub fn copy_placement_offset(
        &self,
        scene: &eui::UiScene,
        context: BlueprintEditContext,
        destination: &BlueprintEditor,
        source: &BlueprintEditor,
        selected: Option<&[NodeId]>,
    ) -> Option<Vec2> {
        let selected = selected.map(|ids| ids.iter().copied().collect::<BTreeSet<_>>());
        let advanced = source
            .connections
            .iter()
            .filter(|edge| BlueprintPaint::PRINT_ADVANCED.contains(&edge.to_pin))
            .map(|edge| edge.to_node)
            .collect::<BTreeSet<_>>();
        let group = source
            .nodes
            .iter()
            .filter(|n| selected.as_ref().is_none_or(|ids| ids.contains(&n.id)))
            .map(|n| {
                let mut size = BlueprintPaint::compact_size(n).unwrap_or(n.size);
                if n.template == NodeTemplate::PrintString {
                    size.y = BlueprintPaint::print_height(!advanced.contains(&n.id), size.y);
                }
                Rect::from_min_max(n.position, n.position + size)
            })
            .reduce(union)?;
        let geometry = self
            .canvas_geometry()
            .filter(|g| g.context == context && g.screen_to_document(g.bounds.min).is_some());
        let occupied = geometry
            .and_then(|g| {
                scene
                    .with_widget(g.widget, |widget| {
                        let view = widget.as_any().downcast_ref::<View>()?;
                        Some(
                            destination
                                .nodes
                                .iter()
                                .map(|n| view.node_rect(n, Vec2::ZERO, 1.))
                                .collect::<Vec<_>>(),
                        )
                    })
                    .flatten()
            })
            .unwrap_or_else(|| {
                destination
                    .nodes
                    .iter()
                    .map(|n| Rect::from_min_max(n.position, n.position + n.size))
                    .collect()
            });
        let visible = geometry.map(|g| {
            let bounds = inset(g.bounds);
            Rect::from_min_max(
                (bounds.min - g.origin) / g.scale,
                (bounds.max - g.origin) / g.scale,
            )
        });
        Some(free_offset(group, occupied, visible))
    }
}

impl View {
    pub(super) fn reveal_created_nodes(&mut self) {
        let (document, first, geometry) = {
            let mut state = self.state.borrow_mut();
            let Some(pending) = &state.viewport.pending_reveal else {
                return;
            };
            let Some(context) = state.author.context else {
                return;
            };
            let before = pending.geometry.context;
            if self.id != pending.geometry.widget
                || state.author.author_context != Some(context)
                || context == before
            {
                return;
            }
            let pending = state.viewport.pending_reveal.take().unwrap();
            if !pending.accepted
                || !context.same_graph(before)
                || before.document_revision.checked_add(1) != Some(context.document_revision)
                || self.bounds != pending.geometry.bounds
                || self.bounds.width() <= 0.
                || self.bounds.height() <= 0.
                || self.interaction.gesture.is_some()
                || self.interaction.drag.is_some()
            {
                return;
            }
            let Some(document) = state.author.document.clone() else {
                return;
            };
            (document, pending.first, pending.geometry)
        };
        let (origin, scale) = self.transform(&document);
        // 等待期间用户已导航时，不能把相机拉回去。
        if origin != geometry.origin || scale != geometry.scale {
            return;
        }
        // 创建和复制命令均按片段顺序追加。使用最终展示几何，包含变量胶囊和已连接的高级引脚。
        let Some(created) = document.nodes.get(first..) else {
            return;
        };
        let scope = self.state.borrow().org.group_scope;
        let Some(rect) = created
            .iter()
            .filter(|n| crate::organization_view::node_visible(&document, scope, n.id))
            .map(|n| self.node_rect(n, origin, scale))
            .reduce(union)
        else {
            return;
        };
        let pin = if let [node] = created {
            document.connections.iter().find_map(|edge| {
                let pin = if edge.from_node == node.id {
                    edge.from_pin
                } else if edge.to_node == node.id {
                    edge.to_pin
                } else {
                    return None;
                };
                Some(self.pin_position(node, pin, origin, scale))
            })
        } else {
            None
        };
        let delta = reveal_delta(self.bounds, rect, pin);
        if delta != Vec2::ZERO {
            self.camera.cancel_animations();
            self.camera.pan += delta;
            self.clear_hover();
            self.state.borrow_mut().viewport.geometry = None;
            self.dirty = true;
        }
    }
}

fn inset(bounds: Rect) -> Rect {
    let margin = Vec2::new(
        INSET.min(bounds.width() * 0.1),
        INSET.min(bounds.height() * 0.1),
    );
    Rect::from_min_max(bounds.min + margin, bounds.max - margin)
}

fn union(a: Rect, b: Rect) -> Rect {
    Rect::from_min_max(
        Vec2::new(a.min.x.min(b.min.x), a.min.y.min(b.min.y)),
        Vec2::new(a.max.x.max(b.max.x), a.max.y.max(b.max.y)),
    )
}

fn reveal_delta(bounds: Rect, rect: Rect, pin: Option<Vec2>) -> Vec2 {
    let safe = inset(bounds);
    let mut delta = Vec2::ZERO;
    for axis in 0..2 {
        let margin = ((bounds.size()[axis] - rect.size()[axis]) * 0.5)
            .clamp(0., safe.min[axis] - bounds.min[axis]);
        let near = bounds.min[axis] + margin - rect.min[axis];
        let far = bounds.max[axis] - margin - rect.max[axis];
        delta[axis] = if near <= far {
            0_f32.clamp(near, far)
        } else {
            // 超大节点先展示标题起点，必要时滑到已连接的目标端口。
            let anchor = pin.unwrap_or(rect.min)[axis];
            (safe.min[axis] - rect.min[axis])
                .clamp(safe.min[axis] - anchor, safe.max[axis] - anchor)
        };
    }
    delta
}

// 在每条候选竖线上从期望位置向两端扫描障碍区间。排序一次，限制大图扫描次数。
// 优先无需平移的落点，视口放不下时选择平移最少的空位。
fn free_offset(group: Rect, mut occupied: Vec<Rect>, visible: Option<Rect>) -> Vec2 {
    let size = group.size();
    let preferred = visible.map_or(group.min + Vec2::splat(GAP), |r| {
        (r.min + r.max - size) * 0.5
    });
    let mut columns = vec![preferred.x];
    for rect in &mut occupied {
        rect.min -= size + Vec2::splat(GAP);
        rect.max += Vec2::splat(GAP);
        columns.extend([rect.min.x, rect.max.x]);
    }
    occupied.sort_by(|a, b| a.min.y.total_cmp(&b.min.y));
    columns.sort_by(|a, b| {
        (a - preferred.x)
            .abs()
            .total_cmp(&(b - preferred.x).abs())
            .then(a.total_cmp(b))
    });
    columns.dedup();
    let mut best = (f32::INFINITY, f32::INFINITY, Vec2::ZERO);
    for x in columns.into_iter().take(128) {
        let mut below = preferred.y;
        let mut above = preferred.y;
        for r in &occupied {
            if r.min.x < x && x < r.max.x && r.min.y < below && below < r.max.y {
                below = r.max.y;
            }
        }
        for r in occupied.iter().rev() {
            if r.min.x < x && x < r.max.x && r.min.y < above && above < r.max.y {
                above = r.min.y;
            }
        }
        for y in [below, above] {
            let p = Vec2::new(x, y);
            let overflow = visible.map_or(0., |v| {
                let mut pan = Vec2::ZERO;
                for axis in 0..2 {
                    let min = v.min[axis];
                    let max = (v.max[axis] - size[axis]).max(min);
                    pan[axis] = p[axis] - p[axis].clamp(min, max);
                }
                pan.length_squared()
            });
            let distance = (p - preferred).length_squared();
            if (overflow, distance) < (best.0, best.1) {
                best = (overflow, distance, p);
            }
        }
    }
    best.2 - group.min
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reveal_preserves_visible_axes_and_handles_all_corners_at_each_zoom() {
        for width in [520., 950.] {
            let bounds = Rect::from_min_max(Vec2::new(200., 80.), Vec2::new(200. + width, 650.));
            for scale in [0.5, 1., 1.5] {
                let size = Vec2::new(210., 240.) * scale;
                for center in bounds.corners() {
                    let rect = Rect::from_center_size(center, size);
                    let delta = reveal_delta(bounds, rect, None);
                    for axis in 0..2 {
                        let expected = if center[axis] == bounds.min[axis] {
                            1.
                        } else {
                            -1.
                        };
                        assert_eq!(delta[axis], expected * (size[axis] * 0.5 + INSET));
                    }
                    let after = Rect::from_min_max(rect.min + delta, rect.max + delta);
                    assert_eq!(reveal_delta(bounds, after, None), Vec2::ZERO);
                }
            }
        }
    }

    #[test]
    fn repeated_pastes_avoid_each_other_and_reveal_when_canvas_is_full() {
        let bounds = Rect::from_min_max(Vec2::ZERO, Vec2::new(900., 600.));
        let group = Rect::from_center_size(Vec2::new(450., 300.), Vec2::new(420., 120.));
        let mut occupied = vec![group];
        for _ in 0..2 {
            let delta = free_offset(group, occupied.clone(), Some(bounds));
            let placed = Rect::from_min_max(group.min + delta, group.max + delta);
            assert_eq!(reveal_delta(bounds, placed, None), Vec2::ZERO);
            assert!(occupied.iter().all(|other| !rects_overlap(*other, placed)));
            occupied.push(placed);
        }
        let delta = free_offset(group, vec![bounds], Some(bounds));
        let placed = Rect::from_min_max(group.min + delta, group.max + delta);
        assert!(!rects_overlap(bounds, placed));
        assert_ne!(reveal_delta(bounds, placed, None), Vec2::ZERO);
    }
}
