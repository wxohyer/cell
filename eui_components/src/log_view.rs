use std::{cell::Cell, collections::HashMap, ops::Range};

use eui::layout::panel::ScrollbarStyle;
use eui::widgets::widget::{
    EventContext, PointerEventKind, SemanticsRole, UiCommand, UiEvent, UiEventKind, UiEventPhase,
    UiFocusEventKind, WidgetSemantics, estimate_text_size_with_font,
};
use eui::widgets::{PanelStyle, ScrollView};
use eui::{
    FocusOrigin, FontRequest, FontRole, Renderer, StrokeStyle, Theme, Widget, WidgetId,
    WidgetInvalidation,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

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
    pub row_hover: Color32,
    pub focus_border: Color32,
    pub divider_color: Color32,
    pub command_color: Color32,
    pub success_color: Color32,
    pub pending_color: Color32,
    pub error_color: Color32,
    pub info_color: Color32,
    pub error_background: Color32,
    pub message_font_role: FontRole,
    pub meta_font_role: FontRole,
}

/// Field overrides layered over the current theme. `style_mut` still opts out
/// of automatic theme management for the complete style.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LogViewStylePatch {
    pub row_height: Option<f32>,
    pub content_padding: Option<f32>,
    pub message_offset: Option<f32>,
    pub sequence_font_size: Option<f32>,
    pub kind_font_size: Option<f32>,
    pub message_font_size: Option<f32>,
    pub border_color: Option<Color32>,
    pub selection_color: Option<Color32>,
    pub progress_track: Option<Color32>,
    pub progress_fill: Option<Color32>,
    pub empty_text: Option<Color32>,
    pub sequence_text: Option<Color32>,
    pub message_text: Option<Color32>,
    pub muted_message_text: Option<Color32>,
    pub row_hover: Option<Color32>,
    pub focus_border: Option<Color32>,
    pub divider_color: Option<Color32>,
    pub command_color: Option<Color32>,
    pub success_color: Option<Color32>,
    pub pending_color: Option<Color32>,
    pub error_color: Option<Color32>,
    pub info_color: Option<Color32>,
    pub error_background: Option<Color32>,
    pub message_font_role: Option<FontRole>,
    pub meta_font_role: Option<FontRole>,
}

impl LogViewStylePatch {
    fn apply_to(&self, style: &mut LogViewStyle) {
        if let Some(value) = self.row_height {
            style.row_height = value;
        }
        if let Some(value) = self.content_padding {
            style.content_padding = value;
        }
        if let Some(value) = self.message_offset {
            style.message_offset = value;
        }
        if let Some(value) = self.sequence_font_size {
            style.sequence_font_size = value;
        }
        if let Some(value) = self.kind_font_size {
            style.kind_font_size = value;
        }
        if let Some(value) = self.message_font_size {
            style.message_font_size = value;
        }
        if let Some(value) = self.border_color {
            style.border_color = value;
        }
        if let Some(value) = self.selection_color {
            style.selection_color = value;
        }
        if let Some(value) = self.progress_track {
            style.progress_track = value;
        }
        if let Some(value) = self.progress_fill {
            style.progress_fill = value;
        }
        if let Some(value) = self.empty_text {
            style.empty_text = value;
        }
        if let Some(value) = self.sequence_text {
            style.sequence_text = value;
        }
        if let Some(value) = self.message_text {
            style.message_text = value;
        }
        if let Some(value) = self.muted_message_text {
            style.muted_message_text = value;
        }
        if let Some(value) = self.row_hover {
            style.row_hover = value;
        }
        if let Some(value) = self.focus_border {
            style.focus_border = value;
        }
        if let Some(value) = self.divider_color {
            style.divider_color = value;
        }
        if let Some(value) = self.command_color {
            style.command_color = value;
        }
        if let Some(value) = self.success_color {
            style.success_color = value;
        }
        if let Some(value) = self.pending_color {
            style.pending_color = value;
        }
        if let Some(value) = self.error_color {
            style.error_color = value;
        }
        if let Some(value) = self.info_color {
            style.info_color = value;
        }
        if let Some(value) = self.error_background {
            style.error_background = value;
        }
        if let Some(value) = self.message_font_role {
            style.message_font_role = value;
        }
        if let Some(value) = self.meta_font_role {
            style.meta_font_role = value;
        }
    }

    fn merge(&mut self, patch: Self) {
        if patch.row_height.is_some() {
            self.row_height = patch.row_height;
        }
        if patch.content_padding.is_some() {
            self.content_padding = patch.content_padding;
        }
        if patch.message_offset.is_some() {
            self.message_offset = patch.message_offset;
        }
        if patch.sequence_font_size.is_some() {
            self.sequence_font_size = patch.sequence_font_size;
        }
        if patch.kind_font_size.is_some() {
            self.kind_font_size = patch.kind_font_size;
        }
        if patch.message_font_size.is_some() {
            self.message_font_size = patch.message_font_size;
        }
        if patch.border_color.is_some() {
            self.border_color = patch.border_color;
        }
        if patch.selection_color.is_some() {
            self.selection_color = patch.selection_color;
        }
        if patch.progress_track.is_some() {
            self.progress_track = patch.progress_track;
        }
        if patch.progress_fill.is_some() {
            self.progress_fill = patch.progress_fill;
        }
        if patch.empty_text.is_some() {
            self.empty_text = patch.empty_text;
        }
        if patch.sequence_text.is_some() {
            self.sequence_text = patch.sequence_text;
        }
        if patch.message_text.is_some() {
            self.message_text = patch.message_text;
        }
        if patch.muted_message_text.is_some() {
            self.muted_message_text = patch.muted_message_text;
        }
        if patch.row_hover.is_some() {
            self.row_hover = patch.row_hover;
        }
        if patch.focus_border.is_some() {
            self.focus_border = patch.focus_border;
        }
        if patch.divider_color.is_some() {
            self.divider_color = patch.divider_color;
        }
        if patch.command_color.is_some() {
            self.command_color = patch.command_color;
        }
        if patch.success_color.is_some() {
            self.success_color = patch.success_color;
        }
        if patch.pending_color.is_some() {
            self.pending_color = patch.pending_color;
        }
        if patch.error_color.is_some() {
            self.error_color = patch.error_color;
        }
        if patch.info_color.is_some() {
            self.info_color = patch.info_color;
        }
        if patch.error_background.is_some() {
            self.error_background = patch.error_background;
        }
        if patch.message_font_role.is_some() {
            self.message_font_role = patch.message_font_role;
        }
        if patch.meta_font_role.is_some() {
            self.meta_font_role = patch.meta_font_role;
        }
    }
}

