//! 按下时决定命中目标和捕获对象，冻结视图几何和选择。值编辑等到松手判定。

use super::*;
use editor_input::{PointerIntent, SelectionIntent};

impl View {
    pub(super) fn begin_pointer(
        &mut self,
        ctx: &mut EventContext<'_>,
        pointer: &PointerIntent,
        document: &Arc<BlueprintEditor>,
    ) {
        let point = pointer.position;
        self.interaction.edge_pointer = None;
        self.interaction.previous_edge_origin.set(None);
        if matches!(self.kind, Kind::Canvas) && editor_input::force_marquee_requested(pointer) {
            self.camera.cancel_animations();
            let (origin, scale) = self.transform(document);
            self.begin_marquee(ctx, point, SelectionIntent::Replace, origin, scale);
            return;
        }
        if self.organization_pointer_begin(ctx, pointer, document) {
            return;
        }
        self.interaction.released_fusion = None;
        self.camera.cancel_animations();
        if matches!(self.kind, Kind::Canvas)
            && (self.begin_wire_transfer(ctx, pointer, document)
                || self.begin_disconnect(ctx, pointer, document))
        {
            return;
        }
        if matches!(self.kind, Kind::Canvas) && pointer.button != eui::PointerButton::Primary {
            self.interaction.drag = Some(point);
            self.interaction.gesture = None;
            ctx.capture_pointer();
            ctx.request_focus();
            ctx.stop_propagation();
            return;
        }
        if pointer.button != eui::PointerButton::Primary {
            return;
        }
        match self.kind {
            Kind::Canvas => {
                if let Some(hint) = self.start_hint_rect(document)
                    && contains(hint, point)
                {
                    if point.x >= hint.max.x - 46. {
                        self.camera.dismissed_start_hint = true;
                        ctx.request_paint();
                    }
                    ctx.request_focus();
                    ctx.stop_propagation();
                    return;
                }
                if self.return_pill_visible(document)
                    && contains(camera_motion::return_to_nodes_pill_rect(self.bounds), point)
                {
                    self.smooth_fit_canvas(document);
                    ctx.request_focus();
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return;
                }
                if self.begin_quick_node(ctx, document, point) {
                    return;
                }
                self.begin_canvas_selection(
                    ctx,
                    document,
                    point,
                    editor_input::selection_intent(pointer),
                    editor_input::duplicate_drag_requested(pointer),
                )
            }
            Kind::Hierarchy => {
                self.inline_editor.last_value_click = None;
                let y = point.y - self.bounds.min.y - 39. + self.camera.scroll;
                if y < 0. {
                    return;
                }
                let selected = document.nodes.get((y / 28.) as usize).map(|n| n.id);
                self.apply_pointer_selection(ctx, selected);
                if let Some(node) = selected {
                    let mut state = self.state.borrow_mut();
                    state.viewport.pending_focus_node = Some(node);
                    state.viewport.pan_inertia_active = true;
                }
            }
        }
    }

    fn begin_quick_node(
        &mut self,
        ctx: &mut EventContext<'_>,
        document: &Arc<BlueprintEditor>,
        point: Vec2,
    ) -> bool {
        let (template, context) = {
            let state = self.state.borrow();
            let Some(template) = state.input_actions.spawn_node else {
                return false;
            };
            if state.debug_surface.graph_trial
                || self.node_search.visible()
                || self.inline_editor.field.is_some()
                || state.org.organization_layout.is_some()
                || state.quick_create_candidate(template).is_none()
            {
                return false;
            }
            (template, state.author.context)
        };
        let Some(geometry) = context.and_then(|c| self.capture_gesture_geometry(c)) else {
            return false;
        };
        if !contains(geometry.bounds, point) || !self.blank_canvas_point(document, point) {
            return false;
        }
        let position = (point - geometry.origin) / geometry.scale;
        if !position.x.is_finite() || !position.y.is_finite() {
            return false;
        }
        self.inline_editor.last_value_click = None;
        self.interaction.gesture = Some(Gesture::SpawnNode {
            template,
            context: geometry.context,
            start: point,
            position,
            dragged: false,
        });
        self.interaction.gesture_geometry = Some(geometry);
        self.remember_gesture_selection();
        self.clear_hover();
        ctx.capture_pointer();
        ctx.request_focus();
        ctx.stop_propagation();
        true
    }

