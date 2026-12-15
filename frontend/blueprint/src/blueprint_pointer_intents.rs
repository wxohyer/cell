//! 视图局部指针意图；框选和等待中的拖动都不拥有作者数据。
//! Busy 时保留按下意图，避免丢失 Begin。转为 Draft/Command 前须匹配已交付目标；
//! 修订推进只能由精确本地 Applied 回执证明，不能以任意刷新替代。
use super::*;
use editor_input::{PointerIntent, PointerPhase, SelectionIntent};

/// Busy 期间仍保留的节点按下/拖动意图；来源连续性校验后才转为作者草稿或命令。
#[derive(Clone)]
pub(super) struct DeferredNodeDrag {
    pub expected: BlueprintNode,
    pub others: std::collections::BTreeMap<NodeId, BlueprintNode>,
    source: BlueprintEditContext,
    validated: BlueprintEditContext,
    dispatched: Option<BlueprintEditContext>,
    down: Vec2,
    current: Vec2,
    origin: Vec2,
    scale: f32,
    bounds: Rect,
    rejected_generation: u64,
    pub released: bool,
    dragging: bool,
}
impl DeferredNodeDrag {
    pub fn position(&self) -> Vec2 {
        self.expected.position
            + if self.dragging {
                (self.current - self.down) / self.scale
            } else {
                Vec2::ZERO
            }
    }
    pub(super) fn position_for(&self, id: NodeId) -> Option<Vec2> {
        if id == self.expected.id {
            Some(self.position())
        } else {
            self.others
                .get(&id)
                .map(|n| n.position + (self.position() - self.expected.position))
        }
    }
    fn kind(&self) -> BlueprintEditKind {
        let delta = self.position() - self.expected.position;
        node_move_kind(
            self.expected.id,
            self.position(),
            self.others
                .iter()
                .map(|(id, n)| (*id, n.position + delta))
                .collect(),
        )
    }
    fn matches_action(&self, action: &BlueprintEditAction) -> bool {
        action.kind == self.kind()
    }
    fn update(&mut self, point: Vec2) {
        let position = self.expected.position + (point - self.down) / self.scale;
        if point.x.is_finite()
            && point.y.is_finite()
            && position.x.is_finite()
            && position.y.is_finite()
        {
            self.current = point;
            self.dragging |= (point - self.down).length_squared() >= 16.;
        }
    }
}

/// 视图局部框选草稿，冻结起始选择、相机和选择策略，不修改作者图。
pub(super) struct Marquee {
    source: BlueprintEditContext,
    down: Vec2,
    current: Vec2,
    bounds: Rect,
    origin: Vec2,
    scale: f32,
    initial: Vec<NodeId>,
    primary: Option<NodeId>,
    intent: SelectionIntent,
}
impl Marquee {
    pub(super) fn crossing(&self) -> bool {
        self.current.x < self.down.x
    }

    pub(super) fn pan_to(&mut self, origin: Vec2) {
        self.down += origin - self.origin;
        self.origin = origin;
    }

    pub fn rect(&self) -> Rect {
        Rect::from_min_max(
            Vec2::new(
                self.down.x.min(self.current.x),
                self.down.y.min(self.current.y),
            ),
            Vec2::new(
                self.down.x.max(self.current.x),
                self.down.y.max(self.current.y),
            ),
        )
    }
    pub fn selection(&self, view: &View, document: &BlueprintEditor) -> Vec<NodeId> {
        let mut selected: BTreeSet<_> = if self.intent == SelectionIntent::Replace {
            BTreeSet::new()
        } else {
            self.initial
                .iter()
                .copied()
                .filter(|id| document.node(*id).is_some())
                .collect()
        };
        if (self.current - self.down).length_squared() >= 16. {
            let r = self.rect();
            for node in &document.nodes {
                let n = view.node_rect(node, self.origin, self.scale);
                let hit = if self.crossing() {
                    n.min.x <= r.max.x
                        && n.max.x >= r.min.x
                        && n.min.y <= r.max.y
                        && n.max.y >= r.min.y
                } else {
                    n.min.x >= r.min.x
                        && n.max.x <= r.max.x
                        && n.min.y >= r.min.y
                        && n.max.y <= r.max.y
                };
                if hit {
                    // Ctrl/Cmd toggles a single click and subtracts from a marquee.
                    match self.intent {
                        SelectionIntent::Toggle => {
                            selected.remove(&node.id);
                        }
                        SelectionIntent::Replace | SelectionIntent::Add => {
                            selected.insert(node.id);
                        }
                    }
                }
            }
        }
        selected.into_iter().collect()
    }
}

