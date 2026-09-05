//! 图标控件：从字体图标或 SVG 资源生成可渲染图形。

use std::sync::Arc;

use math::{Color32, CornerRadii, Rect, SvgIcon, SvgIconOptions, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId};
use crate::font::FontId;
use crate::image::ImageHandle;
use crate::renderer::{Renderer, StrokeStyle};
use crate::style::Theme;

/// 基础图标控件，支持字体符号渲染与背景装饰。
#[derive(Clone, Debug)]
pub struct Icon {
    id: WidgetId,
    symbol: String,
    image: Option<ImageHandle>,
    svg: Option<Arc<SvgIcon>>,
    svg_options: SvgIconOptions,
    svg_uses_style_color: bool,
    content: IconContent,
    style: IconStyle,
    bounds: Rect,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IconContent {
    Glyph,
    Image,
    Svg,
}

impl Icon {
    pub fn new(symbol: impl Into<String>) -> Self {
        let mut icon = Self::with_style(symbol, IconStyle::from_theme(&Theme::default()));
        icon.theme_managed = true;
        icon
    }

    pub fn with_style(symbol: impl Into<String>, style: IconStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            symbol: symbol.into(),
            image: None,
            svg: None,
            svg_options: SvgIconOptions::default(),
            svg_uses_style_color: false,
            content: IconContent::Glyph,
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            theme_managed: false,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn from_image(handle: ImageHandle) -> Self {
        let mut icon = Self::image_with_style(handle, IconStyle::from_theme(&Theme::default()));
        icon.theme_managed = true;
        icon
    }

    pub fn image_with_style(handle: ImageHandle, style: IconStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            symbol: String::new(),
            image: Some(handle),
            svg: None,
            svg_options: SvgIconOptions::default(),
            svg_uses_style_color: false,
            content: IconContent::Image,
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            theme_managed: false,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn from_svg(icon: Arc<SvgIcon>) -> Self {
        let mut widget = Self::svg_with_style(icon, IconStyle::from_theme(&Theme::default()));
        widget.theme_managed = true;
        widget
    }

    pub fn svg_with_style(icon: Arc<SvgIcon>, style: IconStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            symbol: String::new(),
            image: None,
            svg: Some(icon),
            svg_options: SvgIconOptions::default(),
            svg_uses_style_color: false,
            content: IconContent::Svg,
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            theme_managed: false,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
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
            self.layout_dirty = true;
        }
        if !self.symbol.is_empty() {
            self.content = IconContent::Glyph;
            self.image = None;
            self.svg = None;
        }
    }

    pub fn image(&self) -> Option<ImageHandle> {
        self.image
    }

    pub fn set_image(&mut self, handle: Option<ImageHandle>) {
        if self.image != handle {
            self.image = handle;
            self.dirty = true;
            self.layout_dirty = true;
        }
        self.content = if handle.is_some() {
            IconContent::Image
        } else {
            IconContent::Glyph
        };
        if self.content == IconContent::Image {
            self.svg = None;
            if !self.symbol.is_empty() {
                self.symbol.clear();
            }
        }
    }

    pub fn svg_icon(&self) -> Option<&Arc<SvgIcon>> {
        self.svg.as_ref()
    }

    pub fn set_svg_icon(&mut self, icon: Option<Arc<SvgIcon>>) {
        match icon {
            Some(svg) => {
                self.svg = Some(svg);
                self.image = None;
                if !self.symbol.is_empty() {
                    self.symbol.clear();
                }
                self.content = IconContent::Svg;
            }
            None => {
                self.svg = None;
                self.content = if self.image.is_some() {
                    IconContent::Image
                } else {
                    IconContent::Glyph
                };
            }
        }
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub(crate) fn use_style_color_for_svg(&mut self) {
        self.svg_uses_style_color = true;
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn svg_options(&self) -> SvgIconOptions {
        self.svg_options
    }

    pub fn set_svg_options(&mut self, options: SvgIconOptions) {
        self.svg_options = options;
        self.svg_uses_style_color = false;
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn style(&self) -> &IconStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut IconStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }
}

impl Widget for Icon {
    fn invalidation(&self) -> crate::WidgetInvalidation {
        if self.layout_dirty {
            crate::WidgetInvalidation::Layout
        } else if self.dirty {
            crate::WidgetInvalidation::Paint
        } else {
            crate::WidgetInvalidation::Clean
        }
    }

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
            self.layout_dirty = true;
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
                renderer
                    .draw_text_layout(&layout, self.style.color)
                    .expect("layout created by this renderer");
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
            IconContent::Svg => {
                let Some(svg) = self.svg.as_ref() else {
                    return;
                };
                let mut options = self.svg_options;
                if self.svg_uses_style_color {
                    if options.stroke_color.is_some() {
                        options.stroke_color = Some(self.style.color);
                    } else {
                        options.fill = Some(self.style.color);
                    }
                } else if options.fill.is_none() && options.stroke_color.is_none() {
                    options.fill = Some(self.style.color);
                }
                let _ = renderer.draw_svg_icon(svg, self.bounds, options);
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
        self.layout_dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_resolved_style(IconStyle::from_theme(theme));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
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
        Self::from_theme(&Theme::default())
    }
}

impl IconStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            size: 32.0,
            font_size: 22.0,
            color: theme.palette.text,
            font: FontId::default(),
            background_color: Some(theme.palette.surface),
            border_color: Some(theme.palette.border),
            border_width: 1.0,
            corner_radii: CornerRadii::same(theme.metrics.corner_radius),
            image_tint: Color32::white(),
            stretch_image: false,
        }
    }
}

impl Icon {
    fn apply_resolved_style(&mut self, style: IconStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    pub(crate) fn set_declarative_style(&mut self, style: IconStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl IconStyle {
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.size == other.size
            && self.font_size == other.font_size
            && self.font == other.font
            && self.border_width == other.border_width
            && self.corner_radii == other.corner_radii
            && self.stretch_image == other.stretch_image
    }
}

impl Icon {
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}
