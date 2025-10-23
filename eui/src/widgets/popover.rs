use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId, estimate_text_size};
use crate::{
    frame::Shadow,
    renderer::{Renderer, StrokeStyle},
};

#[derive(Clone, Debug)]
pub struct Popover {
    id: WidgetId,
    title: Option<String>,
    content: String,
    style: PopoverStyle,
    bounds: Rect,
    title_origin: Vec2,
    content_origin: Vec2,
    visible: bool,
    dirty: bool,
}

impl Popover {
    pub fn new(content: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            title: None,
            content: content.into(),
            style: PopoverStyle::default(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            title_origin: Vec2::ZERO,
            content_origin: Vec2::ZERO,
            visible: true,
            dirty: true,
        }
    }

    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self.dirty = true;
        self
    }

    pub fn set_title(&mut self, title: Option<String>) {
        if self.title != title {
            self.title = title;
            self.dirty = true;
        }
    }

    pub fn set_content(&mut self, content: impl Into<String>) {
        let new_content = content.into();
        if self.content != new_content {
            self.content = new_content;
            self.dirty = true;
        }
    }

    pub fn content(&self) -> &str {
        &self.content
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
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

    pub fn style(&self) -> &PopoverStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut PopoverStyle {
        self.dirty = true;
        &mut self.style
    }

    fn measure(&self) -> Vec2 {
        let mut width = self.style.min_width;
        let mut height = self.style.padding.y * 2.0;

        if let Some(title) = &self.title {
            let size = estimate_text_size(title, self.style.title_font_size);
            width = width.max(size.x + self.style.padding.x * 2.0);
            height += size.y;
            if !self.content.is_empty() {
                height += self.style.spacing;
            }
        }

        if !self.content.is_empty() {
            let size = estimate_text_size(&self.content, self.style.content_font_size);
            width = width.max(size.x + self.style.padding.x * 2.0);
            height += size.y;
        }

        Vec2::new(width, height)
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
        self.measure()
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        if !self.visible {
            self.bounds = Rect::from_min_max(origin, origin);
            return;
        }

        let desired = self.measure();
        let size = Vec2::new(desired.x.min(max_size.x), desired.y.min(max_size.y));
        let bounds = Rect::from_min_max(origin, origin + size);
        if self.bounds != bounds {
            self.bounds = bounds;
            self.dirty = true;
        }

        let mut cursor = Vec2::new(
            bounds.min.x + self.style.padding.x,
            bounds.min.y + self.style.padding.y,
        );

        if let Some(title) = &self.title {
            let size = estimate_text_size(title, self.style.title_font_size);
            self.title_origin = cursor;
            cursor.y += size.y + self.style.spacing;
        } else {
            self.title_origin = cursor;
        }

        self.content_origin = cursor;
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

        if let Some(title) = &self.title {
            renderer.draw_text(
                self.title_origin,
                title,
                self.style.title_color,
                self.style.title_font_size,
                None,
            );
        }

        if !self.content.is_empty() {
            renderer.draw_text(
                self.content_origin,
                &self.content,
                self.style.content_color,
                self.style.content_font_size,
                None,
            );
        }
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

#[derive(Clone, Copy, Debug)]
pub struct PopoverStyle {
    pub padding: Vec2,
    pub spacing: f32,
    pub min_width: f32,
    pub background: Color32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub corner_radius: f32,
    pub title_color: Color32,
    pub content_color: Color32,
    pub title_font_size: f32,
    pub content_font_size: f32,
    pub shadow: Option<Shadow>,
}

impl Default for PopoverStyle {
    fn default() -> Self {
        Self {
            padding: Vec2::new(12.0, 10.0),
            spacing: 8.0,
            min_width: 160.0,
            background: Color32::from_rgb(32, 36, 52),
            border_color: Some(Color32::from_rgba_unmultiplied(12, 16, 32, 140)),
            border_width: 1.0,
            corner_radius: 8.0,
            title_color: Color32::from_rgb(220, 230, 248),
            content_color: Color32::from_rgb(198, 208, 230),
            title_font_size: 16.0,
            content_font_size: 14.0,
            shadow: Some(Shadow {
                offset: Vec2::new(0.0, 6.0),
                blur: 18.0,
                spread: 0.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 120),
            }),
        }
    }
}
