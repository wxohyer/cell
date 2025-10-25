use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId, WidgetInteraction};
use crate::renderer::{Renderer, StrokeStyle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopoverEvent {
    None,
    Opened,
    Closed,
}

impl Default for PopoverEvent {
    fn default() -> Self {
        PopoverEvent::None
    }
}

#[derive(Clone, Debug)]
pub struct Popover {
    id: WidgetId,
    bounds: Rect,
    style: PopoverStyle,
    content: String,
    text_origin: Vec2,
    visible: bool,
    dirty: bool,
}

impl Popover {
    pub fn new(content: impl Into<String>) -> Self {
        Self::with_style(content, PopoverStyle::default())
    }

    pub fn with_style(content: impl Into<String>, style: PopoverStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            style,
            content: content.into(),
            text_origin: Vec2::ZERO,
            visible: false,
            dirty: true,
        }
    }

    pub fn set_visible(&mut self, visible: bool) -> PopoverEvent {
        if self.visible != visible {
            self.visible = visible;
            self.dirty = true;
            if visible {
                PopoverEvent::Opened
            } else {
                PopoverEvent::Closed
            }
        } else {
            PopoverEvent::None
        }
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn set_content(&mut self, content: impl Into<String>) {
        let content = content.into();
        if self.content != content {
            self.content = content;
            self.update_text_origin();
            self.dirty = true;
        }
    }

    pub fn style(&self) -> &PopoverStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut PopoverStyle {
        self.dirty = true;
        &mut self.style
    }

    fn update_text_origin(&mut self) {
        let body = self.body_bounds();
        let origin = Vec2::new(
            body.min.x + self.style.padding.x,
            body.min.y + self.style.padding.y,
        );
        if (self.text_origin - origin).length_squared() > f32::EPSILON {
            self.text_origin = origin;
            self.dirty = true;
        }
    }

    pub fn update_interaction(&mut self, interaction: WidgetInteraction) -> PopoverEvent {
        if !self.visible {
            return PopoverEvent::None;
        }

        if let Some(pointer) = interaction.pointer {
            let inside = rect_contains(self.bounds, pointer.position);
            if pointer.pressed && !inside {
                self.visible = false;
                self.dirty = true;
                return PopoverEvent::Closed;
            }
        }

        PopoverEvent::None
    }

    fn body_bounds(&self) -> Rect {
        let arrow_height = self.style.arrow_size.y.max(0.0);
        let mut max = self.bounds.max;
        max.y = (max.y - arrow_height).max(self.bounds.min.y);
        Rect::from_min_max(self.bounds.min, max)
    }

    fn arrow_points(&self, body_bounds: &Rect) -> Option<[Vec2; 3]> {
        let width = self.style.arrow_size.x;
        let height = self.style.arrow_size.y;
        if width <= f32::EPSILON || height <= f32::EPSILON {
            return None;
        }

        let body_width = body_bounds.width();
        if body_width <= f32::EPSILON {
            return None;
        }

        let radii = self.style.corner_radii.normalized(body_bounds.size());
        let flat_left = body_bounds.min.x + radii.bottom_left;
        let flat_right = body_bounds.max.x - radii.bottom_right;
        if flat_right <= flat_left {
            return None;
        }

        let half_width = (width * 0.5).min((flat_right - flat_left) * 0.5);
        if half_width <= f32::EPSILON {
            return None;
        }

        let desired_center = body_bounds.min.x + body_width * 0.5 + self.style.arrow_offset;
        let clamped_center = desired_center
            .max(flat_left + half_width)
            .min(flat_right - half_width);
        let base_y = body_bounds.max.y;

        Some([
            Vec2::new(clamped_center - half_width, base_y),
            Vec2::new(clamped_center + half_width, base_y),
            Vec2::new(clamped_center, base_y + height),
        ])
    }
}

impl Widget for Popover {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        if self.visible {
            self.style.size
        } else {
            Vec2::ZERO
        }
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = if self.visible {
            Vec2::new(
                self.style.size.x.min(max_size.x),
                self.style.size.y.min(max_size.y),
            )
        } else {
            Vec2::ZERO
        };
        let new_bounds = Rect::from_min_max(origin, origin + size);
        if self.bounds != new_bounds {
            self.bounds = new_bounds;
            self.dirty = true;
        }
        self.update_text_origin();
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if !self.visible {
            return;
        }

        let body_bounds = self.body_bounds();
        renderer.draw_rounded_rect_with_shadow(
            body_bounds,
            self.style.corner_radii,
            Some(self.style.background_color),
            self.style
                .border_color
                .map(|color| StrokeStyle::new(color, self.style.border_width)),
            self.style.shadow,
        );

        if let Some(points) = self.arrow_points(&body_bounds) {
            renderer.draw_polygon(&points, Some(self.style.background_color), None);
            if let Some(border_color) = self.style.border_color {
                renderer.draw_polyline(
                    &points,
                    StrokeStyle::new(border_color, self.style.border_width),
                    false,
                );
            }
        }

        let text_max_width = (body_bounds.width() - self.style.padding.x * 2.0).max(0.0);
        renderer.draw_text(
            self.text_origin,
            &self.content,
            self.style.text_color,
            self.style.font_size,
            if text_max_width > 0.0 {
                Some(text_max_width)
            } else {
                None
            },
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
pub struct PopoverStyle {
    pub size: Vec2,
    pub padding: Vec2,
    pub background_color: Color32,
    pub text_color: Color32,
    pub font_size: f32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
    pub shadow: Option<crate::frame::Shadow>,
    pub arrow_size: Vec2,
    pub arrow_offset: f32,
}

impl Default for PopoverStyle {
    fn default() -> Self {
        Self {
            size: Vec2::new(200.0, 124.0),
            padding: Vec2::new(16.0, 12.0),
            background_color: Color32::from_rgb(255, 255, 255),
            text_color: Color32::from_rgb(29, 33, 41),
            font_size: 14.0,
            border_color: Some(Color32::from_rgb(229, 231, 235)),
            border_width: 1.0,
            corner_radii: CornerRadii::same(6.0),
            shadow: Some(crate::frame::Shadow {
                offset: Vec2::new(0.0, 8.0),
                spread: 0.0,
                blur: 24.0,
                color: Color32::from_rgba_unmultiplied(15, 23, 42, 48),
            }),
            arrow_size: Vec2::new(16.0, 8.0),
            arrow_offset: 0.0,
        }
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}
