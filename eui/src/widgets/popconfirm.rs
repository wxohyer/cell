use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId, WidgetInteraction, estimate_text_size};
use crate::{
    frame::Shadow,
    renderer::{Renderer, StrokeStyle},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopconfirmEvent {
    None,
    Confirmed,
    Canceled,
}

impl Default for PopconfirmEvent {
    fn default() -> Self {
        PopconfirmEvent::None
    }
}

#[derive(Clone, Debug)]
pub struct Popconfirm {
    id: WidgetId,
    message: String,
    confirm_label: String,
    cancel_label: String,
    style: PopconfirmStyle,
    bounds: Rect,
    message_origin: Vec2,
    confirm_bounds: Rect,
    cancel_bounds: Rect,
    confirm_hovered: bool,
    confirm_pressed: bool,
    cancel_hovered: bool,
    cancel_pressed: bool,
    visible: bool,
    dirty: bool,
}

impl Popconfirm {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            message: message.into(),
            confirm_label: "确认".to_string(),
            cancel_label: "取消".to_string(),
            style: PopconfirmStyle::default(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            message_origin: Vec2::ZERO,
            confirm_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            cancel_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            confirm_hovered: false,
            confirm_pressed: false,
            cancel_hovered: false,
            cancel_pressed: false,
            visible: true,
            dirty: true,
        }
    }

    pub fn set_message(&mut self, message: impl Into<String>) {
        let new_msg = message.into();
        if self.message != new_msg {
            self.message = new_msg;
            self.dirty = true;
        }
    }

    pub fn set_confirm_label(&mut self, label: impl Into<String>) {
        let new_label = label.into();
        if self.confirm_label != new_label {
            self.confirm_label = new_label;
            self.dirty = true;
        }
    }

    pub fn set_cancel_label(&mut self, label: impl Into<String>) {
        let new_label = label.into();
        if self.cancel_label != new_label {
            self.cancel_label = new_label;
            self.dirty = true;
        }
    }

    pub fn set_visible(&mut self, visible: bool) {
        if self.visible != visible {
            self.visible = visible;
            self.dirty = true;
        }
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn style(&self) -> &PopconfirmStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut PopconfirmStyle {
        self.dirty = true;
        &mut self.style
    }

    pub fn confirm_bounds(&self) -> Rect {
        self.confirm_bounds
    }

    pub fn cancel_bounds(&self) -> Rect {
        self.cancel_bounds
    }

    fn preferred_inner_size(&self) -> Vec2 {
        let mut width = self.style.padding.x * 2.0;
        let mut height = self.style.padding.y * 2.0 + self.style.button_height + self.style.spacing;
        let message_size = estimate_text_size(&self.message, self.style.message_font_size);
        width = width.max(message_size.x + self.style.padding.x * 2.0);
        height += message_size.y;

        let buttons_width =
            self.style.button_spacing + self.style.button_width * 2.0 + self.style.padding.x * 2.0;
        Vec2::new(width.max(buttons_width), height)
    }

    pub fn update_interaction(&mut self, interaction: WidgetInteraction) -> PopconfirmEvent {
        if !self.visible {
            return PopconfirmEvent::None;
        }

        if let Some(pointer) = interaction.pointer {
            let confirm_inside = rect_contains(self.confirm_bounds, pointer.position);
            let cancel_inside = rect_contains(self.cancel_bounds, pointer.position);

            if self.confirm_hovered != confirm_inside {
                self.confirm_hovered = confirm_inside;
                self.dirty = true;
            }
            if self.cancel_hovered != cancel_inside {
                self.cancel_hovered = cancel_inside;
                self.dirty = true;
            }

            if pointer.pressed {
                if confirm_inside && !self.confirm_pressed {
                    self.confirm_pressed = true;
                    self.cancel_pressed = false;
                    self.dirty = true;
                } else if cancel_inside && !self.cancel_pressed {
                    self.cancel_pressed = true;
                    self.confirm_pressed = false;
                    self.dirty = true;
                }
            }

            if pointer.released {
                let mut event = PopconfirmEvent::None;
                if self.confirm_pressed && confirm_inside {
                    event = PopconfirmEvent::Confirmed;
                } else if self.cancel_pressed && cancel_inside {
                    event = PopconfirmEvent::Canceled;
                }
                if self.confirm_pressed || self.cancel_pressed {
                    self.confirm_pressed = false;
                    self.cancel_pressed = false;
                    self.dirty = true;
                }
                if event != PopconfirmEvent::None {
                    return event;
                }
            }

            if !pointer.pressed {
                if !confirm_inside && self.confirm_pressed {
                    self.confirm_pressed = false;
                    self.dirty = true;
                }
                if !cancel_inside && self.cancel_pressed {
                    self.cancel_pressed = false;
                    self.dirty = true;
                }
            }
        } else {
            if self.confirm_hovered
                || self.cancel_hovered
                || self.confirm_pressed
                || self.cancel_pressed
            {
                self.confirm_hovered = false;
                self.cancel_hovered = false;
                self.confirm_pressed = false;
                self.cancel_pressed = false;
                self.dirty = true;
            }
        }

        PopconfirmEvent::None
    }
}

impl Widget for Popconfirm {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        if !self.visible {
            return Vec2::ZERO;
        }
        self.preferred_inner_size()
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        if !self.visible {
            self.bounds = Rect::from_min_max(origin, origin);
            return;
        }

        let desired = self.preferred_inner_size();
        let size = Vec2::new(desired.x.min(max_size.x), desired.y.min(max_size.y));
        let bounds = Rect::from_min_max(origin, origin + size);
        if self.bounds != bounds {
            self.bounds = bounds;
            self.dirty = true;
        }

        self.message_origin = Vec2::new(
            bounds.min.x + self.style.padding.x,
            bounds.min.y + self.style.padding.y,
        );

        let buttons_top = bounds.max.y - self.style.padding.y - self.style.button_height;
        let cancel_min = Vec2::new(
            bounds.max.x - self.style.padding.x - self.style.button_width,
            buttons_top,
        );
        let cancel_max = Vec2::new(
            bounds.max.x - self.style.padding.x,
            buttons_top + self.style.button_height,
        );
        self.cancel_bounds = Rect::from_min_max(cancel_min, cancel_max);

        let confirm_max = Vec2::new(
            self.cancel_bounds.min.x - self.style.button_spacing,
            buttons_top + self.style.button_height,
        );
        let confirm_min = Vec2::new(confirm_max.x - self.style.button_width, buttons_top);
        self.confirm_bounds = Rect::from_min_max(confirm_min, confirm_max);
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
            CornerRadii::same(self.style.corner_radius),
            Some(self.style.background),
            self.style
                .border_color
                .map(|color| StrokeStyle::new(color, self.style.border_width)),
            self.style.shadow,
        );

        renderer.draw_text(
            self.message_origin,
            &self.message,
            self.style.message_color,
            self.style.message_font_size,
            Some(self.bounds.width() - self.style.padding.x * 2.0),
        );

        self.draw_button(
            renderer,
            self.confirm_bounds,
            &self.confirm_label,
            self.confirm_hovered,
            self.confirm_pressed,
            self.style.confirm_button,
            self.style.confirm_text,
        );
        self.draw_button(
            renderer,
            self.cancel_bounds,
            &self.cancel_label,
            self.cancel_hovered,
            self.cancel_pressed,
            self.style.cancel_button,
            self.style.cancel_text,
        );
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

impl Popconfirm {
    fn draw_button(
        &self,
        renderer: &mut Renderer,
        bounds: Rect,
        label: &str,
        hovered: bool,
        pressed: bool,
        normal_color: Color32,
        text_color: Color32,
    ) {
        let fill = if pressed {
            self.style.button_pressed
        } else if hovered {
            self.style.button_hover
        } else {
            normal_color
        };
        renderer.draw_rounded_rect(
            bounds,
            CornerRadii::same(self.style.button_radius),
            Some(fill),
            Some(StrokeStyle::new(
                self.style.button_border,
                self.style.button_border_width,
            )),
        );

        let text_size = estimate_text_size(label, self.style.button_font_size);
        let origin = Vec2::new(
            bounds.min.x + (bounds.width() - text_size.x) * 0.5,
            bounds.min.y + (bounds.height() - text_size.y) * 0.5,
        );
        renderer.draw_text(origin, label, text_color, self.style.button_font_size, None);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PopconfirmStyle {
    pub padding: Vec2,
    pub spacing: f32,
    pub button_spacing: f32,
    pub button_width: f32,
    pub button_height: f32,
    pub button_radius: f32,
    pub background: Color32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub corner_radius: f32,
    pub message_color: Color32,
    pub message_font_size: f32,
    pub confirm_button: Color32,
    pub confirm_text: Color32,
    pub cancel_button: Color32,
    pub cancel_text: Color32,
    pub button_hover: Color32,
    pub button_pressed: Color32,
    pub button_border: Color32,
    pub button_border_width: f32,
    pub button_font_size: f32,
    pub shadow: Option<Shadow>,
}

impl Default for PopconfirmStyle {
    fn default() -> Self {
        Self {
            padding: Vec2::new(16.0, 14.0),
            spacing: 12.0,
            button_spacing: 8.0,
            button_width: 76.0,
            button_height: 30.0,
            button_radius: 6.0,
            background: Color32::from_rgb(30, 34, 46),
            border_color: Some(Color32::from_rgba_unmultiplied(12, 16, 32, 150)),
            border_width: 1.0,
            corner_radius: 10.0,
            message_color: Color32::from_rgb(210, 218, 238),
            message_font_size: 15.0,
            confirm_button: Color32::from_rgb(47, 128, 237),
            confirm_text: Color32::white(),
            cancel_button: Color32::from_rgb(60, 66, 88),
            cancel_text: Color32::from_rgb(220, 224, 236),
            button_hover: Color32::from_rgb(70, 140, 240),
            button_pressed: Color32::from_rgb(36, 104, 210),
            button_border: Color32::from_rgba_unmultiplied(10, 14, 24, 160),
            button_border_width: 1.0,
            button_font_size: 14.0,
            shadow: Some(Shadow {
                offset: Vec2::new(0.0, 10.0),
                blur: 24.0,
                spread: 0.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 140),
            }),
        }
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}
