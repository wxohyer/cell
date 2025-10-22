use math::{Color32, Rect, Vec2};
use std::cell::Cell;
use uuid::Uuid;

use super::widget::{Widget, WidgetId, WidgetInteraction};
use crate::renderer::{Renderer, StrokeStyle};

/// 单行文本输入控件，支持基础的插入 / 删除 / 光标移动
#[derive(Clone, Debug)]
pub struct TextInput {
    id: WidgetId,
    text: String,
    placeholder: Option<String>,
    style: TextInputStyle,
    bounds: Rect,
    cursor: usize,
    focused: bool,
    hovered: bool,
    multiline: bool,
    dirty: bool,
    caret_rect: Cell<Option<Rect>>,
}

impl TextInput {
    pub fn new() -> Self {
        Self::with_style(TextInputStyle::default())
    }

    pub fn with_style(style: TextInputStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            text: String::new(),
            placeholder: None,
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            cursor: 0,
            focused: false,
            hovered: false,
            multiline: false,
            dirty: true,
            caret_rect: Cell::new(None),
        }
    }

    pub fn set_placeholder(&mut self, placeholder: impl Into<String>) {
        let new_placeholder = placeholder.into();
        if self.placeholder.as_deref() != Some(new_placeholder.as_str()) {
            self.placeholder = Some(new_placeholder);
            self.dirty = true;
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, text: impl Into<String>) {
        let new_text = text.into();
        if self.text != new_text {
            self.text = new_text;
            self.cursor = self.text.len();
            self.dirty = true;
        } else {
            self.cursor = self.text.len();
        }
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn set_cursor(&mut self, cursor: usize) {
        self.set_cursor_internal(cursor);
    }

    pub fn is_multiline(&self) -> bool {
        self.multiline
    }

    pub fn set_multiline(&mut self, multiline: bool) {
        if self.multiline != multiline {
            self.multiline = multiline;
            self.dirty = true;
        }
    }

    pub fn style(&self) -> &TextInputStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut TextInputStyle {
        &mut self.style
    }

    pub fn caret_rect(&self) -> Option<Rect> {
        self.caret_rect.get()
    }

    pub fn update_interaction(&mut self, interaction: WidgetInteraction) -> TextInputEvent {
        let mut event = TextInputEvent::default();

        if let Some(pointer) = interaction.pointer {
            let inside = rect_contains(self.bounds, pointer.position);
            if self.hovered != inside {
                self.hovered = inside;
                self.dirty = true;
            }
            if inside && pointer.pressed {
                let cursor = self.cursor_from_pointer(pointer.position);
                if self.set_cursor_internal(cursor) {
                    self.dirty = true;
                }
                event.focus_requested = true;
            }
        } else {
            if self.hovered {
                self.hovered = false;
                self.dirty = true;
            }
        }

        if self.focused != interaction.focus {
            self.focused = interaction.focus;
            self.dirty = true;
        }

        if self.focused {
            if let Some(edit) = interaction.text_edit {
                if let Some(mut insert) = edit.insert {
                    if !self.multiline {
                        insert.retain(|ch| ch != '\n');
                    }
                    if !insert.is_empty() {
                        self.text.insert_str(self.cursor, &insert);
                        self.cursor += insert.len();
                        event.changed = true;
                        self.dirty = true;
                    }
                }

                for _ in 0..edit.backspace {
                    if self.delete_prev_char() {
                        event.changed = true;
                        self.dirty = true;
                    }
                }

                for _ in 0..edit.delete {
                    if self.delete_next_char() {
                        event.changed = true;
                        self.dirty = true;
                    }
                }

                for _ in 0..edit.move_left {
                    if self.move_cursor_left() {
                        self.dirty = true;
                    }
                }

                for _ in 0..edit.move_right {
                    if self.move_cursor_right() {
                        self.dirty = true;
                    }
                }

                if edit.move_to_start {
                    if self.set_cursor_internal(0) {
                        self.dirty = true;
                    }
                }

                if edit.move_to_end {
                    if self.set_cursor_internal(self.text.len()) {
                        self.dirty = true;
                    }
                }

                if edit.submit {
                    if self.multiline {
                        let newline = '\n';
                        self.text.insert(self.cursor, newline);
                        self.cursor += newline.len_utf8();
                        event.changed = true;
                        self.dirty = true;
                    } else {
                        event.submitted = true;
                    }
                }
            }
        }

        event
    }

    fn cursor_from_pointer(&self, position: Vec2) -> usize {
        let char_width = (self.style.font_size * 0.6).max(1.0);
        let padding_x = self.style.padding.x;
        let local_x = (position.x - (self.bounds.min.x + padding_x)).max(0.0);
        let char_index = (local_x / char_width).round() as usize;
        byte_index_from_char_index(&self.text, char_index)
    }

    fn layout_text_at_field(
        &self,
        renderer: &mut Renderer,
        text: &str,
        max_width: f32,
    ) -> crate::font::TextLayout {
        let font_size = self.style.font_size;
        let padding = self.style.padding;
        let base_layout = renderer.layout_text(text, font_size, Vec2::ZERO, Some(max_width));
        let inner_height = (self.bounds.height() - padding.y * 2.0).max(0.0);
        let text_height = if base_layout.glyphs.is_empty() {
            font_size * 1.2
        } else {
            (base_layout.bounds.max.y - base_layout.bounds.min.y).max(0.0)
        };
        let origin_x = self.bounds.min.x + padding.x - base_layout.bounds.min.x;
        let origin_y = if self.multiline {
            self.bounds.min.y + padding.y - base_layout.bounds.min.y
        } else {
            let top = self.bounds.min.y + padding.y + (inner_height - text_height).max(0.0) * 0.5;
            top - base_layout.bounds.min.y
        };

        renderer.layout_text(
            text,
            font_size,
            Vec2::new(origin_x, origin_y),
            Some(max_width),
        )
    }

    fn delete_prev_char(&mut self) -> bool {
        if self.cursor == 0 {
            return false;
        }
        let mut iter = self.text[..self.cursor].char_indices();
        if let Some((index, ch)) = iter.next_back() {
            let char_end = index + ch.len_utf8();
            self.text.drain(index..char_end);
            self.cursor = index;
            self.dirty = true;
            true
        } else {
            false
        }
    }

    fn delete_next_char(&mut self) -> bool {
        if self.cursor >= self.text.len() {
            return false;
        }
        let mut iter = self.text[self.cursor..].char_indices();
        if let Some((_, ch)) = iter.next() {
            let next_index = self.cursor + ch.len_utf8();
            self.text.drain(self.cursor..next_index);
            self.dirty = true;
            true
        } else {
            false
        }
    }

    fn move_cursor_left(&mut self) -> bool {
        if self.cursor == 0 {
            return false;
        }
        let mut iter = self.text[..self.cursor].char_indices();
        if let Some((index, _)) = iter.next_back() {
            return self.set_cursor_internal(index);
        } else {
            return self.set_cursor_internal(0);
        }
    }

    fn move_cursor_right(&mut self) -> bool {
        if self.cursor >= self.text.len() {
            return self.set_cursor_internal(self.text.len());
        }
        let mut iter = self.text[self.cursor..].char_indices();
        if let Some((_, ch)) = iter.next() {
            return self.set_cursor_internal(self.cursor + ch.len_utf8());
        } else {
            return self.set_cursor_internal(self.text.len());
        }
    }

    fn set_cursor_internal(&mut self, cursor: usize) -> bool {
        let clamped = clamp_byte_index(&self.text, cursor);
        if self.cursor != clamped {
            self.cursor = clamped;
            true
        } else {
            false
        }
    }
}

impl Widget for TextInput {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.style.min_size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = Vec2::new(
            self.style.min_size.x.min(max_size.x),
            self.style.min_size.y.min(max_size.y),
        );
        let new_bounds =
            Rect::from_min_max(origin, Vec2::new(origin.x + size.x, origin.y + size.y));
        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
        }
        let clamped = self.cursor.min(self.text.len());
        if self.cursor != clamped {
            self.cursor = clamped;
            self.dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        self.caret_rect.set(None);

        let (background, border_color) = if self.focused {
            (self.style.background_focus, self.style.border_focus)
        } else if self.hovered {
            (self.style.background_hover, self.style.border_color)
        } else {
            (self.style.background, self.style.border_color)
        };

        renderer.draw_rect(
            self.bounds,
            Some(background),
            Some(StrokeStyle::new(border_color, self.style.border_width)),
        );

        let padding = self.style.padding;
        let available_width = (self.bounds.width() - padding.x * 2.0).max(1.0);

        let mut text_layout = None;

        if self.text.is_empty() {
            if let Some(placeholder) = self.placeholder.as_deref() {
                let layout = self.layout_text_at_field(renderer, placeholder, available_width);
                renderer.draw_text_layout(&layout, self.style.placeholder_color);
            }
        } else {
            let layout = self.layout_text_at_field(renderer, &self.text, available_width);
            renderer.draw_text_layout(&layout, self.style.text_color);
            text_layout = Some(layout);
        }

        if self.focused {
            let text_layout = text_layout.unwrap_or_else(|| {
                self.layout_text_at_field(renderer, &self.text, available_width)
            });
            let prefix = &self.text[..self.cursor];
            let prefix_layout = self.layout_text_at_field(renderer, prefix, available_width);

            let caret_x = if let Some(last) = prefix_layout.glyphs.last() {
                last.rect.max.x
            } else {
                text_layout.bounds.min.x
            };

            let caret_min_y = if let Some(last) = prefix_layout.glyphs.last() {
                last.rect.min.y
            } else {
                text_layout.bounds.min.y
            };
            let mut caret_max_y = if let Some(last) = prefix_layout.glyphs.last() {
                last.rect.max.y
            } else {
                text_layout.bounds.max.y
            };

            if (caret_max_y - caret_min_y).abs() <= f32::EPSILON {
                caret_max_y = caret_min_y + self.style.font_size * 1.2;
            }

            let caret_min = Vec2::new(caret_x, caret_min_y);
            let caret_max = Vec2::new(caret_x + self.style.caret_width, caret_max_y);
            let caret_rect = Rect::from_min_max(caret_min, caret_max);
            renderer.draw_rect(caret_rect, Some(self.style.caret_color), None);
            self.caret_rect.set(Some(caret_rect));
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
    }
}

/// 文本输入控件的外观配置，包括字体、背景与光标样式。
#[derive(Clone, Copy, Debug)]
pub struct TextInputStyle {
    pub font_size: f32,
    pub padding: Vec2,
    pub min_size: Vec2,
    pub background: Color32,
    pub background_hover: Color32,
    pub background_focus: Color32,
    pub border_color: Color32,
    pub border_focus: Color32,
    pub border_width: f32,
    pub text_color: Color32,
    pub placeholder_color: Color32,
    pub caret_color: Color32,
    pub caret_width: f32,
}

impl Default for TextInputStyle {
    fn default() -> Self {
        Self {
            font_size: 18.0,
            padding: Vec2::new(8.0, 6.0),
            min_size: Vec2::new(220.0, 36.0),
            background: Color32::from_rgb(42, 42, 48),
            background_hover: Color32::from_rgb(52, 52, 58),
            background_focus: Color32::from_rgb(58, 90, 150),
            border_color: Color32::from_rgb(72, 72, 80),
            border_focus: Color32::from_rgb(110, 160, 255),
            border_width: 1.0,
            text_color: Color32::white(),
            placeholder_color: Color32::from_rgb(150, 150, 160),
            caret_color: Color32::from_rgb(255, 255, 255),
            caret_width: 2.0,
        }
    }
}

/// 文本输入控件在一帧内产生的事件信息。
#[derive(Clone, Copy, Debug, Default)]
pub struct TextInputEvent {
    pub changed: bool,
    pub submitted: bool,
    pub focus_requested: bool,
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

fn clamp_byte_index(text: &str, index: usize) -> usize {
    if index >= text.len() {
        return text.len();
    }
    let mut last_boundary = 0;
    for (byte_index, _) in text.char_indices() {
        if byte_index == index {
            return index;
        }
        if byte_index > index {
            return last_boundary;
        }
        last_boundary = byte_index;
    }
    last_boundary
}

fn byte_index_from_char_index(text: &str, char_index: usize) -> usize {
    if char_index == 0 {
        return 0;
    }
    let mut count = 0;
    for (byte, _) in text.char_indices() {
        if count == char_index {
            return byte;
        }
        count += 1;
    }
    text.len()
}