fn same_node(a: &BlueprintNode, b: &BlueprintNode) -> bool {
    a.id == b.id
        && a.template == b.template
        && a.title == b.title
        && a.position == b.position
        && a.size == b.size
        && a.enabled == b.enabled
        && a.property == b.property
        && a.format_text_arguments == b.format_text_arguments
        && a.pin_count() == b.pin_count()
        && (0..a.pin_count()).all(|index| a.pin_id(index) == b.pin_id(index))
}
fn same_owner(a: BlueprintEditContext, b: BlueprintEditContext) -> bool {
    a.same_graph(b)
}

// 作者回执可以先于同一修订的能力回执到达。此时只保留指针意图，
// 不用旧修订的能力允许移动，也不在缺失作者图时产生新意图。
fn move_admission_pending(state: &State) -> bool {
    state.busy
        || state.pending.pending_move.is_some()
        || state.pending.pending_field.is_some()
        || state.pending.pending_wire.is_some()
        || state.availability.as_ref().is_some_and(|a| {
            a.pending
                && a.context.is_some()
                && a.context == state.author.context
                && a.context == state.author.author_context
        })
}

impl View {
    pub(super) fn begin_deferred_drag(
        &mut self,
        node: &BlueprintNode,
        down: Vec2,
        origin: Vec2,
        scale: f32,
    ) {
        if self.interaction.deferred_drag.is_some() || self.inline_editor.field.is_some() || self.interaction.queued_drags.len() >= 32 {
            return;
        }
        let state = self.state.borrow();
        if state.read_only
            || (!move_admission_pending(&state) && self.interaction.queued_drags.is_empty())
        {
            return;
        }
        let Some(source) = state.author.author_context.or(state.author.context) else {
            return;
        };
        let Some(painted) = state.viewport.painted_canvas else {
            return;
        };
        if state.author.context.is_some_and(|c| !same_owner(c, source))
            || !painted.context.is_some_and(|c| same_owner(c, source))
            || painted.bounds != self.bounds
            || painted.widget != self.id
            || painted.origin != origin
            || painted.scale != scale
            || !scale.is_finite()
            || scale <= 0.
        {
            return;
        }
        let mut expected = node.clone();
        // 包含已释放的本地意图，但不改变作者图。
        expected.position = self.node_position(node);
        let others = state
            .author.document
            .as_ref()
            .map(|d| self.drag_others(node.id, d))
            .unwrap_or_default();
        self.interaction.deferred_drag = Some(DeferredNodeDrag {
            expected,
            others,
            source,
            validated: source,
            dispatched: None,
            down,
            current: down,
            origin,
            scale,
            bounds: self.bounds,
            rejected_generation: state.author.rejected_generation,
            released: false,
            dragging: false,
        });
        self.inline_editor.last_value_click = None;
        self.dirty = true;
    }

    pub(super) fn cancel_pointer_intents(&mut self, include_released: bool) {
        let preview = self.interaction.pin_effects_drag.take().is_some();
        if self.interaction.marquee.take().is_some() || preview {
            self.interaction.release_pointer_pending = true;
            self.dirty = true;
        }
        if include_released && !self.interaction.queued_drags.is_empty() {
            let mut s = self.state.borrow_mut();
            // 进入 UI 分派队列不等于 ProjectSession 已接受；只取消匹配的未接受动作，已接受写入仍须完成。
            if s.pending.pending_move.as_ref().is_some_and(|pending| {
                !pending.accepted
                    && self.interaction.queued_drags.iter().any(|d| {
                        d.dispatched == Some(pending.context)
                            && pending.matches(&BlueprintEditAction {
                                context: pending.context,
                                kind: d.kind(),
                            })
                    })
            }) {
                s.cancel_unsubmitted_move();
            }
            self.interaction.queued_drags.clear();
            self.dirty = true;
            s.epoch = s.epoch.wrapping_add(1);
        }
        if self
            .interaction.deferred_drag
            .as_ref()
            .is_some_and(|d| include_released || !d.released)
        {
            self.interaction.release_pointer_pending |=
                self.interaction.deferred_drag.as_ref().is_some_and(|d| !d.released);
            self.interaction.deferred_drag = None;
            self.dirty = true;
        }
    }

