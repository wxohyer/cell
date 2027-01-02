use std::cell::Cell;

use eui::widgets::widget::{
    EventContext, PointerEventKind, UiEvent, UiEventKind, UiEventPhase,
    estimate_text_size_with_font,
};
use eui::{FontRequest, Renderer, StrokeStyle, Theme, Widget, WidgetId, WidgetInvalidation};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::store::{LogStore, TextPosition};
use super::types::{LogEntry, LogKind, LogViewStyle, LogViewStylePatch, rect_contains, with_alpha};

pub(super) struct LogBody {
    pub(super) id: WidgetId,
    pub(super) store: LogStore,
    pub(super) style: LogViewStyle,
    pub(super) style_patch: LogViewStylePatch,
    pub(super) bounds: Rect,
    pub(super) viewport: Rect,
    pub(super) selection_anchor: Option<TextPosition>,
    pub(super) selection_head: Option<TextPosition>,
    pub(super) pointer_selecting: bool,
    pub(super) hovered_row: Option<usize>,
    pub(super) focus_visible: bool,
    pub(super) theme_managed: bool,
    pub(super) dirty: bool,
    pub(super) layout_dirty: bool,
    pub(super) rendered_range: Cell<(usize, usize)>,
    pub(super) rendered_rows: Cell<usize>,
}

impl LogBody {
    pub(super) fn new() -> Self {
        Self::themed(LogViewStyle::from_theme(&Theme::default()), true)
    }

    pub(super) fn themed(style: LogViewStyle, theme_managed: bool) -> Self {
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

    pub(super) fn apply_style(&mut self, style: LogViewStyle) {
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

    pub(super) fn apply_style_patch(&mut self, patch: LogViewStylePatch) {
        let mut style = self.style.clone();
        patch.apply_to(&mut style);
        self.style_patch.merge(patch);
        self.apply_style(style);
    }

    pub(super) fn set_rows(&mut self, rows: impl IntoIterator<Item = LogEntry>) -> bool {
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
    pub(super) fn upsert(&mut self, row: LogEntry) -> (bool, bool) {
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

    pub(super) fn set_filter(&mut self, query: impl Into<String>, kinds: Vec<LogKind>) -> bool {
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

    pub(super) fn visible_rows_in(&self, viewport: Rect) -> impl Iterator<Item = (usize, &LogEntry)> {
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

    pub(super) fn filtered_row(&self, index: usize) -> Option<&LogEntry> {
        self.store.row(index)
    }

    pub(super) fn position_from_pointer(&self, position: Vec2) -> Option<TextPosition> {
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

    pub(super) fn hovered_row_from_pointer(&self, position: Vec2) -> Option<usize> {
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

    pub(super) fn byte_at_x(&self, text: &str, x: f32) -> usize {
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

    pub(super) fn ordered_selection(&self) -> Option<(TextPosition, TextPosition)> {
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

    pub(super) fn selection_span(&self, row: usize, text: &str) -> Option<(usize, usize)> {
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

    pub(super) fn clamp_byte(text: &str, byte: usize) -> usize {
        let mut byte = byte.min(text.len());
        while !text.is_char_boundary(byte) {
            byte -= 1;
        }
        byte
    }

    pub(super) fn clear_selection(&mut self) {
        self.selection_anchor = None;
        self.selection_head = None;
        self.pointer_selecting = false;
    }

    pub(super) fn validate_selection(&mut self) {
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

    pub(super) fn palette(&self, kind: LogKind) -> (Color32, Option<Color32>, &'static str) {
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

    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::LayoutSupport::Slot,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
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

impl eui::WidgetSurface for LogBody {
    fn measure_with(&self, input: eui::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
}