impl Default for LogViewStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl LogViewStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            row_height: 22.0,
            content_padding: 2.0,
            message_offset: 118.0,
            sequence_font_size: 9.5,
            kind_font_size: 9.5,
            message_font_size: 11.0,
            border_color: with_alpha(theme.palette.border, 150),
            selection_color: with_alpha(theme.palette.accent, 92),
            progress_track: with_alpha(theme.palette.border, 150),
            progress_fill: theme.palette.accent,
            empty_text: theme.palette.muted,
            sequence_text: with_alpha(theme.palette.muted, 176),
            message_text: theme.palette.text,
            muted_message_text: with_alpha(theme.palette.text, 190),
            row_hover: with_alpha(theme.palette.text, 12),
            focus_border: theme.palette.accent,
            divider_color: with_alpha(theme.palette.border, 96),
            command_color: theme.palette.accent,
            success_color: theme.palette.success,
            pending_color: theme.palette.warning,
            error_color: theme.palette.danger,
            info_color: theme.palette.muted,
            error_background: with_alpha(theme.palette.danger, 20),
            message_font_role: theme.typography.monospace,
            meta_font_role: theme.typography.ui,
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
    sequence_text: Vec<String>,
    visible_indices: Vec<usize>,
    visible_rank: HashMap<u64, usize>,
    sequence_index: HashMap<u64, usize>,
    query_folded: String,
    kinds: Vec<LogKind>,
    #[cfg(test)]
    visible_rebuilds: usize,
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
        self.sequence_text
            .push(format_sequence(self.rows[index].sequence));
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
        let was_visible = self.contains_visible_sequence(row.sequence);
        if self.rows[index].text != row.text {
            self.display_text[index] = compact_text(&row.text);
            self.search_text[index] = self.display_text[index].to_lowercase();
        }
        let is_visible = self.matches_cached(row.kind, &self.search_text[index]);
        self.rows[index] = row;
        if was_visible != is_visible {
            self.rebuild_visible();
        }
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
        self.sequence_text.drain(..remove);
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
        self.sequence_text.clear();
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

    fn sequence_label(&self, visible_index: usize) -> Option<&str> {
        self.visible_indices
            .get(visible_index)
            .and_then(|index| self.sequence_text.get(*index))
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
        self.sequence_text = self
            .rows
            .iter()
            .map(|row| format_sequence(row.sequence))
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
        #[cfg(test)]
        {
            self.visible_rebuilds += 1;
        }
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
    style_patch: LogViewStylePatch,
    bounds: Rect,
    viewport: Rect,
    selection_anchor: Option<TextPosition>,
    selection_head: Option<TextPosition>,
    pointer_selecting: bool,
    hovered_row: Option<usize>,
    focus_visible: bool,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
    rendered_range: Cell<(usize, usize)>,
    rendered_rows: Cell<usize>,
}

impl LogBody {
    fn new() -> Self {
        Self::themed(LogViewStyle::from_theme(&Theme::default()), true)
    }

    fn themed(style: LogViewStyle, theme_managed: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            store: LogStore::default(),
            style,
            style_patch: LogViewStylePatch::default(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            viewport: Rect::from_min_max(Vec2::ZERO, Vec2::new(1600.0, 1200.0)),
            selection_anchor: None,
            selection_head: None,
            pointer_selecting: false,
            hovered_row: None,
            focus_visible: false,
            theme_managed,
            dirty: true,
            layout_dirty: true,
            rendered_range: Cell::new((0, 0)),
            rendered_rows: Cell::new(0),
        }
    }

