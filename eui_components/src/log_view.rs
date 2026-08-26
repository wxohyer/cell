use std::collections::HashMap;

use eui::widgets::ScrollView;
use eui::widgets::widget::{
    EventContext, PointerEventKind, UiEvent, UiEventKind, UiEventPhase, estimate_text_size,
};
use eui::{Renderer, StrokeStyle, Widget, WidgetId, WidgetInvalidation};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use crate::theme::{srgb, srgb_alpha};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum LogKind {
    Command,
    Success,
    Pending,
    Error,
    Info,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LogEntry {
    pub sequence: u64,
    pub kind: LogKind,
    pub text: String,
    pub progress: Option<f32>,
}

impl LogEntry {
    pub fn new(sequence: u64, kind: LogKind, text: impl Into<String>) -> Self {
        Self {
            sequence,
            kind,
            text: text.into(),
            progress: None,
        }
    }

    pub fn with_progress(mut self, progress: Option<f32>) -> Self {
        self.progress = progress;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LogViewStyle {
    pub row_height: f32,
    pub content_padding: f32,
    pub message_offset: f32,
    pub sequence_font_size: f32,
    pub kind_font_size: f32,
    pub message_font_size: f32,
    pub border_color: Color32,
    pub selection_color: Color32,
    pub progress_track: Color32,
    pub progress_fill: Color32,
    pub empty_text: Color32,
    pub sequence_text: Color32,
    pub message_text: Color32,
    pub muted_message_text: Color32,
}

impl Default for LogViewStyle {
    fn default() -> Self {
        Self {
            row_height: 20.0,
            content_padding: 3.0,
            message_offset: 108.0,
            sequence_font_size: 9.0,
            kind_font_size: 9.5,
            message_font_size: 10.0,
            border_color: srgb_alpha(52, 52, 52, 90),
            selection_color: srgb_alpha(22, 139, 210, 118),
            progress_track: srgb(52, 52, 52),
            progress_fill: srgb(22, 139, 210),
            empty_text: srgb(112, 112, 112),
            sequence_text: srgb(104, 104, 104),
            message_text: srgb(210, 210, 210),
            muted_message_text: srgb(160, 160, 160),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct TextPosition {
    sequence: u64,
    byte: usize,
}

#[derive(Default)]
struct LogStore {
    rows: Vec<LogEntry>,
    display_text: Vec<String>,
    search_text: Vec<String>,
    visible_indices: Vec<usize>,
    visible_rank: HashMap<u64, usize>,
    sequence_index: HashMap<u64, usize>,
    query_folded: String,
    kinds: Vec<LogKind>,
}

impl LogStore {
    fn set_rows(&mut self, rows: Vec<LogEntry>) -> bool {
        if self.rows == rows {
            return false;
        }
        self.rows = rows;
        self.rebuild_all();
        true
    }

    fn append(&mut self, row: LogEntry) -> bool {
        if self.sequence_index.contains_key(&row.sequence) {
            return false;
        }
        let index = self.rows.len();
        let display = compact_text(&row.text);
        let search = display.to_lowercase();
        let visible = self.matches_cached(row.kind, &search);
        self.sequence_index.insert(row.sequence, index);
        self.rows.push(row);
        self.display_text.push(display);
        self.search_text.push(search);
        if visible {
            let rank = self.visible_indices.len();
            self.visible_indices.push(index);
            self.visible_rank.insert(self.rows[index].sequence, rank);
        }
        true
    }

    fn upsert(&mut self, row: LogEntry) -> bool {
        let Some(index) = self.sequence_index.get(&row.sequence).copied() else {
            self.append(row);
            return false;
        };
        if self.rows[index] == row {
            return false;
        }
        self.rows[index] = row;
        self.display_text[index] = compact_text(&self.rows[index].text);
        self.search_text[index] = self.display_text[index].to_lowercase();
        self.rebuild_visible();
        true
    }

    fn truncate(&mut self, max_rows: usize) -> bool {
        if self.rows.len() <= max_rows {
            return false;
        }
        let remove = self.rows.len() - max_rows;
        self.rows.drain(..remove);
        self.display_text.drain(..remove);
        self.search_text.drain(..remove);
        self.rebuild_indices();
        self.rebuild_visible();
        true
    }

    fn clear(&mut self) -> bool {
        if self.rows.is_empty() {
            return false;
        }
        self.rows.clear();
        self.display_text.clear();
        self.search_text.clear();
        self.visible_indices.clear();
        self.visible_rank.clear();
        self.sequence_index.clear();
        true
    }

    fn set_filter(&mut self, query: String, kinds: Vec<LogKind>) -> bool {
        let query_folded = query.to_lowercase();
        if self.query_folded == query_folded && self.kinds == kinds {
            return false;
        }
        self.query_folded = query_folded;
        self.kinds = kinds;
        self.rebuild_visible();
        true
    }

    fn row(&self, visible_index: usize) -> Option<&LogEntry> {
        self.visible_indices
            .get(visible_index)
            .and_then(|index| self.rows.get(*index))
    }

    fn display(&self, visible_index: usize) -> Option<&str> {
        self.visible_indices
            .get(visible_index)
            .and_then(|index| self.display_text.get(*index))
            .map(String::as_str)
    }

    fn visible_position(&self, sequence: u64) -> Option<usize> {
        self.visible_rank.get(&sequence).copied()
    }

    fn contains_visible_sequence(&self, sequence: u64) -> bool {
        self.visible_rank.contains_key(&sequence)
    }

    fn matches_cached(&self, kind: LogKind, search_text: &str) -> bool {
        (self.kinds.is_empty() || self.kinds.contains(&kind))
            && (self.query_folded.is_empty() || search_text.contains(&self.query_folded))
    }

    fn rebuild_all(&mut self) {
        self.display_text = self
            .rows
            .iter()
            .map(|row| compact_text(&row.text))
            .collect();
        self.search_text = self
            .display_text
            .iter()
            .map(|text| text.to_lowercase())
            .collect();
        self.rebuild_indices();
        self.rebuild_visible();
    }

    fn rebuild_indices(&mut self) {
        self.sequence_index.clear();
        self.sequence_index.extend(
            self.rows
                .iter()
                .enumerate()
                .map(|(index, row)| (row.sequence, index)),
        );
    }

    fn rebuild_visible(&mut self) {
        self.visible_indices.clear();
        self.visible_rank.clear();
        for (index, row) in self.rows.iter().enumerate() {
            if self.matches_cached(row.kind, &self.search_text[index]) {
                let rank = self.visible_indices.len();
                self.visible_indices.push(index);
                self.visible_rank.insert(row.sequence, rank);
            }
        }
    }
}

struct LogBody {
    id: WidgetId,
    store: LogStore,
    style: LogViewStyle,
    bounds: Rect,
    viewport: Rect,
    selection_anchor: Option<TextPosition>,
    selection_head: Option<TextPosition>,
    pointer_selecting: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl LogBody {
    fn new() -> Self {
        Self::with_style(LogViewStyle::default())
    }

    fn with_style(style: LogViewStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            store: LogStore::default(),
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            viewport: Rect::from_min_max(Vec2::ZERO, Vec2::new(1600.0, 1200.0)),
            selection_anchor: None,
            selection_head: None,
            pointer_selecting: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn style(&self) -> &LogViewStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut LogViewStyle {
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    pub fn set_rows(&mut self, rows: impl IntoIterator<Item = LogEntry>) {
        let rows = rows.into_iter().collect::<Vec<_>>();
        if self.store.set_rows(rows) {
            self.validate_selection();
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn rows(&self) -> &[LogEntry] {
        &self.store.rows
    }

    /// Appends one uniquely sequenced row without rebuilding existing caches.
    /// Returns false when the sequence already exists.
    pub fn append(&mut self, row: LogEntry) -> bool {
        let changed = self.store.append(row);
        if changed {
            self.dirty = true;
            self.layout_dirty = true;
        }
        changed
    }

    /// Appends every row whose sequence is not already present.
    pub fn extend(&mut self, rows: impl IntoIterator<Item = LogEntry>) -> usize {
        let mut appended = 0;
        for row in rows {
            appended += usize::from(self.store.append(row));
        }
        if appended > 0 {
            self.dirty = true;
            self.layout_dirty = true;
        }
        appended
    }

    /// Updates a matching sequence or appends it when absent. Returns true when
    /// an existing row was replaced.
    pub fn upsert(&mut self, row: LogEntry) -> bool {
        let existed = self.store.sequence_index.contains_key(&row.sequence);
        let changed = self.store.upsert(row);
        if changed || !existed {
            self.validate_selection();
            self.dirty = true;
            self.layout_dirty = true;
        }
        existed && changed
    }

    /// Retains at most the newest `max_rows` entries.
    pub fn truncate(&mut self, max_rows: usize) -> bool {
        let changed = self.store.truncate(max_rows);
        if changed {
            self.validate_selection();
            self.dirty = true;
            self.layout_dirty = true;
        }
        changed
    }

    pub fn clear(&mut self) -> bool {
        let changed = self.store.clear();
        if changed {
            self.clear_selection();
            self.dirty = true;
            self.layout_dirty = true;
        }
        changed
    }

    pub fn set_filter(&mut self, query: impl Into<String>, kinds: Vec<LogKind>) {
        if self.store.set_filter(query.into(), kinds) {
            self.validate_selection();
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn set_viewport(&mut self, viewport: Rect) {
        if self.viewport != viewport {
            self.viewport = viewport;
            self.dirty = true;
        }
    }

    pub fn filtered_count(&self) -> usize {
        self.store.visible_indices.len()
    }

    pub fn select_all(&mut self) {
        let count = self.filtered_count();
        let Some(last) = count.checked_sub(1) else {
            return;
        };
        let end = self
            .filtered_row(last)
            .and_then(|row| {
                self.store
                    .sequence_index
                    .get(&row.sequence)
                    .and_then(|index| self.store.display_text.get(*index))
            })
            .map(String::len)
            .unwrap_or(0);
        let first_sequence = self.filtered_row(0).map(|row| row.sequence).unwrap_or(0);
        let last_sequence = self.filtered_row(last).map(|row| row.sequence).unwrap_or(0);
        self.selection_anchor = Some(TextPosition {
            sequence: first_sequence,
            byte: 0,
        });
        self.selection_head = Some(TextPosition {
            sequence: last_sequence,
            byte: end,
        });
        self.dirty = true;
    }

    pub fn selected_text(&self) -> Option<String> {
        let (start, end) = self.ordered_selection()?;
        let start_rank = self.store.visible_position(start.sequence)?;
        let end_rank = self.store.visible_position(end.sequence)?;
        let lines = (start_rank..=end_rank)
            .filter_map(|rank| {
                let text = self.store.display(rank)?;
                let (start_byte, end_byte) = self.selection_span(rank, text)?;
                Some(text[start_byte..end_byte].to_owned())
            })
            .collect::<Vec<_>>();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    #[cfg(test)]
    fn visible_rows(&self) -> impl Iterator<Item = (usize, &LogEntry)> {
        self.visible_rows_in(self.viewport)
    }

    fn visible_rows_in(&self, viewport: Rect) -> impl Iterator<Item = (usize, &LogEntry)> {
        let origin_y = self.bounds.min.y + self.style.content_padding;
        let row_height = self.style.row_height.max(1.0);
        let count = self.filtered_count();
        let first =
            (((viewport.min.y - origin_y) / row_height).floor() as isize - 1).max(0) as usize;
        let end = (((viewport.max.y - origin_y) / row_height).ceil() as isize + 1).max(0) as usize;
        let range = first.min(count)..end.min(count);
        range.filter_map(|visible_index| {
            self.store
                .row(visible_index)
                .map(|row| (visible_index, row))
        })
    }

    fn filtered_row(&self, index: usize) -> Option<&LogEntry> {
        self.store.row(index)
    }

    fn position_from_pointer(&self, position: Vec2) -> Option<TextPosition> {
        let count = self.filtered_count();
        if count == 0 {
            return None;
        }
        let relative_y = position.y - self.bounds.min.y - self.style.content_padding;
        let row = if relative_y <= 0.0 {
            0
        } else {
            (relative_y / self.style.row_height).floor() as usize
        }
        .min(count - 1);
        let row_entry = self.filtered_row(row)?;
        let text = self.store.display(row)?;
        let text_x = self.bounds.min.x + 2.0 + self.style.message_offset;
        Some(TextPosition {
            sequence: row_entry.sequence,
            byte: self.byte_at_x(text, (position.x - text_x).max(0.0)),
        })
    }

    fn byte_at_x(&self, text: &str, x: f32) -> usize {
        if x <= 0.0 || text.is_empty() {
            return 0;
        }
        let mut previous = (0, 0.0);
        for (byte, _) in text.char_indices().skip(1) {
            let width = estimate_text_size(&text[..byte], self.style.message_font_size).x;
            if x < (previous.1 + width) * 0.5 {
                return previous.0;
            }
            if x < width {
                return byte;
            }
            previous = (byte, width);
        }
        text.len()
    }

    fn ordered_selection(&self) -> Option<(TextPosition, TextPosition)> {
        let anchor = self.selection_anchor?;
        let head = self.selection_head?;
        if anchor == head {
            return None;
        }
        let anchor_rank = self.store.visible_position(anchor.sequence)?;
        let head_rank = self.store.visible_position(head.sequence)?;
        Some(if (anchor_rank, anchor.byte) <= (head_rank, head.byte) {
            (anchor, head)
        } else {
            (head, anchor)
        })
    }

    fn selection_span(&self, row: usize, text: &str) -> Option<(usize, usize)> {
        let (start, end) = self.ordered_selection()?;
        let start_row = self.store.visible_position(start.sequence)?;
        let end_row = self.store.visible_position(end.sequence)?;
        if row < start_row || row > end_row {
            return None;
        }
        let start_byte = Self::clamp_byte(text, if row == start_row { start.byte } else { 0 });
        let end_byte = Self::clamp_byte(text, if row == end_row { end.byte } else { text.len() });
        (start_byte < end_byte).then_some((start_byte, end_byte))
    }

    fn clamp_byte(text: &str, byte: usize) -> usize {
        let mut byte = byte.min(text.len());
        while !text.is_char_boundary(byte) {
            byte -= 1;
        }
        byte
    }

    fn clear_selection(&mut self) {
        self.selection_anchor = None;
        self.selection_head = None;
        self.pointer_selecting = false;
    }

    fn validate_selection(&mut self) {
        let valid = self
            .selection_anchor
            .zip(self.selection_head)
            .is_none_or(|(anchor, head)| {
                self.store.contains_visible_sequence(anchor.sequence)
                    && self.store.contains_visible_sequence(head.sequence)
            });
        if !valid {
            self.clear_selection();
        }
    }

    fn palette(kind: LogKind) -> (Color32, Option<Color32>, &'static str) {
        match kind {
            LogKind::Command => (srgb(22, 139, 210), None, "CMD"),
            LogKind::Success => (srgb(111, 207, 151), None, "OK"),
            LogKind::Pending => (srgb(91, 169, 214), None, "TASK"),
            LogKind::Error => (srgb(224, 108, 117), Some(srgb(42, 25, 25)), "ERR"),
            LogKind::Info => (srgb(141, 141, 141), None, "INFO"),
        }
    }
}

fn compact_text(text: &str) -> String {
    text.lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("  ·  ")
}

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
    pub fn new() -> Self {
        Self::with_style(LogViewStyle::default())
    }

    pub fn with_style(style: LogViewStyle) -> Self {
        let body = LogBody::with_style(style);
        let mut scroll = ScrollView::with_content(Box::new(body));
        scroll.set_padding(Vec2::ZERO);
        scroll.set_allow_horizontal_scroll(false);
        let scroll_style = scroll.style_mut();
        scroll_style.background = None;
        scroll_style.border_color = None;
        scroll_style.border_width = 0.0;
        scroll_style.shadow = None;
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

    fn preserve_tail_for_data_change(&mut self) {
        self.pending_follow_tail |= self.follow_tail && self.is_at_tail();
    }

    pub fn style(&self) -> &LogViewStyle {
        self.body().style()
    }

    pub fn style_mut(&mut self) -> &mut LogViewStyle {
        self.body_mut().style_mut()
    }

    pub fn set_rows(&mut self, rows: impl IntoIterator<Item = LogEntry>) {
        self.preserve_tail_for_data_change();
        self.body_mut().set_rows(rows);
    }

    pub fn rows(&self) -> &[LogEntry] {
        self.body().rows()
    }

    pub fn append(&mut self, row: LogEntry) -> bool {
        self.preserve_tail_for_data_change();
        self.body_mut().append(row)
    }

    pub fn extend(&mut self, rows: impl IntoIterator<Item = LogEntry>) -> usize {
        self.preserve_tail_for_data_change();
        self.body_mut().extend(rows)
    }

    pub fn upsert(&mut self, row: LogEntry) -> bool {
        self.preserve_tail_for_data_change();
        self.body_mut().upsert(row)
    }

    pub fn truncate(&mut self, max_rows: usize) -> bool {
        self.preserve_tail_for_data_change();
        self.body_mut().truncate(max_rows)
    }

    pub fn clear(&mut self) -> bool {
        self.pending_follow_tail = true;
        self.body_mut().clear()
    }

    pub fn set_filter(&mut self, query: impl Into<String>, kinds: Vec<LogKind>) {
        self.pending_follow_tail = self.follow_tail;
        self.body_mut().set_filter(query, kinds);
    }

    /// Compatibility hook for older external ScrollView integrations. The
    /// internal LogBody now derives its visible range from the renderer clip.
    pub fn set_viewport(&mut self, viewport: Rect) {
        self.body_mut_preserving_layout().set_viewport(viewport);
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

    pub fn vertical_scroll_range(&self) -> f32 {
        self.scroll.vertical_scroll_range()
    }

    pub fn set_follow_tail(&mut self, follow: bool) {
        self.follow_tail = follow;
        if follow {
            self.pending_follow_tail = true;
        }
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

    fn is_focusable(&self) -> bool {
        true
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

    fn is_dirty(&self) -> bool {
        self.scroll.is_dirty()
    }

    fn invalidation(&self) -> WidgetInvalidation {
        self.scroll.invalidation()
    }

    fn mark_clean(&mut self) {
        self.scroll.mark_clean();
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
}

impl Default for LogBody {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for LogBody {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(
            900.0,
            self.style.content_padding * 2.0
                + self.filtered_count().max(1) as f32 * self.style.row_height,
        )
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let height = self.preferred_size().y.max(max_size.y);
        let next = Rect::from_min_max(origin, Vec2::new(origin.x + max_size.x, origin.y + height));
        if self.bounds != next {
            self.bounds = next;
            self.dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.store.rows.is_empty() {
            renderer.draw_text(
                self.bounds.min + Vec2::new(10.0, 10.0),
                "LogView 已就绪。",
                self.style.empty_text,
                self.style.message_font_size,
                None,
            );
            return;
        }

        let viewport = renderer.clip_rect().unwrap_or(self.viewport);
        for (visible_index, row) in self.visible_rows_in(viewport) {
            let y = self.bounds.min.y
                + self.style.content_padding
                + visible_index as f32 * self.style.row_height;
            let rect = Rect::from_min_max(
                Vec2::new(self.bounds.min.x + 2.0, y),
                Vec2::new(self.bounds.max.x - 6.0, y + self.style.row_height),
            );
            let (color, background, label) = Self::palette(row.kind);
            if let Some(background) = background {
                renderer.draw_rect(rect, Some(background), None);
            }
            renderer.draw_text(
                Vec2::new(rect.min.x + 6.0, rect.min.y + 3.0),
                &format!("#{:04}", row.sequence),
                self.style.sequence_text,
                self.style.sequence_font_size,
                None,
            );
            renderer.draw_text(
                Vec2::new(rect.min.x + 62.0, rect.min.y + 3.0),
                label,
                color,
                self.style.kind_font_size,
                None,
            );
            let text = self.store.display(visible_index).unwrap_or_default();
            let text_origin = Vec2::new(rect.min.x + self.style.message_offset, rect.min.y + 3.0);
            if let Some((start, end)) = self.selection_span(visible_index, &text) {
                let start_x = estimate_text_size(&text[..start], self.style.message_font_size).x;
                let end_x = estimate_text_size(&text[..end], self.style.message_font_size).x;
                renderer.draw_rect(
                    Rect::from_min_max(
                        Vec2::new(text_origin.x + start_x, rect.min.y + 1.0),
                        Vec2::new(text_origin.x + end_x, rect.max.y - 1.0),
                    ),
                    Some(self.style.selection_color),
                    None,
                );
            }
            renderer.draw_text(
                text_origin,
                text,
                if row.kind == LogKind::Info {
                    self.style.muted_message_text
                } else {
                    self.style.message_text
                },
                self.style.message_font_size,
                None,
            );
            if let Some(progress) = row.progress {
                let track = Rect::from_min_max(
                    Vec2::new(rect.min.x + self.style.message_offset, rect.max.y - 3.0),
                    Vec2::new(rect.max.x - 14.0, rect.max.y - 1.0),
                );
                renderer.draw_rounded_rect(
                    track,
                    CornerRadii::same(1.5),
                    Some(self.style.progress_track),
                    None,
                );
                let fill = Rect::from_min_max(
                    track.min,
                    Vec2::new(
                        track.min.x + track.width() * progress.clamp(0.0, 1.0),
                        track.max.y,
                    ),
                );
                renderer.draw_rounded_rect(
                    fill,
                    CornerRadii::same(1.5),
                    Some(self.style.progress_fill),
                    None,
                );
            }
        }

        renderer.draw_rect(
            self.bounds,
            None,
            Some(StrokeStyle::new(self.style.border_color, 1.0)),
        );
    }

    fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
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
        let UiEventKind::Pointer(pointer) = &event.kind else {
            return;
        };
        match pointer.kind {
            PointerEventKind::Enter | PointerEventKind::Leave => {}
            PointerEventKind::Down => {
                if let Some(position) = self.position_from_pointer(pointer.position) {
                    self.selection_anchor = Some(position);
                    self.selection_head = Some(position);
                    self.pointer_selecting = true;
                    self.dirty = true;
                    ctx.capture_pointer();
                    ctx.request_paint();
                }
            }
            PointerEventKind::Move if self.pointer_selecting && pointer.pressed => {
                if let Some(position) = self.position_from_pointer(pointer.position)
                    && self.selection_head != Some(position)
                {
                    self.selection_head = Some(position);
                    self.dirty = true;
                    ctx.request_paint();
                }
            }
            PointerEventKind::Up if self.pointer_selecting => {
                if let Some(position) = self.position_from_pointer(pointer.position) {
                    self.selection_head = Some(position);
                }
                self.pointer_selecting = false;
                self.dirty = true;
                ctx.release_pointer();
                ctx.request_paint();
            }
            PointerEventKind::Cancel if self.pointer_selecting => {
                self.pointer_selecting = false;
                self.dirty = true;
                ctx.release_pointer();
                ctx.request_paint();
            }
            PointerEventKind::Move | PointerEventKind::Up | PointerEventKind::Cancel => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::PointerEvent;

    fn row(sequence: u64) -> LogEntry {
        LogEntry::new(sequence, LogKind::Info, format!("row {sequence}"))
    }

    #[test]
    fn large_output_only_selects_viewport_rows_for_rendering() {
        let mut view = LogView::new();
        view.set_rows((0..2_048).map(row));
        view.layout(Vec2::ZERO, Vec2::new(900.0, 64_000.0));
        view.set_viewport(Rect::from_min_max(
            Vec2::new(0.0, 620.0),
            Vec2::new(900.0, 1_220.0),
        ));

        assert_eq!(view.filtered_count(), 2_048);
        let viewport_rows = (600.0 / view.style().row_height).ceil() as usize + 4;
        assert!(view.body().visible_rows().count() <= viewport_rows);
    }

    #[test]
    fn selection_copies_unicode_text_across_filtered_rows() {
        let mut view = LogView::new();
        view.set_rows([row(1), LogEntry::new(2, LogKind::Info, "渲染 完成")]);
        {
            let body = view.body_mut_preserving_layout();
            body.selection_anchor = Some(TextPosition {
                sequence: 1,
                byte: 4,
            });
            body.selection_head = Some(TextPosition {
                sequence: 2,
                byte: "渲染".len(),
            });
        }

        assert_eq!(view.selected_text().as_deref(), Some("1\n渲染"));
    }

    #[test]
    fn select_all_uses_the_compact_single_line_representation() {
        let mut view = LogView::new();
        view.set_rows([LogEntry::new(1, LogKind::Info, "first\nsecond")]);

        view.select_all();

        assert_eq!(view.selected_text().as_deref(), Some("first  ·  second"));
    }

    #[test]
    fn pointer_cancel_ends_selection_drag_without_clearing_selection() {
        let mut view = LogView::new();
        view.set_rows([row(1)]);
        let body = view.body_mut_preserving_layout();
        body.pointer_selecting = true;
        body.selection_anchor = Some(TextPosition {
            sequence: 1,
            byte: 0,
        });
        body.selection_head = Some(TextPosition {
            sequence: 1,
            byte: 2,
        });
        let body_id = body.id();
        let path = [body_id];
        let cancel = UiEvent {
            kind: UiEventKind::Pointer(PointerEvent {
                kind: PointerEventKind::Cancel,
                button: Default::default(),
                position: Vec2::ZERO,
                pressed: false,
            }),
            target: body_id,
        };

        let mut ctx = EventContext::new(UiEventPhase::Target, body_id, body_id, &path);
        body.handle_event(&mut ctx, &cancel);

        assert!(!body.pointer_selecting);
        assert!(body.selection_anchor.is_some());
        assert!(body.selection_head.is_some());
    }

    #[test]
    fn incremental_rows_update_cached_filter_without_replacing_the_store() {
        let mut view = LogView::new();
        view.set_filter("build", vec![LogKind::Success]);

        assert!(view.append(LogEntry::new(1, LogKind::Success, "Build completed")));
        assert!(view.append(LogEntry::new(2, LogKind::Info, "build skipped")));
        assert!(!view.append(LogEntry::new(1, LogKind::Success, "duplicate")));
        assert_eq!(view.filtered_count(), 1);

        assert!(view.upsert(LogEntry::new(1, LogKind::Error, "build failed")));
        assert_eq!(view.filtered_count(), 0);
    }

    #[test]
    fn append_and_filter_preserve_selection_by_sequence() {
        let mut view = LogView::new();
        view.set_rows([row(10), row(20)]);
        {
            let body = view.body_mut_preserving_layout();
            body.selection_anchor = Some(TextPosition {
                sequence: 10,
                byte: 0,
            });
            body.selection_head = Some(TextPosition {
                sequence: 20,
                byte: 3,
            });
        }

        assert!(view.append(row(30)));
        assert_eq!(view.selected_text().as_deref(), Some("row 10\nrow"));

        view.set_filter("row", Vec::new());
        assert_eq!(view.selected_text().as_deref(), Some("row 10\nrow"));
        assert!(view.truncate(2));
        assert!(view.selected_text().is_none());
    }

    #[test]
    fn internal_scroll_follows_tail_until_the_user_scrolls_away() {
        let mut view = LogView::new();
        view.set_rows((0..100).map(row));
        view.layout(Vec2::ZERO, Vec2::new(360.0, 100.0));
        assert!(view.vertical_scroll_range() > 0.0);
        assert!(view.is_at_tail());

        view.set_scroll_offset(Vec2::ZERO);
        assert!(!view.is_at_tail());
        assert!(view.append(row(100)));
        view.layout(Vec2::ZERO, Vec2::new(360.0, 100.0));
        assert_eq!(view.scroll_offset().y, 0.0);

        view.scroll_to_end();
        view.layout(Vec2::ZERO, Vec2::new(360.0, 100.0));
        assert!(view.is_at_tail());
    }
}