    fn begin_disconnect(
        &mut self,
        ctx: &mut EventContext<'_>,
        pointer: &PointerIntent,
        document: &Arc<BlueprintEditor>,
    ) -> bool {
        let point = pointer.position;
        let requested = {
            let s = self.state.borrow();
            let actions = s.input_actions;
            s.operation_reason("blueprint.pin_disconnect").is_none()
                && editor_input::disconnect_requested(
                    actions.disconnect,
                    actions.disconnect_modifiers,
                    pointer,
                    actions.author_shortcuts_managed,
                )
        };
        if !requested {
            return false;
        }
        let (origin, scale) = self.transform(document);
        let context = self
            .state
            .borrow()
            .author
            .context
            .filter(|c| self.editable(*c));
        if let Some(context) = context
            && let Some(geometry) = self.capture_gesture_geometry(context)
        {
            self.interaction.gesture = self
                .hit_pin(document, point, origin, scale)
                .map(|(node, pin)| Gesture::Disconnect { context, node, pin })
                .or_else(|| {
                    self.hit_wire(document, point, origin, scale)
                        .map(|(node, pin)| Gesture::DisconnectWire { context, node, pin })
                });
            if self.interaction.gesture.is_some() {
                self.clear_hover();
                self.interaction.gesture_geometry = Some(geometry);
                self.remember_gesture_selection();
                self.dirty = true;
                ctx.request_paint();
                ctx.capture_pointer();
                ctx.request_focus();
                ctx.stop_propagation();
                return true;
            }
        }
        false
    }

    fn begin_canvas_selection(
        &mut self,
        ctx: &mut EventContext<'_>,
        document: &Arc<BlueprintEditor>,
        point: Vec2,
        selection_intent: SelectionIntent,
        duplicate: bool,
    ) {
        let (origin, scale) = self.transform(document);
        let target = self
            .hit_node_at(document, point, origin, scale)
            .and_then(|id| document.node(id));
        // 条件文字只读。整行拦截节点的选择和拖动，只有开关能发起点击。
        if let Some(node) = target
            && matches!(
                node.template,
                blueprint_editor::NodeTemplate::Branch | blueprint_editor::NodeTemplate::Boolean
            )
            && let Some((_, row, _)) = self.hit_node_value(document, node, point, origin, scale)
            && (node.template == blueprint_editor::NodeTemplate::Branch
                || contains(BlueprintPaint::boolean_switch_rect(row, scale), point))
        {
            self.inline_editor.last_value_click = None;
            let track = BlueprintPaint::boolean_switch_rect(row, scale);
            let context = self.state.borrow().author.context;
            if contains(track, point)
                && self.interaction.queued_drags.is_empty()
                && let Some(geometry) = context.and_then(|c| self.capture_gesture_geometry(c))
            {
                self.interaction.gesture = Some(Gesture::BooleanSwitch {
                    context: geometry.context,
                    node: node.id,
                    track,
                    start: point,
                    dragged: false,
                });
                self.interaction.gesture_geometry = Some(geometry);
                self.remember_gesture_selection();
                ctx.capture_pointer();
                ctx.request_focus();
            }
            ctx.stop_propagation();
            return;
        }
        if target.is_none()
            && self.hit_pin(document, point, origin, scale).is_none()
            && self.hit_wire(document, point, origin, scale).is_none()
        {
            self.begin_marquee(ctx, point, selection_intent, origin, scale);
            return;
        }
        if selection_intent != SelectionIntent::Replace {
            let target = target.map(|node| node.id);
            self.state
                .borrow_mut()
                .select_target(target, selection_intent);
            self.interaction.gesture = None;
            self.interaction.drag = None;
            ctx.request_focus();
            ctx.request_paint();
            ctx.stop_propagation();
            return;
        }
        if self.activate_node_control(ctx, document, point, origin, scale) {
            return;
        }
        let previous = self.inline_editor.last_value_click.take();
        let value = target.and_then(|node| {
            self.node_value_click(document, node, point, (origin, scale), previous)
        });
        // 即使缩放后命中区域重叠，值区优先于 Pin，Pin 优先于线身。
        let hit_pin = value
            .is_none()
            .then(|| self.hit_pin(document, point, origin, scale))
            .flatten();
        if value.is_none()
            && hit_pin.is_none()
            && let Some((node, pin_index)) = self.hit_wire(document, point, origin, scale)
            && let Some(pin) = document.node(node).and_then(|node| node.pin_id(pin_index))
        {
            {
                let mut state = self.state.borrow_mut();
                state.selection.selected_wire = Some((node, pin));
                state.selection.selected = None;
                state.selection.selected_nodes.clear();
                state.selection.actions.clear();
                state.selection.actions.push(None);
                state.selection.selection_actions.clear();
                state.epoch = state.epoch.wrapping_add(1);
            }
            self.dirty = true;
            ctx.request_focus();
            ctx.request_paint();
            ctx.stop_propagation();
            return;
        }
        let selected = value
            .map(|(node, _)| node)
            .or_else(|| hit_pin.map(|(node, _)| node))
            .or_else(|| target.map(|node| node.id));
        // 先按旧选区捕获本次按下，才能拖动整个多选集合。
        self.arm_canvas_gesture(
            ctx,
            document,
            point,
            (origin, scale),
            CanvasHit {
                selected,
                hit_pin,
                value_click: value.map(|(_, click)| click),
            },
            duplicate,
        );
        self.apply_pointer_selection(ctx, selected);
    }

