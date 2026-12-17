//! 使用松手位置结束手势。只有通过当前上下文和能力校验的变化才进入编辑队列。

use super::*;

impl View {
    pub(super) fn release_canvas_pointer(
        &mut self,
        ctx: &mut EventContext<'_>,
        point: Vec2,
        document: &Arc<BlueprintEditor>,
    ) {
        if self.interaction.drag.take().is_some() {
            let sample = self.camera.drag_velocity_sample.take();
            let overscroll = self.pan_overscroll(document);
            if overscroll.length_squared() > 0.01 {
                self.camera.pan_inertia.cancel();
                self.camera.pan_bouncing = true;
                self.state.borrow_mut().viewport.pan_inertia_active = true;
                self.dirty = true;
                ctx.request_paint();
            } else if let Some((at, applied)) = sample
                && Instant::now().duration_since(at).as_millis() <= 60
                && applied.length_squared() >= 16.0
            {
                camera_motion::push_pan_inertia(&mut self.camera.pan_inertia, applied);
                if self.camera.pan_inertia.is_active() {
                    self.state.borrow_mut().viewport.pan_inertia_active = true;
                    self.dirty = true;
                    ctx.request_paint();
                }
            }
            ctx.release_pointer();
            ctx.stop_propagation();
            return;
        }
        self.update_node_drag_position(document, point);
        if let Some(gesture) = self.interaction.gesture.take() {
            self.interaction.edge_pointer = None;
            self.vfx.end_node_grab();
            ctx.set_cursor_icon(eui::CursorIcon::Default);
            self.interaction.gesture_geometry = None;
            let context = gesture.context();
            let denied = if self.editable(context)
                && let Some(kind) = self.resolve_gesture(ctx, document, point, gesture)
            {
                !self.stage_gesture_edit(context, kind)
            } else {
                false
            };
            if !denied {
                self.dirty = true;
            }
            ctx.release_pointer();
            ctx.request_paint();
            ctx.stop_propagation();
            if denied {
                return;
            }
        }
        if self.interaction.gesture.is_none() && self.inline_editor.field.is_none() {
            let (origin, scale) = self.transform(document);
            self.update_hover(document, point, origin, scale);
        }
    }

    fn stage_gesture_edit(
        &mut self,
        context: BlueprintEditContext,
        kind: BlueprintEditKind,
    ) -> bool {
        let operation = operation_for_edit(&kind);
        let mut s = self.state.borrow_mut();
        if s.deny_operation(operation) {
            return false;
        }
        if let Some(pending) = PendingMove::from_kind(context, &kind) {
            // 没有 Update 时，End 也可以携带全部位移。
            self.inline_editor.last_value_click = None;
            s.pending.pending_move = Some(pending);
        }
        s.stage_wire(context, &kind);
        s.edits.push(BlueprintEditAction { context, kind });
        true
    }

