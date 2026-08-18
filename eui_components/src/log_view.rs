use eui::widgets::widget::{
    EventContext, PointerEventKind, UiEvent, UiEventKind, UiEventPhase, estimate_text_size,
};
use eui::{Renderer, StrokeStyle, Widget, WidgetEventMode, WidgetId, WidgetInvalidation};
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
    row: usize,
    byte: usize,
}

pub struct LogView {
    id: WidgetId,
    rows: Vec<LogEntry>,
    query: String,
    kinds: Vec<LogKind>,
    style: LogViewStyle,
    bounds: Rect,
    viewport: Rect,
    selection_anchor: Option<TextPosition>,
    selection_head: Option<TextPosition>,
    pointer_selecting: bool,
    dirty: bool,
}

impl LogView {
    pub fn new() -> Self {
        Self::with_style(LogViewStyle::default())
    }

    pub fn with_style(style: LogViewStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            rows: Vec::new(),
            query: String::new(),
            kinds: Vec::new(),
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            viewport: Rect::from_min_max(Vec2::ZERO, Vec2::new(1600.0, 1200.0)),
            selection_anchor: None,
            selection_head: None,
            pointer_selecting: false,
            dirty: true,
        }
    }

    pub fn style(&self) -> &LogViewStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut LogViewStyle {
        self.dirty = true;
        &mut self.style
    }

    pub fn set_rows(&mut self, rows: impl IntoIterator<Item = LogEntry>) {
        let rows = rows.into_iter().collect::<Vec<_>>();
        if self.rows != rows {
            self.rows = rows;
            if self
                .selection_head
                .is_some_and(|position| position.row >= self.filtered_count())
            {
                self.clear_selection();
            }
            self.dirty = true;
        }
    }

    pub fn rows(&self) -> &[LogEntry] {
        &self.rows
    }

    pub fn set_filter(&mut self, query: impl Into<String>, kinds: Vec<LogKind>) {
        let query = query.into();
        if self.query != query || self.kinds != kinds {
            self.query = query;
            self.kinds = kinds;
            self.clear_selection();
            self.dirty = true;
        }
    }

    pub fn set_viewport(&mut self, viewport: Rect) {
        if self.viewport != viewport {
            self.viewport = viewport;
            self.dirty = true;
        }
    }

    pub fn filtered_count(&self) -> usize {
        self.rows.iter().filter(|row| self.matches(row)).count()
    }

    pub fn select_all(&mut self) {
        let count = self.filtered_count();
        let Some(last) = count.checked_sub(1) else {
            return;
        };
        let end = self
            .filtered_row(last)
            .map(|row| Self::single_line_text(&row.text).len())
            .unwrap_or(0);
        self.selection_anchor = Some(TextPosition { row: 0, byte: 0 });
        self.selection_head = Some(TextPosition {
            row: last,
            byte: end,
        });
        self.dirty = true;
    }

    pub fn selected_text(&self) -> Option<String> {
        let (start, end) = self.ordered_selection()?;
        let lines = self
            .rows
            .iter()
            .filter(|row| self.matches(row))
            .enumerate()
            .filter(|(index, _)| *index >= start.row && *index <= end.row)
            .filter_map(|(index, row)| {
                let text = Self::single_line_text(&row.text);
                let (start_byte, end_byte) = self.selection_span(index, &text)?;
                Some(text[start_byte..end_byte].to_owned())
            })
            .collect::<Vec<_>>();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    fn matches(&self, row: &LogEntry) -> bool {
        let kind_matches = self.kinds.is_empty() || self.kinds.contains(&row.kind);
        let query_matches =
            self.query.is_empty() || row.text.to_lowercase().contains(&self.query.to_lowercase());
        kind_matches && query_matches
    }

    fn visible_rows(&self) -> impl Iterator<Item = (usize, &LogEntry)> {
        let viewport = self.viewport;
        let origin_y = self.bounds.min.y + self.style.content_padding;
        let row_height = self.style.row_height;
        self.rows
            .iter()
            .filter(|row| self.matches(row))
            .enumerate()
            .filter(move |(index, _)| {
                let y = origin_y + *index as f32 * row_height;
                y + row_height >= viewport.min.y && y <= viewport.max.y
            })
    }

    fn filtered_row(&self, index: usize) -> Option<&LogEntry> {
        self.rows.iter().filter(|row| self.matches(row)).nth(index)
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
        let text = Self::single_line_text(&self.filtered_row(row)?.text);
        let text_x = self.bounds.min.x + 2.0 + self.style.message_offset;
        Some(TextPosition {
            row,
            byte: self.byte_at_x(&text, (position.x - text_x).max(0.0)),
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
        (anchor != head).then(|| {
            if anchor <= head {
                (anchor, head)
            } else {
                (head, anchor)
            }
        })
    }

    fn selection_span(&self, row: usize, text: &str) -> Option<(usize, usize)> {
        let (start, end) = self.ordered_selection()?;
        if row < start.row || row > end.row {
            return None;
        }
        let start_byte = Self::clamp_byte(text, if row == start.row { start.byte } else { 0 });
        let end_byte = Self::clamp_byte(text, if row == end.row { end.byte } else { text.len() });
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

    fn palette(kind: LogKind) -> (Color32, Option<Color32>, &'static str) {
        match kind {
            LogKind::Command => (srgb(22, 139, 210), None, "CMD"),
            LogKind::Success => (srgb(111, 207, 151), None, "OK"),
            LogKind::Pending => (srgb(91, 169, 214), None, "TASK"),
            LogKind::Error => (srgb(224, 108, 117), Some(srgb(42, 25, 25)), "ERR"),
            LogKind::Info => (srgb(141, 141, 141), None, "INFO"),
        }
    }

    fn single_line_text(text: &str) -> String {
        text.lines()
            .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("  ·  ")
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

    fn event_mode(&self) -> WidgetEventMode {
        WidgetEventMode::Routed
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(
            900.0,
            self.style.content_padding * 2.0
                + self.filtered_count().max(1) as f32 * self.style.row_height,
        )
    }

    fn is_focusable(&self) -> bool {
        true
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
        if self.rows.is_empty() {
            renderer.draw_text(
                self.bounds.min + Vec2::new(10.0, 10.0),
                "LogView 已就绪。",
                self.style.empty_text,
                self.style.message_font_size,
                None,
            );
            return;
        }

        for (visible_index, row) in self.visible_rows() {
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
            let text = Self::single_line_text(&row.text);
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
                &text,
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
        if self.dirty {
            WidgetInvalidation::Layout
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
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
        let viewport_rows = (600.0 / view.style.row_height).ceil() as usize + 2;
        assert!(view.visible_rows().count() <= viewport_rows);
    }

    #[test]
    fn selection_copies_unicode_text_across_filtered_rows() {
        let mut view = LogView::new();
        view.set_rows([row(1), LogEntry::new(2, LogKind::Info, "渲染 完成")]);
        view.selection_anchor = Some(TextPosition { row: 0, byte: 4 });
        view.selection_head = Some(TextPosition {
            row: 1,
            byte: "渲染".len(),
        });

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
        view.pointer_selecting = true;
        view.selection_anchor = Some(TextPosition { row: 0, byte: 0 });
        view.selection_head = Some(TextPosition { row: 0, byte: 2 });
        let view_id = view.id();
        let path = [view_id];
        let cancel = UiEvent {
            kind: UiEventKind::Pointer(PointerEvent {
                kind: PointerEventKind::Cancel,
                position: Vec2::ZERO,
                pressed: false,
            }),
            target: view_id,
        };

        let mut ctx = EventContext::new(UiEventPhase::Target, view_id, view_id, &path);
        view.handle_event(&mut ctx, &cancel);

        assert!(!view.pointer_selecting);
        assert!(view.selection_anchor.is_some());
        assert!(view.selection_head.is_some());
    }
}
