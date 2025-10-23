use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId, estimate_text_size};
use crate::renderer::{Renderer, StrokeStyle};

/// 基础图标控件，支持字体符号渲染与背景装饰。
#[derive(Clone, Debug)]
pub struct Icon {
    id: WidgetId,
    symbol: String,
    style: IconStyle,
    bounds: Rect,
    glyph_origin: Vec2,
    dirty: bool,
}

impl Icon {
    pub fn new(symbol: impl Into<String>) -> Self {
        Self::with_style(symbol, IconStyle::default())
    }

    pub fn with_style(symbol: impl Into<String>, style: IconStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            symbol: symbol.into(),
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            glyph_origin: Vec2::ZERO,
            dirty: true,
        }
    }

    pub fn id(&self) -> WidgetId {
        self.id
    }

    pub fn symbol(&self) -> &str {
        &self.symbol
    }

    pub fn set_symbol(&mut self, symbol: impl Into<String>) {
        let symbol = symbol.into();
        if self.symbol != symbol {
            self.symbol = symbol;
            self.dirty = true;
        }
    }

    pub fn style(&self) -> &IconStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut IconStyle {
        self.dirty = true;
        &mut self.style
    }

    fn update_glyph_origin(&mut self) {
        let text_size = estimate_text_size(&self.symbol, self.style.font_size);
        let center = Vec2::new(
            (self.bounds.min.x + self.bounds.max.x) * 0.5,
            (self.bounds.min.y + self.bounds.max.y) * 0.5,
        );
        let origin = Vec2::new(center.x - text_size.x * 0.5, center.y - text_size.y * 0.5);
        if (self.glyph_origin - origin).length_squared() > f32::EPSILON {
            self.glyph_origin = origin;
            self.dirty = true;
        }
    }
}

impl Widget for Icon {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::splat(self.style.size)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = Vec2::splat(self.style.size.min(max_size.x.min(max_size.y)));
        let new_bounds = Rect::from_min_max(origin, origin + size);
        if self.bounds != new_bounds {
            self.bounds = new_bounds;
            self.dirty = true;
        }
        self.update_glyph_origin();
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if let Some(color) = self.style.background_color {
            renderer.draw_rounded_rect(
                self.bounds,
                self.style.corner_radii,
                Some(color),
                self.style
                    .border_color
                    .map(|c| StrokeStyle::new(c, self.style.border_width)),
            );
        } else if let Some(border) = self.style.border_color {
            renderer.draw_rounded_rect(
                self.bounds,
                self.style.corner_radii,
                None,
                Some(StrokeStyle::new(border, self.style.border_width)),
            );
        }
        renderer.draw_text(
            self.glyph_origin,
            &self.symbol,
            self.style.color,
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
pub struct IconStyle {
    pub size: f32,
    pub font_size: f32,
    pub color: Color32,
    pub background_color: Option<Color32>,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
}

impl Default for IconStyle {
    fn default() -> Self {
        Self {
            size: 32.0,
            font_size: 22.0,
            color: Color32::from_rgb(220, 224, 235),
            background_color: Some(Color32::from_rgb(36, 38, 46)),
            border_color: Some(Color32::from_rgba_unmultiplied(255, 255, 255, 25)),
            border_width: 1.0,
            corner_radii: CornerRadii::same(6.0),
        }
    }
}