    pub(super) fn reconcile_pointer_intents(&mut self) {
        if self.interaction.deferred_drag.is_none()
            && let Some(Gesture::Node {
                duplicate: false,
                context,
                node,
                start,
                position,
                others,
                pointer,
                origin,
                scale,
                dragging,
                ..
            }) = self.interaction.gesture.clone()
        {
            let s = self.state.borrow();
            let camera_ok = self.interaction.gesture_geometry.is_some_and(|g| {
                g.bounds == self.bounds
                    && s.viewport.painted_canvas.is_some_and(|p| {
                        p.widget == g.widget
                            && p.bounds == g.bounds
                            && p.origin == g.origin
                            && p.scale == g.scale
                    })
            });
            let selection_ok = self
                .interaction.gesture_selection
                .as_ref()
                .is_none_or(|(p, n)| s.selection.selected == *p && s.selection.selected_nodes == *n);
            if move_admission_pending(&s)
                && !s.read_only
                && s.author.context == Some(context)
                && camera_ok
                && selection_ok
                && let Some(mut expected) = s.author.document.as_ref().and_then(|d| d.node(node)).cloned()
            {
                expected.position = start;
                let others = others
                    .into_iter()
                    .filter_map(|(id, start)| {
                        let mut node = s.author.document.as_ref()?.node(id)?.clone();
                        node.position = start;
                        Some((id, node))
                    })
                    .collect();
                self.interaction.deferred_drag = Some(DeferredNodeDrag {
                    expected,
                    others,
                    source: context,
                    validated: context,
                    dispatched: None,
                    down: pointer,
                    current: pointer + (position - start) * scale,
                    origin,
                    scale,
                    bounds: self.bounds,
                    rejected_generation: s.author.rejected_generation,
                    released: false,
                    dragging,
                });
                self.interaction.gesture = None;
                self.interaction.gesture_geometry = None;
                self.dirty = true;
            }
        }
        if self.interaction.marquee.as_ref().is_some_and(|m| {
            let s = self.state.borrow();
            !s.author.document
                .as_ref()
                .is_some_and(|d| self.transform(d) == (m.origin, m.scale))
                || self.bounds != m.bounds
                || !s
                    .author.author_context
                    .or(s.author.context)
                    .is_some_and(|c| same_owner(c, m.source))
        }) {
            self.cancel_pointer_intents(false);
        }
        // 释放后的意图保留到分派器确认；升级到队列与 process_frame 之间启动的读取任务可能清除未接受编辑。
        let acknowledgement = self.interaction.queued_drags.front().and_then(|d| {
            let context = d.dispatched?;
            self.state
                .borrow()
                .author.pointer_submission_ack
                .as_ref()
                .and_then(|(action, accepted)| {
                    (action.context == context && d.matches_action(action)).then_some(*accepted)
                })
        });
        if let Some(accepted) = acknowledgement {
            if !accepted {
                self.reject_pointer_queue("后续拖动提交被明确拒绝");
                return;
            }
            self.interaction.queued_drags.pop_front();
            self.dirty = true;
            let mut s = self.state.borrow_mut();
            s.epoch = s.epoch.wrapping_add(1);
        }
        if self.interaction.deferred_drag.is_none() && self.interaction.queued_drags.is_empty() {
            return;
        }
        let s = self.state.borrow();
        let owner = s.author.author_context.or(s.author.context);
        let invalid_owner = self
            .interaction.deferred_drag
            .iter()
            .chain(self.interaction.queued_drags.iter())
            .any(|d| {
                s.read_only
                    || !s.author.document.as_ref().is_some_and(|graph| {
                        graph.node(d.expected.id).is_some()
                            && d.others.keys().all(|id| graph.node(*id).is_some())
                    })
                    || s.author.context.is_some_and(|c| !same_owner(c, d.source))
                    || !owner.is_some_and(|c| same_owner(c, d.source))
                    || s.author.rejected_generation != d.rejected_generation
            });
        if invalid_owner {
            drop(s);
            self.cancel_pointer_intents(true);
            return;
        }
        let cancel_held = self.interaction.deferred_drag.as_ref().is_some_and(|d| {
            s.selection.selected != Some(d.expected.id)
                || s.selection.selected_nodes.len() != d.others.len() + 1
                || !s
                    .selection.selected_nodes
                    .iter()
                    .all(|id| *id == d.expected.id || d.others.contains_key(id))
                || self.bounds != d.bounds
                || !s
                    .author.document
                    .as_ref()
                    .is_some_and(|doc| self.transform(doc) == (d.origin, d.scale))
        });
        let context = s.author.context;
        let delivered = context.is_some() && s.author.author_context.is_none_or(|a| Some(a) == context);
        let receipt = s.author.applied_receipt;
        // Host 先安装作者回执，再刷新能力。在两者之间，上一笔写入的
        // pending 投影不能视作新修订的明确拒绝。
        let blocked = move_admission_pending(&s)
            || s.availability.as_ref().is_some_and(|a| {
                a.pending
                    && receipt.is_some_and(|r| {
                        Some(r.after) == context && a.context.is_none_or(|old| old == r.before)
                    })
            });
        drop(s);
        if cancel_held {
            self.cancel_pointer_intents(false);
        }
        let Some(context) = context.filter(|_| delivered) else {
            return;
        };
        // 逐条跟随精确本地前驱回执并保留原来源供诊断；这些仍是指针意图，不是重新设置版本基线的写入。
        let mut unexplained = false;
        for d in self
            .interaction.deferred_drag
            .iter_mut()
            .chain(self.interaction.queued_drags.iter_mut())
        {
            if context != d.validated {
                if receipt.is_some_and(|r| r.before == d.validated && r.after == context) {
                    d.validated = context;
                } else {
                    unexplained = true;
                }
            }
        }
        if unexplained {
            self.reject_pointer_queue("文档版本发生了非本地提交变化");
            return;
        }
        if blocked {
            return;
        }
        // 松手可能早于核对完成。只有当前来源明确允许移动时才能升级到编辑队列。
        let denied = self.state.borrow().operation_reason("blueprint.nodes_move");
        if let Some(reason) = denied {
            self.reject_pointer_queue(&reason);
            return;
        }
        if let Some(front) = self.interaction.queued_drags.front_mut()
            && let Some(context) = front.dispatched
        {
            let queued = self
                .state
                .borrow()
                .edits
                .iter()
                .any(|action| action.context == context && front.matches_action(action));
            if queued {
                return;
            }
            front.dispatched = None;
        }
        // 较早释放的拖动优先取得下一个处理位置；前次 Applied 作者状态安装前不得写入，目标比较包含所有节点字段。
        let Some(waiting) = self.interaction.queued_drags.front().or(self.interaction.deferred_drag.as_ref()) else {
            return;
        };
        let matched = self.state.borrow().author.document.as_ref().is_some_and(|d| {
            d.node(waiting.expected.id)
                .is_some_and(|n| same_node(n, &waiting.expected))
                && waiting
                    .others
                    .iter()
                    .all(|(id, expected)| d.node(*id).is_some_and(|n| same_node(n, expected)))
        });
        if !matched {
            self.reject_pointer_queue("目标节点在等待期间发生了变化");
            return;
        }
        let geometry = if waiting.released {
            None
        } else {
            self.capture_gesture_geometry(context)
        };
        if !waiting.released && geometry.is_none() {
            return;
        }
        let waiting = if waiting.released {
            let front = self.interaction.queued_drags.front_mut().unwrap();
            front.dispatched = Some(context);
            front.clone()
        } else {
            self.interaction.deferred_drag.take().unwrap()
        };
        let position = waiting.position();
        let node = waiting.expected.id;
        log::debug!(target: "cell_editor::blueprint_drag", "admit waiting pointer: source={:?} delivered={:?} node={:?}", waiting.source, context, node);
        if waiting.released {
            if position != waiting.expected.position {
                let mut s = self.state.borrow_mut();
                let kind = waiting.kind();
                s.pending.pending_move = PendingMove::from_kind(context, &kind);
                s.edits.push(BlueprintEditAction { context, kind });
                s.epoch = s.epoch.wrapping_add(1);
            }
        } else {
            self.interaction.gesture = Some(Gesture::Node {
                context,
                node,
                duplicate: false,
                start: waiting.expected.position,
                position,
                others: waiting
                    .others
                    .into_iter()
                    .map(|(id, n)| (id, n.position))
                    .collect(),
                pointer: waiting.down,
                origin: waiting.origin,
                scale: waiting.scale,
                dragging: waiting.dragging,
                value_click: None,
            });
            self.interaction.gesture_geometry = geometry;
            let s = self.state.borrow();
            self.interaction.gesture_selection = Some((s.selection.selected, s.selection.selected_nodes.clone()));
        }
        self.dirty = true;
    }