    fn activate_node_control(
        &mut self,
        ctx: &mut EventContext<'_>,
        document: &BlueprintEditor,
        point: Vec2,
        origin: Vec2,
        scale: f32,
    ) -> bool {
        let hit = self
            .hit_node_at(document, point, origin, scale)
            .and_then(|id| document.node(id));
        if let Some(node) = hit
            && node.template == blueprint_editor::NodeTemplate::PrintString
            && contains(
                BlueprintPaint::print_toggle(self.node_rect(node, origin, scale), scale),
                point,
            )
            && !document.connections.iter().any(|edge| {
                edge.to_node == node.id && BlueprintPaint::PRINT_ADVANCED.contains(&edge.to_pin)
            })
        {
            self.render_caches.pan_cache.get_mut().toggle_print(node.id);
            self.dirty = true;
            ctx.request_focus();
            ctx.request_paint();
            ctx.stop_propagation();
            return true;
        }
        if let Some(node) = hit.filter(|node| {
            let painted = {
                let state = self.state.borrow();
                self.previewed_node(node, &state)
            };
            let drawn = painted.as_ref().unwrap_or(node);
            BlueprintPaint::flow_add_pin_rect(drawn, self.node_position(node), origin, scale)
                .is_some_and(|rect| contains(rect, point))
        }) {
            let node_id = node.id;
            let context = self
                .state
                .borrow()
                .author
                .context
                .filter(|c| self.editable(*c));
            let edit = context.and_then(|context| {
                let kind = parse_field(node, Field::FlowAdd, "activate").ok()?;
                Some((
                    operation_for_edit(&kind),
                    BlueprintEditAction { context, kind },
                ))
            });
            {
                let mut state = self.state.borrow_mut();
                state.select_target(Some(node_id), editor_input::SelectionIntent::Replace);
                if let Some((operation, action)) = edit
                    && !state.deny_operation(operation)
                {
                    state.edits.push(action);
                    state.epoch = state.epoch.wrapping_add(1);
                }
            }
            self.interaction.gesture = None;
            self.interaction.drag = None;
            self.dirty = true;
            ctx.request_focus();
            ctx.request_paint();
            ctx.stop_propagation();
            return true;
        }
        false
    }

