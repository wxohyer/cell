mod body;
mod store;
mod types;

#[cfg(test)]
mod tests;

pub use types::{LogEntry, LogKind, LogViewStyle, LogViewStylePatch};

use std::ops::Range;

use eui::widgets::widget::{
    EventContext, SemanticsRole, UiCommand, UiEvent, UiEventKind, UiEventPhase, UiFocusEventKind,
    WidgetSemantics,
};
use eui::widgets::{PanelStyle, ScrollView};
use eui::{FocusOrigin, Renderer, Theme, Widget, WidgetId, WidgetInvalidation};
use math::{Rect, Vec2};
use uuid::Uuid;

use body::LogBody;
use types::apply_scroll_theme;

/// Scrollable, virtualized application log built from EUI's retained
/// [`ScrollView`] and a private fixed-row content widget.
pub struct LogView {
    id: WidgetId,
    scroll: ScrollView,
    bounds: Rect,
    follow_tail: bool,
    pending_follow_tail: bool,
}

impl LogView {
    pub(crate) fn declarative_patch_state(&self) -> (LogViewStylePatch, bool) {
        (self.body().style_patch.clone(), !self.body().theme_managed)
    }

    pub fn new() -> Self {
        Self::themed(LogViewStyle::from_theme(&Theme::default()), true)
    }

    pub fn with_style(style: LogViewStyle) -> Self {
        Self::themed(style, false)
    }

    fn themed(style: LogViewStyle, theme_managed: bool) -> Self {
        let body = LogBody::themed(style, theme_managed);
        let mut scroll = ScrollView::with_content(Box::new(body));
        scroll.set_padding(Vec2::ZERO);
        scroll.set_allow_horizontal_scroll(false);
        apply_scroll_theme(&mut scroll, &Theme::default());
        Self {
            id: Uuid::new_v4(),
            scroll,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            follow_tail: true,
            pending_follow_tail: true,
        }
    }

    fn body(&self) -> &LogBody {
        self.scroll
            .content()
            .and_then(|content| content.as_any().downcast_ref::<LogBody>())
            .expect("LogView must retain its LogBody content")
    }

    fn body_mut(&mut self) -> &mut LogBody {
        self.scroll
            .content_mut()
            .and_then(|content| content.as_any_mut().downcast_mut::<LogBody>())
            .expect("LogView must retain its LogBody content")
    }

    fn body_mut_preserving_layout(&mut self) -> &mut LogBody {
        self.scroll
            .content_mut_preserving_layout()
            .and_then(|content| content.as_any_mut().downcast_mut::<LogBody>())
            .expect("LogView must retain its LogBody content")
    }

    fn body_mut_untracked(&mut self) -> &mut LogBody {
        self.scroll
            .content_mut_untracked()
            .and_then(|content| content.as_any_mut().downcast_mut::<LogBody>())
            .expect("LogView must retain its LogBody content")
    }

    fn commit_data_layout_change(&mut self, follow_tail: bool) {
        self.pending_follow_tail |= follow_tail;
        self.scroll.invalidate_content_layout();
    }

    pub fn style(&self) -> &LogViewStyle {
        self.body().style()
    }

    pub fn style_mut(&mut self) -> &mut LogViewStyle {
        self.body_mut().style_mut()
    }

    pub fn apply_style_patch(&mut self, patch: LogViewStylePatch) {
        self.body_mut_untracked().apply_style_patch(patch);
    }

    pub fn scroll_style_mut(&mut self) -> &mut PanelStyle {
        self.scroll.style_mut()
    }

    pub fn set_rows(&mut self, rows: impl IntoIterator<Item = LogEntry>) {
        let follow_tail = self.follow_tail && self.is_at_tail();
        let anchor = self.scroll_anchor();
        if self.body_mut_untracked().set_rows(rows) {
            self.commit_data_layout_change(follow_tail);
            if !follow_tail {
                self.restore_scroll_anchor(anchor);
            }
        }
    }

    pub fn rows(&self) -> &[LogEntry] {
        self.body().rows()
    }

    pub fn append(&mut self, row: LogEntry) -> bool {
        let follow_tail = self.follow_tail && self.is_at_tail();
        let changed = self.body_mut_untracked().append(row);
        if changed {
            self.commit_data_layout_change(follow_tail);
        }
        changed
    }

    pub fn extend(&mut self, rows: impl IntoIterator<Item = LogEntry>) -> usize {
        let follow_tail = self.follow_tail && self.is_at_tail();
        let appended = self.body_mut_untracked().extend(rows);
        if appended > 0 {
            self.commit_data_layout_change(follow_tail);
        }
        appended
    }

    pub fn upsert(&mut self, row: LogEntry) -> bool {
        let follow_tail = self.follow_tail && self.is_at_tail();
        let (replaced, geometry_changed) = self.body_mut_untracked().upsert(row);
        if geometry_changed {
            self.commit_data_layout_change(follow_tail);
        }
        replaced
    }

