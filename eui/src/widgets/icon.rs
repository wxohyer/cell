use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId};
use crate::font::FontId;
use crate::image::ImageHandle;
use crate::renderer::{Renderer, StrokeStyle};

/// 基础图标控件，支持字体符号渲染与背景装饰。
#[derive(Clone, Debug)]
pub struct Icon {
    id: WidgetId,
    symbol: String,
    image: Option<ImageHandle>,
    content: IconContent,
    style: IconStyle,
    bounds: Rect,
    dirty: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IconContent {
    Glyph,
    Image,
}

impl Icon {
    pub fn new(symbol: impl Into<String>) -> Self {
        Self::with_style(symbol, IconStyle::default())
    }

    pub fn with_style(symbol: impl Into<String>, style: IconStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            symbol: symbol.into(),
            image: None,
            content: IconContent::Glyph,
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
        }
    }

    pub fn from_image(handle: ImageHandle) -> Self {
        Self::image_with_style(handle, IconStyle::default())
    }

    pub fn image_with_style(handle: ImageHandle, style: IconStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            symbol: String::new(),
            image: Some(handle),
            content: IconContent::Image,
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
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
        if !self.symbol.is_empty() {
            self.content = IconContent::Glyph;
        }
    }

    pub fn image(&self) -> Option<ImageHandle> {
        self.image
    }

    pub fn set_image(&mut self, handle: Option<ImageHandle>) {
        if self.image != handle {
            self.image = handle;
            self.dirty = true;
        }
        self.content = if handle.is_some() {
            IconContent::Image
        } else {
            IconContent::Glyph
        };
    }

    pub fn style(&self) -> &IconStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut IconStyle {
        self.dirty = true;
        &mut self.style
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

        match self.content {
            IconContent::Glyph => {
                if self.symbol.is_empty() {
                    return;
                }
                let mut layout = renderer.layout_text_with_font(
                    &self.symbol,
                    self.style.font_size,
                    Vec2::ZERO,
                    None,
                    self.style.font,
                );
                let bounds_size = Vec2::new(self.bounds.width(), self.bounds.height());
                let text_size = layout.bounds.size();
                let offset = Vec2::new(
                    self.bounds.min.x + (bounds_size.x - text_size.x) * 0.5 - layout.bounds.min.x,
                    self.bounds.min.y + (bounds_size.y - text_size.y) * 0.5 - layout.bounds.min.y,
                );
                for glyph in &mut layout.glyphs {
                    glyph.rect =
                        Rect::from_min_max(glyph.rect.min + offset, glyph.rect.max + offset);
                }
                layout.bounds =
                    Rect::from_min_max(layout.bounds.min + offset, layout.bounds.max + offset);
                renderer.draw_text_layout(&layout, self.style.color);
            }
            IconContent::Image => {
                let Some(handle) = self.image else {
                    return;
                };
                let Some(info) = renderer.image_info(handle) else {
                    return;
                };

                let available = Vec2::new(self.bounds.width(), self.bounds.height());
                if available.x <= 0.0 || available.y <= 0.0 {
                    return;
                }

                let draw_size = if self.style.stretch_image {
                    available
                } else {
                    if info.size.x <= 0.0 || info.size.y <= 0.0 {
                        return;
                    }
                    let scale = (available.x / info.size.x).min(available.y / info.size.y);
                    Vec2::new(info.size.x * scale, info.size.y * scale)
                };

                let min = Vec2::new(
                    self.bounds.min.x + (available.x - draw_size.x) * 0.5,
                    self.bounds.min.y + (available.y - draw_size.y) * 0.5,
                );
                let rect = Rect::from_min_max(min, min + draw_size);
                renderer.draw_image_quad(rect, info.uv_min, info.uv_max, self.style.image_tint);
            }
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
pub struct IconStyle {
    pub size: f32,
    pub font_size: f32,
    pub color: Color32,
    pub font: FontId,
    pub background_color: Option<Color32>,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
    pub image_tint: Color32,
    pub stretch_image: bool,
}

impl Default for IconStyle {
    fn default() -> Self {
        Self {
            size: 32.0,
            font_size: 22.0,
            color: Color32::from_rgb(220, 224, 235),
            font: FontId::default(),
            background_color: Some(Color32::from_rgb(36, 38, 46)),
            border_color: Some(Color32::from_rgba_unmultiplied(255, 255, 255, 25)),
            border_width: 1.0,
            corner_radii: CornerRadii::same(6.0),
            image_tint: Color32::white(),
            stretch_image: false,
        }
    }
}
