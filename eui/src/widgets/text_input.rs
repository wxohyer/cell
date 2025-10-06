use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId, WidgetInteraction, estimate_text_size};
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
        }
    }

    pub fn set_placeholder(&mut self, placeholder: impl Into<String>) {
        self.placeholder = Some(placeholder.into());
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.cursor = self.text.len();
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn set_cursor(&mut self, cursor: usize) {
        self.cursor = clamp_byte_index(&self.text, cursor);
    }

    pub fn style(&self) -> &TextInputStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut TextInputStyle {
        &mut self.style
    }

    pub fn update_interaction(&mut self, interaction: WidgetInteraction) -> TextInputEvent {
        let mut event = TextInputEvent::default();

        if let Some(pointer) = interaction.pointer {
            let inside = rect_contains(self.bounds, pointer.position);
            self.hovered = inside;
            if inside && pointer.pressed {
                let cursor = self.cursor_from_pointer(pointer.position);
                self.cursor = cursor;
                event.focus_requested = true;
            }
        } else {
            self.hovered = false;
        }

        self.focused = interaction.focus;

        if self.focused {
            if let Some(edit) = interaction.text_edit {
                if let Some(insert) = edit.insert {
                    if !insert.is_empty() {
                        self.text.insert_str(self.cursor, &insert);
                        self.cursor += insert.len();
                        event.changed = true;
                    }
                }

                for _ in 0..edit.backspace {
                    if self.delete_prev_char() {
                        event.changed = true;
                    }
                }

                for _ in 0..edit.delete {
                    if self.delete_next_char() {
                        event.changed = true;
                    }
                }

                for _ in 0..edit.move_left {
                    self.move_cursor_left();
                }

                for _ in 0..edit.move_right {
                    self.move_cursor_right();
                }

                if edit.move_to_start {
                    self.cursor = 0;
                }

                if edit.move_to_end {
                    self.cursor = self.text.len();
                }

                if edit.submit {
                    event.submitted = true;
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

    fn delete_prev_char(&mut self) -> bool {
        if self.cursor == 0 {
            return false;
        }
        let mut iter = self.text[..self.cursor].char_indices();
        if let Some((index, ch)) = iter.next_back() {
            let char_end = index + ch.len_utf8();
            self.text.drain(index..char_end);
            self.cursor = index;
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
            true
        } else {
            false
        }
    }

    fn move_cursor_left(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let mut iter = self.text[..self.cursor].char_indices();
        if let Some((index, _)) = iter.next_back() {
            self.cursor = index;
        } else {
            self.cursor = 0;
        }
    }

    fn move_cursor_right(&mut self) {
        if self.cursor >= self.text.len() {
            self.cursor = self.text.len();
            return;
        }
        let mut iter = self.text[self.cursor..].char_indices();
        if let Some((_, ch)) = iter.next() {
            self.cursor += ch.len_utf8();
        } else {
            self.cursor = self.text.len();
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
        self.bounds = Rect::from_min_max(origin, Vec2::new(origin.x + size.x, origin.y + size.y));
        self.cursor = self.cursor.min(self.text.len());
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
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

        let text = if self.text.is_empty() {
            self.placeholder.as_deref().unwrap_or("")
        } else {
            &self.text
        };
        let text_size = estimate_text_size(text, self.style.font_size);
        let padding = self.style.padding;
        let text_origin = Vec2::new(
            self.bounds.min.x + padding.x,
            self.bounds.min.y + (self.bounds.height() - text_size.y).max(0.0) * 0.5,
        );

        if self.text.is_empty() {
            if let Some(placeholder) = self.placeholder.as_deref() {
                renderer.draw_text(
                    text_origin,
                    placeholder,
                    self.style.placeholder_color,
                    self.style.font_size,
                );
            }
        } else {
            renderer.draw_text(
                text_origin,
                &self.text,
                self.style.text_color,
                self.style.font_size,
            );
        }

        if self.focused {
            let prefix = &self.text[..self.cursor];
            let offset = estimate_text_size(prefix, self.style.font_size).x;
            let caret_min = Vec2::new(text_origin.x + offset, self.bounds.min.y + padding.y);
            let caret_max = Vec2::new(
                caret_min.x + self.style.caret_width,
                self.bounds.max.y - padding.y,
            );
            let caret_rect = Rect::from_min_max(caret_min, caret_max);
            renderer.draw_rect(caret_rect, Some(self.style.caret_color), None);
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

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