    fn reject_pointer_queue(&mut self, reason: &str) {
        self.cancel_pointer_intents(true);
        let mut s = self.state.borrow_mut();
        s.status = format!("后续拖动已取消：{reason}");
        s.epoch = s.epoch.wrapping_add(1);
        log::debug!(target: "cell_editor::blueprint_drag", "deferred press rejected: {reason}");
    }

    pub(super) fn begin_marquee(
        &mut self,
        ctx: &mut EventContext<'_>,
        down: Vec2,
        intent: SelectionIntent,
        origin: Vec2,
        scale: f32,
    ) {
        let s = self.state.borrow();
        let Some(source) = s.author.author_context.or(s.author.context) else {
            return;
        };
        self.interaction.marquee = Some(Marquee {
            source,
            down,
            current: down,
            bounds: self.bounds,
            origin,
            scale,
            initial: s.selection.selected_nodes.clone(),
            primary: s.selection.selected,
            intent,
        });
        drop(s);
        self.interaction.gesture = None;
        self.interaction.drag = None;
        self.inline_editor.last_value_click = None;
        self.camera.pan_inertia.cancel();
        self.clear_hover();
        self.dirty = true;
        ctx.capture_pointer();
        ctx.request_focus();
        ctx.request_paint();
        ctx.set_cursor_icon(eui::CursorIcon::Crosshair);
        ctx.stop_propagation();
    }

