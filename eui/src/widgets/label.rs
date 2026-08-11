//! 带样式、边框和内边距的文本标签控件。

use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId, estimate_text_size};
use crate::renderer::{Renderer, StrokeStyle};

/// 简易文本标签控件，支持背景、边框与内边距。
#[derive(Clone, Debug)]
pub struct Label {
    id: WidgetId,
    text: String,
    style: LabelStyle,
    bounds: Rect,
    text_origin: Vec2,
    dirty: bool,
}

impl Label {
    pub fn new(text: impl Into<String>) -> Self {
        Self::with_style(text, LabelStyle::default())
    }

    pub fn with_style(text: impl Into<String>, style: LabelStyle) -> Self {
        let mut label = Self {
            id: Uuid::new_v4(),
            text: text.into(),
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            text_origin: Vec2::ZERO,
            dirty: true,
        };
        label.update_text_origin();
        label
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, text: impl Into<String>) {
        let new_text = text.into();
        if self.text != new_text {
            self.text = new_text;
            self.update_text_origin();
            self.dirty = true;
        }
    }

    pub fn style(&self) -> &LabelStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut LabelStyle {
        &mut self.style
    }

    fn update_text_origin(&mut self) {
        let padding = self.style.padding;
        let new_origin = Vec2::new(self.bounds.min.x + padding.x, self.bounds.min.y + padding.y);
        if self.text_origin != new_origin {
            self.text_origin = new_origin;
            self.dirty = true;
        }
    }
}

impl Widget for Label {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        let text_size = estimate_text_size(&self.text, self.style.font_size);
        let mut size = Vec2::new(
            text_size.x + self.style.padding.x * 2.0,
            text_size.y + self.style.padding.y * 2.0,
        );
        if let Some(min_size) = self.style.min_size {
            size.x = size.x.max(min_size.x);
            size.y = size.y.max(min_size.y);
        }
        size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = Vec2::new(
            self.preferred_size().x.min(max_size.x),
            self.preferred_size().y.min(max_size.y),
        );
        let new_bounds =
            Rect::from_min_max(origin, Vec2::new(origin.x + size.x, origin.y + size.y));
        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
        }
        self.update_text_origin();
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if let Some(bg) = self.style.background {
            let stroke = self
                .style
                .border_color
                .map(|color| StrokeStyle::new(color, self.style.border_width));
            renderer.draw_rect(self.bounds, Some(bg), stroke);
        } else if let Some(color) = self.style.border_color {
            renderer.draw_rect(
                self.bounds,
                None,
                Some(StrokeStyle::new(color, self.style.border_width)),
            );
        }

        renderer.draw_text(
            self.text_origin,
            &self.text,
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

/// 标签控件的外观配置，包括字体、颜色与边距。
#[derive(Clone, Copy, Debug)]
pub struct LabelStyle {
    pub text_color: Color32,
    pub background: Option<Color32>,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub padding: Vec2,
    pub font_size: f32,
    pub min_size: Option<Vec2>,
}

impl Default for LabelStyle {
    fn default() -> Self {
        Self {
            text_color: Color32::white(),
            background: None,
            border_color: None,
            border_width: 1.0,
            padding: Vec2::new(6.0, 3.0),
            font_size: 15.0,
            min_size: None,
        }
    }
}
