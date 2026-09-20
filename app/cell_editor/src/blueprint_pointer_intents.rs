//! View-local pointer intentions. Neither marquee nor a waiting drag owns author data.
//!
//! A busy press is retained instead of silently losing its Begin event. Before it
//! becomes a Draft/Command, the delivered target must match and any revision advance
//! must be explained by an exact local Applied receipt, never an arbitrary refresh.
use super::*;
use editor_input::{PointerIntent, PointerPhase, SelectionIntent};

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
                if n.min.x <= r.max.x
                    && n.max.x >= r.min.x
                    && n.min.y <= r.max.y
                    && n.max.y >= r.min.y
                    && (self.intent != SelectionIntent::Toggle || !selected.remove(&node.id))
                {
                    selected.insert(node.id);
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
    a.project == b.project && a.asset == b.asset
}

impl View {
    pub(super) fn begin_deferred_drag(
        &mut self,
        node: &BlueprintNode,
        down: Vec2,
        origin: Vec2,
        scale: f32,
    ) {
        if self.deferred_drag.is_some() || self.field.is_some() || self.queued_drags.len() >= 32 {
            return;
        }
        let state = self.state.borrow();
        if state.read_only
            || !(state.busy
                || state.pending_move.is_some()
                || state.pending_field.is_some()
                || state.pending_wire.is_some()
                || !self.queued_drags.is_empty())
        {
            return;
        }
        let Some(source) = state.author_context.or(state.context) else {
            return;
        };
        let Some(painted) = state.painted_canvas else {
            return;
        };
        if state.context.is_some_and(|c| !same_owner(c, source))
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
        // Include already released local intentions, without changing the author graph.
        expected.position = self.node_position(node);
        let others = state
            .document
            .as_ref()
            .map(|d| self.drag_others(node.id, d))
            .unwrap_or_default();
        self.deferred_drag = Some(DeferredNodeDrag {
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
            rejected_generation: state.rejected_generation,
            released: false,
            dragging: false,
        });
        self.last_value_click = None;
        self.dirty = true;
    }

    pub(super) fn cancel_pointer_intents(&mut self, include_released: bool) {
        if self.marquee.take().is_some() {
            self.release_pointer_pending = true;
            self.dirty = true;
        }
        if include_released && !self.queued_drags.is_empty() {
            let mut s = self.state.borrow_mut();
            // Promotion into the UI dispatch queue is not acceptance by ProjectSession.
            // Cancel only our matching unaccepted action; an accepted write still finishes.
            if s.pending_move.as_ref().is_some_and(|pending| {
                !pending.accepted
                    && self.queued_drags.iter().any(|d| {
                        d.dispatched == Some(pending.context)
                            && pending.matches(&BlueprintEditAction {
                                context: pending.context,
                                kind: d.kind(),
                            })
                    })
            }) {
                s.cancel_unsubmitted_move();
            }
            self.queued_drags.clear();
            self.dirty = true;
            s.epoch = s.epoch.wrapping_add(1);
        }
        if self
            .deferred_drag
            .as_ref()
            .is_some_and(|d| include_released || !d.released)
        {
            self.release_pointer_pending |=
                self.deferred_drag.as_ref().is_some_and(|d| !d.released);
            self.deferred_drag = None;
            self.dirty = true;
        }
    }

