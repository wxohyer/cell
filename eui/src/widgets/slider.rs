use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId};
use crate::renderer::{Renderer, StrokeStyle};

/// 水平滑杆控件，可通过拖拽调整数值
#[derive(Clone, Debug)]
pub struct Slider {
    id: WidgetId,
    value: f32,
    min: f32,
    max: f32,
    step: Option<f32>,
    style: SliderStyle,
    bounds: Rect,
    dragging: bool,
    hovered: bool,
    dirty: bool,
}

impl Slider {
    pub fn new(min: f32, max: f32) -> Self {
        Self::with_style(min, max, SliderStyle::default())
    }

    pub fn with_style(min: f32, max: f32, style: SliderStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            value: min,
            min,
            max: max.max(min + f32::EPSILON),
            step: None,
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dragging: false,
            hovered: false,
            dirty: true,
        }
    }

    pub fn value(&self) -> f32 {
        self.value
    }

    pub fn set_value(&mut self, value: f32) {
        let quantized = self.quantize(value);
        if (self.value - quantized).abs() > f32::EPSILON {
            self.value = quantized;
            self.dirty = true;
        }
    }

    pub fn set_step(&mut self, step: Option<f32>) {
        let filtered = step.filter(|s| *s > 0.0);
        if self.step != filtered {
            self.step = filtered;
            self.dirty = true;
        }
        let quantized = self.quantize(self.value);
        if (self.value - quantized).abs() > f32::EPSILON {
            self.value = quantized;
            self.dirty = true;
        }
    }

    pub fn style(&self) -> &SliderStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut SliderStyle {
        &mut self.style
    }

    fn normalized(&self) -> f32 {
        if self.max <= self.min {
            0.0
        } else {
            ((self.value - self.min) / (self.max - self.min)).clamp(0.0, 1.0)
        }
    }

    fn value_from_normalized(&self, t: f32) -> f32 {
        let value = self.min + (self.max - self.min) * t.clamp(0.0, 1.0);
        self.quantize(value)
    }

    fn quantize(&self, value: f32) -> f32 {
        let clamped = value.clamp(self.min, self.max);
        if let Some(step) = self.step {
            let steps = ((clamped - self.min) / step).round();
            (self.min + steps * step).clamp(self.min, self.max)
        } else {
            clamped
        }
    }

    fn track_rect(&self) -> Rect {
        let padding = self.style.padding;
        let min = Vec2::new(
            self.bounds.min.x + padding.x,
            self.bounds.min.y + (self.bounds.height() - self.style.track_height) * 0.5,
        );
        Rect::from_min_max(
            min,
            Vec2::new(
                self.bounds.max.x - padding.x,
                min.y + self.style.track_height,
            ),
        )
    }

    fn handle_rect(&self) -> Rect {
        let track = self.track_rect();
        let t = self.normalized();
        let track_width = track.max.x - track.min.x;
        let center = Vec2::new(
            track.min.x + track_width * t,
            (track.min.y + track.max.y) * 0.5,
        );
        Rect::from_center_size(center, self.style.handle_size)
    }

    fn update_from_pointer(&mut self, pointer_pos: Vec2) -> bool {
        let track = self.track_rect();
        let track_width = track.max.x - track.min.x;
        let t = if track_width <= f32::EPSILON {
            0.0
        } else {
            ((pointer_pos.x - track.min.x) / track_width).clamp(0.0, 1.0)
        };
        let new_value = self.value_from_normalized(t);
        if (new_value - self.value).abs() > f32::EPSILON {
            self.value = new_value;
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub fn update_interaction(
        &mut self,
        interaction: super::widget::WidgetInteraction,
    ) -> SliderResponse {
        let mut response = SliderResponse::default();

        if let Some(pointer_state) = interaction.pointer {
            let handle = self.handle_rect();
            let track = self.track_rect();
            let inside_handle = handle_contains(handle, pointer_state.position);
            let inside_track = rect_contains(track, pointer_state.position);

            let new_hovered = inside_handle || inside_track;
            if self.hovered != new_hovered {
                self.hovered = new_hovered;
                self.dirty = true;
            }

            if pointer_state.pressed && (inside_handle || inside_track) {
                self.dragging = true;
                self.dirty = true;
                response.drag_started = true;
            }

            if self.dragging {
                if self.update_from_pointer(pointer_state.position) {
                    response.changed = true;
                    response.value = self.value;
                }

                if pointer_state.released {
                    if self.dragging {
                        self.dragging = false;
                        self.dirty = true;
                    }
                    response.drag_ended = true;
                }
            }
        } else {
            if self.hovered {
                self.hovered = false;
                self.dirty = true;
            }
            if self.dragging {
                self.dragging = false;
                self.dirty = true;
                response.drag_ended = true;
            }
        }

        response
    }
}

impl Widget for Slider {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.style.preferred_size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = Vec2::new(
            self.style.preferred_size.x.min(max_size.x),
            self.style.preferred_size.y.min(max_size.y),
        );
        let new_bounds =
            Rect::from_min_max(origin, Vec2::new(origin.x + size.x, origin.y + size.y));
        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let track = self.track_rect();
        let track_width = track.max.x - track.min.x;
        let fill_max_x = track.min.x + track_width * self.normalized();
        let fill_rect = Rect::from_min_max(track.min, Vec2::new(fill_max_x, track.max.y));

        renderer.draw_rect(
            track,
            Some(self.style.track_color),
            self.style
                .track_border_color
                .map(|color| StrokeStyle::new(color, self.style.track_border_width)),
        );

        renderer.draw_rect(fill_rect, Some(self.style.fill_color), None);

        let handle_rect = self.handle_rect();
        let handle_color = if self.dragging {
            self.style.handle_drag_color
        } else if self.hovered {
            self.style.handle_hover_color
        } else {
            self.style.handle_color
        };
        renderer.draw_rect(handle_rect, Some(handle_color), None);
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
pub struct SliderStyle {
    pub preferred_size: Vec2,
    pub padding: Vec2,
    pub track_height: f32,
    pub track_color: Color32,
    pub track_border_color: Option<Color32>,
    pub track_border_width: f32,
    pub fill_color: Color32,
    pub handle_size: Vec2,
    pub handle_color: Color32,
    pub handle_hover_color: Color32,
    pub handle_drag_color: Color32,
}

impl Default for SliderStyle {
    fn default() -> Self {
        Self {
            preferred_size: Vec2::new(200.0, 32.0),
            padding: Vec2::new(12.0, 8.0),
            track_height: 6.0,
            track_color: Color32::from_rgb(60, 60, 66),
            track_border_color: Some(Color32::from_rgb(90, 90, 98)),
            track_border_width: 1.0,
            fill_color: Color32::from_rgb(90, 160, 255),
            handle_size: Vec2::new(14.0, 28.0),
            handle_color: Color32::from_rgb(200, 200, 210),
            handle_hover_color: Color32::from_rgb(220, 220, 230),
            handle_drag_color: Color32::from_rgb(255, 220, 170),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SliderResponse {
    pub changed: bool,
    pub value: f32,
    pub drag_started: bool,
    pub drag_ended: bool,
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

fn handle_contains(rect: Rect, point: Vec2) -> bool {
    rect_contains(rect, point)
}
