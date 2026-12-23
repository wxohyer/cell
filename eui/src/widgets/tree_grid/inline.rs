//! A single, disposable row editor. The owner keeps its draft and command
//! lifecycle; neither the draft nor a provisional ID enters the virtual rows.
use super::*;
use crate::{
    PointerButton, PointerEventKind, UiActionKind, UiEventKind, UiEventPhase, UiKey, WidgetRef,
};

pub(super) struct InlineEditor {
    pub(super) root: WidgetRef,
    pub(super) row: Option<TreeGridRowId>,
    pub(super) height: f32,
}

impl TreeGrid {
    /// Mount a real child at a stable row, or immediately below the header
    /// for creation. Supply a scrollable child for a tall inspector. This is
    /// a structural change: use UiScene::with_widget_mut, not a state lease.
    pub fn set_inline_editor(&mut self, row: Option<TreeGridRowId>, root: Option<WidgetRef>) {
        self.inline = root.map(|root| InlineEditor {
            root,
            row,
            height: 0.,
        });
        self.press = None;
        self.last_cell_click = None;
        self.hover = None;
        self.hovered_divider = None;
        self.invalidation = WidgetInvalidation::Layout;
    }

    pub(super) fn inline_position(&self) -> Option<usize> {
        self.rows.position(self.inline.as_ref()?.row?)
    }

    pub(super) fn layout_inline(&mut self) {
        let Some(editor) = self.inline.as_ref() else {
            return;
        };
        let body = self.body_bounds();
        let height = editor
            .root
            .preferred_size()
            .y
            .max(self.style.row_height)
            .min(body.height());
        // Include the additional height in the scroll limit before revealing the last row.
        let Some(editor) = self.inline.as_mut() else {
            return;
        };
        editor.height = height;
        let body = self.row_viewport();
        // Keep the anchor in view as a signature grows or the dock shrinks.
        // A retired row stays cancellable at the top, never on a different ID.
        if let Some(index) = self.inline_position() {
            let top = index as f32 * self.style.row_height;
            self.set_scroll_offset_internal(
                self.offset.min(top).max(top + height - body.height()),
                false,
            );
        }
        self.arrange_inline();
    }

    pub(super) fn arrange_inline(&mut self) {
        let Some(height) = self.inline.as_ref().map(|editor| editor.height) else {
            return;
        };
        let body = self.row_viewport();
        let y = if let Some(index) = self.inline_position() {
            let top = index as f32 * self.style.row_height;
            body.min.y + (top - self.offset)
        } else {
            body.min.y
        };
        let Some(editor) = self.inline.as_mut() else {
            return;
        };
        editor.root.arrange(Rect::from_min_max(
            Vec2::new(body.min.x, y),
            Vec2::new(body.max.x, y + height),
        ));
    }

    pub(super) fn inline_shift(&self, position: usize) -> f32 {
        let Some(editor) = self.inline.as_ref() else {
            return 0.;
        };
        match self.inline_position() {
            Some(index) if position <= index => 0.,
            Some(_) => (editor.height - self.style.row_height).max(0.),
            None => editor.height,
        }
    }

    // The child owns text, IME, selectors and its own scrolling. Keep virtual
    // selection and row dragging out of the same gesture. Escape reaches the
    // row only after Scene has given a nested dropdown first refusal.
    pub(super) fn inline_event(&self, ctx: &mut EventContext<'_>, event: &UiEvent) -> bool {
        let Some(editor) = &self.inline else {
            return false;
        };
        let target = ctx.phase() == UiEventPhase::Target;
        let cancel = match &event.kind {
            UiEventKind::Key(key) => {
                key.key == UiKey::Escape && ctx.phase() != UiEventPhase::Bubble
            }
            UiEventKind::Pointer(pointer) => {
                target
                    && pointer.kind == PointerEventKind::Down
                    && pointer.button == PointerButton::Primary
                    && !contains(editor.root.bounds(), pointer.position)
            }
            UiEventKind::Focus(_) => return false,
            _ => false,
        };
        if cancel {
            ctx.emit_action(UiActionKind::EditCancelled);
            ctx.stop_propagation();
        }
        target || cancel
    }
}
