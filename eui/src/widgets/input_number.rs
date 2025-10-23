use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId, WidgetInteraction, estimate_text_size};
use crate::renderer::{Renderer, StrokeStyle};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputNumberEvent {
    pub changed: bool,
    pub value: f32,
}

impl Default for InputNumberEvent {
    fn default() -> Self {
        Self {
            changed: false,
            value: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ButtonArea {
    Decrement,
    Increment,
}

#[derive(Clone, Debug)]
pub struct InputNumber {
    id: WidgetId,
    value: f32,
    step: f32,
    min: Option<f32>,
    max: Option<f32>,
    style: InputNumberStyle,
    bounds: Rect,
    text_bounds: Rect,
    decrement_bounds: Rect,
    increment_bounds: Rect,
    hovered: Option<ButtonArea>,
    pressed: Option<ButtonArea>,
    enabled: bool,
    dirty: bool,
}

impl InputNumber {
    pub fn new(value: f32) -> Self {
        Self {
            id: Uuid::new_v4(),
            value,
            step: 1.0,
            min: None,
            max: None,
            style: InputNumberStyle::default(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            text_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            decrement_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            increment_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            hovered: None,
            pressed: None,
            enabled: true,
            dirty: true,
        }
    }

    pub fn with_style(mut self, style: InputNumberStyle) -> Self {
        self.style = style;
        self.dirty = true;
        self
    }

    pub fn value(&self) -> f32 {
        self.value
    }

    pub fn set_value(&mut self, value: f32) {
        let clamped = self.clamp(value);
        if (self.value - clamped).abs() > f32::EPSILON {
            self.value = clamped;
            self.dirty = true;
        }
    }

    pub fn set_step(&mut self, step: f32) {
        if step > 0.0 && (self.step - step).abs() > f32::EPSILON {
            self.step = step;
        }
    }

    pub fn set_range(&mut self, min: Option<f32>, max: Option<f32>) {
        if self.min != min || self.max != max {
            self.min = min;
            self.max = max;
            self.set_value(self.value);
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            if !enabled {
                self.hovered = None;
                self.pressed = None;
            }
            self.dirty = true;
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn style(&self) -> &InputNumberStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut InputNumberStyle {
        self.dirty = true;
        &mut self.style
    }

    pub fn decrement_bounds(&self) -> Rect {
        self.decrement_bounds
    }

    pub fn increment_bounds(&self) -> Rect {
        self.increment_bounds
    }

    fn clamp(&self, value: f32) -> f32 {
        let mut result = value;
        if let Some(min) = self.min {
            result = result.max(min);
        }
        if let Some(max) = self.max {
            result = result.min(max);
        }
        result
    }

    fn apply_change(&mut self, delta: f32) -> bool {
        if !self.enabled {
            return false;
        }
        let new_value = self.clamp(self.value + delta);
        if (new_value - self.value).abs() > f32::EPSILON {
            self.value = new_value;
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub fn update_interaction(&mut self, interaction: WidgetInteraction) -> InputNumberEvent {
        if !self.enabled {
            if self.hovered.is_some() || self.pressed.is_some() {
                self.hovered = None;
                self.pressed = None;
                self.dirty = true;
            }
            return InputNumberEvent::default();
        }

        let mut event = InputNumberEvent {
            changed: false,
            value: self.value,
        };

        if let Some(pointer) = interaction.pointer {
            let hovered = if rect_contains(self.decrement_bounds, pointer.position) {
                Some(ButtonArea::Decrement)
            } else if rect_contains(self.increment_bounds, pointer.position) {
                Some(ButtonArea::Increment)
            } else if rect_contains(self.bounds, pointer.position) {
                None
            } else {
                None
            };

            if self.hovered != hovered {
                self.hovered = hovered;
                self.dirty = true;
            }

            if pointer.pressed {
                if self.pressed != hovered {
                    self.pressed = hovered;
                    self.dirty = true;
                }
            }

            if pointer.released {
                if let Some(pressed) = self.pressed.take() {
                    if hovered == Some(pressed) {
                        let changed = match pressed {
                            ButtonArea::Decrement => self.apply_change(-self.step),
                            ButtonArea::Increment => self.apply_change(self.step),
                        };
                        if changed {
                            event.changed = true;
                            event.value = self.value;
                        }
                    }
                    self.dirty = true;
                }
            }

            if hovered.is_none() && !pointer.pressed {
                if self.hovered.is_some() {
                    self.hovered = None;
                    self.dirty = true;
                }
            }
        } else {
            if self.hovered.is_some() {
                self.hovered = None;
                self.dirty = true;
            }
            if self.pressed.is_some() {
                self.pressed = None;
                self.dirty = true;
            }
        }

        event
    }
}

impl Widget for InputNumber {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(self.style.min_width, self.style.height)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let min_width = (self.style.button_width * 2.0).max(self.style.min_width);
        let width = max_size.x.min(min_width);
        let height = self.style.height.min(max_size.y);
        let bounds = Rect::from_min_max(origin, Vec2::new(origin.x + width, origin.y + height));
        if self.bounds != bounds {
            self.bounds = bounds;
            self.dirty = true;
        }

        let left = Rect::from_min_max(
            Vec2::new(bounds.min.x, bounds.min.y),
            Vec2::new(bounds.min.x + self.style.button_width, bounds.max.y),
        );
        let right = Rect::from_min_max(
            Vec2::new(bounds.max.x - self.style.button_width, bounds.min.y),
            Vec2::new(bounds.max.x, bounds.max.y),
        );
        let text_bounds = Rect::from_min_max(
            Vec2::new(left.max.x, bounds.min.y),
            Vec2::new(right.min.x, bounds.max.y),
        );

        if self.decrement_bounds != left
            || self.increment_bounds != right
            || self.text_bounds != text_bounds
        {
            self.decrement_bounds = left;
            self.increment_bounds = right;
            self.text_bounds = text_bounds;
            self.dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let background = if self.enabled {
            self.style.background
        } else {
            scale_alpha(self.style.background, self.style.disabled_alpha)
        };
        let border = self
            .style
            .border_color
            .map(|color| StrokeStyle::new(color, self.style.border_width));
        renderer.draw_rect(self.bounds, Some(background), border);

        let left_color = self.button_fill(ButtonArea::Decrement);
        let right_color = self.button_fill(ButtonArea::Increment);
        renderer.draw_rect(self.decrement_bounds, Some(left_color), None);
        renderer.draw_rect(self.increment_bounds, Some(right_color), None);

        if self.style.show_dividers {
            let divider_color = self.style.divider_color;
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(self.decrement_bounds.max.x - 0.5, self.bounds.min.y),
                    Vec2::new(self.decrement_bounds.max.x + 0.5, self.bounds.max.y),
                ),
                Some(divider_color),
                None,
            );
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(self.increment_bounds.min.x - 0.5, self.bounds.min.y),
                    Vec2::new(self.increment_bounds.min.x + 0.5, self.bounds.max.y),
                ),
                Some(divider_color),
                None,
            );
        }

        let text_origin = Vec2::new(
            self.text_bounds.min.x + self.style.padding.x,
            self.text_bounds.min.y + self.style.padding.y,
        );
        let text = if self.style.decimals == 0 {
            format!("{:.0}", self.value)
        } else {
            format!("{:.*}", self.style.decimals as usize, self.value)
        };
        renderer.draw_text(
            text_origin,
            &text,
            self.style.text_color,
            self.style.font_size,
            Some(self.text_bounds.width() - self.style.padding.x * 2.0),
        );

        self.draw_button_label(renderer, self.decrement_bounds, "-");
        self.draw_button_label(renderer, self.increment_bounds, "+");
    }

    fn is_dirty(&self) -> bool {
        self.dirty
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
}

impl InputNumber {
    fn button_fill(&self, area: ButtonArea) -> Color32 {
        if !self.enabled {
            return scale_alpha(self.style.button_color, self.style.disabled_alpha);
        }
        if self.pressed == Some(area) {
            self.style.button_pressed_color
        } else if self.hovered == Some(area) {
            self.style.button_hover_color
        } else {
            self.style.button_color
        }
    }

    fn draw_button_label(&self, renderer: &mut Renderer, bounds: Rect, label: &str) {
        let size = estimate_text_size(label, self.style.font_size);
        let origin = Vec2::new(
            bounds.min.x + (bounds.width() - size.x) * 0.5,
            bounds.min.y + (bounds.height() - size.y) * 0.5,
        );
        let color = if self.enabled {
            self.style.button_text_color
        } else {
            scale_alpha(self.style.button_text_color, self.style.disabled_alpha)
        };
        renderer.draw_text(origin, label, color, self.style.font_size, None);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct InputNumberStyle {
    pub min_width: f32,
    pub height: f32,
    pub button_width: f32,
    pub padding: Vec2,
    pub background: Color32,
    pub text_color: Color32,
    pub button_color: Color32,
    pub button_hover_color: Color32,
    pub button_pressed_color: Color32,
    pub button_text_color: Color32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub divider_color: Color32,
    pub show_dividers: bool,
    pub font_size: f32,
    pub decimals: u8,
    pub disabled_alpha: f32,
}

impl Default for InputNumberStyle {
    fn default() -> Self {
        Self {
            min_width: 140.0,
            height: 32.0,
            button_width: 28.0,
            padding: Vec2::new(8.0, 6.0),
            background: Color32::from_rgb(28, 32, 44),
            text_color: Color32::from_rgb(226, 230, 240),
            button_color: Color32::from_rgb(45, 52, 70),
            button_hover_color: Color32::from_rgb(62, 70, 90),
            button_pressed_color: Color32::from_rgb(78, 88, 110),
            button_text_color: Color32::from_rgb(226, 230, 240),
            border_color: Some(Color32::from_rgba_unmultiplied(12, 16, 32, 140)),
            border_width: 1.0,
            divider_color: Color32::from_rgba_unmultiplied(12, 16, 32, 160),
            show_dividers: true,
            font_size: 16.0,
            decimals: 0,
            disabled_alpha: 0.4,
        }
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

fn scale_alpha(color: Color32, factor: f32) -> Color32 {
    let scaled = (color.a() as f32 * factor).clamp(0.0, 255.0) as u8;
    color.with_alpha(scaled)
}
