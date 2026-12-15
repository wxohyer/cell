//! Temporary wire edits are hit-tested against the displayed graph. Only a
//! successful release can produce an author intent.
use super::*;
use blueprint_editor::{PinType, author_commands::WireChange, behavior::graph_actions::OPERATION};
type Endpoint = (NodeId, usize);

#[derive(Clone, Copy, Debug)]
pub(super) struct Transfer {
    pub(super) endpoint: Endpoint,
    start: Vec2,
    disconnect_on_click: bool,
}

impl Transfer {
    pub(super) fn update(&mut self, point: Vec2) {
        self.disconnect_on_click &= (point - self.start).length_squared() < 16.;
    }
}

fn transfer_requested(pointer: &editor_input::PointerIntent) -> bool {
    pointer.phase == editor_input::PointerPhase::Begin
        && pointer.button == eui::PointerButton::Primary
        && !pointer.modifiers.shift
        && !pointer.modifiers.alt
        && (pointer.modifiers.command || pointer.modifiers.control)
}

fn stable(document: &BlueprintEditor, (node, index): Endpoint) -> Option<(NodeId, BlueprintPinId)> {
    Some((node, document.node(node)?.pin_id(index)?))
}

impl View {
    pub(super) fn begin_wire_transfer(
        &mut self,
        ctx: &mut EventContext<'_>,
        pointer: &editor_input::PointerIntent,
        document: &Arc<BlueprintEditor>,
    ) -> bool {
        if !transfer_requested(pointer) || !self.interaction.queued_drags.is_empty() {
            return false;
        }
        let (context, actions) = {
            let state = self.state.borrow();
            if state.operation_reason(OPERATION).is_some()
                || state.operation_reason("blueprint.pin_disconnect").is_some()
                || state.operation_reason("blueprint.pin_connect").is_some()
            {
                return false;
            }
            (state.author.context, state.input_actions)
        };
        let Some(geometry) = context.and_then(|c| self.capture_gesture_geometry(c)) else {
            return false;
        };
        let CanvasGeometry {
            context,
            origin,
            scale,
            ..
        } = geometry;
        let Some(endpoint) = self.hit_pin(document, pointer.position, origin, scale) else {
            return false;
        };
        let mut edges = document.connections.iter().filter_map(|edge| {
            let a = (edge.from_node, edge.from_pin);
            let b = (edge.to_node, edge.to_pin);
            if a == endpoint {
                Some(b)
            } else if b == endpoint {
                Some(a)
            } else {
                None
            }
        });
        // A pin with several edges has no unambiguous free end. Preserve
        // its configured disconnect gesture instead of choosing an arbitrary edge.
        let Some((node, pin)) = edges.next() else {
            return false;
        };
        if edges.next().is_some() {
            return false;
        }
        let transfer = Transfer {
            endpoint,
            start: pointer.position,
            disconnect_on_click: editor_input::disconnect_requested(
                actions.disconnect,
                actions.disconnect_modifiers,
                pointer,
                actions.author_shortcuts_managed,
            ),
        };
        self.interaction.gesture = Some(Gesture::Wire {
            transfer: Some(transfer),
            context,
            node,
            pin,
            pointer: pointer.position,
            origin,
            scale,
        });
        self.interaction.gesture_geometry = Some(geometry);
        self.remember_gesture_selection();
        self.clear_hover();
        self.dirty = true;
        ctx.capture_pointer();
        ctx.request_focus();
        ctx.request_paint();
        ctx.stop_propagation();
        true
    }

