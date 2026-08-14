//! 滑杆控件，把指针位置映射为指定范围内的数值。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId};
use crate::{
    frame::Shadow,
    renderer::{Renderer, StrokeStyle},
};

/// 水平滑杆控件，可通过拖拽调整数值
#[derive(Clone, Debug)]
/// 在数值范围内拖动选择的滑杆控件。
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

    fn handle_center(&self, track: Rect) -> Vec2 {
        let t = self.normalized();
        let track_width = track.max.x - track.min.x;
        Vec2::new(
            track.min.x + track_width * t,
            (track.min.y + track.max.y) * 0.5,
        )
    }

    fn handle_rect(&self) -> Rect {
        let track = self.track_rect();
        let center = self.handle_center(track);
        let half = self.style.handle_shape.half_extents();
        Rect::from_min_max(
            Vec2::new(center.x - half.x, center.y - half.y),
            Vec2::new(center.x + half.x, center.y + half.y),
        )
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
            let inside_handle = self
                .style
                .handle_shape
                .contains(handle, pointer_state.position);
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

    fn is_focusable(&self) -> bool {
        true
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

        let track_rounding = self
            .style
            .track_corner_radii
            .map(|radius| radius.min(self.style.track_height * 0.5));
        let track_stroke = self
            .style
            .track_border_color
            .map(|color| StrokeStyle::new(color, self.style.track_border_width));
        renderer.draw_rounded_rect_with_shadow(
            track,
            track_rounding,
            Some(self.style.track_color),
            track_stroke,
            self.style.track_shadow,
        );

        if fill_rect.max.x > fill_rect.min.x {
            let fill_rounding = self.style.fill_corner_radii.min(track_rounding);
            renderer.draw_rounded_rect(fill_rect, fill_rounding, Some(self.style.fill_color), None);
        }

        let handle_rect = self.handle_rect();
        let track_center = self.handle_center(track);
        let handle_color = if self.dragging {
            self.style.handle_drag_color
        } else if self.hovered {
            self.style.handle_hover_color
        } else {
            self.style.handle_color
        };
        let handle_border = self
            .style
            .handle_border_color
            .map(|color| StrokeStyle::new(color, self.style.handle_border_width));
        self.style.handle_shape.draw(
            renderer,
            track_center,
            handle_rect,
            handle_color,
            handle_border,
            self.style.handle_shadow,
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

/// 滑杆的外观配置，包括轨道、填充与滑块效果。
#[derive(Clone, Copy, Debug)]
pub struct SliderStyle {
    pub preferred_size: Vec2,
    pub padding: Vec2,
    pub track_height: f32,
    pub track_color: Color32,
    pub track_corner_radii: CornerRadii,
    pub track_shadow: Option<Shadow>,
    pub track_border_color: Option<Color32>,
    pub track_border_width: f32,
    pub fill_color: Color32,
    pub fill_corner_radii: CornerRadii,
    pub handle_shape: SliderHandleShape,
    pub handle_color: Color32,
    pub handle_hover_color: Color32,
    pub handle_drag_color: Color32,
    pub handle_border_color: Option<Color32>,
    pub handle_border_width: f32,
    pub handle_shadow: Option<Shadow>,
}

impl Default for SliderStyle {
    fn default() -> Self {
        Self {
            preferred_size: Vec2::new(200.0, 28.0),
            padding: Vec2::new(10.0, 6.0),
            track_height: 4.0,
            track_color: Color32::from_rgb(60, 60, 66),
            track_corner_radii: CornerRadii::same(3.0),
            track_shadow: Some(Shadow {
                offset: Vec2::new(0.0, 1.5),
                spread: 0.0,
                blur: 4.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 80),
            }),
            track_border_color: Some(Color32::from_rgb(90, 90, 98)),
            track_border_width: 1.0,
            fill_color: Color32::from_rgb(90, 160, 255),
            fill_corner_radii: CornerRadii::same(3.0),
            handle_shape: SliderHandleShape::Circle { radius: 9.0 },
            handle_color: Color32::from_rgb(200, 200, 210),
            handle_hover_color: Color32::from_rgb(220, 220, 230),
            handle_drag_color: Color32::from_rgb(255, 220, 170),
            handle_border_color: Some(Color32::from_rgb(120, 120, 128)),
            handle_border_width: 1.0,
            handle_shadow: Some(Shadow {
                offset: Vec2::new(0.0, 2.0),
                spread: 0.0,
                blur: 6.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 100),
            }),
        }
    }
}

/// 滑杆在一次交互中的反馈信息。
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
/// 滑块的形状定义，支持矩形与圆形两种样式。
#[derive(Clone, Copy, Debug)]
pub enum SliderHandleShape {
    Rect {
        size: Vec2,
        corner_radii: CornerRadii,
    },
    Circle {
        radius: f32,
    },
}

impl SliderHandleShape {
    fn half_extents(&self) -> Vec2 {
        match *self {
            SliderHandleShape::Rect { size, .. } => Vec2::new(size.x * 0.5, size.y * 0.5),
            SliderHandleShape::Circle { radius } => Vec2::splat(radius),
        }
    }

    fn contains(&self, rect: Rect, point: Vec2) -> bool {
        match *self {
            SliderHandleShape::Rect { .. } => rect_contains(rect, point),
            SliderHandleShape::Circle { radius } => {
                let center = Vec2::new(
                    (rect.min.x + rect.max.x) * 0.5,
                    (rect.min.y + rect.max.y) * 0.5,
                );
                (point - center).length_squared() <= radius * radius
            }
        }
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        center: Vec2,
        rect: Rect,
        color: Color32,
        border: Option<StrokeStyle>,
        shadow: Option<Shadow>,
    ) {
        match *self {
            SliderHandleShape::Rect { corner_radii, .. } => {
                renderer.draw_rounded_rect_with_shadow(
                    rect,
                    corner_radii,
                    Some(color),
                    border,
                    shadow,
                );
            }
            SliderHandleShape::Circle { radius } => {
                let rounded_rect = Rect::from_center_size(center, Vec2::splat(radius * 2.0));
                renderer.draw_rounded_rect_with_shadow(
                    rounded_rect,
                    radius,
                    Some(color),
                    border,
                    shadow,
                );
            }
        }
    }
}
