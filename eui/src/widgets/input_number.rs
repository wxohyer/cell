//! 可编辑数值控件，支持键盘输入、上下微调和最小/最大值约束。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::widget::{TextEditState, Widget, WidgetId, WidgetInteraction, estimate_text_size};
use crate::renderer::{Renderer, StrokeStyle};

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum InputNumberEvent {
    #[default]
    None,
    Changed(f64),
    Incremented(f64),
    Decremented(f64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InputRegion {
    Field,
    Increment,
    Decrement,
}

#[derive(Clone, Debug)]
pub struct InputNumber {
    id: WidgetId,
    bounds: Rect,
    field_bounds: Rect,
    increment_bounds: Rect,
    decrement_bounds: Rect,
    style: InputNumberStyle,
    value: f64,
    min: Option<f64>,
    max: Option<f64>,
    step: f64,
    hovered: Option<InputRegion>,
    active: Option<InputRegion>,
    focused: bool,
    focus_visible: bool,
    edit_buffer: String,
    cursor: usize,
    dirty: bool,
}

impl Default for InputNumber {
    fn default() -> Self {
        Self::new()
    }
}

impl InputNumber {
    pub fn new() -> Self {
        Self::with_style(InputNumberStyle::default())
    }

    pub fn with_style(style: InputNumberStyle) -> Self {
        let mut input = Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            field_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            increment_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            decrement_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            style,
            value: 0.0,
            min: None,
            max: None,
            step: 1.0,
            hovered: None,
            active: None,
            focused: false,
            focus_visible: false,
            edit_buffer: String::new(),
            cursor: 0,
            dirty: true,
        };
        input.sync_buffer_with_value();
        input
    }

    pub fn value(&self) -> f64 {
        self.value
    }

    pub fn set_value(&mut self, value: f64) {
        let clamped = self.clamp_value(value);
        if (self.value - clamped).abs() > f64::EPSILON {
            self.value = clamped;
            if !self.focused {
                self.sync_buffer_with_value();
            }
            self.dirty = true;
        }
    }

    pub fn set_bounds(&mut self, min: Option<f64>, max: Option<f64>) {
        self.min = min;
        self.max = max;
        self.set_value(self.value);
    }

    pub fn set_step(&mut self, step: f64) {
        if step > 0.0 {
            self.step = step;
        }
    }

    pub fn style(&self) -> &InputNumberStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut InputNumberStyle {
        self.dirty = true;
        &mut self.style
    }

    fn sync_buffer_with_value(&mut self) {
        self.edit_buffer = self.format_value();
        self.cursor = self.edit_buffer.len();
    }

    fn format_value(&self) -> String {
        if (self.value.fract()).abs() < f64::EPSILON {
            format!("{:.0}", self.value)
        } else {
            format!("{}", self.value)
        }
    }

    fn clamp_value(&self, value: f64) -> f64 {
        let mut clamped = value;
        if let Some(min) = self.min
            && clamped < min
        {
            clamped = min;
        }
        if let Some(max) = self.max
            && clamped > max
        {
            clamped = max;
        }
        clamped
    }

    fn hit_test(&self, position: Vec2) -> Option<InputRegion> {
        if self.focused && rect_contains(self.increment_bounds, position) {
            Some(InputRegion::Increment)
        } else if self.focused && rect_contains(self.decrement_bounds, position) {
            Some(InputRegion::Decrement)
        } else if rect_contains(self.field_bounds, position) {
            Some(InputRegion::Field)
        } else {
            None
        }
    }

    fn adjust_by_step(&mut self, direction: f64) -> Option<InputNumberEvent> {
        let delta = self.step * direction;
        let next = self.clamp_value(self.value + delta);
        if (next - self.value).abs() > f64::EPSILON {
            self.value = next;
            self.sync_buffer_with_value();
            self.dirty = true;
            if direction > 0.0 {
                Some(InputNumberEvent::Incremented(self.value))
            } else {
                Some(InputNumberEvent::Decremented(self.value))
            }
        } else {
            None
        }
    }

    fn commit_edit_buffer(&mut self) -> Option<InputNumberEvent> {
        let trimmed = self.edit_buffer.trim();
        if trimmed.is_empty() || trimmed == "-" || trimmed == "." || trimmed == "-." {
            self.sync_buffer_with_value();
            return None;
        }
        if let Ok(parsed) = trimmed.parse::<f64>() {
            let clamped = self.clamp_value(parsed);
            if (clamped - self.value).abs() > f64::EPSILON {
                self.value = clamped;
                self.sync_buffer_with_value();
                self.dirty = true;
                return Some(InputNumberEvent::Changed(self.value));
            }
        }
        self.sync_buffer_with_value();
        None
    }

    fn apply_text_edit(&mut self, edit: &TextEditState) -> bool {
        let mut changed = false;
        if let Some(insert) = &edit.insert {
            let sanitized = sanitize_insert(&self.edit_buffer, self.cursor, insert);
            if !sanitized.is_empty() {
                self.edit_buffer.insert_str(self.cursor, &sanitized);
                self.cursor += sanitized.len();
                changed = true;
            }
        }

        for _ in 0..edit.backspace {
            if self.cursor > 0 {
                self.cursor -= 1;
                self.edit_buffer.remove(self.cursor);
                changed = true;
            }
        }

        for _ in 0..edit.delete {
            if self.cursor < self.edit_buffer.len() {
                self.edit_buffer.remove(self.cursor);
                changed = true;
            }
        }

        for _ in 0..edit.move_left {
            if self.cursor > 0 {
                self.cursor -= 1;
                changed = true;
            }
        }

        for _ in 0..edit.move_right {
            if self.cursor < self.edit_buffer.len() {
                self.cursor += 1;
                changed = true;
            }
        }

        if edit.move_to_start && self.cursor != 0 {
            self.cursor = 0;
            changed = true;
        }

        if edit.move_to_end && self.cursor != self.edit_buffer.len() {
            self.cursor = self.edit_buffer.len();
            changed = true;
        }

        changed
    }

    pub fn update_interaction(&mut self, interaction: WidgetInteraction) -> InputNumberEvent {
        let mut result = InputNumberEvent::None;

        if let Some(pointer) = interaction.pointer {
            let region = self.hit_test(pointer.position);
            if self.hovered != region {
                self.hovered = region;
                self.dirty = true;
            }

            if pointer.pressed
                && matches!(
                    region,
                    Some(InputRegion::Increment | InputRegion::Decrement)
                )
            {
                self.active = region;
            }

            if pointer.released {
                if let (Some(active), Some(hit)) = (self.active, region)
                    && active == hit
                {
                    let event = match active {
                        InputRegion::Increment => self.adjust_by_step(1.0),
                        InputRegion::Decrement => self.adjust_by_step(-1.0),
                        InputRegion::Field => None,
                    };
                    if let Some(event) = event {
                        result = event;
                    }
                }
                self.active = None;
            }
        } else {
            if self.hovered.take().is_some() {
                self.dirty = true;
            }
            self.active = None;
        }

        if self.focused != interaction.focus {
            self.focused = interaction.focus;
            self.dirty = true;
            if self.focused {
                self.sync_buffer_with_value();
            } else {
                if let Some(event) = self.commit_edit_buffer() {
                    result = event;
                }
                self.hovered = None;
                self.active = None;
            }
        }
        if self.focus_visible != interaction.focus_visible {
            self.focus_visible = interaction.focus_visible;
            self.dirty = true;
        }

        if self.focused
            && let Some(edit) = interaction.text_edit
        {
            if self.apply_text_edit(&edit) {
                self.dirty = true;
            }
            if edit.submit
                && let Some(event) = self.commit_edit_buffer()
            {
                result = event;
            }
        }

        result
    }
}

impl Widget for InputNumber {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_focusable(&self) -> bool {
        true
    }

    fn preferred_size(&self) -> Vec2 {
        self.style.size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = Vec2::new(
            self.style.size.x.min(max_size.x),
            self.style.size.y.min(max_size.y),
        );
        let new_bounds = Rect::from_min_max(origin, origin + size);
        if self.bounds != new_bounds {
            self.bounds = new_bounds;
            self.dirty = true;
        }

        let spinner_width = if self.focused {
            self.style.spinner_width.min(size.x * 0.5)
        } else {
            0.0
        };
        let field_width = (size.x - spinner_width).max(0.0);

        self.field_bounds = Rect::from_min_max(
            Vec2::new(self.bounds.min.x, self.bounds.min.y),
            Vec2::new(self.bounds.min.x + field_width, self.bounds.max.y),
        );

        if spinner_width > 0.0 {
            let spinner_min = Vec2::new(self.field_bounds.max.x, self.bounds.min.y);
            let spinner_max = Vec2::new(self.bounds.max.x, self.bounds.max.y);
            let spinner_rect = Rect::from_min_max(spinner_min, spinner_max);
            let half_height = spinner_rect.height() * 0.5;
            self.increment_bounds = Rect::from_min_max(
                spinner_rect.min,
                Vec2::new(spinner_rect.max.x, spinner_rect.min.y + half_height),
            );
            self.decrement_bounds = Rect::from_min_max(
                Vec2::new(spinner_rect.min.x, spinner_rect.min.y + half_height),
                spinner_rect.max,
            );
        } else {
            let collapsed = Rect::from_min_max(self.bounds.max, self.bounds.max);
            self.increment_bounds = collapsed;
            self.decrement_bounds = collapsed;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let border_color = if self.focus_visible {
            self.style.focused_border_color.or(self.style.border_color)
        } else {
            self.style.border_color
        };

        renderer.draw_rounded_rect(
            self.bounds,
            self.style.corner_radii,
            Some(self.style.background_color),
            border_color.map(|color| StrokeStyle::new(color, self.style.border_width)),
        );

        let text_rect = Rect::from_min_max(
            Vec2::new(
                self.field_bounds.min.x + self.style.padding.x,
                self.field_bounds.min.y + self.style.padding.y,
            ),
            Vec2::new(
                self.field_bounds.max.x - self.style.padding.x,
                self.field_bounds.max.y - self.style.padding.y,
            ),
        );

        let display_value_owned;
        let display_value = if self.focused {
            self.edit_buffer.as_str()
        } else {
            display_value_owned = self.format_value();
            display_value_owned.as_str()
        };

        let text_size = estimate_text_size(display_value, self.style.font_size);
        let origin = Vec2::new(
            text_rect.min.x,
            text_rect.min.y + (text_rect.height() - text_size.y).max(0.0) * 0.5,
        );
        renderer.draw_text(
            origin,
            display_value,
            self.style.text_color,
            self.style.font_size,
            None,
        );

        if self.focused {
            let caret_prefix = &self.edit_buffer[..self.cursor.min(self.edit_buffer.len())];
            let caret_offset = estimate_text_size(caret_prefix, self.style.font_size).x;
            let caret_x = (origin.x + caret_offset).min(self.field_bounds.max.x - 1.0);
            let caret_min = Vec2::new(caret_x, self.field_bounds.min.y + self.style.padding.y);
            let caret_max = Vec2::new(
                caret_x + self.style.caret_width,
                self.field_bounds.max.y - self.style.padding.y,
            );
            let caret_rect = Rect::from_min_max(caret_min, caret_max);
            renderer.draw_rect(caret_rect, Some(self.style.caret_color), None);
        }

        if self.focused {
            let separator = Rect::from_min_max(
                Vec2::new(self.field_bounds.max.x, self.bounds.min.y),
                Vec2::new(
                    self.field_bounds.max.x + self.style.separator_width,
                    self.bounds.max.y,
                ),
            );
            renderer.draw_rect(separator, Some(self.style.spinner_separator_color), None);

            draw_spinner_button(
                renderer,
                self.increment_bounds,
                self.hovered == Some(InputRegion::Increment),
                "▲",
                &self.style,
            );
            draw_spinner_button(
                renderer,
                self.decrement_bounds,
                self.hovered == Some(InputRegion::Decrement),
                "▼",
                &self.style,
            );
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

fn draw_spinner_button(
    renderer: &mut Renderer,
    rect: Rect,
    hovered: bool,
    symbol: &str,
    style: &InputNumberStyle,
) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let fill = if hovered {
        style.spinner_hover_background
    } else {
        style.spinner_background
    };
    renderer.draw_rect(rect, Some(fill), None);
    let text_size = estimate_text_size(symbol, style.font_size);
    let origin = Vec2::new(
        rect.min.x + (rect.width() - text_size.x) * 0.5,
        rect.min.y + (rect.height() - text_size.y) * 0.5,
    );
    renderer.draw_text(
        origin,
        symbol,
        style.spinner_icon_color,
        style.font_size,
        None,
    );
}

fn sanitize_insert(buffer: &str, cursor: usize, insert: &str) -> String {
    let mut result = String::new();
    let mut has_dot = buffer.contains('.');
    let mut has_minus = buffer.starts_with('-');
    for ch in insert.chars() {
        match ch {
            '0'..='9' => result.push(ch),
            '.' => {
                if !has_dot && !result.contains('.') {
                    result.push(ch);
                    has_dot = true;
                }
            }
            '-' => {
                if cursor == 0 && !has_minus && !result.contains('-') {
                    result.push(ch);
                    has_minus = true;
                }
            }
            _ => {}
        }
    }
    result
}

#[derive(Clone, Copy, Debug)]
pub struct InputNumberStyle {
    pub size: Vec2,
    pub corner_radii: CornerRadii,
    pub background_color: Color32,
    pub text_color: Color32,
    pub font_size: f32,
    pub padding: Vec2,
    pub spinner_width: f32,
    pub spinner_background: Color32,
    pub spinner_hover_background: Color32,
    pub spinner_icon_color: Color32,
    pub spinner_separator_color: Color32,
    pub border_color: Option<Color32>,
    pub focused_border_color: Option<Color32>,
    pub border_width: f32,
    pub separator_width: f32,
    pub caret_color: Color32,
    pub caret_width: f32,
}

impl Default for InputNumberStyle {
    fn default() -> Self {
        Self {
            size: Vec2::new(160.0, 34.0),
            corner_radii: CornerRadii::same(8.0),
            background_color: Color32::from_rgb(32, 34, 42),
            text_color: Color32::from_rgb(220, 224, 235),
            font_size: 16.0,
            padding: Vec2::new(10.0, 6.0),
            spinner_width: 28.0,
            spinner_background: Color32::from_rgb(44, 48, 58),
            spinner_hover_background: Color32::from_rgb(60, 64, 74),
            spinner_icon_color: Color32::from_rgb(220, 224, 235),
            spinner_separator_color: Color32::from_rgba_unmultiplied(255, 255, 255, 32),
            border_color: Some(Color32::from_rgba_unmultiplied(255, 255, 255, 30)),
            focused_border_color: Some(Color32::from_rgb(64, 121, 255)),
            border_width: 1.0,
            separator_width: 1.0,
            caret_color: Color32::from_rgb(220, 224, 235),
            caret_width: 1.0,
        }
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}