    pub fn truncate(&mut self, max_rows: usize) -> bool {
        let follow_tail = self.follow_tail && self.is_at_tail();
        let anchor = self.scroll_anchor();
        let changed = self.body_mut_untracked().truncate(max_rows);
        if changed {
            self.commit_data_layout_change(follow_tail);
            if !follow_tail {
                self.restore_scroll_anchor(anchor);
            }
        }
        changed
    }

    pub fn clear(&mut self) -> bool {
        let changed = self.body_mut_untracked().clear();
        if changed {
            self.pending_follow_tail = self.follow_tail;
            self.scroll.invalidate_content_layout();
        }
        changed
    }

    pub fn set_filter(&mut self, query: impl Into<String>, kinds: Vec<LogKind>) {
        let follow_tail = self.follow_tail && self.is_at_tail();
        let anchor = self.scroll_anchor();
        if self.body_mut_untracked().set_filter(query, kinds) {
            self.pending_follow_tail = follow_tail;
            self.scroll.invalidate_content_layout();
            if !follow_tail {
                self.restore_scroll_anchor(anchor);
            }
        }
    }

    pub fn filtered_count(&self) -> usize {
        self.body().filtered_count()
    }

    pub fn select_all(&mut self) {
        self.body_mut_preserving_layout().select_all();
    }

    pub fn selected_text(&self) -> Option<String> {
        self.body().selected_text()
    }

    /// Full original selected rows, including original whitespace/newlines, with a
    /// caller-owned clipboard budget. A click selects its current row for this action.
    pub fn selected_original_text(&self, max_bytes: usize) -> Option<String> {
        let body = self.body();
        let (start, end) = body
            .ordered_selection()
            .map(|(start, end)| {
                (
                    body.store.visible_position(start.sequence).unwrap(),
                    body.store.visible_position(end.sequence).unwrap(),
                )
            })
            .or_else(|| {
                body.selection_head.and_then(|head| {
                    body.store
                        .visible_position(head.sequence)
                        .map(|rank| (rank, rank))
                })
            })?;
        let mut text = String::new();
        for rank in start..=end {
            let row = body.filtered_row(rank)?;
            let separator = if text.is_empty() { "" } else { "\n" };
            if text
                .len()
                .saturating_add(separator.len())
                .saturating_add(row.text.len())
                > max_bytes
            {
                const MARKER: &str = "\n[复制内容过长，已截断]";
                if max_bytes < MARKER.len() {
                    return None;
                }
                let remaining =
                    max_bytes.saturating_sub(text.len() + separator.len() + MARKER.len());
                let mut end = remaining.min(row.text.len());
                while !row.text.is_char_boundary(end) {
                    end -= 1;
                }
                if text.len() + separator.len() + end + MARKER.len() > max_bytes {
                    while text.len() + MARKER.len() > max_bytes {
                        text.pop();
                    }
                } else {
                    text.push_str(separator);
                    text.push_str(&row.text[..end]);
                }
                text.push_str(MARKER);
                return Some(text);
            }
            text.push_str(separator);
            text.push_str(&row.text);
        }
        (!text.is_empty()).then_some(text)
    }

    /// Actual rows visited by the most recent paint, after clipping.
    pub fn last_rendered_row_count(&self) -> usize {
        self.body().rendered_rows.get()
    }
    pub fn last_rendered_row_range(&self) -> Range<usize> {
        let (start, end) = self.body().rendered_range.get();
        start..end
    }
    /// LogView retains one LogBody and zero per-record row Widgets.
    pub fn retained_row_widget_count(&self) -> usize {
        0
    }
    /// UTF-8 payload in original/display/search/sequence caches; excludes allocator
    /// and index overhead. This diagnostic query is O(total records), never in paint.
    pub fn cached_text_bytes(&self) -> usize {
        let store = &self.body().store;
        store.rows.iter().map(|row| row.text.len()).sum::<usize>()
            + [
                &store.display_text,
                &store.search_text,
                &store.sequence_text,
            ]
            .into_iter()
            .flat_map(|texts| texts.iter())
            .map(String::len)
            .sum::<usize>()
    }

    fn scroll_anchor(&self) -> Option<(u64, f32)> {
        let body = self.body();
        let height = body.style.row_height.max(1.);
        let offset = self.scroll_offset().y;
        let rank = ((offset - body.style.content_padding).max(0.) / height).floor() as usize;
        let row = body.filtered_row(rank.min(body.filtered_count().saturating_sub(1)))?;
        Some((
            row.sequence,
            offset - body.style.content_padding - rank as f32 * height,
        ))
    }
    fn restore_scroll_anchor(&mut self, anchor: Option<(u64, f32)>) {
        let Some((sequence, inside)) = anchor else {
            return;
        };
        let body = self.body();
        let rank = body.store.visible_position(sequence).unwrap_or(0);
        let offset =
            (body.style.content_padding + rank as f32 * body.style.row_height.max(1.) + inside)
                .max(0.);
        self.pending_follow_tail = false;
        self.scroll
            .set_scroll_offset(Vec2::new(self.scroll.scroll_offset().x, offset));
    }

    pub fn scroll_id(&self) -> WidgetId {
        self.scroll.id()
    }