    pub fn style(&self) -> &LogViewStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut LogViewStyle {
        self.theme_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    fn apply_style(&mut self, style: LogViewStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= self.style.row_height != style.row_height
            || self.style.content_padding != style.content_padding
            || self.style.message_offset != style.message_offset
            || self.style.sequence_font_size != style.sequence_font_size
            || self.style.kind_font_size != style.kind_font_size
            || self.style.message_font_size != style.message_font_size
            || self.style.message_font_role != style.message_font_role
            || self.style.meta_font_role != style.meta_font_role;
        self.style = style;
        self.dirty = true;
    }

    fn apply_style_patch(&mut self, patch: LogViewStylePatch) {
        let mut style = self.style.clone();
        patch.apply_to(&mut style);
        self.style_patch.merge(patch);
        self.apply_style(style);
    }

    fn set_rows(&mut self, rows: impl IntoIterator<Item = LogEntry>) -> bool {
        let rows = rows.into_iter().collect::<Vec<_>>();
        let append_from = self.store.rows.len();
        let append_only = rows.len() >= append_from
            && self
                .store
                .rows
                .iter()
                .zip(&rows)
                .all(|(current, next)| current == next);
        let changed = if append_only {
            rows.into_iter()
                .skip(append_from)
                .map(|row| usize::from(self.store.append(row)))
                .sum::<usize>()
                > 0
        } else {
            self.store.set_rows(rows)
        };
        if changed {
            self.validate_selection();
            self.dirty = true;
            self.layout_dirty = true;
        }
        changed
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

    /// Updates a matching sequence or appends it when absent. Returns whether an
    /// existing row was replaced and whether visible content height changed.
    fn upsert(&mut self, row: LogEntry) -> (bool, bool) {
        let existed = self.store.sequence_index.contains_key(&row.sequence);
        let was_visible = self.store.contains_visible_sequence(row.sequence);
        let visible_count = self.filtered_count();
        let sequence = row.sequence;
        let changed = self.store.upsert(row);
        let geometry_changed = visible_count != self.filtered_count();
        if changed || !existed {
            self.validate_selection();
            self.dirty |= was_visible || self.store.contains_visible_sequence(sequence);
            self.layout_dirty |= geometry_changed;
        }
        (existed && changed, geometry_changed)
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

    fn set_filter(&mut self, query: impl Into<String>, kinds: Vec<LogKind>) -> bool {
        let changed = self.store.set_filter(query.into(), kinds);
        if changed {
            self.validate_selection();
            self.dirty = true;
            self.layout_dirty = true;
        }
        changed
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

    fn visible_rows_in(&self, viewport: Rect) -> impl Iterator<Item = (usize, &LogEntry)> {
        let origin_y = self.bounds.min.y + self.style.content_padding;
        let row_height = self.style.row_height.max(1.0);
        let count = self.filtered_count();
        let first = ((viewport.min.y - origin_y) / row_height).floor().max(0.0) as usize;
        let end = ((viewport.max.y - origin_y) / row_height).ceil().max(0.0) as usize;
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

    fn hovered_row_from_pointer(&self, position: Vec2) -> Option<usize> {
        if !rect_contains(self.bounds, position) {
            return None;
        }
        let relative_y = position.y - self.bounds.min.y - self.style.content_padding;
        if relative_y < 0.0 {
            return None;
        }
        let row = (relative_y / self.style.row_height.max(1.0)).floor() as usize;
        (row < self.filtered_count()).then_some(row)
    }

    fn byte_at_x(&self, text: &str, x: f32) -> usize {
        if x <= 0.0 || text.is_empty() {
            return 0;
        }
        let boundaries = text
            .char_indices()
            .map(|(byte, _)| byte)
            .chain([text.len()])
            .collect::<Vec<_>>();
        let mut low = 0usize;
        let mut high = boundaries.len() - 1;
        while low < high {
            let middle = (low + high) / 2;
            let width = estimate_text_size_with_font(
                &text[..boundaries[middle]],
                self.style.message_font_size,
                self.style.message_font_role,
                None,
            )
            .x;
            if width < x {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        let right = boundaries[low];
        let left = boundaries[low.saturating_sub(1)];
        let left_width = estimate_text_size_with_font(
            &text[..left],
            self.style.message_font_size,
            self.style.message_font_role,
            None,
        )
        .x;
        let right_width = estimate_text_size_with_font(
            &text[..right],
            self.style.message_font_size,
            self.style.message_font_role,
            None,
        )
        .x;
        if x - left_width <= right_width - x {
            left
        } else {
            right
        }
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

    fn palette(&self, kind: LogKind) -> (Color32, Option<Color32>, &'static str) {
        match kind {
            LogKind::Command => (self.style.command_color, None, "CMD"),
            LogKind::Success => (self.style.success_color, None, "OK"),
            LogKind::Pending => (self.style.pending_color, None, "TASK"),
            LogKind::Error => (
                self.style.error_color,
                Some(self.style.error_background),
                "ERR",
            ),
            LogKind::Info => (self.style.info_color, None, "INFO"),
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

fn format_sequence(sequence: u64) -> String {
    format!("#{sequence:04}")
}

fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    let [red, green, blue, _] = color.to_rgba();
    Color32::from_rgba_unmultiplied(red, green, blue, alpha)
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

fn apply_scroll_theme(scroll: &mut ScrollView, theme: &Theme) {
    let style = scroll.style_mut();
    style.background = Some(theme.palette.field);
    style.border_color = None;
    style.border_width = 0.0;
    style.shadow = None;
    style.scrollbar.track_color = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
    style.scrollbar.thumb_color = theme.palette.muted.with_alpha(ScrollbarStyle::IDLE_ALPHA);
    style.scrollbar.thumb_hover_color = theme.palette.muted.with_alpha(ScrollbarStyle::HOVER_ALPHA);
    style.scrollbar.thumb_pressed_color = theme
        .palette
        .accent
        .with_alpha(ScrollbarStyle::PRESSED_ALPHA);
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
                UiCommand::Cut | UiCommand::Paste => {}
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
        self.rendered_rows.set(0);
        self.rendered_range.set((0, 0));
        if self.store.rows.is_empty() {
            renderer.draw_text_with_request(
                self.bounds.min + Vec2::new(10.0, 10.0),
                "LogView 已就绪。",
                self.style.empty_text,
                self.style.message_font_size,
                None,
                &FontRequest::role(self.style.message_font_role),
            );
            return;
        }

        let meta_request = FontRequest::role(self.style.meta_font_role);
        let message_request = FontRequest::role(self.style.message_font_role);
        let viewport = renderer.clip_rect().unwrap_or(self.viewport);
        if viewport.width() <= 0.0 || viewport.height() <= 0.0 {
            return;
        }
        for (visible_index, row) in self.visible_rows_in(viewport) {
            let y = self.bounds.min.y
                + self.style.content_padding
                + visible_index as f32 * self.style.row_height;
            let rect = Rect::from_min_max(
                Vec2::new(self.bounds.min.x + 2.0, y),
                Vec2::new(self.bounds.max.x - 6.0, y + self.style.row_height),
            );
            if rect.max.x <= viewport.min.x
                || rect.min.x >= viewport.max.x
                || rect.max.y <= viewport.min.y
                || rect.min.y >= viewport.max.y
            {
                continue;
            }
            let count = self.rendered_rows.get();
            if count == 0 {
                self.rendered_range.set((visible_index, visible_index + 1));
            } else {
                self.rendered_range
                    .set((self.rendered_range.get().0, visible_index + 1));
            }
            self.rendered_rows.set(count + 1);
            let (color, background, label) = self.palette(row.kind);
            if let Some(background) = background {
                renderer.draw_rect(rect, Some(background), None);
            }
            if self.hovered_row == Some(visible_index) {
                renderer.draw_rect(rect, Some(self.style.row_hover), None);
            }
            renderer.draw_text_with_request(
                Vec2::new(rect.min.x + 7.0, rect.min.y + 4.0),
                self.store.sequence_label(visible_index).unwrap_or_default(),
                self.style.sequence_text,
                self.style.sequence_font_size,
                None,
                &meta_request,
            );
            let kind_rect = Rect::from_min_max(
                Vec2::new(rect.min.x + 62.0, rect.min.y + 3.0),
                Vec2::new(rect.min.x + 108.0, rect.max.y - 3.0),
            );
            renderer.draw_rounded_rect(
                kind_rect,
                CornerRadii::same(3.0),
                Some(with_alpha(color, 22)),
                None,
            );
            renderer.draw_text_with_request(
                Vec2::new(kind_rect.min.x + 6.0, kind_rect.min.y + 2.0),
                label,
                color,
                self.style.kind_font_size,
                None,
                &meta_request,
            );
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(
                        rect.min.x + self.style.message_offset - 7.0,
                        rect.min.y + 4.0,
                    ),
                    Vec2::new(
                        rect.min.x + self.style.message_offset - 6.0,
                        rect.max.y - 4.0,
                    ),
                ),
                Some(self.style.divider_color),
                None,
            );
            let text = self.store.display(visible_index).unwrap_or_default();
            let text_origin = Vec2::new(rect.min.x + self.style.message_offset, rect.min.y + 3.5);
            if let Some((start, end)) = self.selection_span(visible_index, text) {
                let start_x = estimate_text_size_with_font(
                    &text[..start],
                    self.style.message_font_size,
                    self.style.message_font_role,
                    None,
                )
                .x;
                let end_x = estimate_text_size_with_font(
                    &text[..end],
                    self.style.message_font_size,
                    self.style.message_font_role,
                    None,
                )
                .x;
                renderer.draw_rect(
                    Rect::from_min_max(
                        Vec2::new(text_origin.x + start_x, rect.min.y + 1.0),
                        Vec2::new(text_origin.x + end_x, rect.max.y - 1.0),
                    ),
                    Some(self.style.selection_color),
                    None,
                );
            }
            renderer.draw_text_with_request(
                text_origin,
                text,
                if row.kind == LogKind::Info {
                    self.style.muted_message_text
                } else {
                    self.style.message_text
                },
                self.style.message_font_size,
                None,
                &message_request,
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
            Some(StrokeStyle::new(
                if self.focus_visible {
                    self.style.focus_border
                } else {
                    self.style.border_color
                },
                if self.focus_visible { 1.5 } else { 1.0 },
            )),
        );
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

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            let mut style = LogViewStyle::from_theme(theme);
            self.style_patch.apply_to(&mut style);
            self.apply_style(style);
        }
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
        let next_hover = match pointer.kind {
            PointerEventKind::Leave | PointerEventKind::Cancel => None,
            _ => self.hovered_row_from_pointer(pointer.position),
        };
        if self.hovered_row != next_hover {
            self.hovered_row = next_hover;
            self.dirty = true;
            ctx.request_paint();
        }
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
    use eui::WidgetExt;
    use super::*;
    use eui::{FontAtlas, PointerEvent, TextEditState, UiInput, UiScene};

    fn row(sequence: u64) -> LogEntry {
        LogEntry::new(sequence, LogKind::Info, format!("row {sequence}"))
    }

    #[test]
    fn audit_regression_keyboard_scroll_only_paints_and_does_not_leave_a_pending_tail_jump() {
        let mut view = LogView::new();
        view.set_rows((0..100).map(row));
        view.select_all();
        let selection = view.selected_text();
        let row_height = view.style().row_height;
        let id = view.id();
        let mut scene = UiScene::new(view);
        let size = Vec2::new(480., 160.);
        scene.update(size, UiInput::default());
        scene.request_focus(id);
        scene.update(size, UiInput::default());
        let range = scene
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<LogView>()
                    .unwrap()
                    .vertical_scroll_range()
            })
            .unwrap();
        let page = size.y - row_height;
        for (key, expected) in [
            (eui::UiKey::Home, 0.),
            (eui::UiKey::ArrowUp, 0.),
            (eui::UiKey::ArrowDown, row_height),
            (eui::UiKey::PageDown, row_height + page),
            (eui::UiKey::End, range),
            (eui::UiKey::PageUp, range - page),
            (eui::UiKey::ArrowUp, range - page - row_height),
        ] {
            let frame = scene.update_with_event(
                size,
                UiInput::default(),
                UiEventKind::Key(eui::UiKeyEvent {
                    key,
                    repeat_count: 1,
                    modifiers: Default::default(),
                }),
            );
            assert_eq!(frame.timings.layout_passes, 0, "{key:?}");
            scene
                .with_widget(id, |widget| {
                    let view = widget.as_any().downcast_ref::<LogView>().unwrap();
                    assert!((view.scroll_offset().y - expected).abs() < 0.01, "{key:?}");
                    assert_eq!(view.selected_text(), selection);
                })
                .unwrap();
        }
        scene
            .with_widget(id, |widget| {
                let view = widget.as_any().downcast_ref::<LogView>().unwrap();
                assert!(!view.is_at_tail());
                assert!(!view.pending_follow_tail);
            })
            .unwrap();
        scene
            .with_widget_mut_preserving_structure(id, |widget| {
                let view = widget.as_any_mut().downcast_mut::<LogView>().unwrap();
                view.append(row(100));
            })
            .unwrap();
        scene.update(size, UiInput::default());
        scene
            .with_widget(id, |widget| {
                let view = widget.as_any().downcast_ref::<LogView>().unwrap();
                assert!((view.scroll_offset().y - (range - page - row_height)).abs() < 0.01);
            })
            .unwrap();
        scene.update_with_event(
            size,
            UiInput::default(),
            UiEventKind::Key(eui::UiKeyEvent {
                key: eui::UiKey::End,
                repeat_count: 1,
                modifiers: Default::default(),
            }),
        );
        scene
            .with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<LogView>()
                    .unwrap()
                    .append(row(101));
            })
            .unwrap();
        scene.update(size, UiInput::default());
        scene
            .with_widget(id, |widget| {
                assert!(
                    widget
                        .as_any()
                        .downcast_ref::<LogView>()
                        .unwrap()
                        .is_at_tail()
                )
            })
            .unwrap();
    }

    #[test]
    fn audit_regression_style_patch_same_value_is_clean_colors_only_paint_and_geometry_relayouts() {
        let mut view = LogView::new();
        view.set_follow_tail(false);
        view.set_rows((0..100).map(row));
        view.layout(Vec2::ZERO, Vec2::new(480., 160.));
        view.mark_clean();
        view.apply_style_patch(LogViewStylePatch {
            message_text: Some(view.style().message_text),
            ..Default::default()
        });
        assert_eq!(view.body().invalidation(), WidgetInvalidation::Clean);
        view.apply_style_patch(LogViewStylePatch {
            message_text: Some(Color32::from_rgb(255, 255, 255)),
            ..Default::default()
        });
        assert_eq!(view.body().invalidation(), WidgetInvalidation::Paint);
        view.mark_clean();
        view.apply_style_patch(LogViewStylePatch {
            row_height: Some(view.style().row_height + 4.),
            ..Default::default()
        });
        assert_eq!(view.body().invalidation(), WidgetInvalidation::Layout);
        let id = view.id();
        let mut scene = UiScene::new(view);
        let size = Vec2::new(480., 160.);
        scene.update(size, UiInput::default());
        let range = scene
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<LogView>()
                    .unwrap()
                    .vertical_scroll_range()
            })
            .unwrap();
        scene
            .with_widget_mut_preserving_structure(id, |widget| {
                let view = widget.as_any_mut().downcast_mut::<LogView>().unwrap();
                view.apply_style_patch(LogViewStylePatch {
                    message_text: Some(Color32::from_rgb(3, 5, 7)),
                    ..Default::default()
                });
            })
            .unwrap();
        let frame = scene.update(size, UiInput::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(!frame.timings.base_mesh_reused);
        scene
            .with_widget_mut_preserving_structure(id, |widget| {
                let view = widget.as_any_mut().downcast_mut::<LogView>().unwrap();
                view.apply_style_patch(LogViewStylePatch {
                    row_height: Some(view.style().row_height + 4.),
                    ..Default::default()
                });
            })
            .unwrap();
        let frame = scene.update(size, UiInput::default());
        assert_eq!(frame.timings.layout_passes, 1);
        scene
            .with_widget(id, |widget| {
                assert!(
                    widget
                        .as_any()
                        .downcast_ref::<LogView>()
                        .unwrap()
                        .vertical_scroll_range()
                        > range
                )
            })
            .unwrap();
    }

    #[test]
    fn audit_regression_offscreen_log_rows_do_not_enter_font_layout_and_partial_edges_still_paint()
    {
        let mut view = LogView::new();
        view.set_follow_tail(false);
        view.set_rows([
            LogEntry::new(0, LogKind::Error, "above exclusive long label"),
            LogEntry::new(1, LogKind::Info, "visible unique label"),
            LogEntry::new(2, LogKind::Success, "below exclusive long label"),
        ]);
        view.layout(Vec2::new(31., 55.), Vec2::new(480., 160.));
        let row_top =
            view.body().bounds.min.y + view.style().content_padding + view.style().row_height;
        let clip = Rect::from_min_max(
            Vec2::new(31., row_top),
            Vec2::new(511., row_top + view.style().row_height),
        );
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        let destination =
            Rect::from_min_max(Vec2::new(11., 17.), Vec2::new(11., 17.) + clip.size());
        renderer.render_translated_clipped(destination, destination.min - clip.min, |renderer| {
            renderer.render_widget(view.body());
        });
        let mesh = renderer.into_mesh();
        assert!(!mesh.glyphs.is_empty());
        assert_eq!(view.last_rendered_row_range(), 1..2);
        assert_eq!(
            font.text_layout_cache_stats().1,
            3,
            "only sequence, kind and message for one row"
        );
        let mut renderer = Renderer::new(&mut font, None);
        renderer.push_clip(Rect::from_min_max(
            Vec2::new(0., row_top - 2.),
            Vec2::new(480., row_top + 2.),
        ));
        renderer.render_widget(view.body());
        renderer.into_mesh();
        assert_eq!(view.last_rendered_row_range(), 0..2);
        for clip in [
            Rect::from_min_max(Vec2::new(512., row_top), Vec2::new(600., row_top + 10.)),
            Rect::from_min_max(Vec2::new(32., row_top), Vec2::new(32., row_top + 10.)),
        ] {
            let mut renderer = Renderer::new(&mut font, None);
            renderer.push_clip(clip);
            renderer.render_widget(view.body());
            assert!(renderer.into_mesh().glyphs.is_empty());
            assert_eq!(view.last_rendered_row_count(), 0);
        }
    }

    #[test]
    fn audit_regression_progress_upsert_only_paints_without_rebuilding_filter_or_changing_selection()
     {
        let mut view = LogView::new();
        view.set_follow_tail(false);
        view.set_rows((0..1000).map(|sequence| {
            LogEntry::new(sequence, LogKind::Pending, format!("task {sequence}"))
                .with_progress(Some(0.1))
        }));
        view.set_filter("task", vec![LogKind::Pending]);
        view.select_all();
        let id = view.id();
        let mut scene = UiScene::new(view);
        let size = Vec2::new(480., 160.);
        let before_mesh = scene.update(size, UiInput::default()).mesh;
        let before = scene
            .with_widget(id, |widget| {
                let view = widget.as_any().downcast_ref::<LogView>().unwrap();
                (
                    view.body().store.visible_rebuilds,
                    view.vertical_scroll_range(),
                    view.selected_text(),
                    view.body().store.display_text[2].as_ptr() as usize,
                    view.body().store.search_text[2].as_ptr() as usize,
                    view.body().store.sequence_text[2].as_ptr() as usize,
                )
            })
            .unwrap();
        scene
            .with_widget_mut_preserving_structure(id, |widget| {
                let view = widget.as_any_mut().downcast_mut::<LogView>().unwrap();
                assert!(
                    view.upsert(
                        LogEntry::new(2, LogKind::Pending, "task 2").with_progress(Some(0.8))
                    )
                );
                assert_eq!(view.body().store.visible_rebuilds, before.0);
                assert_eq!(
                    view.body().store.display_text[2].as_ptr() as usize,
                    before.3
                );
                assert_eq!(view.body().store.search_text[2].as_ptr() as usize, before.4);
                assert_eq!(
                    view.body().store.sequence_text[2].as_ptr() as usize,
                    before.5
                );
            })
            .unwrap();
        let frame = scene.update(size, UiInput::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(!frame.timings.base_mesh_reused);
        assert_ne!(
            frame.mesh.vertices, before_mesh.vertices,
            "progress fill geometry changes"
        );
        scene
            .with_widget(id, |widget| {
                let view = widget.as_any().downcast_ref::<LogView>().unwrap();
                assert_eq!(view.vertical_scroll_range(), before.1);
                assert_eq!(view.selected_text(), before.2);
                assert_eq!(view.filtered_count(), 1000);
            })
            .unwrap();
    }

    #[test]
    fn audit_regression_upsert_text_kind_filter_membership_and_hidden_rows_remain_consistent() {
        let mut view = LogView::new();
        view.set_follow_tail(false);
        view.set_filter("task", vec![LogKind::Pending]);
        view.set_rows(
            (0..5).map(|sequence| {
                LogEntry::new(sequence, LogKind::Pending, format!("task {sequence}"))
            }),
        );
        view.layout(Vec2::ZERO, Vec2::new(480., 80.));
        view.mark_clean();
        let rebuilds = view.body().store.visible_rebuilds;
        assert!(view.upsert(LogEntry::new(2, LogKind::Pending, "task renamed")));
        assert_eq!(view.body().invalidation(), WidgetInvalidation::Paint);
        assert_eq!(view.body().store.visible_rebuilds, rebuilds);
        assert_eq!(view.body().store.display(2), Some("task renamed"));
        view.mark_clean();
        assert!(view.upsert(LogEntry::new(2, LogKind::Success, "task renamed")));
        assert_eq!(view.filtered_count(), 4);
        assert_eq!(view.body().store.visible_position(3), Some(2));
        assert_eq!(view.body().invalidation(), WidgetInvalidation::Layout);
        view.layout(Vec2::ZERO, Vec2::new(480., 80.));
        view.mark_clean();
        let rebuilds = view.body().store.visible_rebuilds;
        assert!(
            view.upsert(
                LogEntry::new(2, LogKind::Success, "task renamed").with_progress(Some(0.9))
            )
        );
        assert_eq!(view.body().store.visible_rebuilds, rebuilds);
        assert_eq!(view.body().invalidation(), WidgetInvalidation::Clean);
        assert!(view.upsert(LogEntry::new(2, LogKind::Pending, "does not match")));
        assert_eq!(view.body().invalidation(), WidgetInvalidation::Clean);
        assert_eq!(view.filtered_count(), 4);
        assert!(view.upsert(LogEntry::new(2, LogKind::Pending, "task returns")));
        assert_eq!(view.filtered_count(), 5);
        assert_eq!(view.body().store.visible_position(2), Some(2));
        assert_eq!(view.body().store.visible_position(3), Some(3));
        assert_eq!(view.body().invalidation(), WidgetInvalidation::Layout);
        view.select_all();
        assert!(view.selected_text().unwrap().contains("task returns"));
        view.upsert(LogEntry::new(
            0,
            LogKind::Info,
            "task selected endpoint removed",
        ));
        assert!(view.selected_text().is_none());
        view.layout(Vec2::ZERO, Vec2::new(480., 80.));
        view.mark_clean();
        let count = view.filtered_count();
        assert!(!view.upsert(LogEntry::new(20, LogKind::Info, "task hidden append")));
        assert_eq!(view.filtered_count(), count);
        assert_eq!(view.body().invalidation(), WidgetInvalidation::Clean);
        assert!(!view.upsert(LogEntry::new(21, LogKind::Pending, "task visible append")));
        assert_eq!(view.filtered_count(), count + 1);
        assert_eq!(view.body().invalidation(), WidgetInvalidation::Layout);
    }

    #[test]
    fn large_output_only_selects_viewport_rows_for_rendering() {
        let mut view = LogView::new();
        view.set_rows((0..2_048).map(row));
        view.layout(Vec2::ZERO, Vec2::new(900.0, 64_000.0));
        let viewport = Rect::from_min_max(Vec2::new(0.0, 620.0), Vec2::new(900.0, 1_220.0));

        assert_eq!(view.filtered_count(), 2_048);
        let viewport_rows = (600.0 / view.style().row_height).ceil() as usize + 4;
        assert!(view.body().visible_rows_in(viewport).count() <= viewport_rows);
    }

    #[test]
    fn ten_thousand_rows_paint_only_first_middle_and_tail_viewports() {
        fn widgets(widget: &dyn Widget) -> usize {
            let mut count = 1;
            widget.visit_all_children(&mut |child| count += widgets(child));
            count
        }
        let mut view = LogView::new();
        let initial_widgets = widgets(&view);
        view.set_follow_tail(false);
        view.extend((0..10_000).map(row));
        let size = Vec2::new(900., 240.);
        view.layout(Vec2::ZERO, size);
        let range = view.vertical_scroll_range();
        assert!(range > 200_000.);
        let mut font = FontAtlas::default();
        let max_rows = (size.y / view.style().row_height).ceil() as usize + 4;
        for offset in [0., range * 0.5, range] {
            view.set_scroll_offset(Vec2::new(0., offset));
            view.layout(Vec2::ZERO, size);
            let mut renderer = Renderer::new(&mut font, None);
            renderer.render_widget(&view);
            let mesh = renderer.into_mesh();
            assert!(!mesh.vertices.is_empty());
            let visible = view.last_rendered_row_range();
            assert!(view.last_rendered_row_count() > 0);
            assert!(view.last_rendered_row_count() <= max_rows);
            assert_eq!(visible.len(), view.last_rendered_row_count());
            if offset == 0. {
                assert_eq!(visible.start, 0);
            } else if offset == range {
                assert_eq!(visible.end, 10_000);
            } else {
                assert!(visible.start > 4_000 && visible.end < 6_000);
            }
            println!(
                "LogView 10000: offset={offset}, rendered={visible:?}, row_widgets={}, fixed_widgets={}, cache_utf8_bytes={}",
                view.retained_row_widget_count(),
                widgets(&view),
                view.cached_text_bytes()
            );
        }
        assert_eq!(widgets(&view), initial_widgets);
        assert_eq!(view.retained_row_widget_count(), 0);
        let cache = view.cached_text_bytes();
        view.extend((10_000..11_000).map(row));
        view.truncate(10_000);
        assert_eq!(view.rows().len(), 10_000);
        assert!(view.cached_text_bytes() < cache * 2);
        println!(
            "LogView steady retention: cached_utf8_before={cache}, after={}",
            view.cached_text_bytes()
        );
    }

    #[test]
    fn truncation_and_filter_preserve_the_retained_sequence_scroll_anchor() {
        let mut view = LogView::new();
        view.set_follow_tail(false);
        view.set_rows((0..10_000).map(row));
        let size = Vec2::new(800., 240.);
        view.layout(Vec2::ZERO, size);
        let offset = view.style().content_padding + 5_000. * view.style().row_height + 7.;
        view.set_scroll_offset(Vec2::new(0., offset));
        let anchor = view.scroll_anchor().unwrap();
        assert_eq!(anchor.0, 5_000);
        view.extend((10_000..11_000).map(row));
        view.truncate(10_000);
        view.layout(Vec2::ZERO, size);
        assert_eq!(view.scroll_anchor().unwrap(), anchor);
        view.set_filter("row", Vec::new());
        view.layout(Vec2::ZERO, size);
        assert_eq!(view.scroll_anchor().unwrap(), anchor);
        view.layout(Vec2::ZERO, Vec2::new(420., 180.));
        assert_eq!(view.scroll_anchor().unwrap(), anchor);
    }

    #[test]
    fn normalized_keyboard_reaches_home_middle_tail_without_losing_selection() {
        let mut view = LogView::new();
        view.set_rows((0..10_000).map(row));
        view.select_all();
        let id = view.id();
        let mut scene = UiScene::new(view);
        let size = Vec2::new(800., 240.);
        scene.update(size, UiInput::default());
        scene.request_focus(id);
        scene.update(size, UiInput::default());
        let key = |scene: &mut UiScene, key| {
            scene.update_with_event(
                size,
                UiInput::default(),
                UiEventKind::Key(eui::UiKeyEvent {
                    key,
                    repeat_count: 1,
                    modifiers: Default::default(),
                }),
            );
        };
        key(&mut scene, eui::UiKey::Home);
        scene.with_widget(id, |widget| {
            assert_eq!(
                widget
                    .as_any()
                    .downcast_ref::<LogView>()
                    .unwrap()
                    .scroll_offset()
                    .y,
                0.
            )
        });
        key(&mut scene, eui::UiKey::ArrowDown);
        key(&mut scene, eui::UiKey::PageDown);
        let first = scene
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<LogView>()
                    .unwrap()
                    .scroll_offset()
                    .y
            })
            .unwrap();
        assert!(first > 100.);
        for _ in 0..500 {
            key(&mut scene, eui::UiKey::PageDown);
        }
        let middle = scene
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<LogView>()
                    .unwrap()
                    .scroll_offset()
                    .y
            })
            .unwrap();
        assert!(middle > 90_000. && middle < 130_000.);
        key(&mut scene, eui::UiKey::End);
        scene.with_widget(id, |widget| {
            let log = widget.as_any().downcast_ref::<LogView>().unwrap();
            assert!(log.is_at_tail());
            assert!(log.selected_text().unwrap().contains("row 9999"));
        });
        key(&mut scene, eui::UiKey::PageUp);
        key(&mut scene, eui::UiKey::ArrowUp);
        scene.with_widget(id, |widget| {
            assert!(
                !widget
                    .as_any()
                    .downcast_ref::<LogView>()
                    .unwrap()
                    .is_at_tail()
            )
        });
    }

    #[test]
    fn original_copy_preserves_newlines_and_has_an_explicit_utf8_budget() {
        let mut view = LogView::new();
        view.set_rows([LogEntry::new(1, LogKind::Info, "  first\n second🙂  ")]);
        view.select_all();
        assert_eq!(view.selected_text().as_deref(), Some("first  ·  second🙂"));
        assert_eq!(
            view.selected_original_text(1024).as_deref(),
            Some("  first\n second🙂  ")
        );
        view.append(LogEntry::new(2, LogKind::Error, "很长🙂".repeat(100)));
        view.select_all();
        let copied = view.selected_original_text(128).unwrap();
        assert!(copied.len() <= 128);
        assert!(copied.ends_with("[复制内容过长，已截断]"));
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
                modifiers: Default::default(),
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

    #[test]
    fn disabling_follow_tail_cancels_the_initial_pending_jump() {
        let mut view = LogView::new();
        view.set_follow_tail(false);
        view.set_rows((0..100).map(row));
        view.layout(Vec2::ZERO, Vec2::new(360.0, 100.0));

        assert_eq!(view.scroll_offset().y, 0.0);
        assert!(!view.is_at_tail());
    }

    #[test]
    fn identical_data_and_filter_sync_remain_clean() {
        let rows = (0..128).map(row).collect::<Vec<_>>();
        let mut view = LogView::new();
        view.set_rows(rows.clone());
        view.set_filter("row", Vec::new());
        view.layout(Vec2::ZERO, Vec2::new(360.0, 100.0));
        view.mark_clean();

        view.set_rows(rows);
        view.set_filter("row", Vec::new());

        assert!(!view.is_dirty());
        assert_eq!(view.invalidation(), WidgetInvalidation::Clean);
    }

    #[test]
    fn scene_routes_select_all_and_copy_to_the_focused_log_view() {
        let mut view = LogView::new();
        view.set_rows([
            LogEntry::new(1, LogKind::Info, "第一行"),
            LogEntry::new(2, LogKind::Success, "second"),
        ]);
        let view_id = view.id();
        let mut scene = UiScene::new(view);
        let size = Vec2::new(480.0, 160.0);
        scene.update(size, UiInput::default());
        scene.request_focus(view_id);
        scene.update(size, UiInput::default());

        let frame = scene.update(
            size,
            UiInput {
                text_edit: Some(TextEditState {
                    select_all: true,
                    copy: true,
                    ..TextEditState::default()
                }),
                ..UiInput::default()
            },
        );
        assert_eq!(frame.clipboard_text.as_deref(), Some("第一行\nsecond"));
    }

    #[test]
    fn managed_log_style_tracks_theme_but_explicit_style_does_not() {
        let managed = LogView::new();
        let managed_id = managed.id();
        let mut managed_scene = UiScene::new(managed);
        managed_scene.set_theme(Theme::light()).unwrap();
        let managed_colors = managed_scene
            .with_widget(managed_id, |widget| {
                let view = widget.as_any().downcast_ref::<LogView>().unwrap();
                (view.style().message_text, view.style().error_color)
            })
            .unwrap();
        assert_eq!(managed_colors.0, Theme::light().palette.text);
        assert_eq!(managed_colors.1, Theme::light().palette.danger);

        let custom_color = Color32::from_rgb(1, 2, 3);
        let custom = LogView::with_style(LogViewStyle {
            message_text: custom_color,
            ..LogViewStyle::default()
        });
        let custom_id = custom.id();
        let mut custom_scene = UiScene::new(custom);
        custom_scene.set_theme(Theme::light()).unwrap();
        let custom_message = custom_scene
            .with_widget(custom_id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<LogView>()
                    .unwrap()
                    .style()
                    .message_text
            })
            .unwrap();
        assert_eq!(custom_message, custom_color);
    }

    #[test]
    fn fifty_thousand_rows_emit_only_viewport_geometry() {
        let mut view = LogView::new();
        view.set_follow_tail(false);
        view.set_rows((0..50_000).map(row));
        view.layout(Vec2::ZERO, Vec2::new(900.0, 320.0));
        view.set_scroll_offset(Vec2::new(0.0, 400_000.0));

        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        renderer.push_clip(view.bounds());
        view.render(&mut renderer);
        renderer.pop_clip();
        let mesh = renderer.into_mesh();

        assert!(mesh.glyphs.len() < 1_000, "glyphs={}", mesh.glyphs.len());
        assert!(
            mesh.vertices.len() < 2_000,
            "vertices={}",
            mesh.vertices.len()
        );
    }
}