    fn resolve_gesture(
        &mut self,
        ctx: &mut EventContext<'_>,
        document: &Arc<BlueprintEditor>,
        point: Vec2,
        gesture: Gesture,
    ) -> Option<BlueprintEditKind> {
        let context = gesture.context();
        match gesture {
            Gesture::BooleanSwitch {
                node,
                track,
                start,
                dragged,
                ..
            } => {
                if !dragged && (point - start).length_squared() < 16. && contains(track, point) {
                    self.toggle_boolean(document.node(node)?, context);
                }
                None
            }
            Gesture::Node {
                duplicate,
                node,
                start,
                others,
                pointer: down,
                position,
                scale,
                dragging,
                value_click,
                ..
            } => {
                let delta = point - down;
                let offset = if self.state.borrow().node_alignment.snapping {
                    position - start
                } else {
                    delta / scale
                };
                if dragging || delta.length_squared() >= 16. {
                    self.inline_editor.last_value_click = None;
                    (position != start && position.x.is_finite() && position.y.is_finite()).then(
                        || {
                            if duplicate {
                                return BlueprintEditKind::DuplicateMany {
                                    nodes: std::iter::once(node)
                                        .chain(others.into_keys())
                                        .collect(),
                                    offset,
                                };
                            }
                            if others.is_empty()
                                && let Some(insert) =
                                    self.insert_on_wire(document, node, position, point)
                            {
                                return insert;
                            }
                            node_move_kind(
                                node,
                                position,
                                others.into_iter().map(|(id, p)| (id, p + offset)).collect(),
                            )
                        },
                    )
                } else {
                    if let Some(click) = value_click {
                        self.release_node_value(ctx, document, context, node, down, click);
                    }
                    None
                }
            }
            Gesture::Wire {
                node,
                pin,
                origin,
                scale,
                transfer,
                ..
            } => {
                if let Some(source) = transfer {
                    self.finish_wire_transfer(document, (node, pin), source, point, (origin, scale))
                } else {
                    self.release_wire(ctx, document, context, (node, pin), point, (origin, scale))
                }
            }
            Gesture::SpawnNode {
                template,
                start,
                position,
                dragged,
                ..
            } => {
                if dragged
                    || (point - start).length_squared() >= 16.
                    || !contains(self.bounds, point)
                    || !self.blank_canvas_point(document, point)
                {
                    return None;
                }
                let candidate = self.state.borrow().quick_create_candidate(template)?;
                if template == blueprint_editor::NodeTemplate::BeginPlay {
                    // 入口属于事件图。主图已带启动入口时，定位它而不是新增第二个。
                    if document
                        .nodes
                        .iter()
                        .any(|n| n.template == blueprint_editor::NodeTemplate::FunctionEntry)
                    {
                        return None;
                    }
                    let entry = {
                        let state = self.state.borrow();
                        if let Some(metadata) = state.qualified_inspector_metadata() {
                            let GraphTarget::Definition { graph, .. } = context.graph;
                            if metadata
                                .definition
                                .main_event_graph
                                .is_some_and(|main| main != graph)
                            {
                                return None;
                            }
                            metadata.definition.handlers.iter().find_map(|handler| {
                                (handler.graph == graph && handler.host_event == "blueprint.ready")
                                    .then_some(handler.entry)
                                    .filter(|id| document.node(*id).is_some())
                            })
                        } else {
                            document
                                .nodes
                                .iter()
                                .find(|n| n.template == template)
                                .map(|n| n.id)
                        }
                    };
                    if let Some(entry) = entry {
                        self.apply_pointer_selection(ctx, Some(entry));
                        let mut state = self.state.borrow_mut();
                        state.viewport.pending_focus_node = Some(entry);
                        state.viewport.pan_inertia_active = true;
                        return None;
                    }
                }
                Some(candidate.edit(position))
            }
            Gesture::DisconnectWire { node, pin, .. } => {
                let (origin, scale) = self.transform(document);
                (self.hit_wire(document, point, origin, scale) == Some((node, pin)))
                    .then(|| {
                        document
                            .node(node)?
                            .pin_id(pin)
                            .map(|pin| BlueprintEditKind::Disconnect { node, pin })
                    })
                    .flatten()
            }
            Gesture::Disconnect { node, pin, .. } => {
                let (origin, scale) = self.transform(document);
                (self.hit_pin(document, point, origin, scale) == Some((node, pin)))
                    .then(|| {
                        document
                            .node(node)?
                            .pin_id(pin)
                            .map(|pin| BlueprintEditKind::Disconnect { node, pin })
                    })
                    .flatten()
            }
        }
    }

    fn release_node_value(
        &mut self,
        ctx: &mut EventContext<'_>,
        document: &BlueprintEditor,
        context: BlueprintEditContext,
        node: NodeId,
        down: Vec2,
        click: NodeValueClick,
    ) {
        if !click.activate {
            self.inline_editor.last_value_click = Some((node, Instant::now(), down));
            return;
        }
        let Some(target) = document.node(node) else {
            return;
        };
        if let Some(index) = click.input {
            self.begin_numeric_input(target, index, context, click.anchor, ctx);
        } else if target.template == blueprint_editor::NodeTemplate::Timeline {
            let mut s = self.state.borrow_mut();
            s.timeline_edit_requests
                .push(TimelineEditRequest { context, node });
            s.epoch = s.epoch.wrapping_add(1);
        } else if Self::has_variable_declaration(target) {
            self.state.borrow_mut().variable_declaration = Some((context, node));
        } else if let Some(spec) = BlueprintPaint::inline_value_field(target) {
            let lease = FieldLease {
                context,
                node,
                field: spec.field,
            };
            if matches!(target.property, blueprint_editor::NodeProperty::Boolean(_)) {
                self.toggle_boolean(target, context);
            } else {
                self.begin_field_at(lease, spec.value, click.anchor, ctx);
            }
        }
    }

