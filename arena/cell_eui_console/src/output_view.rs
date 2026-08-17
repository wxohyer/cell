use cell_console::{ConsoleLine, ConsoleLineKind};
use eui::widgets::widget::{
    EventContext, PointerEventKind, UiEvent, UiEventKind, UiEventPhase, estimate_text_size,
};
use eui::{Renderer, StrokeStyle, Widget, WidgetId};
use math::{Color32 as EuiColor, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use crate::theme::SrgbColor as Color32;

const ROW_HEIGHT: f32 = 20.0;
const CONTENT_PADDING: f32 = 3.0;
const MESSAGE_OFFSET: f32 = 108.0;
const MESSAGE_FONT_SIZE: f32 = 10.0;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct TextPosition {
    row: usize,
    byte: usize,
}

pub struct ConsoleOutputView {
    id: WidgetId,
    rows: Vec<ConsoleLine>,
    query: String,
    kinds: Vec<ConsoleLineKind>,
    bounds: Rect,
    viewport: Rect,
    selection_anchor: Option<TextPosition>,
    selection_head: Option<TextPosition>,
    pointer_selecting: bool,
    dirty: bool,
}

impl ConsoleOutputView {
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            rows: Vec::new(),
            query: String::new(),
            kinds: Vec::new(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            viewport: Rect::from_min_max(Vec2::ZERO, Vec2::new(1600.0, 1200.0)),
            selection_anchor: None,
            selection_head: None,
            pointer_selecting: false,
            dirty: true,
        }
    }

    pub fn set_rows(&mut self, rows: impl IntoIterator<Item = ConsoleLine>) {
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

    pub fn set_filter(&mut self, query: impl Into<String>, kinds: Vec<ConsoleLineKind>) {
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

    fn matches(&self, row: &ConsoleLine) -> bool {
        let kind_matches = self.kinds.is_empty() || self.kinds.contains(&row.kind);
        let query_matches =
            self.query.is_empty() || row.text.to_lowercase().contains(&self.query.to_lowercase());
        kind_matches && query_matches
    }

    fn visible_rows(&self) -> impl Iterator<Item = (usize, &ConsoleLine)> {
        let viewport = self.viewport;
        let origin_y = self.bounds.min.y + CONTENT_PADDING;
        self.rows
            .iter()
            .filter(|row| self.matches(row))
            .enumerate()
            .filter(move |(index, _)| {
                let y = origin_y + *index as f32 * ROW_HEIGHT;
                y + ROW_HEIGHT >= viewport.min.y && y <= viewport.max.y
            })
    }

    fn filtered_row(&self, index: usize) -> Option<&ConsoleLine> {
        self.rows.iter().filter(|row| self.matches(row)).nth(index)
    }

    fn position_from_pointer(&self, position: Vec2) -> Option<TextPosition> {
        let count = self.filtered_count();
        if count == 0 {
            return None;
        }
        let relative_y = position.y - self.bounds.min.y - CONTENT_PADDING;
        let row = if relative_y <= 0.0 {
            0
        } else {
            (relative_y / ROW_HEIGHT).floor() as usize
        }
        .min(count - 1);
        let text = Self::single_line_text(&self.filtered_row(row)?.text);
        let text_x = self.bounds.min.x + 2.0 + MESSAGE_OFFSET;
        Some(TextPosition {
            row,
            byte: Self::byte_at_x(&text, (position.x - text_x).max(0.0)),
        })
    }

    fn byte_at_x(text: &str, x: f32) -> usize {
        if x <= 0.0 || text.is_empty() {
            return 0;
        }
        let mut previous = (0, 0.0);
        for (byte, _) in text.char_indices().skip(1) {
            let width = estimate_text_size(&text[..byte], MESSAGE_FONT_SIZE).x;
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
        let start_byte = if row == start.row { start.byte } else { 0 };
        let end_byte = if row == end.row { end.byte } else { text.len() };
        let start_byte = Self::clamp_byte(text, start_byte);
        let end_byte = Self::clamp_byte(text, end_byte);
        (start_byte < end_byte).then_some((start_byte, end_byte))
    }

    fn clamp_byte(text: &str, byte: usize) -> usize {
        let mut byte = byte.min(text.len());
        while !text.is_char_boundary(byte) {
            byte -= 1;
        }
        byte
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

    fn clear_selection(&mut self) {
        self.selection_anchor = None;
        self.selection_head = None;
        self.pointer_selecting = false;
    }

    fn palette(kind: ConsoleLineKind) -> (EuiColor, Option<EuiColor>, &'static str) {
        match kind {
            ConsoleLineKind::Input => (Color32::from_rgb(22, 139, 210), None, "CMD"),
            ConsoleLineKind::Success => (Color32::from_rgb(111, 207, 151), None, "OK"),
            ConsoleLineKind::Pending => (Color32::from_rgb(91, 169, 214), None, "TASK"),
            ConsoleLineKind::Error => (
                Color32::from_rgb(224, 108, 117),
                Some(Color32::from_rgb(42, 25, 25)),
                "ERR",
            ),
            ConsoleLineKind::Event => (Color32::from_rgb(141, 141, 141), None, "INFO"),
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

impl Default for ConsoleOutputView {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for ConsoleOutputView {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(
            900.0,
            CONTENT_PADDING * 2.0 + self.filtered_count().max(1) as f32 * ROW_HEIGHT,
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
                self.bounds.min + Vec2::new(10.0, 12.0),
                "Console 已就绪，输入命令开始。",
                Color32::from_rgb(112, 112, 112),
                10.5,
                None,
            );
            return;
        }

        for (visible_index, row) in self.visible_rows() {
            let y = self.bounds.min.y + CONTENT_PADDING + visible_index as f32 * ROW_HEIGHT;
            let rect = Rect::from_min_max(
                Vec2::new(self.bounds.min.x + 2.0, y),
                Vec2::new(self.bounds.max.x - 6.0, y + ROW_HEIGHT),
            );
            let (color, background, label) = Self::palette(row.kind);
            if let Some(background) = background {
                renderer.draw_rect(rect, Some(background), None);
            }
            renderer.draw_text(
                Vec2::new(rect.min.x + 6.0, rect.min.y + 3.0),
                &format!("#{:04}", row.sequence),
                Color32::from_rgb(104, 104, 104),
                9.0,
                None,
            );
            renderer.draw_text(
                Vec2::new(rect.min.x + 62.0, rect.min.y + 3.0),
                label,
                color,
                9.5,
                None,
            );
            let text = Self::single_line_text(&row.text);
            let text_origin = Vec2::new(rect.min.x + MESSAGE_OFFSET, rect.min.y + 3.0);
            if let Some((start, end)) = self.selection_span(visible_index, &text) {
                let start_x = estimate_text_size(&text[..start], MESSAGE_FONT_SIZE).x;
                let end_x = estimate_text_size(&text[..end], MESSAGE_FONT_SIZE).x;
                renderer.draw_rect(
                    Rect::from_min_max(
                        Vec2::new(text_origin.x + start_x, rect.min.y + 1.0),
                        Vec2::new(text_origin.x + end_x, rect.max.y - 1.0),
                    ),
                    Some(Color32::from_rgba_unmultiplied(22, 139, 210, 118)),
                    None,
                );
            }
            renderer.draw_text(
                text_origin,
                &text,
                if row.kind == ConsoleLineKind::Event {
                    Color32::from_rgb(160, 160, 160)
                } else {
                    Color32::from_rgb(210, 210, 210)
                },
                MESSAGE_FONT_SIZE,
                None,
            );
            if let Some(progress) = row.progress {
                let track = Rect::from_min_max(
                    Vec2::new(rect.min.x + 108.0, rect.max.y - 3.0),
                    Vec2::new(rect.max.x - 14.0, rect.max.y - 1.0),
                );
                renderer.draw_rounded_rect(
                    track,
                    CornerRadii::same(1.5),
                    Some(Color32::from_rgb(52, 52, 52)),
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
                    Some(Color32::from_rgb(22, 139, 210)),
                    None,
                );
            }
        }

        let border = Rect::from_min_max(self.bounds.min, self.bounds.max);
        renderer.draw_rect(
            border,
            None,
            Some(StrokeStyle::new(
                Color32::from_rgba_unmultiplied(52, 52, 52, 90),
                1.0,
            )),
        );
    }

    fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.dirty {
            eui::WidgetInvalidation::Layout
        } else {
            eui::WidgetInvalidation::Clean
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
        let UiEventKind::Pointer(pointer) = event.kind;
        match pointer.kind {
            PointerEventKind::Down => {
                if let Some(position) = self.position_from_pointer(pointer.position) {
                    self.selection_anchor = Some(position);
                    self.selection_head = Some(position);
                    self.pointer_selecting = true;
                    self.dirty = true;
                }
            }
            PointerEventKind::Move if self.pointer_selecting && pointer.pressed => {
                if let Some(position) = self.position_from_pointer(pointer.position)
                    && self.selection_head != Some(position)
                {
                    self.selection_head = Some(position);
                    self.dirty = true;
                }
            }
            PointerEventKind::Up if self.pointer_selecting => {
                if let Some(position) = self.position_from_pointer(pointer.position) {
                    self.selection_head = Some(position);
                }
                self.pointer_selecting = false;
                self.dirty = true;
            }
            PointerEventKind::Move | PointerEventKind::Up => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(sequence: u64) -> ConsoleLine {
        ConsoleLine {
            sequence,
            kind: ConsoleLineKind::Event,
            text: format!("row {sequence}"),
            request_id: None,
            task_id: None,
            progress: None,
        }
    }

    #[test]
    fn large_output_only_selects_viewport_rows_for_rendering() {
        let mut view = ConsoleOutputView::new();
        view.set_rows((0..2_048).map(row));
        view.layout(Vec2::ZERO, Vec2::new(900.0, 64_000.0));
        view.set_viewport(Rect::from_min_max(
            Vec2::new(0.0, 620.0),
            Vec2::new(900.0, 1_220.0),
        ));

        assert_eq!(view.filtered_count(), 2_048);
        let viewport_rows = (600.0 / ROW_HEIGHT).ceil() as usize + 2;
        assert!(view.visible_rows().count() <= viewport_rows);
    }

    #[test]
    fn multiline_messages_are_flattened_before_fixed_height_rendering() {
        assert_eq!(
            ConsoleOutputView::single_line_text("app.fps_limit = 120\n前台窗口的目标帧率上限"),
            "app.fps_limit = 120  ·  前台窗口的目标帧率上限"
        );
    }

    #[test]
    fn selection_copies_unicode_text_across_filtered_rows() {
        let mut view = ConsoleOutputView::new();
        view.set_rows([
            row(1),
            ConsoleLine {
                text: "渲染 完成".to_owned(),
                ..row(2)
            },
        ]);
        view.selection_anchor = Some(TextPosition { row: 0, byte: 4 });
        view.selection_head = Some(TextPosition {
            row: 1,
            byte: "渲染".len(),
        });

        assert_eq!(view.selected_text().as_deref(), Some("1\n渲染"));
    }

    #[test]
    fn select_all_uses_the_compact_single_line_representation() {
        let mut view = ConsoleOutputView::new();
        view.set_rows([ConsoleLine {
            text: "first\nsecond".to_owned(),
            ..row(1)
        }]);

        view.select_all();

        assert_eq!(view.selected_text().as_deref(), Some("first  ·  second"));
    }
}
