use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId, WidgetInteraction, estimate_text_size};
use crate::{
    frame::Shadow,
    renderer::{Renderer, StrokeStyle},
};

/// Popover 控件的交互反馈。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopoverEvent {
    None,
    Dismissed,
}

impl Default for PopoverEvent {
    fn default() -> Self {
        PopoverEvent::None
    }
}

/// Popover 控件的样式配置。
#[derive(Clone, Copy, Debug)]
pub struct PopoverStyle {
    pub padding: Vec2,
    pub spacing: f32,
    pub background: Color32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub title_color: Color32,
    pub title_font_size: f32,
    pub content_color: Color32,
    pub content_font_size: f32,
    pub corner_radii: CornerRadii,
    pub shadow: Option<Shadow>,
    pub dismiss_on_background: bool,
    pub preferred_size: Vec2,
}

impl Default for PopoverStyle {
    fn default() -> Self {
        Self {
            padding: Vec2::new(16.0, 12.0),
            spacing: 12.0,
            background: Color32::from_rgb(32, 36, 48),
            border_color: Some(Color32::from_rgb(72, 86, 120)),
            border_width: 1.0,
            title_color: Color32::from_rgb(210, 220, 240),
            title_font_size: 18.0,
            content_color: Color32::from_rgb(200, 208, 220),
            content_font_size: 16.0,
            corner_radii: CornerRadii::same(8.0),
            shadow: Some(Shadow {
                offset: Vec2::new(0.0, 6.0),
                spread: 0.0,
                blur: 20.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 140),
            }),
            dismiss_on_background: true,
            preferred_size: Vec2::new(240.0, 160.0),
        }
    }
}

/// 轻量级的气泡卡片，用于展示额外信息。
#[derive(Clone, Debug)]
pub struct Popover {
    id: WidgetId,
    title: Option<String>,
    content: String,
    style: PopoverStyle,
    bounds: Rect,
    title_origin: Option<Vec2>,
    content_origin: Vec2,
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
            title: None,
            content: content.into(),
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            title_origin: None,
            content_origin: Vec2::ZERO,
            visible: true,
            dirty: true,
        }
    }

    pub fn id(&self) -> WidgetId {
        self.id
    }

    pub fn set_title(&mut self, title: Option<String>) {
        if self.title != title {
            self.title = title;
            self.dirty = true;
        }
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn set_content(&mut self, content: impl Into<String>) {
        let content = content.into();
        if self.content != content {
            self.content = content;
            self.dirty = true;
        }
    }

    pub fn content(&self) -> &str {
        &self.content
    }

    pub fn style(&self) -> &PopoverStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut PopoverStyle {
        self.dirty = true;
        &mut self.style
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn set_visible(&mut self, visible: bool) {
        if self.visible != visible {
            self.visible = visible;
            self.dirty = true;
        }
    }

    fn measure_title(&self) -> Vec2 {
        self.title
            .as_ref()
            .map(|text| estimate_text_size(text, self.style.title_font_size))
            .unwrap_or(Vec2::ZERO)
    }

    fn measure_content(&self) -> Vec2 {
        if self.content.is_empty() {
            Vec2::ZERO
        } else {
            estimate_text_size(&self.content, self.style.content_font_size)
        }
    }

    pub fn update_interaction(&mut self, interaction: WidgetInteraction) -> PopoverEvent {
        if !self.visible {
            return PopoverEvent::None;
        }
        if !self.style.dismiss_on_background {
            return PopoverEvent::None;
        }
        if let Some(pointer) = interaction.pointer {
            if pointer.pressed && !rect_contains(self.bounds, pointer.position) {
                self.visible = false;
                self.dirty = true;
                return PopoverEvent::Dismissed;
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
        if !self.visible {
            return Vec2::ZERO;
        }
        let title = self.measure_title();
        let content = self.measure_content();
        let mut height = content.y;
        if title.y > 0.0 {
            height += title.y + self.style.spacing;
        }
        Vec2::new(
            self.style
                .preferred_size
                .x
                .max(title.x.max(content.x) + self.style.padding.x * 2.0),
            self.style
                .preferred_size
                .y
                .max(height + self.style.padding.y * 2.0),
        )
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        if !self.visible {
            self.bounds = Rect::from_min_max(origin, origin);
            self.title_origin = None;
            self.content_origin = origin;
            self.dirty = false;
            return;
        }

        let preferred = self.preferred_size();
        let width = preferred.x.min(max_size.x);
        let height = preferred.y.min(max_size.y);
        let new_bounds = Rect::from_min_max(origin, Vec2::new(origin.x + width, origin.y + height));
        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
        }

        let mut cursor = Vec2::new(
            self.bounds.min.x + self.style.padding.x,
            self.bounds.min.y + self.style.padding.y,
        );
        if let Some(title) = self.title.as_ref() {
            self.title_origin = Some(cursor);
            cursor.y += estimate_text_size(title, self.style.title_font_size).y;
            cursor.y += self.style.spacing;
        } else {
            self.title_origin = None;
        }
        self.content_origin = cursor;
        self.dirty = false;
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
            Some(self.style.background),
            self.style
                .border_color
                .map(|color| StrokeStyle::new(color, self.style.border_width)),
            self.style.shadow,
        );

        if let Some(origin) = self.title_origin {
            if let Some(title) = self.title.as_ref() {
                renderer.draw_text(
                    origin,
                    title,
                    self.style.title_color,
                    self.style.title_font_size,
                    None,
                );
            }
        }

        renderer.draw_text(
            self.content_origin,
            &self.content,
            self.style.content_color,
            self.style.content_font_size,
            None,
        );
    }

    fn is_dirty(&self) -> bool {
        if !self.visible {
            self.dirty
        } else {
            self.dirty
        }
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

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}
