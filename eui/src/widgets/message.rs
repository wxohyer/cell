use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId, estimate_text_size};
use crate::{
    frame::Shadow,
    renderer::{Renderer, StrokeStyle},
};

#[derive(Clone, Debug)]
pub struct Message {
    id: WidgetId,
    items: Vec<String>,
    style: MessageStyle,
    bounds: Rect,
    line_origins: Vec<Vec2>,
    dirty: bool,
}

impl Message {
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            items: Vec::new(),
            style: MessageStyle::default(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            line_origins: Vec::new(),
            dirty: true,
        }
    }

    pub fn with_messages(messages: impl IntoIterator<Item = impl Into<String>>) -> Self {
        let mut message = Self::new();
        for text in messages {
            message.items.push(text.into());
        }
        message
    }

    pub fn push(&mut self, text: impl Into<String>) {
        self.items.push(text.into());
        self.dirty = true;
    }

    pub fn clear(&mut self) {
        if !self.items.is_empty() {
            self.items.clear();
            self.dirty = true;
        }
    }

    pub fn messages(&self) -> &[String] {
        &self.items
    }

    pub fn set_messages(&mut self, messages: impl IntoIterator<Item = impl Into<String>>) {
        self.items.clear();
        for text in messages {
            self.items.push(text.into());
        }
        self.dirty = true;
    }

    pub fn style(&self) -> &MessageStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut MessageStyle {
        self.dirty = true;
        &mut self.style
    }

    fn measure(&self) -> Vec2 {
        if self.items.is_empty() {
            return Vec2::new(
                self.style.min_width,
                self.style.padding.y * 2.0 + self.style.empty_height,
            );
        }
        let mut max_width = self.style.min_width;
        let mut total_height = self.style.padding.y * 2.0;
        for line in &self.items {
            let size = estimate_text_size(line, self.style.font_size);
            max_width = max_width.max(size.x + self.style.padding.x * 2.0);
            total_height += size.y;
        }
        total_height += self.style.line_spacing * (self.items.len().saturating_sub(1) as f32);
        Vec2::new(max_width, total_height)
    }
}

impl Widget for Message {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.measure()
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let desired = self.measure();
        let size = Vec2::new(desired.x.min(max_size.x), desired.y.min(max_size.y));
        let bounds = Rect::from_min_max(origin, origin + size);
        if self.bounds != bounds {
            self.bounds = bounds;
            self.dirty = true;
        }

        self.line_origins.clear();
        let mut cursor = Vec2::new(
            bounds.min.x + self.style.padding.x,
            bounds.min.y + self.style.padding.y,
        );
        for line in &self.items {
            self.line_origins.push(cursor);
            let size = estimate_text_size(line, self.style.font_size);
            cursor.y += size.y + self.style.line_spacing;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rounded_rect_with_shadow(
            self.bounds,
            CornerRadii::same(self.style.corner_radius),
            Some(self.style.background),
            self.style
                .border_color
                .map(|color| StrokeStyle::new(color, self.style.border_width)),
            self.style.shadow,
        );

        if self.items.is_empty() {
            let origin = Vec2::new(
                self.bounds.min.x + self.style.padding.x,
                self.bounds.min.y + self.style.padding.y,
            );
            renderer.draw_text(
                origin,
                &self.style.empty_placeholder,
                self.style.placeholder_color,
                self.style.font_size,
                Some(self.bounds.width() - self.style.padding.x * 2.0),
            );
            return;
        }

        for (line, origin) in self.items.iter().zip(&self.line_origins) {
            renderer.draw_text(
                *origin,
                line,
                self.style.text_color,
                self.style.font_size,
                Some(self.bounds.width() - self.style.padding.x * 2.0),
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

#[derive(Clone, Debug)]
pub struct MessageStyle {
    pub padding: Vec2,
    pub line_spacing: f32,
    pub min_width: f32,
    pub empty_height: f32,
    pub background: Color32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub text_color: Color32,
    pub placeholder_color: Color32,
    pub font_size: f32,
    pub corner_radius: f32,
    pub shadow: Option<Shadow>,
    pub empty_placeholder: String,
}

impl Default for MessageStyle {
    fn default() -> Self {
        Self {
            padding: Vec2::new(18.0, 14.0),
            line_spacing: 6.0,
            min_width: 240.0,
            empty_height: 24.0,
            background: Color32::from_rgb(32, 40, 54),
            border_color: Some(Color32::from_rgba_unmultiplied(18, 22, 34, 160)),
            border_width: 1.0,
            text_color: Color32::from_rgb(214, 222, 240),
            placeholder_color: Color32::from_rgba_unmultiplied(160, 170, 190, 200),
            font_size: 15.0,
            corner_radius: 10.0,
            shadow: Some(Shadow {
                offset: Vec2::new(0.0, 8.0),
                blur: 20.0,
                spread: 0.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 110),
            }),
            empty_placeholder: "暂无消息".to_string(),
        }
    }
}