    fn toggle_boolean(&mut self, target: &BlueprintNode, context: BlueprintEditContext) {
        let blueprint_editor::NodeProperty::Boolean(checked) = &target.property else {
            return;
        };
        // Branch 只修改条件默认值，已有的输入连线保持不变。
        self.inline_editor.last_value_click = None;
        let value = (!*checked).to_string();
        let lease = FieldLease {
            context,
            node: target.id,
            field: Field::Value,
        };
        if let Ok(kind) = parse_field(target, lease.field, &value) {
            let mut state = self.state.borrow_mut();
            if !state.deny_operation(operation_for_edit(&kind)) {
                state.queue_field(lease, value, kind);
            }
        }
    }

    fn release_wire(
        &mut self,
        ctx: &mut EventContext<'_>,
        document: &Arc<BlueprintEditor>,
        context: BlueprintEditContext,
        (node, pin): (NodeId, usize),
        point: Vec2,
        (origin, scale): (Vec2, f32),
    ) -> Option<BlueprintEditKind> {
        let candidate = self.wire_candidate(document, node, pin, point, origin, scale);
        if candidate.is_none()
            && contains(self.bounds, point)
            && self.blank_canvas_point(document, point)
            && let Some(source) = document.node(node)
            && {
                let state = self.state.borrow();
                state.can_create_connected()
                    || (state.can_connect_host() && state.wire_object_kind(source, pin).is_some())
            }
            && source.pin(pin).is_some_and(|p| {
                p.direction == PinDirection::Output
                    || !document
                        .connections
                        .iter()
                        .any(|e| e.to_node == node && e.to_pin == pin)
            })
            && self.open_node_search(point, ctx)
        {
            self.node_search.restrict_to_pin(source, pin);
        }
        let candidate = candidate?;
        if !candidate.compatible {
            self.state
                .borrow_mut()
                .ui_feedback
                .push("无法连接：请选择方向相反且类型兼容的引脚".into());
            return None;
        }
        let other = candidate.node;
        let other_pin = candidate.pin;
        let first = document.node(node)?;
        let second = document.node(other)?;
        let a = first.pin(pin)?;
        let b = second.pin(other_pin)?;
        if node == other || a.direction == b.direction {
            return None;
        }
        let (from, fp, to, tp) = if a.direction == PinDirection::Output {
            (first, pin, second, other_pin)
        } else {
            (second, other_pin, first, pin)
        };
        if !wire_feedback::pin_types_compatible(
            self.state
                .borrow()
                .inspector
                .inspector_metadata
                .as_ref()
                .map(|metadata| metadata.definition.as_ref()),
            to.pin(tp)?.data_type,
            from.pin(fp)?.data_type,
        ) {
            return None;
        }
        let data_type = from.pin(fp)?.data_type;
        if document.connections.contains(&BlueprintConnection {
            from_node: from.id,
            from_pin: fp,
            to_node: to.id,
            to_pin: tp,
            data_type,
        }) {
            return None;
        }
        let from_pin = from.pin_id(fp)?;
        let to_pin = to.pin_id(tp)?;
        let target_type = to.pin(tp)?.data_type;
        let start_tip = crate::blueprint_paint::WireFusion::magnetic_tip_with_config(
            point,
            candidate.position,
            scale,
            self.state
                .borrow()
                .pin_effects
                .tuning
                .fusion
                .for_pin(data_type),
        );
        self.interaction.released_fusion = Some(ReleasedFusion {
            context,
            node: other,
            pin: second.pin_id(other_pin)?,
            pointer: start_tip,
            endpoint: candidate.position,
            origin,
            scale,
            bounds: self.bounds,
            elapsed: 0.,
            data_type,
            target_type,
            edge: (from.id, from_pin, to.id, to_pin),
            fixed: self.pin_position(first, pin, origin, scale),
            output_drag: a.direction == PinDirection::Output,
        });
        Some(BlueprintEditKind::Connect {
            from_node: from.id,
            from_pin,
            to_node: to.id,
            to_pin,
        })
    }
}
