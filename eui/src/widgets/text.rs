//! 最基础的静态文本控件。

use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::widget::{
    SemanticsRole, Widget, WidgetId, WidgetSemantics, estimate_text_size_with_options,
};
use crate::{
    font::{FontFamilyList, FontRequest, FontRole, TextLayoutOptions},
    renderer::Renderer,
};

/// 最基础的文本控件，仅负责展示一段静态文本
#[derive(Clone, Debug)]
pub struct Text {
    id: WidgetId,
    content: String,
    style: TextStyle,
    bounds: Rect,
    dirty: bool,
}

impl Text {
    pub fn new(content: impl Into<String>, style: TextStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            content: content.into(),
            style,
            bounds: Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0)),
            dirty: true,
        }
    }

    pub fn content(&self) -> &str {
        &self.content
    }

    pub fn set_content(&mut self, content: impl Into<String>) {
        let new_content = content.into();
        if self.content != new_content {
            self.content = new_content;
            self.dirty = true;
        }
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

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Text).with_label(self.content.clone())
    }

    fn preferred_size(&self) -> Vec2 {
        estimate_text_size_with_options(
            &self.content,
            self.style.font_size,
            &FontRequest {
                families: self.style.font_families.clone(),
                ..FontRequest::role(self.style.font_role)
            },
            TextLayoutOptions {
                line_height: self.style.line_height,
                ..TextLayoutOptions::default()
            },
        )
    }

    fn layout(&mut self, origin: Vec2, _max_size: Vec2) {
        let size = self.preferred_size();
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
        let request = FontRequest {
            families: self.style.font_families.clone(),
            ..FontRequest::role(self.style.font_role)
        };
        renderer.draw_text_with_request_and_options(
            self.bounds.min,
            &self.content,
            self.style.color,
            self.style.font_size,
            TextLayoutOptions {
                line_height: self.style.line_height,
                ..TextLayoutOptions::default()
            },
            &request,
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

/// 文本样式：目前仅包含颜色与字号
/// 文本控件的外观配置。
#[derive(Clone, Debug)]
pub struct TextStyle {
    pub color: Color32,
    pub font_size: f32,
    pub line_height: f32,
    pub font_role: FontRole,
    pub font_families: Option<FontFamilyList>,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            color: Color32::white(),
            font_size: 14.0,
            line_height: 1.571_428_5,
            font_role: FontRole::Body,
            font_families: None,
        }
    }
}
