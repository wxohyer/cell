use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::{Widget, WidgetId, estimate_text_size};
use crate::renderer::Renderer;

#[derive(Clone, Debug)]
pub struct Text {
    id: WidgetId,
    content: String,
    style: TextStyle,
    bounds: Rect,
    baseline: f32,
}

impl Text {
    pub fn new(content: impl Into<String>, style: TextStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            content: content.into(),
            style,
            bounds: Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0)),
            baseline: 0.0,
        }
    }

    pub fn with_content(content: impl Into<String>) -> Self {
        Self::new(content, TextStyle::default())
    }

    pub fn content(&self) -> &str {
        &self.content
    }

    pub fn set_content(&mut self, content: impl Into<String>) {
        self.content = content.into();
    }

    pub fn style(&self) -> &TextStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut TextStyle {
        &mut self.style
    }
}

impl Widget for Text {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        estimate_text_size(&self.content, self.style.font_size)
    }

    fn layout(&mut self, origin: Vec2, _max_size: Vec2) {
        let size = self.preferred_size();
        let min = origin;
        let max = Vec2::new(origin.x + size.x, origin.y + size.y);
        self.bounds = Rect::from_min_max(min, max);
        self.baseline = self.bounds.min.y + self.style.font_size;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_text(
            Vec2::new(self.bounds.min.x, self.baseline),
            &self.content,
            self.style.color,
            self.style.font_size,
        );
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TextStyle {
    pub color: Color32,
    pub font_size: f32,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            color: Color32::white(),
            font_size: 16.0,
        }
    }
}
