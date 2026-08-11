//! 轻量消息提示控件及其显示状态。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId, WidgetInteraction};
use crate::renderer::{Renderer, StrokeStyle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageKind {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageEvent {
    None,
    Closed,
}

impl Default for MessageEvent {
    fn default() -> Self {
        MessageEvent::None
    }
}

#[derive(Clone, Debug)]
pub struct Message {
    id: WidgetId,
    bounds: Rect,
    close_bounds: Rect,
    style: MessageStyle,
    text: String,
    kind: MessageKind,
    closable: bool,
    visible: bool,
    duration: Option<f32>,
    elapsed: f32,
    dirty: bool,
}

impl Message {
    pub fn new(text: impl Into<String>) -> Self {
        Self::with_style(text, MessageKind::Info, MessageStyle::default())
    }

    pub fn with_style(text: impl Into<String>, kind: MessageKind, style: MessageStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            close_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            style,
            text: text.into(),
            kind,
            closable: true,
            visible: true,
            duration: Some(3.0),
            elapsed: 0.0,
            dirty: true,
        }
    }

    pub fn set_kind(&mut self, kind: MessageKind) {
        if self.kind != kind {
            self.kind = kind;
            self.dirty = true;
        }
    }

    pub fn set_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.text != text {
            self.text = text;
            self.dirty = true;
        }
    }

    pub fn set_closable(&mut self, closable: bool) {
        if self.closable != closable {
            self.closable = closable;
            self.dirty = true;
        }
    }

    pub fn set_duration(&mut self, duration: Option<f32>) {
        self.duration = duration;
        self.elapsed = 0.0;
    }

    pub fn tick(&mut self, delta_seconds: f32) -> Option<MessageEvent> {
        if !self.visible {
            return None;
        }
        if let Some(duration) = self.duration {
            self.elapsed += delta_seconds;
            if self.elapsed >= duration {
                self.visible = false;
                self.dirty = true;
                return Some(MessageEvent::Closed);
            }
        }
        None
    }

    pub fn reopen(&mut self) {
        self.visible = true;
        self.elapsed = 0.0;
        self.dirty = true;
    }

    pub fn update_interaction(&mut self, interaction: WidgetInteraction) -> MessageEvent {
        if !self.visible {
            return MessageEvent::None;
        }
        if !self.closable {
            return MessageEvent::None;
        }

        if let Some(pointer) = interaction.pointer {
            if pointer.pressed && rect_contains(self.close_bounds, pointer.position) {
                self.visible = false;
                self.dirty = true;
                return MessageEvent::Closed;
            }
        }

        MessageEvent::None
    }

    fn icon_color(&self) -> Color32 {
        match self.kind {
            MessageKind::Info => self.style.info_color,
            MessageKind::Success => self.style.success_color,
            MessageKind::Warning => self.style.warning_color,
            MessageKind::Error => self.style.error_color,
        }
    }
}

impl Widget for Message {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.style.size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let width = self.style.size.x.min(max_size.x);
        let height = self.style.size.y.min(max_size.y);
        let new_bounds = Rect::from_min_max(origin, origin + Vec2::new(width, height));
        if self.bounds != new_bounds {
            self.bounds = new_bounds;
            self.dirty = true;
        }
        let close_size = Vec2::splat(self.style.close_button_size);
        let close_min = Vec2::new(
            self.bounds.max.x - self.style.padding.x - close_size.x,
            self.bounds.min.y + self.style.padding.y,
        );
        let close_rect = Rect::from_min_max(close_min, close_min + close_size);
        if self.close_bounds != close_rect {
            self.close_bounds = close_rect;
            self.dirty = true;
        }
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

        let icon_center = Vec2::new(
            self.bounds.min.x + self.style.padding.x + self.style.icon_size * 0.5,
            self.bounds.min.y + self.bounds.height() * 0.5,
        );
        renderer.draw_circle(
            icon_center,
            self.style.icon_size * 0.5,
            Some(self.icon_color()),
            None,
        );

        let text_origin = Vec2::new(
            icon_center.x + self.style.icon_spacing,
            self.bounds.min.y + self.style.padding.y,
        );
        renderer.draw_text(
            text_origin,
            &self.text,
            self.style.text_color,
            self.style.font_size,
            None,
        );

        if self.closable {
            renderer.draw_rounded_rect(
                self.close_bounds,
                CornerRadii::same(self.style.close_button_size * 0.5),
                Some(self.style.close_background),
                Some(StrokeStyle::new(
                    self.style.close_border_color,
                    self.style.close_border_width,
                )),
            );
            let line_color = self.style.close_icon_color;
            let padding = 4.0;
            let top_left = Vec2::new(
                self.close_bounds.min.x + padding,
                self.close_bounds.min.y + padding,
            );
            let bottom_right = Vec2::new(
                self.close_bounds.max.x - padding,
                self.close_bounds.max.y - padding,
            );
            let top_right = Vec2::new(bottom_right.x, top_left.y);
            let bottom_left = Vec2::new(top_left.x, bottom_right.y);
            renderer.draw_polyline(
                &[top_left, bottom_right],
                StrokeStyle::new(line_color, 1.5),
                false,
            );
            renderer.draw_polyline(
                &[top_right, bottom_left],
                StrokeStyle::new(line_color, 1.5),
                false,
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

#[derive(Clone, Copy, Debug)]
pub struct MessageStyle {
    pub size: Vec2,
    pub padding: Vec2,
    pub background_color: Color32,
    pub text_color: Color32,
    pub font_size: f32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
    pub shadow: Option<crate::frame::Shadow>,
    pub icon_size: f32,
    pub icon_spacing: f32,
    pub info_color: Color32,
    pub success_color: Color32,
    pub warning_color: Color32,
    pub error_color: Color32,
    pub close_button_size: f32,
    pub close_background: Color32,
    pub close_border_color: Color32,
    pub close_border_width: f32,
    pub close_icon_color: Color32,
}

impl Default for MessageStyle {
    fn default() -> Self {
        Self {
            size: Vec2::new(360.0, 64.0),
            padding: Vec2::new(16.0, 12.0),
            background_color: Color32::from_rgb(38, 40, 50),
            text_color: Color32::from_rgb(230, 234, 243),
            font_size: 16.0,
            border_color: Some(Color32::from_rgba_unmultiplied(255, 255, 255, 35)),
            border_width: 1.0,
            corner_radii: CornerRadii::same(10.0),
            shadow: Some(crate::frame::Shadow {
                offset: Vec2::new(0.0, 8.0),
                spread: 0.0,
                blur: 24.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 130),
            }),
            icon_size: 20.0,
            icon_spacing: 16.0,
            info_color: Color32::from_rgb(70, 135, 255),
            success_color: Color32::from_rgb(54, 201, 124),
            warning_color: Color32::from_rgb(244, 174, 54),
            error_color: Color32::from_rgb(242, 95, 95),
            close_button_size: 24.0,
            close_background: Color32::from_rgba_unmultiplied(0, 0, 0, 60),
            close_border_color: Color32::from_rgba_unmultiplied(255, 255, 255, 40),
            close_border_width: 1.0,
            close_icon_color: Color32::from_rgb(230, 234, 243),
        }
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}