    pub fn scroll_offset(&self) -> Vec2 {
        self.scroll.scroll_offset()
    }

    pub fn set_scroll_offset(&mut self, offset: Vec2) {
        self.pending_follow_tail = false;
        self.scroll.set_scroll_offset(offset);
    }

    pub fn scroll_by(&mut self, delta: Vec2) -> bool {
        self.pending_follow_tail = false;
        self.scroll.scroll_by(delta)
    }

    pub fn vertical_scroll_range(&self) -> f32 {
        self.scroll.vertical_scroll_range()
    }

    pub fn set_follow_tail(&mut self, follow: bool) {
        self.follow_tail = follow;
        self.pending_follow_tail = follow;
    }

    pub fn follows_tail(&self) -> bool {
        self.follow_tail
    }

    pub fn is_at_tail(&self) -> bool {
        (self.scroll.scroll_offset().y - self.scroll.vertical_scroll_range()).abs() <= 0.5
    }

    pub fn scroll_to_end(&mut self) {
        self.pending_follow_tail = true;
        self.scroll.set_scroll_offset(Vec2::new(
            self.scroll.scroll_offset().x,
            self.scroll.vertical_scroll_range(),
        ));
    }

    /// Shared retained-UI navigation, used by normalized keyboard events and accessibility hosts.
    pub fn navigate_key(&mut self, key: eui::UiKey, repeats: u32) -> bool {
        let repeats = repeats.clamp(1, 256) as f32;
        let row = self.style().row_height.max(1.);
        let page = (self.bounds.height() - row).max(row);
        match key {
            eui::UiKey::ArrowUp => {
                self.scroll_by(Vec2::new(0., -row * repeats));
            }
            eui::UiKey::ArrowDown => {
                self.scroll_by(Vec2::new(0., row * repeats));
            }
            eui::UiKey::PageUp => {
                self.scroll_by(Vec2::new(0., -page * repeats));
            }
            eui::UiKey::PageDown => {
                self.scroll_by(Vec2::new(0., page * repeats));
            }
            eui::UiKey::Home => self.set_scroll_offset(Vec2::new(self.scroll_offset().x, 0.)),
            eui::UiKey::End => {
                if self.scroll.invalidation().needs_layout() {
                    self.scroll_to_end();
                } else {
                    self.set_scroll_offset(Vec2::new(
                        self.scroll_offset().x,
                        self.vertical_scroll_range(),
                    ));
                }
            }
            _ => return false,
        }
        true
    }
}

impl Default for LogView {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for LogView {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.body().preferred_size()
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + max_size);
        self.scroll.layout(origin, max_size);
        if self.pending_follow_tail {
            let offset = Vec2::new(
                self.scroll.scroll_offset().x,
                self.scroll.vertical_scroll_range(),
            );
            self.scroll.set_scroll_offset(offset);
            self.scroll.layout(origin, max_size);
            self.pending_follow_tail = false;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.render_widget(&self.scroll);
    }

    fn invalidation(&self) -> WidgetInvalidation {
        self.scroll.invalidation()
    }

    fn mark_clean(&mut self) {
        self.scroll.mark_clean();
    }

    fn apply_theme(&mut self, theme: &Theme) {
        apply_scroll_theme(&mut self.scroll, theme);
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.scroll);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.scroll);
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.current_target() != self.id || ctx.phase() != UiEventPhase::Target {
            return;
        }
        match &event.kind {
            UiEventKind::Zoom { .. }
            | UiEventKind::TouchpadScroll { .. }
            | UiEventKind::Keypad { .. }
            | UiEventKind::KeyState { .. }
            | UiEventKind::Modifiers(_)
            | UiEventKind::Frame { .. } => {}
            UiEventKind::Focus(focus) => {
                let focus_visible =
                    focus.kind == UiFocusEventKind::In && focus.origin == FocusOrigin::Keyboard;
                let body = self.body_mut_preserving_layout();
                if body.focus_visible != focus_visible {
                    body.focus_visible = focus_visible;
                    body.dirty = true;
                    ctx.request_paint();
                }
            }
            UiEventKind::Command(command) => match command.command {
                UiCommand::SelectAll => {
                    self.select_all();
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
                UiCommand::Copy => {
                    if let Some(text) = self.selected_text() {
                        ctx.set_clipboard_text(text);
                    }
                    ctx.stop_propagation();
                }
                UiCommand::Cut | UiCommand::Paste | UiCommand::Undo | UiCommand::Redo => {}
            },
            UiEventKind::Key(key) => {
                if self.navigate_key(key.key, key.repeat_count) {
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
            }
            UiEventKind::Pointer(_)
            | UiEventKind::Wheel(_)
            | UiEventKind::Text(_)
            | UiEventKind::Ime(_)
            | UiEventKind::FocusNavigation(_) => {}
        }
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            focus_policy: if true { eui::FocusPolicy::Strong } else { eui::FocusPolicy::None },
            layout_support: eui::LayoutSupport::Slot,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
}

impl eui::BoundedSemanticsWidget for LogView {

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::List).with_label(format!(
            "Log output, {} visible rows",
            self.filtered_count()
        ))
    }
}