    pub(super) fn finish_wire_transfer(
        &self,
        document: &BlueprintEditor,
        fixed: Endpoint,
        mut transfer: Transfer,
        point: Vec2,
        (origin, scale): (Vec2, f32),
    ) -> Option<BlueprintEditKind> {
        transfer.update(point);
        if !contains(self.bounds, point) {
            return None;
        }
        let previous = stable(document, transfer.endpoint)?;
        if self.hit_pin(document, point, origin, scale) == Some(transfer.endpoint) {
            return transfer
                .disconnect_on_click
                .then_some(BlueprintEditKind::Disconnect {
                    node: previous.0,
                    pin: previous.1,
                });
        }
        let candidate = self.wire_candidate(document, fixed.0, fixed.1, point, origin, scale)?;
        let end = (candidate.node, candidate.pin);
        if !candidate.compatible || candidate.node == fixed.0 || end == transfer.endpoint {
            return None;
        }
        let source = document.node(fixed.0)?.pin(fixed.1)?;
        let (a, b) = if source.direction == PinDirection::Output {
            (fixed, end)
        } else {
            (end, fixed)
        };
        if document
            .connections
            .iter()
            .any(|edge| (edge.from_node, edge.from_pin) == a && (edge.to_node, edge.to_pin) == b)
        {
            return None;
        }
        let from = stable(document, a)?;
        let to = stable(document, b)?;
        // A fixed flow output or data input already has replace semantics.
        if (source.direction == PinDirection::Output) == (source.data_type == PinType::Flow) {
            return Some(BlueprintEditKind::Connect {
                from_node: from.0,
                from_pin: from.1,
                to_node: to.0,
                to_pin: to.1,
            });
        }
        Some(BlueprintEditKind::Rewire {
            from,
            to,
            change: WireChange::Transfer { previous },
        })
    }

    pub(super) fn paint_wire_insertion(
        &self,
        r: &mut Renderer<'_>,
        document: &Arc<BlueprintEditor>,
    ) {
        let Some(Gesture::Node {
            node,
            position,
            start,
            pointer,
            scale,
            others,
            dragging: true,
            duplicate: false,
            ..
        }) = &self.interaction.gesture
        else {
            return;
        };
        if !others.is_empty() || position == start || !self.gesture_at_presented_bounds() {
            return;
        }
        let point = *pointer + (*position - *start) * *scale;
        if self
            .insert_on_wire(document, *node, *position, point)
            .is_none()
        {
            return;
        }
        let palette = self.colors().palette;
        let size = Vec2::new(106., 28.);
        let at = Vec2::new(
            (point.x + 15.)
                .min(self.bounds.max.x - size.x)
                .max(self.bounds.min.x),
            (point.y - 40.)
                .min(self.bounds.max.y - size.y)
                .max(self.bounds.min.y),
        );
        r.draw_rounded_rect(
            Rect::from_min_max(at, at + size),
            6.,
            Some(palette.surface),
            Some(stroke(palette.accent, 1.5)),
        );
        r.draw_text(
            at + Vec2::new(10., 6.),
            "松手插入连线",
            palette.text,
            13.,
            None,
        );
    }

    pub(super) fn insert_on_wire(
        &self,
        document: &Arc<BlueprintEditor>,
        id: NodeId,
        position: Vec2,
        point: Vec2,
    ) -> Option<BlueprintEditKind> {
        if self.state.borrow().operation_reason(OPERATION).is_some()
            || !contains(self.bounds, point)
        {
            return None;
        }
        let node = document.node(id)?;
        let (origin, scale) = self.transform(document);
        // Use the stationary graph in both phases. The dragged card would
        // otherwise mask the very wire its pointer is trying to hit.
        let edge = {
            let mut cache = self.render_caches.wire_hit_cache.borrow_mut();
            if !cache.prepare_many_scope(document, scale, &[], self.state.borrow().org.group_scope)
            {
                return None;
            }
            cache.hit(point - origin, None)?
        };
        if document
            .connections
            .iter()
            .any(|e| e.from_node == id || e.to_node == id)
        {
            return None;
        }
        let from = (edge.from_node, edge.from_pin);
        let to = (edge.to_node, edge.to_pin);
        let expected = document.node(to.0)?.pin(to.1)?.data_type;
        let state = self.state.borrow();
        let definition = state
            .inspector
            .inspector_metadata
            .as_ref()
            .map(|m| m.definition.as_ref());
        let choose = |direction| {
            (0..node.pin_count()).find_map(|index| {
                let pin = node.pin(index)?;
                if pin.direction != direction || self.hidden_pin(node, index) {
                    return None;
                }
                let (target, source) = if direction == PinDirection::Input {
                    (pin.data_type, edge.data_type)
                } else {
                    (expected, pin.data_type)
                };
                wire_feedback::pin_types_compatible(definition, target, source)
                    .then(|| node.pin_id(index))
                    .flatten()
            })
        };
        Some(BlueprintEditKind::Rewire {
            from: stable(document, from)?,
            to: stable(document, to)?,
            change: WireChange::Insert {
                node: id,
                position,
                input: choose(PinDirection::Input)?,
                output: choose(PinDirection::Output)?,
            },
        })
    }
}