    pub(super) fn handle_pointer_intents(
        &mut self,
        ctx: &mut EventContext<'_>,
        pointer: &PointerIntent,
    ) -> bool {
        if self.interaction.marquee.is_some() {
            match pointer.phase {
                PointerPhase::Update | PointerPhase::End => {
                    if pointer.position.x.is_finite() && pointer.position.y.is_finite() {
                        let m = self.interaction.marquee.as_mut().unwrap();
                        m.current = Vec2::new(
                            pointer.position.x.clamp(m.bounds.min.x, m.bounds.max.x),
                            pointer.position.y.clamp(m.bounds.min.y, m.bounds.max.y),
                        );
                    }
                    if pointer.phase == PointerPhase::End {
                        let m = self.interaction.marquee.take().unwrap();
                        let document = self.state.borrow().author.document.clone();
                        if let Some(document) = document {
                            let nodes = m.selection(self, &document);
                            let primary = m
                                .primary
                                .filter(|id| nodes.contains(id))
                                .or_else(|| nodes.last().copied());
                            let mut s = self.state.borrow_mut();
                            s.cancel_unsubmitted_move();
                            s.selection.selected = primary;
                            s.selection.selected_nodes = nodes.clone();
                            s.selection.selected_wire = None;
                            s.pending.pending_field = None;
                            s.selection.actions.clear();
                            s.selection.selection_actions.clear();
                            s.selection.selection_actions.push((nodes, primary));
                            s.epoch = s.epoch.wrapping_add(1);
                        }
                        ctx.release_pointer();
                        ctx.set_cursor_icon(eui::CursorIcon::Default);
                    } else {
                        ctx.set_cursor_icon(eui::CursorIcon::Crosshair);
                    }
                    self.dirty = true;
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return true;
                }
                PointerPhase::Cancel | PointerPhase::Leave => {
                    self.cancel_pointer_intents(false);
                    ctx.release_pointer();
                    ctx.set_cursor_icon(eui::CursorIcon::Default);
                    ctx.request_paint();
                    return true;
                }
                _ => return false,
            }
        }
        if self.interaction.deferred_drag.as_ref().is_some_and(|d| !d.released) {
            match pointer.phase {
                PointerPhase::Update | PointerPhase::End => {
                    let waiting = self.interaction.deferred_drag.as_mut().unwrap();
                    waiting.update(pointer.position);
                    if pointer.phase == PointerPhase::End {
                        let mut waiting = self.interaction.deferred_drag.take().unwrap();
                        waiting.released = true;
                        if waiting.dragging && waiting.position() != waiting.expected.position {
                            self.interaction.queued_drags.push_back(waiting);
                            let mut s = self.state.borrow_mut();
                            s.epoch = s.epoch.wrapping_add(1);
                        }
                        self.reconcile_pointer_intents();
                        ctx.release_pointer();
                        ctx.set_cursor_icon(eui::CursorIcon::Default);
                    } else {
                        ctx.set_cursor_icon(eui::CursorIcon::Grabbing);
                    }
                    self.dirty = true;
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return true;
                }
                PointerPhase::Cancel | PointerPhase::Leave => {
                    self.cancel_pointer_intents(false);
                    ctx.release_pointer();
                    ctx.set_cursor_icon(eui::CursorIcon::Default);
                    ctx.request_paint();
                    return true;
                }
                _ => return false,
            }
        }
        false
    }
}
