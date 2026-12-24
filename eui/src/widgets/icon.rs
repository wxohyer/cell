//! 图标控件：从字体图标或 SVG 资源生成可渲染图形。

use std::sync::Arc;

use cell_graphics::{SvgIcon, SvgIconOptions};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId};
use crate::font::FontId;
use crate::image::ImageHandle;
use crate::renderer::{Renderer, StrokeStyle};
use crate::style::Theme;

/// 持有图标来源与局部外观，绘制字体符号、图片、SVG 或场景注册图标。
#[derive(Clone, Debug)]
pub struct Icon {
    id: WidgetId,
    content: IconContent,
    svg_options: SvgIconOptions,
    svg_uses_style_color: bool,
    style: IconStyle,
    bounds: Rect,
    theme_style: Option<fn(&crate::Theme, &mut IconStyle)>,
    theme_managed: bool,
    declarative_managed: bool,
    resource_style: bool,
    explicit_size: Option<f32>,
    dirty: bool,
    layout_dirty: bool,
}

/// 区分空图标、字体符号、图集图片、SVG 数据与场景注册表引用。
#[derive(Clone, Debug)]
enum IconContent {
    Empty,
    Glyph(String),
    Image(ImageHandle),
    Svg(Arc<SvgIcon>),
    Ref(crate::IconRef),
}

