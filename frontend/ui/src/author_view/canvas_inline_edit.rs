//! 画布内联文本编辑状态机与屏幕区域定位。

use super::*;

impl AuthorView {
    pub(super) fn valid_inline_edit(s: &State, edit: &InlineTextEdit) -> bool {
        s.surface == UiAuthorSurface::Layout
            && s.mode == UiAuthorMode::Design
            && !s.read_only
            && !s.busy
            && s.revision == edit.revision
            && s.selected == Some(edit.node)
            && s.document
                .as_ref()
                .is_some_and(|doc| doc.nodes.contains_key(&edit.node))
    }

    pub(super) fn inline_edit_screen_rect(&self, s: &State, edit: &InlineTextEdit) -> Option<Rect> {
        let preview = self
            .transient
            .as_ref()
            .filter(|_| self.transient_revision == Some(s.revision))
            .or(s.preview.as_ref())?;
        let g = preview.geometry()?;
        self.inline_edit_screen_rect_in_geometry(s, g, edit)
    }

    pub(super) fn inline_edit_screen_rect_in_geometry(
        &self,
        s: &State,
        g: &PreviewGeometry,
        edit: &InlineTextEdit,
    ) -> Option<Rect> {
        let node = g.nodes.get(&edit.node).filter(|n| n.visible)?;
        let raw = Rect::from_min_max(
            self.bounds.min
                + clamp_canvas_pan(
                    s.canvas.pan,
                    self.bounds,
                    s.canvas.viewport,
                    s.canvas.zoom,
                    s.mode,
                )
                + node.actual_bounds.min * s.canvas.zoom,
            self.bounds.min
                + clamp_canvas_pan(
                    s.canvas.pan,
                    self.bounds,
                    s.canvas.viewport,
                    s.canvas.zoom,
                    s.mode,
                )
                + node.actual_bounds.max * s.canvas.zoom,
        );
        let width = raw.width().max(84.0);
        let height = raw.height().max(24.0);
        let min_x = (self.bounds.min.x + CANVAS_RULER_SIZE + 2.0).min(self.bounds.max.x);
        let min_y = (self.bounds.min.y + CANVAS_RULER_SIZE + 2.0).min(self.bounds.max.y);
        let max_x = (self.bounds.max.x - width - 2.0).max(min_x);
        let max_y = (self.bounds.max.y - height - 2.0).max(min_y);
        let origin = Vec2::new(
            raw.min.x.clamp(min_x, max_x).round(),
            raw.min.y.clamp(min_y, max_y).round(),
        );
        Some(Rect::from_min_max(
            origin,
            origin + Vec2::new(width.round(), height.round()),
        ))
    }

    pub(super) fn commit_inline_text_edit(&mut self, s: &mut State) {
        let Some(mut edit) = self.interaction.take_inline_text_edit() else {
            return;
        };
        if let Some(preedit) = edit.preedit.take() {
            edit.insert_text(&preedit);
        }
        if Self::valid_inline_edit(s, &edit) && edit.draft != edit.original {
            s.actions.push(UiAuthorAction::SetProperty {
                node: edit.node,
                revision: edit.revision,
                property: "text".into(),
                value: cell_semantics::SemanticValue::Text(edit.draft),
            });
        }
        self.local_dirty = true;
    }
}

pub(super) fn is_inline_text_editable_tag(tag: &str) -> bool {
    matches!(tag, "Label" | "Text" | "Button" | "Typography" | "Checkbox")
}

impl InlineTextEdit {
    pub(super) fn new(node: UiNodeId, revision: u64, text: String) -> Self {
        let cursor = text.len();
        let select_all = !text.is_empty();
        Self {
            node,
            revision,
            original: text.clone(),
            draft: text,
            cursor,
            select_all,
            preedit: None,
        }
    }

    pub(super) fn display_text(&self) -> String {
        let Some(preedit) = &self.preedit else {
            return self.draft.clone();
        };
        let cursor = self.cursor.min(self.draft.len());
        let mut out = String::with_capacity(self.draft.len() + preedit.len());
        out.push_str(&self.draft[..cursor]);
        out.push_str(preedit);
        out.push_str(&self.draft[cursor..]);
        out
    }

    pub(super) fn insert_text(&mut self, text: &str) {
        let clean: String = text.chars().filter(|c| !matches!(c, '\r' | '\n')).collect();
        if clean.is_empty() {
            return;
        }
        if self.select_all {
            self.draft.clear();
            self.cursor = 0;
            self.select_all = false;
        }
        let idx = self.cursor.min(self.draft.len());
        self.draft.insert_str(idx, &clean);
        self.cursor = idx + clean.len();
    }

    pub(super) fn backspace(&mut self) {
        if self.select_all {
            self.draft.clear();
            self.cursor = 0;
            self.select_all = false;
            return;
        }
        let idx = self.cursor.min(self.draft.len());
        if idx == 0 {
            return;
        }
        if let Some((prev, _)) = self.draft[..idx].char_indices().next_back() {
            self.draft.drain(prev..idx);
            self.cursor = prev;
        }
    }

    pub(super) fn delete(&mut self) {
        if self.select_all {
            self.draft.clear();
            self.cursor = 0;
            self.select_all = false;
            return;
        }
        let idx = self.cursor.min(self.draft.len());
        if idx >= self.draft.len() {
            return;
        }
        if let Some(ch) = self.draft[idx..].chars().next() {
            self.draft.drain(idx..idx + ch.len_utf8());
        }
    }

    pub(super) fn move_left(&mut self) {
        if self.select_all {
            self.cursor = 0;
            self.select_all = false;
            return;
        }
        let idx = self.cursor.min(self.draft.len());
        if let Some((prev, _)) = self.draft[..idx].char_indices().next_back() {
            self.cursor = prev;
        }
    }

    pub(super) fn move_right(&mut self) {
        if self.select_all {
            self.cursor = self.draft.len();
            self.select_all = false;
            return;
        }
        let idx = self.cursor.min(self.draft.len());
        if let Some(ch) = self.draft[idx..].chars().next() {
            self.cursor = idx + ch.len_utf8();
        }
    }

    pub(super) fn move_home(&mut self) {
        self.cursor = 0;
        self.select_all = false;
    }

    pub(super) fn move_end(&mut self) {
        self.cursor = self.draft.len();
        self.select_all = false;
    }
}

