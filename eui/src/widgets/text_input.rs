//! 单行文本输入控件，维护编辑缓冲区、光标、焦点和输入事件。

use math::{Color32, CornerRadii, Rect, Vec2};
use std::cell::Cell;
use std::ops::Range;
use uuid::Uuid;

use super::widget::{Widget, WidgetId, WidgetInteraction};
use crate::renderer::{Renderer, StrokeStyle};

/// 单行文本输入控件，支持基础的插入、删除和光标移动。
#[derive(Clone, Debug)]
pub struct TextInput {
    id: WidgetId,
    text: String,
    placeholder: Option<String>,
    style: TextInputStyle,
    bounds: Rect,
    cursor: usize,
    selection_anchor: Option<usize>,
    pointer_selecting: bool,
    focused: bool,
    focus_visible: bool,
    hovered: bool,
    multiline: bool,
    dirty: bool,
    caret_rect: Cell<Option<Rect>>,
}

impl Default for TextInput {
    fn default() -> Self {
        Self::new()
    }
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
            selection_anchor: None,
            pointer_selecting: false,
            focused: false,
            focus_visible: false,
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
            self.selection_anchor = None;
            self.dirty = true;
        } else {
            self.cursor = self.text.len();
            self.selection_anchor = None;
        }
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn is_focused(&self) -> bool {
        self.focused
    }

    pub fn is_focus_visible(&self) -> bool {
        self.focus_visible
    }

    pub fn set_cursor(&mut self, cursor: usize) {
        self.set_cursor_internal(cursor);
        self.selection_anchor = None;
    }

    /// 返回当前选中的 UTF-8 字节范围；没有有效选区时返回 `None`。
    pub fn selection_range(&self) -> Option<Range<usize>> {
        let anchor = self.selection_anchor?;
        if anchor == self.cursor {
            return None;
        }
        Some(anchor.min(self.cursor)..anchor.max(self.cursor))
    }

    /// 选中输入框中的全部文字。
    pub fn select_all(&mut self) {
        self.selection_anchor = Some(0);
        self.cursor = self.text.len();
        self.dirty = true;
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
            if inside && pointer.pressed && !self.pointer_selecting {
                let cursor = self.cursor_from_pointer(pointer.position);
                self.selection_anchor = Some(cursor);
                self.pointer_selecting = true;
                if self.set_cursor_internal(cursor) {
                    self.dirty = true;
                }
                event.focus_requested = true;
            }
            // 场景会捕获按下路径，所以拖出输入框后仍能继续扩展选区。
            if self.pointer_selecting && pointer.pressed {
                let cursor = self.cursor_from_pointer(pointer.position);
                if self.set_cursor_internal(cursor) {
                    self.dirty = true;
                }
            }
            if self.pointer_selecting && pointer.released {
                self.pointer_selecting = false;
                if self.selection_range().is_none() {
                    self.selection_anchor = None;
                }
                self.dirty = true;
            }
        } else if self.hovered {
            self.hovered = false;
            self.dirty = true;
        }

        if self.focused != interaction.focus {
            self.focused = interaction.focus;
            self.dirty = true;
        }
        if self.focus_visible != interaction.focus_visible {
            self.focus_visible = interaction.focus_visible;
            self.dirty = true;
        }

        if self.focused
            && let Some(edit) = interaction.text_edit
        {
            if edit.select_all {
                self.select_all();
            }
            if let Some(mut insert) = edit.insert {
                if !self.multiline {
                    insert.retain(|ch| ch != '\n');
                }
                if !insert.is_empty() {
                    self.delete_selection();
                    self.text.insert_str(self.cursor, &insert);
                    self.cursor += insert.len();
                    event.changed = true;
                    self.dirty = true;
                }
            }

            let mut backspace = edit.backspace;
            if backspace > 0 && self.delete_selection() {
                backspace -= 1;
                event.changed = true;
                self.dirty = true;
            }
            for _ in 0..backspace {
                if self.delete_prev_char() {
                    event.changed = true;
                    self.dirty = true;
                }
            }

            let mut delete = edit.delete;
            if delete > 0 && self.delete_selection() {
                delete -= 1;
                event.changed = true;
                self.dirty = true;
            }
            for _ in 0..delete {
                if self.delete_next_char() {
                    event.changed = true;
                    self.dirty = true;
                }
            }

            for _ in 0..edit.move_left {
                if self.collapse_selection(false) || self.move_cursor_left() {
                    self.dirty = true;
                }
            }

            for _ in 0..edit.move_right {
                if self.collapse_selection(true) || self.move_cursor_right() {
                    self.dirty = true;
                }
            }

            if edit.move_to_start {
                self.selection_anchor = None;
                if self.set_cursor_internal(0) {
                    self.dirty = true;
                }
            }

            if edit.move_to_end {
                self.selection_anchor = None;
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

        event
    }

    fn cursor_from_pointer(&self, position: Vec2) -> usize {
        let padding_x = self.style.padding.x;
        let local_x = (position.x - (self.bounds.min.x + padding_x)).max(0.0);
        let mut previous_width = 0.0;
        for (byte, ch) in self.text.char_indices() {
            let next = byte + ch.len_utf8();
            let width =
                super::widget::estimate_text_size(&self.text[..next], self.style.font_size).x;
            if local_x < (previous_width + width) * 0.5 {
                return byte;
            }
            previous_width = width;
        }
        self.text.len()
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

    fn delete_selection(&mut self) -> bool {
        let Some(range) = self.selection_range() else {
            return false;
        };
        let start = range.start;
        self.text.drain(range);
        self.cursor = start;
        self.selection_anchor = None;
        self.dirty = true;
        true
    }

    fn collapse_selection(&mut self, to_end: bool) -> bool {
        let Some(range) = self.selection_range() else {
            return false;
        };
        self.cursor = if to_end { range.end } else { range.start };
        self.selection_anchor = None;
        true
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
            self.set_cursor_internal(index)
        } else {
            self.set_cursor_internal(0)
        }
    }

    fn move_cursor_right(&mut self) -> bool {
        if self.cursor >= self.text.len() {
            return self.set_cursor_internal(self.text.len());
        }
        let mut iter = self.text[self.cursor..].char_indices();
        if let Some((_, ch)) = iter.next() {
            self.set_cursor_internal(self.cursor + ch.len_utf8())
        } else {
            self.set_cursor_internal(self.text.len())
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

    fn is_focusable(&self) -> bool {
        true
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

        let (background, border_color) = if self.focus_visible {
            (self.style.background_focus, self.style.border_focus)
        } else if self.hovered {
            (self.style.background_hover, self.style.border_color)
        } else {
            (self.style.background, self.style.border_color)
        };

        // 背景铺满控件；描边向内缩半个线宽，避免贴着父级裁剪边界时
        // 左边或上边只剩半条线，从而出现四边粗细不一致。
        renderer.draw_rounded_rect(self.bounds, self.style.corner_radii, Some(background), None);
        if self.style.border_width > 0.0 {
            let half = self.style.border_width * 0.5;
            let border_bounds = Rect::from_min_max(
                self.bounds.min + Vec2::splat(half),
                self.bounds.max - Vec2::splat(half),
            );
            renderer.draw_rounded_rect(
                border_bounds,
                self.style.corner_radii.shrink(half),
                None,
                Some(StrokeStyle::new(border_color, self.style.border_width)),
            );
        }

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
            if self.focused
                && let Some(selection) = self.selection_range()
            {
                let start_layout = self.layout_text_at_field(
                    renderer,
                    &self.text[..selection.start],
                    available_width,
                );
                let end_layout = self.layout_text_at_field(
                    renderer,
                    &self.text[..selection.end],
                    available_width,
                );
                let start_x = layout_end_x(&start_layout, layout.bounds.min.x);
                let end_x = layout_end_x(&end_layout, layout.bounds.min.x);
                let top = self.bounds.min.y + padding.y;
                let bottom = self.bounds.max.y - padding.y;
                renderer.draw_rounded_rect(
                    Rect::from_min_max(Vec2::new(start_x, top), Vec2::new(end_x, bottom)),
                    CornerRadii::same(2.0),
                    Some(self.style.selection_color),
                    None,
                );
            }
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
    /// 输入框四角半径；设置为零时等价于普通矩形。
    pub corner_radii: CornerRadii,
    pub text_color: Color32,
    pub placeholder_color: Color32,
    pub caret_color: Color32,
    pub caret_width: f32,
    pub selection_color: Color32,
}

impl Default for TextInputStyle {
    fn default() -> Self {
        Self {
            font_size: 15.0,
            padding: Vec2::new(8.0, 5.0),
            min_size: Vec2::new(220.0, 32.0),
            background: Color32::from_rgb(36, 39, 46),
            background_hover: Color32::from_rgb(43, 47, 55),
            background_focus: Color32::from_rgb(38, 43, 53),
            border_color: Color32::from_rgb(72, 72, 80),
            border_focus: Color32::from_rgb(110, 160, 255),
            border_width: 1.0,
            corner_radii: CornerRadii::same(7.0),
            text_color: Color32::white(),
            placeholder_color: Color32::from_rgb(150, 150, 160),
            caret_color: Color32::from_rgb(255, 255, 255),
            caret_width: 2.0,
            selection_color: Color32::from_rgba_unmultiplied(112, 86, 210, 170),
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

fn layout_end_x(layout: &crate::font::TextLayout, fallback: f32) -> f32 {
    layout
        .glyphs
        .last()
        .map(|glyph| glyph.rect.max.x)
        .unwrap_or(fallback)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::{PointerState, TextEditState, WidgetInteraction};

    #[test]
    fn selected_text_is_replaced_by_insert() {
        let mut input = TextInput::new();
        input.set_text("中文 abc");
        input.select_all();

        let event = input.update_interaction(WidgetInteraction {
            focus: true,
            focus_visible: true,
            text_edit: Some(TextEditState {
                insert: Some("新内容".into()),
                ..Default::default()
            }),
            ..Default::default()
        });

        assert!(event.changed);
        assert_eq!(input.text(), "新内容");
        assert!(input.selection_range().is_none());
    }

    #[test]
    fn pointer_drag_creates_a_selection() {
        let mut input = TextInput::new();
        input.set_text("abcdef");
        input.layout(Vec2::ZERO, Vec2::new(220.0, 32.0));

        input.update_interaction(WidgetInteraction {
            pointer: Some(PointerState {
                position: Vec2::new(9.0, 16.0),
                pressed: true,
                released: false,
            }),
            ..Default::default()
        });
        input.update_interaction(WidgetInteraction {
            pointer: Some(PointerState {
                position: Vec2::new(180.0, 16.0),
                pressed: true,
                released: false,
            }),
            focus: true,
            focus_visible: true,
            ..Default::default()
        });

        assert_eq!(input.selection_range(), Some(0..6));
    }
}
