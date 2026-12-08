use super::*;

pub(super) const SPLITTER_WIDTH: f32 = 6.0;
pub(super) const SOURCE_MIN_WIDTH: f32 = 120.0;
pub(super) const ASSET_MIN_WIDTH: f32 = 160.0;

#[derive(Clone, Copy)]
pub(super) struct SourceSplitterDrag {
    pointer_x: f32,
    width: f32,
    original: Option<f32>,
}

impl ProjectBrowser {
    pub(super) fn source_width_limits(&self) -> (f32, f32) {
        let available = (self.geometry.bounds.width() - SPLITTER_WIDTH).max(0.0);
        let min = SOURCE_MIN_WIDTH.min(available);
        let max = (available - ASSET_MIN_WIDTH).max(min).min(available);
        (min, max)
    }

    pub(super) fn cancel_splitter_drag(&mut self) {
        if let Some(drag) = self.gesture.take_splitter_drag() {
            self.model.state.source_width = drag.original;
            self.layout_dirty = true;
            self.dirty = true;
        }
        self.panes.splitter_hovered = false;
    }

    fn resize_source_to(&mut self, pointer_x: f32) {
        let Some(drag) = self.gesture.active_splitter_drag() else {
            return;
        };
        let (min, max) = self.source_width_limits();
        let width = (drag.width + pointer_x - drag.pointer_x).clamp(min, max);
        if (width - self.geometry.source_bounds.width()).abs() > f32::EPSILON {
            self.model.state.source_width = Some(width);
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub(super) fn handle_splitter_event(
        &mut self,
        ctx: &mut EventContext<'_>,
        event: &UiEvent,
    ) -> bool {
        if !matches!(ctx.phase(), UiEventPhase::Capture | UiEventPhase::Target) {
            return false;
        }
        let cancelled = matches!(&event.kind,
            UiEventKind::Key(key) if key.key == UiKey::Escape)
            || matches!(&event.kind,
                UiEventKind::Focus(focus) if focus.kind == eui::UiFocusEventKind::Out)
            || matches!(&event.kind, UiEventKind::Pointer(pointer)
                if pointer.kind == PointerEventKind::Cancel
                    || !pointer.position.x.is_finite() || !pointer.position.y.is_finite());
        if self.gesture.is_dragging_splitter() && cancelled {
            self.cancel_splitter_drag();
            ctx.release_pointer();
            ctx.request_layout();
            ctx.stop_propagation();
            return true;
        }
        let UiEventKind::Pointer(pointer) = &event.kind else {
            return false;
        };
        let hovered = self.model.state.source_tree_visible
            && self.model.state.asset_view_visible
            && !self.context.menu.is_visible()
            && self.geometry.splitter_bounds.width() > 0.0
            && self.geometry.splitter_bounds.height() > 0.0
            && rect_contains(self.geometry.splitter_bounds, pointer.position);
        if self.panes.splitter_hovered != hovered {
            self.panes.splitter_hovered = hovered;
            self.dirty = true;
            ctx.request_paint();
        }
        if self.gesture.is_dragging_splitter() {
            match pointer.kind {
                PointerEventKind::Move => self.resize_source_to(pointer.position.x),
                PointerEventKind::Up if pointer.button == PointerButton::Primary => {
                    self.resize_source_to(pointer.position.x);
                    let drag = self.gesture.take_splitter_drag().expect("active splitter drag");
                    if self.model.state.source_width != drag.original {
                        ctx.emit_action(UiActionKind::ViewChanged);
                    }
                    ctx.release_pointer();
                    self.dirty = true;
                }
                _ => {}
            }
            ctx.set_cursor_icon(eui::CursorIcon::EwResize);
            ctx.request_layout();
            ctx.stop_propagation();
            return true;
        }
        if hovered {
            ctx.set_cursor_icon(eui::CursorIcon::EwResize);
            if pointer.kind == PointerEventKind::Down && pointer.button == PointerButton::Primary {
                self.cancel_drag();
                self.cancel_rename();
                self.gesture = BrowserGestureState::DraggingSplitter(SourceSplitterDrag {
                    pointer_x: pointer.position.x,
                    width: self.geometry.source_bounds.width(),
                    original: self.model.state.source_width,
                });
                // The separator is parent chrome, so pointer-down would otherwise clear
                // keyboard focus and route Escape outside this browser's event path.
                ctx.request_focus_for(match self.panes.active_pane {
                    BrowserPane::SourceTree => self.source_tree_id(),
                    BrowserPane::Assets => self.asset_view_id(),
                });
                ctx.capture_pointer();
                ctx.request_layout();
                ctx.stop_propagation();
                return true;
            }
        }
        false
    }
}