impl Icon {
    /// 按默认主题创建字体符号图标。
    pub fn new(symbol: impl Into<String>) -> Self {
        let mut icon = Self::with_style(symbol, IconStyle::from_theme(&Theme::default()));
        icon.theme_managed = true;
        icon
    }
    /// 以显式图标样式创建字体符号，不自动跟随主题。
    pub fn with_style(symbol: impl Into<String>, style: IconStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            content: IconContent::Glyph(symbol.into()),
            svg_options: SvgIconOptions::default(),
            svg_uses_style_color: false,
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            theme_managed: false,
            theme_style: None,
            declarative_managed: false,
            resource_style: false,
            explicit_size: None,
            dirty: true,
            layout_dirty: true,
        }
    }
    /// 用图集句柄创建默认主题图标。
    pub fn from_image(handle: ImageHandle) -> Self {
        let mut icon = Self::image_with_style(handle, IconStyle::from_theme(&Theme::default()));
        icon.theme_managed = true;
        icon
    }
    /// 用图集句柄及显式样式创建图标。
    pub fn image_with_style(handle: ImageHandle, style: IconStyle) -> Self {
        let mut icon = Self::with_style("", style);
        icon.content = IconContent::Image(handle);
        icon
    }
    /// 以共享 SVG 数据创建默认主题图标。
    pub fn from_svg(svg: Arc<SvgIcon>) -> Self {
        let mut icon = Self::svg_with_style(svg, IconStyle::from_theme(&Theme::default()));
        icon.theme_managed = true;
        icon
    }
    /// 以共享 SVG 数据和显式样式创建图标。
    pub fn svg_with_style(svg: Arc<SvgIcon>, style: IconStyle) -> Self {
        let mut icon = Self::with_style("", style);
        icon.content = IconContent::Svg(svg);
        icon
    }
    /// 创建使用场景注册表引用的资源图标，采用紧凑资源样式。
    pub fn from_ref(reference: crate::IconRef) -> Self {
        let mut icon = Self::empty_resource();
        icon.content = IconContent::Ref(reference);
        icon
    }
    /// 创建尚无来源的资源图标，预留后续注册表引用入口。
    pub fn empty_resource() -> Self {
        let mut icon = Self::new("");
        icon.content = IconContent::Empty;
        icon.resource_style = true;
        icon.style = icon.resolved_theme_style(&Theme::default());
        icon
    }
    /// 解析图标主题基线，叠加资源图标约定及显式尺寸。
    pub(crate) fn resolved_theme_style(&self, theme: &Theme) -> IconStyle {
        let mut style = IconStyle::from_theme(theme);
        if self.resource_style {
            style.size = 16.0;
            style.background_color = None;
            style.border_color = None;
        }
        if let Some(size) = self.explicit_size {
            style.size = size;
        }
        style
    }
    pub fn icon_ref(&self) -> Option<&crate::IconRef> {
        if let IconContent::Ref(r) = &self.content {
            Some(r)
        } else {
            None
        }
    }
    /// 静默替换注册表引用；None 清空当前来源，变化时仅请求绘制。
    pub fn set_ref(&mut self, reference: Option<crate::IconRef>) {
        if self.icon_ref() == reference.as_ref()
            && (reference.is_some() || matches!(self.content, IconContent::Empty))
        {
            return;
        }
        self.content = reference
            .map(IconContent::Ref)
            .unwrap_or(IconContent::Empty);
        self.dirty = true;
    }
    /// 记录显式图标规格并更新逻辑尺寸，随后请求布局。
    pub fn size(mut self, size: crate::IconSize) -> Self {
        self.set_icon_size(size);
        self
    }
    /// 运行时设置显式图标逻辑边长（像素），变化时请求重新布局与绘制。
    pub fn set_size(&mut self, size: f32) {
        if !size.is_finite() || size <= 0.0 {
            return;
        }
        self.explicit_size = Some(size);
        if (self.style.size - size).abs() > f32::EPSILON {
            self.style.size = size;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }
    /// 运行时按语义规格设置图标尺寸。
    pub fn set_icon_size(&mut self, size: crate::IconSize) {
        self.set_size(size.pixels() as f32);
    }
    /// 返回当前生效的图标逻辑尺寸（像素）。
    pub fn current_size(&self) -> f32 {
        self.style.size
    }
    /// 返回控件的稳定运行身份。
    pub fn id(&self) -> WidgetId {
        self.id
    }
    pub fn symbol(&self) -> &str {
        if let IconContent::Glyph(s) = &self.content {
            s
        } else {
            ""
        }
    }
    /// 替换为字体符号来源，变化时请求布局与绘制。
    pub fn set_symbol(&mut self, symbol: impl Into<String>) {
        let symbol = symbol.into();
        if matches!(&self.content,IconContent::Glyph(s) if s==&symbol) {
            return;
        }
        self.content = IconContent::Glyph(symbol);
        self.dirty = true;
        self.layout_dirty = true;
    }
    pub fn image(&self) -> Option<ImageHandle> {
        if let IconContent::Image(i) = self.content {
            Some(i)
        } else {
            None
        }
    }
    /// 替换为图集图片来源；None 清空图标，变化时重新布局。
    pub fn set_image(&mut self, handle: Option<ImageHandle>) {
        if self.image() == handle
            && (handle.is_some() || matches!(self.content, IconContent::Empty))
        {
            return;
        }
        self.content = handle.map(IconContent::Image).unwrap_or(IconContent::Empty);
        self.dirty = true;
        self.layout_dirty = true;
    }
    pub fn svg_icon(&self) -> Option<&Arc<SvgIcon>> {
        if let IconContent::Svg(s) = &self.content {
            Some(s)
        } else {
            None
        }
    }
    /// 替换为 SVG 来源或清空，并请求布局与绘制。
    pub fn set_svg_icon(&mut self, icon: Option<Arc<SvgIcon>>) {
        self.content = icon.map(IconContent::Svg).unwrap_or(IconContent::Empty);
        self.dirty = true;
        self.layout_dirty = true;
    }
    pub(crate) fn use_style_color_for_svg(&mut self) {
        self.svg_uses_style_color = true;
        self.dirty = true;
    }
    pub fn svg_options(&self) -> SvgIconOptions {
        self.svg_options
    }
    /// 设置 SVG 绘制参数并退出样式前景色着色，仅请求绘制。
    pub fn set_svg_options(&mut self, options: SvgIconOptions) {
        self.svg_options = options;
        self.svg_uses_style_color = false;
        self.dirty = true;
    }
    /// 返回当前已解析的视觉样式。
    pub fn style(&self) -> &IconStyle {
        &self.style
    }
    theme_style_setter!(IconStyle);

    /// 取得完整可变样式并退出主题与声明式样式管理；访问即请求布局与绘制，即使调用方不改值。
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

        match &self.content {
            IconContent::Empty => {}
            IconContent::Ref(icon) => renderer.draw_icon(icon, self.bounds, self.style.color),
            IconContent::Glyph(symbol) => {
                if symbol.is_empty() {
                    return;
                }
                let mut layout = renderer.layout_text_with_font(
                    symbol,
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
            IconContent::Image(handle) => {
                let Some(info) = renderer.image_info(*handle) else {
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
            IconContent::Svg(svg) => {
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

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            let mut style = self.resolved_theme_style(theme);
            if let Some(customize) = self.theme_style {
                customize(theme, &mut style);
            }
            self.apply_resolved_style(style);
        }
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: crate::layout::LayoutSupport::Slot,
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::WidgetSurface for Icon {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
            self.layout_dirty = false;
        }
    }

    fn collect_icon_requests(&self, collector: &mut crate::IconRequestCollector) {
        if let Some(icon) = self.icon_ref() {
            collector.request(icon, self.bounds);
        }
    }
}

/// 配置图标尺寸、前景色及可选背景装饰。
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
    /// 从主题解析图标的默认视觉参数，不修改控件状态。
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
    /// 接纳已解析的声明式样式并记录其所有权，沿原样式差异检查更新绘制或布局。
    pub(crate) fn set_declarative_style(&mut self, style: IconStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl IconStyle {
    /// 只比较影响测量与排列的样式字段，供纯视觉更新保留布局。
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
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}