    pub(super) fn reconcile_pointer_intents(&mut self) {
        if self.deferred_drag.is_none()
            && let Some(Gesture::Node {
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
            }) = self.gesture.clone()
        {
            let s = self.state.borrow();
            let camera_ok = self.gesture_geometry.is_some_and(|g| {
                g.bounds == self.bounds
                    && s.painted_canvas.is_some_and(|p| {
                        p.widget == g.widget
                            && p.bounds == g.bounds
                            && p.origin == g.origin
                            && p.scale == g.scale
                    })
            });
            let selection_ok = self
                .gesture_selection
                .as_ref()
                .is_none_or(|(p, n)| s.selected == *p && s.selected_nodes == *n);
            let writer_blocked = s.busy
                || s.pending_move.is_some()
                || s.pending_field.is_some()
                || s.pending_wire.is_some();
            if writer_blocked
                && !s.read_only
                && s.context == Some(context)
                && camera_ok
                && selection_ok
                && let Some(mut expected) = s.document.as_ref().and_then(|d| d.node(node)).cloned()
            {
                expected.position = start;
                let others = others
                    .into_iter()
                    .filter_map(|(id, start)| {
                        let mut node = s.document.as_ref()?.node(id)?.clone();
                        node.position = start;
                        Some((id, node))
                    })
                    .collect();
                self.deferred_drag = Some(DeferredNodeDrag {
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
                    rejected_generation: s.rejected_generation,
                    released: false,
                    dragging,
                });
                self.gesture = None;
                self.gesture_geometry = None;
                self.dirty = true;
            }
        }
        if self.marquee.as_ref().is_some_and(|m| {
            let s = self.state.borrow();
            !s.document
                .as_ref()
                .is_some_and(|d| self.transform(d) == (m.origin, m.scale))
                || self.bounds != m.bounds
                || !s
                    .author_context
                    .or(s.context)
                    .is_some_and(|c| same_owner(c, m.source))
        }) {
            self.cancel_pointer_intents(false);
        }
        // Keep a released intention until the dispatcher acknowledges it. A read task
        // may start between promotion and process_frame and clear unaccepted UI edits.
        let acknowledgement = self.queued_drags.front().and_then(|d| {
            let context = d.dispatched?;
            self.state
                .borrow()
                .pointer_submission_ack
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
            self.queued_drags.pop_front();
            self.dirty = true;
            let mut s = self.state.borrow_mut();
            s.epoch = s.epoch.wrapping_add(1);
        }
        if self.deferred_drag.is_none() && self.queued_drags.is_empty() {
            return;
        }
        let s = self.state.borrow();
        let owner = s.author_context.or(s.context);
        let invalid_owner = self
            .deferred_drag
            .iter()
            .chain(self.queued_drags.iter())
            .any(|d| {
                s.read_only
                    || !s.document.as_ref().is_some_and(|graph| {
                        graph.node(d.expected.id).is_some()
                            && d.others.keys().all(|id| graph.node(*id).is_some())
                    })
                    || s.context.is_some_and(|c| !same_owner(c, d.source))
                    || !owner.is_some_and(|c| same_owner(c, d.source))
                    || s.rejected_generation != d.rejected_generation
            });
        if invalid_owner {
            drop(s);
            self.cancel_pointer_intents(true);
            return;
        }
        let cancel_held = self.deferred_drag.as_ref().is_some_and(|d| {
            s.selected != Some(d.expected.id)
                || s.selected_nodes.len() != d.others.len() + 1
                || !s
                    .selected_nodes
                    .iter()
                    .all(|id| *id == d.expected.id || d.others.contains_key(id))
                || self.bounds != d.bounds
                || !s
                    .document
                    .as_ref()
                    .is_some_and(|doc| self.transform(doc) == (d.origin, d.scale))
        });
        let context = s.context;
        let delivered = context.is_some() && s.author_context.is_none_or(|a| Some(a) == context);
        let receipt = s.applied_receipt;
        let blocked = s.busy
            || s.pending_move.is_some()
            || s.pending_field.is_some()
            || s.pending_wire.is_some();
        drop(s);
        if cancel_held {
            self.cancel_pointer_intents(false);
        }
        let Some(context) = context.filter(|_| delivered) else {
            return;
        };
        // Follow only exact local receipts, one predecessor at a time. Keep the original
        // source for diagnosis. These are still pointer intentions, not revision-rebased writes.
        let mut unexplained = false;
        for d in self
            .deferred_drag
            .iter_mut()
            .chain(self.queued_drags.iter_mut())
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
        if let Some(front) = self.queued_drags.front_mut() {
            if let Some(context) = front.dispatched {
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
        }
        // Earlier released drags own the next slot. Nothing writes until the previous
        // Applied author has been installed. Target comparison includes all node fields.
        let Some(waiting) = self.queued_drags.front().or(self.deferred_drag.as_ref()) else {
            return;
        };
        let matched = self.state.borrow().document.as_ref().is_some_and(|d| {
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
            let front = self.queued_drags.front_mut().unwrap();
            front.dispatched = Some(context);
            front.clone()
        } else {
            self.deferred_drag.take().unwrap()
        };
        let position = waiting.position();
        let node = waiting.expected.id;
        log::debug!(target: "cell_editor::blueprint_drag", "admit waiting pointer: source={:?} delivered={:?} node={:?}", waiting.source, context, node);
        if waiting.released {
            if position != waiting.expected.position {
                let mut s = self.state.borrow_mut();
                let kind = waiting.kind();
                s.pending_move = PendingMove::from_kind(context, &kind);
                s.edits.push(BlueprintEditAction { context, kind });
                s.epoch = s.epoch.wrapping_add(1);
            }
        } else {
            self.gesture = Some(Gesture::Node {
                context,
                node,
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
            self.gesture_geometry = geometry;
            let s = self.state.borrow();
            self.gesture_selection = Some((s.selected, s.selected_nodes.clone()));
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
        let Some(source) = s.author_context.or(s.context) else {
            return;
        };
        self.marquee = Some(Marquee {
            source,
            down,
            current: down,
            bounds: self.bounds,
            origin,
            scale,
            initial: s.selected_nodes.clone(),
            primary: s.selected,
            intent,
        });
        drop(s);
        self.gesture = None;
        self.drag = None;
        self.last_value_click = None;
        self.pan_inertia.cancel();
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
        if self.marquee.is_some() {
            match pointer.phase {
                PointerPhase::Update | PointerPhase::End => {
                    if pointer.position.x.is_finite() && pointer.position.y.is_finite() {
                        let m = self.marquee.as_mut().unwrap();
                        m.current = Vec2::new(
                            pointer.position.x.clamp(m.bounds.min.x, m.bounds.max.x),
                            pointer.position.y.clamp(m.bounds.min.y, m.bounds.max.y),
                        );
                    }
                    if pointer.phase == PointerPhase::End {
                        let m = self.marquee.take().unwrap();
                        let document = self.state.borrow().document.clone();
                        if let Some(document) = document {
                            let nodes = m.selection(self, &document);
                            let primary = m
                                .primary
                                .filter(|id| nodes.contains(id))
                                .or_else(|| nodes.last().copied());
                            let mut s = self.state.borrow_mut();
                            s.cancel_unsubmitted_move();
                            s.selected = primary;
                            s.selected_nodes = nodes.clone();
                            s.selected_wire = None;
                            s.pending_field = None;
                            s.actions.clear();
                            s.selection_actions.clear();
                            s.selection_actions.push((nodes, primary));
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
        if self.deferred_drag.as_ref().is_some_and(|d| !d.released) {
            match pointer.phase {
                PointerPhase::Update | PointerPhase::End => {
                    let waiting = self.deferred_drag.as_mut().unwrap();
                    waiting.update(pointer.position);
                    if pointer.phase == PointerPhase::End {
                        let mut waiting = self.deferred_drag.take().unwrap();
                        waiting.released = true;
                        if waiting.dragging && waiting.position() != waiting.expected.position {
                            self.queued_drags.push_back(waiting);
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
