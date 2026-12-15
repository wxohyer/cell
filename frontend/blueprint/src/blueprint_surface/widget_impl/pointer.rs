//! 指针路由按菜单、组织控件、框选与延迟拖动、普通手势的顺序分派。
//! Update 只改变相机、悬停或本地草稿。

use super::*;
use editor_input::{PointerIntent, PointerPhase};

impl View {
    pub(super) fn route_pointer(
        &mut self,
        ctx: &mut EventContext<'_>,
        pointer: &PointerIntent,
        document: &Arc<BlueprintEditor>,
    ) {
        if matches!(self.kind, Kind::Canvas) {
            if matches!(
                self.interaction.gesture,
                Some(Gesture::SpawnNode { .. } | Gesture::BooleanSwitch { .. })
            ) && matches!(pointer.phase, PointerPhase::Begin | PointerPhase::End)
                && pointer.button != eui::PointerButton::Primary
            {
                ctx.stop_propagation();
                return;
            }
            if pointer.phase == PointerPhase::Update
                && (self.interaction.marquee.is_some()
                    || matches!(
                        self.interaction.gesture,
                        Some(Gesture::Node { .. } | Gesture::Wire { .. })
                    ))
            {
                self.interaction.edge_pointer = Some(pointer.position);
                self.state.borrow_mut().viewport.pan_inertia_active = true;
            }
            if self.route_context_request(ctx, pointer, document)
                || self.handle_organization_region(ctx, pointer, document)
                || self.handle_organization_point(ctx, pointer, document)
                || self.organization_context_release(ctx, pointer, document)
                || self.handle_pointer_intents(ctx, pointer)
            {
                return;
            }
            match pointer.phase {
                PointerPhase::Cancel | PointerPhase::Leave => {
                    ctx.set_cursor_icon(eui::CursorIcon::Default);
                    self.interaction.gesture = None;
                    self.vfx.end_node_grab();
                    let was_drag = self.interaction.drag.take().is_some();
                    self.camera.drag_velocity_sample = None;
                    self.camera.hovered_return_pill = false;
                    if was_drag && self.pan_overscroll(document).length_squared() > 0.01 {
                        self.camera.pan_bouncing = true;
                        self.state.borrow_mut().viewport.pan_inertia_active = true;
                    }
                    self.clear_hover();
                    self.dirty = true;
                    ctx.release_pointer();
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
                PointerPhase::Update => self.update_canvas_pointer(ctx, pointer.position, document),
                PointerPhase::End => self.release_canvas_pointer(ctx, pointer.position, document),
                PointerPhase::Begin => self.begin_pointer(ctx, pointer, document),
                PointerPhase::Enter => {}
            }
        } else if pointer.phase == PointerPhase::Begin {
            self.begin_pointer(ctx, pointer, document);
        }
    }

    fn route_context_request(
        &mut self,
        ctx: &mut EventContext<'_>,
        pointer: &PointerIntent,
        document: &Arc<BlueprintEditor>,
    ) -> bool {
        if !self.state.borrow().debug_surface.graph_trial
            && self
                .org
                .organization_region_draft
                .as_ref()
                .is_none_or(|draft| draft.submitted)
            && let Some(position) = editor_input::context_request_position(pointer)
        {
            let (origin, scale) = self.transform(document);
            let node = self.context_menu_node(document, position, origin, scale);
            if let Some(node) = node {
                let flow_pin = self.hit_pin(document, position, origin, scale).and_then(
                    |(node_id, pin_index)| {
                        let target = document.node(node_id)?;
                        BlueprintPaint::removable_flow_output_pin(target, pin_index)
                            .map(|(key, label)| (node_id, key, label))
                    },
                );
                self.state.borrow_mut().context_flow_pin = flow_pin;
                if self.open_event_once_menu(node, position) {
                    ctx.request_layout();
                    ctx.request_focus_for(self.inline_editor.event_once_menu.id());
                    ctx.stop_propagation();
                    return true;
                }
                self.state.borrow_mut().context_flow_pin = None;
            }
            if self.blank_canvas_point(document, position)
                && !self.state.borrow().can_open_node_search()
            {
                self.blocked_search_secondary = Some(position);
                self.org.organization_secondary_start = None;
            } else {
                self.blocked_search_secondary = None;
                self.org.organization_secondary_start = self
                    .state
                    .borrow()
                    .author
                    .context
                    .map(|context| (position, context));
            }
        }
        if let Some(start) = self.blocked_search_secondary {
            if matches!(pointer.phase, PointerPhase::Cancel | PointerPhase::Leave)
                || pointer.position.distance(start) > 4.
            {
                self.blocked_search_secondary = None;
            } else if pointer.phase == PointerPhase::End
                && pointer.button == eui::PointerButton::Secondary
            {
                self.blocked_search_secondary = None;
                self.interaction.drag = None;
                ctx.release_pointer();
                self.state.borrow_mut().deny_operation(NODE_CREATE);
                ctx.request_paint();
                ctx.stop_propagation();
                return true;
            }
        }
        false
    }

    fn context_menu_node(
        &self,
        document: &BlueprintEditor,
        position: Vec2,
        origin: Vec2,
        scale: f32,
    ) -> Option<NodeId> {
        let s = self.state.borrow();
        document
            .nodes
            .iter()
            .rev()
            .find(|node| {
                crate::organization_view::node_visible(document, s.org.group_scope, node.id)
                    && contains(self.node_rect(node, origin, scale), position)
            })
            .filter(|node| {
                s.debug_surface.debug.context.is_some()
                    || matches!(
                        node.template,
                        blueprint_editor::NodeTemplate::BeginPlay
                            | blueprint_editor::NodeTemplate::InputEvent
                    )
                    || (node.template == blueprint_editor::NodeTemplate::GetBinding
                        && s.widget_refs.widget_reference_context == s.author.context
                        && s.widget_refs
                            .widget_reference_capabilities
                            .contains_key(&node.id))
            })
            .map(|node| node.id)
    }

    fn update_canvas_pointer(
        &mut self,
        ctx: &mut EventContext<'_>,
        point: Vec2,
        document: &Arc<BlueprintEditor>,
    ) {
        if let Some(previous) = self.interaction.drag {
            let delta = point - previous;
            self.interaction.drag = Some(point);
            let applied = self.apply_rubber_band_pan(delta, document);
            self.camera.drag_velocity_sample = Some((Instant::now(), applied));
            self.camera.hovered_return_pill = false;
            self.clear_hover();
            self.dirty = true;
            ctx.request_paint();
            ctx.stop_propagation();
            return;
        }
        self.interaction.drag = None;
        if matches!(self.interaction.gesture, Some(Gesture::Node { .. })) {
            ctx.set_cursor_icon(eui::CursorIcon::Grabbing);
        } else if matches!(self.interaction.gesture, Some(Gesture::Wire { .. })) {
            ctx.set_cursor_icon(eui::CursorIcon::Hidden);
        }
        if let Some(gesture) = &mut self.interaction.gesture {
            match gesture {
                Gesture::Node {
                    start,
                    position,
                    pointer: down,
                    scale,
                    dragging,
                    value_click,
                    ..
                } => {
                    *dragging |= (point - *down).length_squared() >= 16.;
                    if *dragging {
                        // 移动优先于点击/编辑，即使指针回到原处。
                        *value_click = None;
                        self.inline_editor.last_value_click = None;
                        *position = *start + (point - *down) / *scale;
                    }
                }
                Gesture::Wire {
                    pointer: end,
                    transfer,
                    ..
                } => {
                    if let Some(transfer) = transfer {
                        transfer.update(point);
                    }
                    if self
                        .org
                        .last_organization_click
                        .is_some_and(|(_, _, down)| point.distance(down) > 8.)
                    {
                        self.org.last_organization_click = None;
                    }
                    *end = point;
                }
                Gesture::SpawnNode { start, dragged, .. }
                | Gesture::BooleanSwitch { start, dragged, .. } => {
                    *dragged |= (point - *start).length_squared() >= 16.;
                }
                Gesture::Disconnect { .. } | Gesture::DisconnectWire { .. } => {}
            }
            self.dirty = true;
            ctx.request_paint();
            ctx.stop_propagation();
        } else if self.inline_editor.field.is_none() {
            let pill_hovered = self.return_pill_visible(document)
                && contains(camera_motion::return_to_nodes_pill_rect(self.bounds), point);
            if self.camera.hovered_return_pill != pill_hovered {
                self.camera.hovered_return_pill = pill_hovered;
                self.dirty = true;
                ctx.request_paint();
            }
            if pill_hovered {
                ctx.set_cursor_icon(eui::CursorIcon::Pointer);
                self.clear_hover();
                return;
            }
            let (origin, scale) = self.transform(document);
            if self.update_hover(document, point, origin, scale) {
                ctx.request_paint();
            }
            let hovered_foreground =
                self.hover.hovered_pin.is_some() || self.hover.hovered_node.is_some();
            self.update_organization_cursor(
                ctx,
                document,
                point,
                origin,
                scale,
                hovered_foreground,
            );
        }
    }
}
