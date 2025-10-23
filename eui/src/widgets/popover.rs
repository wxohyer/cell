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
        let origin = Vec2::new(
            self.bounds.min.x + self.style.padding.x,
            self.bounds.min.y + self.style.padding.y,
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
}

impl Widget for Popover {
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
        self.update_text_origin();
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if !self.visible {
            return;
        }

        renderer.draw_rounded_rect_with_shadow(
            self.bounds,
            self.style.corner_radii,
            Some(self.style.background_color),
            self.style
                .border_color
                .map(|color| StrokeStyle::new(color, self.style.border_width)),
            self.style.shadow,
        );

        renderer.draw_text(
            self.text_origin,
            &self.content,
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
}

impl Default for PopoverStyle {
    fn default() -> Self {
        Self {
            size: Vec2::new(220.0, 120.0),
            padding: Vec2::new(16.0, 16.0),
            background_color: Color32::from_rgb(40, 42, 54),
            text_color: Color32::from_rgb(220, 224, 235),
            font_size: 16.0,
            border_color: Some(Color32::from_rgba_unmultiplied(255, 255, 255, 40)),
            border_width: 1.0,
            corner_radii: CornerRadii::same(10.0),
            shadow: Some(crate::frame::Shadow {
                offset: Vec2::new(0.0, 8.0),
                spread: 0.0,
                blur: 24.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 140),
            }),
        }
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}
