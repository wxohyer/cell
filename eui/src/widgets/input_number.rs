use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId, WidgetInteraction, estimate_text_size};
use crate::renderer::{Renderer, StrokeStyle};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InputNumberEvent {
    None,
    Changed(f64),
    Incremented(f64),
    Decremented(f64),
}

impl Default for InputNumberEvent {
    fn default() -> Self {
        InputNumberEvent::None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InputRegion {
    Minus,
    Field,
    Plus,
}

#[derive(Clone, Debug)]
pub struct InputNumber {
    id: WidgetId,
    bounds: Rect,
    minus_bounds: Rect,
    plus_bounds: Rect,
    style: InputNumberStyle,
    value: f64,
    min: Option<f64>,
    max: Option<f64>,
    step: f64,
    hovered: Option<InputRegion>,
    active: Option<InputRegion>,
    dirty: bool,
}

impl InputNumber {
    pub fn new() -> Self {
        Self::with_style(InputNumberStyle::default())
    }

    pub fn with_style(style: InputNumberStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            minus_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            plus_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            style,
            value: 0.0,
            min: None,
            max: None,
            step: 1.0,
            hovered: None,
            active: None,
            dirty: true,
        }
    }

    pub fn value(&self) -> f64 {
        self.value
    }

    pub fn set_value(&mut self, value: f64) {
        let clamped = self.clamp_value(value);
        if (self.value - clamped).abs() > f64::EPSILON {
            self.value = clamped;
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

    fn clamp_value(&self, value: f64) -> f64 {
        let mut value = value;
        if let Some(min) = self.min {
            if value < min {
                value = min;
            }
        }
        if let Some(max) = self.max {
            if value > max {
                value = max;
            }
        }
        value
    }

    fn hit_test(&self, position: Vec2) -> Option<InputRegion> {
        if rect_contains(self.minus_bounds, position) {
            Some(InputRegion::Minus)
        } else if rect_contains(self.plus_bounds, position) {
            Some(InputRegion::Plus)
        } else if rect_contains(self.bounds, position) {
            Some(InputRegion::Field)
        } else {
            None
        }
    }

    pub fn update_interaction(&mut self, interaction: WidgetInteraction) -> InputNumberEvent {
        let mut event = InputNumberEvent::None;
        if let Some(pointer) = interaction.pointer {
            let hit = self.hit_test(pointer.position);
            if self.hovered != hit {
                self.hovered = hit;
                self.dirty = true;
            }

            if pointer.pressed {
                self.active = hit;
            }

            if pointer.released {
                if let (Some(active), Some(hit)) = (self.active, hit) {
                    if active == hit {
                        match active {
                            InputRegion::Minus => {
                                let new_value = self.clamp_value(self.value - self.step);
                                if (self.value - new_value).abs() > f64::EPSILON {
                                    self.value = new_value;
                                    self.dirty = true;
                                    event = InputNumberEvent::Decremented(self.value);
                                }
                            }
                            InputRegion::Plus => {
                                let new_value = self.clamp_value(self.value + self.step);
                                if (self.value - new_value).abs() > f64::EPSILON {
                                    self.value = new_value;
                                    self.dirty = true;
                                    event = InputNumberEvent::Incremented(self.value);
                                }
                            }
                            InputRegion::Field => {}
                        }
                        if let InputNumberEvent::None = event {
                            event = InputNumberEvent::Changed(self.value);
                        }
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

        event
    }
}

impl Widget for InputNumber {
    fn id(&self) -> WidgetId {
        self.id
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

        let button_width = self.style.button_width.min(size.x * 0.5);
        self.minus_bounds = Rect::from_min_max(
            Vec2::new(self.bounds.min.x, self.bounds.min.y),
            Vec2::new(self.bounds.min.x + button_width, self.bounds.max.y),
        );
        self.plus_bounds = Rect::from_min_max(
            Vec2::new(self.bounds.max.x - button_width, self.bounds.min.y),
            Vec2::new(self.bounds.max.x, self.bounds.max.y),
        );
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rounded_rect(
            self.bounds,
            self.style.corner_radii,
            Some(self.style.background_color),
            self.style
                .border_color
                .map(|color| StrokeStyle::new(color, self.style.border_width)),
        );

        let draw_button = |renderer: &mut Renderer,
                           rect: Rect,
                           hovered: bool,
                           label: &str,
                           style: &InputNumberStyle| {
            let background = if hovered {
                style.button_hover_color
            } else {
                style.button_color
            };
            renderer.draw_rect(rect, Some(background), None);
            let text_size = estimate_text_size(label, style.font_size);
            let origin = Vec2::new(
                rect.min.x + (rect.width() - text_size.x) * 0.5,
                rect.min.y + (rect.height() - text_size.y) * 0.5,
            );
            renderer.draw_text(
                origin,
                label,
                style.button_text_color,
                style.font_size,
                None,
            );
        };

        draw_button(
            renderer,
            self.minus_bounds,
            self.hovered == Some(InputRegion::Minus),
            "-",
            &self.style,
        );
        draw_button(
            renderer,
            self.plus_bounds,
            self.hovered == Some(InputRegion::Plus),
            "+",
            &self.style,
        );

        let text_rect = Rect::from_min_max(
            Vec2::new(self.minus_bounds.max.x, self.bounds.min.y),
            Vec2::new(self.plus_bounds.min.x, self.bounds.max.y),
        );
        let value_text = format!("{}", self.value);
        let text_size = estimate_text_size(&value_text, self.style.font_size);
        let origin = Vec2::new(
            text_rect.min.x + (text_rect.width() - text_size.x) * 0.5,
            text_rect.min.y + (text_rect.height() - text_size.y) * 0.5,
        );
        renderer.draw_text(
            origin,
            &value_text,
            self.style.text_color,
            self.style.font_size,
            None,
        );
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

#[derive(Clone, Copy, Debug)]
pub struct InputNumberStyle {
    pub size: Vec2,
    pub corner_radii: CornerRadii,
    pub background_color: Color32,
    pub text_color: Color32,
    pub font_size: f32,
    pub button_width: f32,
    pub button_color: Color32,
    pub button_hover_color: Color32,
    pub button_text_color: Color32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
}

impl Default for InputNumberStyle {
    fn default() -> Self {
        Self {
            size: Vec2::new(160.0, 34.0),
            corner_radii: CornerRadii::same(8.0),
            background_color: Color32::from_rgb(32, 34, 42),
            text_color: Color32::from_rgb(220, 224, 235),
            font_size: 16.0,
            button_width: 34.0,
            button_color: Color32::from_rgb(44, 48, 58),
            button_hover_color: Color32::from_rgb(60, 64, 74),
            button_text_color: Color32::from_rgb(220, 224, 235),
            border_color: Some(Color32::from_rgba_unmultiplied(255, 255, 255, 30)),
            border_width: 1.0,
        }
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}