    fn node_value_click(
        &self,
        document: &BlueprintEditor,
        node: &BlueprintNode,
        point: Vec2,
        (origin, scale): (Vec2, f32),
        previous_value_click: Option<(NodeId, Instant, Vec2)>,
    ) -> Option<(NodeId, NodeValueClick)> {
        let (id, value_rect, input) = self.hit_node_value(document, node, point, origin, scale)?;
        Some((
            id,
            NodeValueClick {
                input,
                anchor: value_rect,
                activate: input.is_some()
                    || node.template == blueprint_editor::NodeTemplate::MathExpression
                        && contains(value_rect, point)
                    || matches!(node.property, blueprint_editor::NodeProperty::Boolean(_))
                    || self.state.borrow().selection.selected == Some(id)
                        && previous_value_click.is_some_and(|(last, at, previous)| {
                            last == id
                                && Instant::now().duration_since(at).as_millis() <= 450
                                && previous.distance(point) <= 8.
                        }),
            },
        ))
    }

    fn hit_node_value(
        &self,
        document: &BlueprintEditor,
        node: &BlueprintNode,
        point: Vec2,
        origin: Vec2,
        scale: f32,
    ) -> Option<(NodeId, Rect, Option<usize>)> {
        if node.template == blueprint_editor::NodeTemplate::Timeline
            && self.hit_pin(document, point, origin, scale).is_none()
        {
            return Some((node.id, self.node_rect(node, origin, scale), None));
        }
        if (matches!(
            node.template,
            blueprint_editor::NodeTemplate::PrintString
                | blueprint_editor::NodeTemplate::MathExpression
        ) || BlueprintPaint::compact_size(node).is_some())
            && let Some(hit) = (0..node.pin_count()).find_map(|index| {
                self.input_chip(document, node, index, origin, scale)
                    .filter(|rect| contains(*rect, point))
                    .map(|rect| (node.id, rect, Some(index)))
            })
        {
            return Some(hit);
        }
        if Self::has_variable_declaration(node)
            && self.hit_pin(document, point, origin, scale).is_none()
        {
            return Some((node.id, self.node_rect(node, origin, scale), None));
        }
        let painted = {
            let state = self.state.borrow();
            self.previewed_node(node, &state)
        };
        let drawn = painted.as_ref().unwrap_or(node);
        BlueprintPaint::value_rect(drawn, self.node_position(node), origin, scale)
            .filter(|rect| {
                contains(*rect, point)
                    && (node.template != blueprint_editor::NodeTemplate::Boolean
                        || contains(BlueprintPaint::boolean_switch_rect(*rect, scale), point))
                    || drawn.template == blueprint_editor::NodeTemplate::MathExpression
                        && point.y <= rect.min.y
                        && self.hit_pin(document, point, origin, scale).is_none()
            })
            .map(|rect| (node.id, rect, None))
    }

