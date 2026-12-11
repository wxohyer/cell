//! 固定 Pin 样本和只读画布拖动共用正式连线的绘制入口。

use super::*;

pub(super) struct WireVisualPointer {
    pub(super) node: NodeId,
    pub(super) pin: usize,
    pub(super) pointer: Vec2,
    pub(super) target: Option<(NodeId, usize)>,
}

impl PinEffectsDrag {
    fn valid(
        &self,
        document: &Arc<BlueprintEditor>,
        state: &State,
        bounds: Rect,
        transform: (Vec2, f32),
    ) -> bool {
        state.read_only
            && state.pin_effects.manual
            && Arc::as_ptr(document) == self.document.as_ptr()
            && self.bounds == bounds
            && (self.origin, self.scale) == transform
            && self.scope == state.org.group_scope
    }
}

impl View {
    pub(super) fn wire_visual_pointer(
        &self,
        document: &Arc<BlueprintEditor>,
        state: &State,
        (origin, scale): (Vec2, f32),
    ) -> Option<WireVisualPointer> {
        if let Some(Gesture::Wire {
            node, pin, pointer, ..
        }) = self.interaction.gesture.as_ref()
            && self.gesture_at_presented_bounds()
        {
            return Some(WireVisualPointer {
                node: *node,
                pin: *pin,
                pointer: *pointer,
                target: None,
            });
        }
        if let Some(drag) = &self.interaction.pin_effects_drag
            && drag.valid(document, state, self.bounds, (origin, scale))
        {
            return Some(WireVisualPointer {
                node: drag.node,
                pin: drag.pin,
                pointer: drag.pointer,
                target: None,
            });
        }
        let (owner, preview) = state.pin_effects.preview.as_ref()?;
        if Arc::as_ptr(document) != owner.as_ptr()
            || !crate::organization_view::node_visible(
                document,
                state.org.group_scope,
                preview.source_node,
            )
            || !crate::organization_view::node_visible(
                document,
                state.org.group_scope,
                preview.target_node,
            )
        {
            return None;
        }
        let target = document.node(preview.target_node)?;
        let pointer =
            self.pin_position(target, preview.target_pin, origin, scale) + preview.offset * scale;
        contains(self.bounds, pointer).then_some(WireVisualPointer {
            node: preview.source_node,
            pin: preview.source_pin,
            pointer,
            target: Some((preview.target_node, preview.target_pin)),
        })
    }

    pub(super) fn cancel_stale_pin_effects_drag(&mut self) {
        let stale = self
            .interaction
            .pin_effects_drag
            .as_ref()
            .is_some_and(|drag| {
                let state = self.state.borrow();
                state.author.document.as_ref().is_none_or(|document| {
                    !drag.valid(document, &state, self.bounds, self.transform(document))
                })
            });
        if stale {
            self.interaction.pin_effects_drag = None;
            self.interaction.release_pointer_pending = true;
            self.dirty = true;
        }
    }

    pub(super) fn handle_pin_effects_pointer(
        &mut self,
        ctx: &mut EventContext<'_>,
        pointer: &editor_input::PointerIntent,
        document: &Arc<BlueprintEditor>,
    ) -> bool {
        use editor_input::PointerPhase;

        if let Some(drag) = &mut self.interaction.pin_effects_drag {
            match pointer.phase {
                PointerPhase::Update => drag.pointer = pointer.position,
                PointerPhase::End if pointer.button == eui::PointerButton::Primary => {
                    self.interaction.pin_effects_drag = None;
                }
                PointerPhase::Cancel | PointerPhase::Leave => {
                    self.interaction.pin_effects_drag = None
                }
                _ => {}
            }
            if self.interaction.pin_effects_drag.is_none() {
                ctx.set_cursor_icon(eui::CursorIcon::Default);
                ctx.release_pointer();
            } else {
                ctx.set_cursor_icon(eui::CursorIcon::Hidden);
            }
        } else {
            if pointer.phase != PointerPhase::Begin
                || pointer.button != eui::PointerButton::Primary
                || self.interaction.drag.is_some()
                || self.interaction.marquee.is_some()
            {
                return false;
            }
            let state = self.state.borrow();
            let (origin, scale) = self.transform(document);
            if !state.read_only
                || !state.pin_effects.manual
                || self.painted.get() != state.epoch
                || !state.viewport.painted_canvas.is_some_and(|painted| {
                    painted.widget == self.id
                        && painted.bounds == self.bounds
                        && painted.origin == origin
                        && painted.scale == scale
                })
            {
                return false;
            }
            let scope = state.org.group_scope;
            drop(state);
            let Some((node, pin)) = self.hit_pin(document, pointer.position, origin, scale) else {
                return false;
            };
            self.interaction.pin_effects_drag = Some(PinEffectsDrag {
                document: Arc::downgrade(document),
                node,
                pin,
                pointer: pointer.position,
                bounds: self.bounds,
                origin,
                scale,
                scope,
            });
            self.camera.pan_inertia.cancel();
            self.clear_hover();
            ctx.set_cursor_icon(eui::CursorIcon::Hidden);
            ctx.capture_pointer();
            ctx.request_focus();
        }
        self.dirty = true;
        ctx.request_paint();
        ctx.stop_propagation();
        true
    }
}