    fn arm_canvas_gesture(
        &mut self,
        ctx: &mut EventContext<'_>,
        document: &Arc<BlueprintEditor>,
        point: Vec2,
        (origin, scale): (Vec2, f32),
        CanvasHit {
            selected,
            hit_pin,
            value_click,
        }: CanvasHit,
        duplicate: bool,
    ) {
        let context = {
            let s = self.state.borrow();
            s.author.context.filter(|_| {
                !s.read_only
                    && !s.busy
                    && s.pending.pending_move.is_none()
                    && s.pending.pending_field.is_none()
                    && s.pending.pending_wire.is_none()
            })
        };
        if let Some(context) = context
            && self.interaction.queued_drags.is_empty()
            && let Some(geometry) = self.capture_gesture_geometry(context)
        {
            self.interaction.gesture_geometry = Some(geometry);
            if let Some((node, pin)) = hit_pin.filter(|_| {
                self.state
                    .borrow()
                    .operation_reason("blueprint.pin_connect")
                    .is_none()
            }) {
                self.interaction.gesture = Some(Gesture::Wire {
                    transfer: None,
                    context,
                    node,
                    pin,
                    pointer: point,
                    origin,
                    scale,
                });
            } else if let Some(node) = selected.and_then(|id| document.node(id)).filter(|_| {
                self.state
                    .borrow()
                    .operation_reason(if duplicate {
                        "blueprint.nodes_duplicate"
                    } else {
                        "blueprint.nodes_move"
                    })
                    .is_none()
            }) {
                self.interaction.gesture = Some(Gesture::Node {
                    duplicate,
                    context,
                    node: node.id,
                    start: node.position,
                    position: node.position,
                    others: self
                        .drag_others(node.id, document)
                        .into_iter()
                        .map(|(id, n)| (id, n.position))
                        .collect(),
                    pointer: point,
                    origin,
                    scale,
                    dragging: false,
                    value_click,
                });
            }
        }
        if !duplicate
            && self.interaction.gesture.is_none()
            && hit_pin.is_none()
            && let Some(node) = selected.and_then(|id| document.node(id))
        {
            self.begin_deferred_drag(node, point, origin, scale);
        }
        if let Some(Gesture::Node { node, others, .. }) = &self.interaction.gesture {
            let mut nodes = Vec::with_capacity(1 + others.len());
            nodes.push(*node);
            nodes.extend(others.keys().copied());
            self.vfx
                .begin_node_grab(*node, nodes, self.colors().palette.accent);
            self.dirty = true;
        } else if let Some(deferred) = self
            .interaction
            .deferred_drag
            .as_ref()
            .filter(|d| !d.released)
        {
            let mut nodes = Vec::with_capacity(1 + deferred.others.len());
            nodes.push(deferred.expected.id);
            nodes.extend(deferred.others.keys().copied());
            self.vfx
                .begin_node_grab(deferred.expected.id, nodes, self.colors().palette.accent);
            self.dirty = true;
        }
        if self.interaction.gesture.is_some()
            || self
                .interaction
                .deferred_drag
                .as_ref()
                .is_some_and(|d| !d.released)
        {
            self.clear_hover();
            ctx.capture_pointer();
            log::debug!(target: "cell_editor::blueprint_drag", "begin captured gesture: node={:?} context={:?}", selected, context);
        } else if selected.is_some() {
            let state = self.state.borrow();
            log::debug!(target: "cell_editor::blueprint_drag",
                        "press not armed: node={:?} busy={} readonly={} pending_move={} pending_field={} pending_wire={} command_context={:?} author_context={:?} painted_camera={:?}",
                        selected, state.busy, state.read_only, state.pending.pending_move.is_some(),
                        state.pending.pending_field.is_some(), state.pending.pending_wire.is_some(), state.author.context,
                        state.author.author_context, state.viewport.painted_canvas);
        }
    }

    pub(in crate::blueprint_surface) fn remember_gesture_selection(&mut self) {
        let s = self.state.borrow();
        self.interaction.gesture_selection =
            Some((s.selection.selected, s.selection.selected_nodes.clone()));
    }

    pub(super) fn apply_pointer_selection(&mut self, ctx: &mut EventContext<'_>, selected: Option<NodeId>) {
        {
            let mut s = self.state.borrow_mut();
            if matches!(self.kind, Kind::Canvas)
                && selected.is_some_and(|id| {
                    s.selection.selected_nodes.len() > 1 && s.selection.selected_nodes.contains(&id)
                })
            {
                s.selection.actions.clear();
                s.selection.selection_actions.clear();
                s.select_target(selected, editor_input::SelectionIntent::Add);
            } else {
                s.select_target(selected, editor_input::SelectionIntent::Replace);
            }
        }
        if self.interaction.gesture.is_some() {
            self.remember_gesture_selection();
        }
        if matches!(self.interaction.gesture, Some(Gesture::Node { .. }))
            || self
                .interaction
                .deferred_drag
                .as_ref()
                .is_some_and(|d| !d.released)
        {
            ctx.set_cursor_icon(eui::CursorIcon::Grabbing);
        } else if matches!(self.interaction.gesture, Some(Gesture::Wire { .. })) {
            ctx.set_cursor_icon(eui::CursorIcon::Hidden);
        }
        ctx.request_focus();
        ctx.request_paint();
        ctx.stop_propagation();
    }
}

struct CanvasHit {
    selected: Option<NodeId>,
    hit_pin: Option<(NodeId, usize)>,
    value_click: Option<NodeValueClick>,
}
