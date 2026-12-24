//! 图片控件和绘制策略，包括拉伸、适配、平铺与九宫格。

use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use crate::image::{ImageHandle, ImageInfo, NineSlice};
use crate::renderer::Renderer;
use crate::style::Theme;

use super::widget::{Widget, WidgetId};

/// 控件用于拉伸图片时的适配方式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFit {
    /// 拉伸铺满整个控件区域，不保持原始比例。
    Stretch,
    /// 在控件区域内保持原始比例，完整显示图片。
    Contain,
    /// 在控件区域内保持原始比例，填满区域但可能裁剪部分内容。
    Cover,
    /// 不缩放图片，使用原始像素尺寸。
    None,
}

/// 图片填充方向。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFillDirection {
    LeftToRight,
    RightToLeft,
    TopToBottom,
    BottomToTop,
}

/// 控制填充类型图片的可见比例。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageFill {
    /// 填充方向。
    pub direction: ImageFillDirection,
    /// 可见比例（0.0~1.0）。
    pub amount: f32,
}

impl Default for ImageFill {
    fn default() -> Self {
        Self {
            direction: ImageFillDirection::LeftToRight,
            amount: 1.0,
        }
    }
}

/// 水平方向上的对齐方式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HorizontalAlignment {
    Left,
    Center,
    Right,
}

/// 垂直方向上的对齐方式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerticalAlignment {
    Top,
    Center,
    Bottom,
}

/// 控件内部图片的对齐策略。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageAlignment {
    pub horizontal: HorizontalAlignment,
    pub vertical: VerticalAlignment,
}

impl ImageAlignment {
    pub const CENTER: Self = Self {
        horizontal: HorizontalAlignment::Center,
        vertical: VerticalAlignment::Center,
    };

    fn factors(self) -> (f32, f32) {
        let h = match self.horizontal {
            HorizontalAlignment::Left => 0.0,
            HorizontalAlignment::Center => 0.5,
            HorizontalAlignment::Right => 1.0,
        };
        let v = match self.vertical {
            VerticalAlignment::Top => 0.0,
            VerticalAlignment::Center => 0.5,
            VerticalAlignment::Bottom => 1.0,
        };
        (h, v)
    }
}

impl Default for ImageAlignment {
    fn default() -> Self {
        Self::CENTER
    }
}

pub type ImageNineSlice = NineSlice;

/// 平铺图片时的参数。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageTiling {
    pub tile_size: Option<Vec2>,
    pub spacing: Vec2,
    pub offset: Vec2,
}

impl Default for ImageTiling {
    fn default() -> Self {
        Self {
            tile_size: None,
            spacing: Vec2::ZERO,
            offset: Vec2::ZERO,
        }
    }
}

/// 图片的绘制方式。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ImageDrawType {
    Simple(ImageFit),
    NineSlice(ImageNineSlice),
    Tiled(ImageTiling),
    Filled(ImageFill),
}

impl Default for ImageDrawType {
    fn default() -> Self {
        ImageDrawType::Simple(ImageFit::Stretch)
    }
}

/// 图片控件的样式配置。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageStyle {
    pub tint: Color32,
    pub background: Option<Color32>,
    pub desired_size: Option<Vec2>,
    pub min_size: Option<Vec2>,
    pub alignment: ImageAlignment,
    pub draw: ImageDrawType,
}

impl Default for ImageStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl ImageStyle {
    /// 从主题解析图片的默认视觉参数，不修改控件状态。
    pub fn from_theme(_theme: &Theme) -> Self {
        Self {
            tint: Color32::white(),
            background: None,
            desired_size: None,
            min_size: None,
            alignment: ImageAlignment::default(),
            draw: ImageDrawType::default(),
        }
    }
}

/// 图片资源引用，封装句柄及基础参数。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageSource {
    pub handle: ImageHandle,
    pub size: Vec2,
    pub flip_x: bool,
    pub flip_y: bool,
}

impl ImageSource {
    /// 用图集句柄和原始逻辑尺寸创建未翻转的图片来源。
    pub fn new(handle: ImageHandle, size: Vec2) -> Self {
        Self {
            handle,
            size,
            flip_x: false,
            flip_y: false,
        }
    }

    /// 切换图片来源的水平翻转标记。
    pub fn flipped_x(mut self) -> Self {
        self.flip_x = !self.flip_x;
        self
    }

    /// 切换图片来源的垂直翻转标记。
    pub fn flipped_y(mut self) -> Self {
        self.flip_y = !self.flip_y;
        self
    }
}

/// 基于共享图集绘制图片的控件。
#[derive(Clone, Debug)]
pub struct Image {
    id: WidgetId,
    source: Option<ImageSource>,
    style: ImageStyle,
    bounds: Rect,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Image {
    /// 单次平铺绘制允许检查的最大候选格子数，包含被边界裁掉的首行／首列。
    /// 非有限、退化、低于坐标精度或超预算的平铺整次不提交图片 quad；背景仍按样式绘制。
    pub const MAX_TILED_QUADS: usize = 16_384;

    /// 创建默认主题样式的图片控件，允许暂时没有来源。
    pub fn new(source: Option<ImageSource>) -> Self {
        Self {
            id: Uuid::new_v4(),
            source,
            style: ImageStyle::from_theme(&Theme::default()),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            theme_managed: true,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    /// 以显式着色、适配与绘制策略创建图片控件。
    pub fn with_style(source: Option<ImageSource>, style: ImageStyle) -> Self {
        let mut image = Self::new(source);
        image.style = style;
        image.theme_managed = false;
        image
    }

    /// 静默替换图片来源，变化时请求布局与绘制。
    pub fn set_source(&mut self, source: Option<ImageSource>) {
        if self.source != source {
            self.source = source;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 返回当前已解析的视觉样式。
    pub fn style(&self) -> &ImageStyle {
        &self.style
    }

    /// 取得完整可变样式并退出主题与声明式样式管理；访问即请求布局与绘制，即使调用方不改值。
    pub fn style_mut(&mut self) -> &mut ImageStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    fn preferred_content_size(&self) -> Vec2 {
        if let Some(size) = self.style.desired_size {
            size
        } else if let Some(source) = self.source {
            source.size
        } else {
            Vec2::ZERO
        }
    }

    fn resolved_alignment(&self) -> (f32, f32) {
        self.style.alignment.factors()
    }

    fn draw_simple(
        &self,
        renderer: &mut Renderer,
        info: &ImageInfo,
        source: ImageSource,
        fit: ImageFit,
    ) {
        let bounds = self.bounds;
        if bounds.max.x <= bounds.min.x || bounds.max.y <= bounds.min.y {
            return;
        }

        let (align_x, align_y) = self.resolved_alignment();
        let base_u_min = info.uv_min.x;
        let base_u_max = info.uv_max.x;
        let base_v_min = info.uv_min.y;
        let base_v_max = info.uv_max.y;

        let mut rect = bounds;
        let mut u_min = base_u_min;
        let mut u_max = base_u_max;
        let mut v_min = base_v_min;
        let mut v_max = base_v_max;

        let image_size = Vec2::new(source.size.x.max(1.0), source.size.y.max(1.0));
        let bounds_size = Vec2::new(bounds.max.x - bounds.min.x, bounds.max.y - bounds.min.y);

        match fit {
            ImageFit::Stretch => {}
            ImageFit::None => {
                let origin = Vec2::new(
                    bounds.min.x + (bounds_size.x - image_size.x).max(0.0) * align_x,
                    bounds.min.y + (bounds_size.y - image_size.y).max(0.0) * align_y,
                );
                rect = Rect::from_min_max(
                    origin,
                    Vec2::new(origin.x + image_size.x, origin.y + image_size.y),
                );
            }
            ImageFit::Contain => {
                let sx = bounds_size.x / image_size.x;
                let sy = bounds_size.y / image_size.y;
                let scale = sx.min(sy);
                let render_size = Vec2::new(image_size.x * scale, image_size.y * scale);
                let origin = Vec2::new(
                    bounds.min.x + (bounds_size.x - render_size.x) * align_x,
                    bounds.min.y + (bounds_size.y - render_size.y) * align_y,
                );
                rect = Rect::from_min_max(
                    origin,
                    Vec2::new(origin.x + render_size.x, origin.y + render_size.y),
                );
            }
            ImageFit::Cover => {
                let sx = bounds_size.x / image_size.x;
                let sy = bounds_size.y / image_size.y;
                let scale = sx.max(sy);
                let scaled = Vec2::new(image_size.x * scale, image_size.y * scale);
                let extra_x = (scaled.x - bounds_size.x).max(0.0);
                let extra_y = (scaled.y - bounds_size.y).max(0.0);
                let offset_x = extra_x * align_x;
                let offset_y = extra_y * align_y;

                let crop_min_x = (offset_x / scaled.x).clamp(0.0, 1.0);
                let crop_min_y = (offset_y / scaled.y).clamp(0.0, 1.0);
                let crop_max_x = ((offset_x + bounds_size.x) / scaled.x).clamp(0.0, 1.0);
                let crop_max_y = ((offset_y + bounds_size.y) / scaled.y).clamp(0.0, 1.0);

                let uv_width = base_u_max - base_u_min;
                let uv_height = base_v_max - base_v_min;

                u_min = base_u_min + uv_width * crop_min_x;
                u_max = base_u_min + uv_width * crop_max_x;
                v_min = base_v_min + uv_height * crop_min_y;
                v_max = base_v_min + uv_height * crop_max_y;
            }
        }

        if source.flip_x {
            std::mem::swap(&mut u_min, &mut u_max);
        }
        if source.flip_y {
            std::mem::swap(&mut v_min, &mut v_max);
        }

        renderer.draw_image_quad(
            rect,
            Vec2::new(u_min, v_min),
            Vec2::new(u_max, v_max),
            self.style.tint,
        );
    }

    fn draw_filled(
        &self,
        renderer: &mut Renderer,
        info: &ImageInfo,
        source: ImageSource,
        fill: ImageFill,
    ) {
        let mut rect = self.bounds;
        let mut u_min = info.uv_min.x;
        let mut u_max = info.uv_max.x;
        let mut v_min = info.uv_min.y;
        let mut v_max = info.uv_max.y;
        let amount = fill.amount.clamp(0.0, 1.0);

        match fill.direction {
            ImageFillDirection::LeftToRight => {
                rect.max.x = rect.min.x + (rect.max.x - rect.min.x) * amount;
                u_max = info.uv_min.x + (info.uv_max.x - info.uv_min.x) * amount;
            }
            ImageFillDirection::RightToLeft => {
                rect.min.x = rect.max.x - (rect.max.x - rect.min.x) * amount;
                u_min = info.uv_max.x - (info.uv_max.x - info.uv_min.x) * amount;
            }
            ImageFillDirection::TopToBottom => {
                rect.max.y = rect.min.y + (rect.max.y - rect.min.y) * amount;
                v_max = info.uv_min.y + (info.uv_max.y - info.uv_min.y) * amount;
            }
            ImageFillDirection::BottomToTop => {
                rect.min.y = rect.max.y - (rect.max.y - rect.min.y) * amount;
                v_min = info.uv_max.y - (info.uv_max.y - info.uv_min.y) * amount;
            }
        }

        if rect.max.x <= rect.min.x || rect.max.y <= rect.min.y {
            return;
        }

        if source.flip_x {
            std::mem::swap(&mut u_min, &mut u_max);
        }
        if source.flip_y {
            std::mem::swap(&mut v_min, &mut v_max);
        }

        renderer.draw_image_quad(
            rect,
            Vec2::new(u_min, v_min),
            Vec2::new(u_max, v_max),
            self.style.tint,
        );
    }

    fn draw_nine_slice(
        &self,
        renderer: &mut Renderer,
        info: &ImageInfo,
        source: ImageSource,
        slice: ImageNineSlice,
    ) {
        renderer.draw_nine_slice(
            self.bounds,
            info,
            slice,
            self.style.tint,
            source.flip_x,
            source.flip_y,
        );
    }

    fn draw_tiled(
        &self,
        renderer: &mut Renderer,
        info: &ImageInfo,
        source: ImageSource,
        tiling: ImageTiling,
    ) {
        let tile_size = tiling.tile_size.unwrap_or(source.size);
        let Some(horizontal) = TiledAxis::new(
            self.bounds.min.x,
            self.bounds.max.x,
            tile_size.x,
            tiling.spacing.x,
            tiling.offset.x,
        ) else {
            return;
        };
        let Some(vertical) = TiledAxis::new(
            self.bounds.min.y,
            self.bounds.max.y,
            tile_size.y,
            tiling.spacing.y,
            tiling.offset.y,
        ) else {
            return;
        };
        if horizontal
            .count
            .checked_mul(vertical.count)
            .is_none_or(|count| count > Self::MAX_TILED_QUADS)
        {
            return;
        }
        // 先验证完整的有界几何，再提交任何图片 quad。后续格子遇到浮点精度退化时，
        // 不能让同一图片留下已经提交的半幅结果。
        let (Some(columns), Some(rows)) = (horizontal.slices(), vertical.slices()) else {
            return;
        };
        let uv_width = info.uv_max.x - info.uv_min.x;
        let uv_height = info.uv_max.y - info.uv_min.y;
        for row in &rows {
            for column in &columns {
                let mut u_min = info.uv_min.x + uv_width * column.uv_min;
                let mut u_max = info.uv_min.x + uv_width * column.uv_max;
                let mut v_min = info.uv_min.y + uv_height * row.uv_min;
                let mut v_max = info.uv_min.y + uv_height * row.uv_max;
                // 先按完整子图反射，再取当前可见 fraction。只交换裁后的端点会让
                // 边缘的半幅 tile 取到错误的半幅内容。
                if source.flip_x {
                    u_min = info.uv_max.x - uv_width * column.uv_min;
                    u_max = info.uv_max.x - uv_width * column.uv_max;
                }
                if source.flip_y {
                    v_min = info.uv_max.y - uv_height * row.uv_min;
                    v_max = info.uv_max.y - uv_height * row.uv_max;
                }
                renderer.draw_image_quad(
                    Rect::from_min_max(
                        Vec2::new(column.min, row.min),
                        Vec2::new(column.max, row.max),
                    ),
                    Vec2::new(u_min, v_min),
                    Vec2::new(u_max, v_max),
                    self.style.tint,
                );
            }
        }
    }
}

/// 平铺只以整数索引推进；f64 计算中间坐标，最终提交前再验证 f32 可表示的正面积。
struct TiledAxis {
    min: f64,
    max: f64,
    start: f64,
    tile: f64,
    step: f64,
    count: usize,
}

struct TiledSlice {
    min: f32,
    max: f32,
    uv_min: f32,
    uv_max: f32,
}

impl TiledAxis {
    fn new(min: f32, max: f32, tile: f32, spacing: f32, offset: f32) -> Option<Self> {
        if ![min, max, tile, spacing, offset]
            .into_iter()
            .all(f32::is_finite)
            || max <= min
            || tile <= 0.0
        {
            return None;
        }
        // 保留原 f32 步距和周期相位语义，包括有重叠的负 spacing。
        let step = tile + spacing;
        if !step.is_finite() || step <= 0.0 {
            return None;
        }
        let phase = offset.rem_euclid(step);
        if !phase.is_finite() {
            return None;
        }
        let start = f64::from(min) - f64::from(phase);
        let count = ((f64::from(max) - start) / f64::from(step)).ceil();
        if !count.is_finite() || count < 1.0 || count > Image::MAX_TILED_QUADS as f64 {
            return None;
        }
        Some(Self {
            min: f64::from(min),
            max: f64::from(max),
            start,
            tile: f64::from(tile),
            step: f64::from(step),
            count: count as usize,
        })
    }

    fn slices(self) -> Option<Vec<TiledSlice>> {
        let mut slices = Vec::with_capacity(self.count);
        for index in 0..self.count {
            let start = self.start + index as f64 * self.step;
            let end = start + self.tile;
            if !start.is_finite() || !end.is_finite() || end <= start {
                return None;
            }
            let min = start.max(self.min);
            let max = end.min(self.max);
            if max <= min {
                continue;
            }
            let (draw_min, draw_max) = (min as f32, max as f32);
            if !draw_min.is_finite() || !draw_max.is_finite() || draw_max <= draw_min {
                return None;
            }
            slices.push(TiledSlice {
                min: draw_min,
                max: draw_max,
                uv_min: ((min - start) / self.tile).clamp(0.0, 1.0) as f32,
                uv_max: ((max - start) / self.tile).clamp(0.0, 1.0) as f32,
            });
        }
        Some(slices)
    }
}

impl Widget for Image {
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
        let mut size = self.preferred_content_size();
        if let Some(min) = self.style.min_size {
            size.x = size.x.max(min.x);
            size.y = size.y.max(min.y);
        }
        size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let preferred = self.preferred_size();
        let size = Vec2::new(preferred.x.min(max_size.x), preferred.y.min(max_size.y));
        let new_bounds =
            Rect::from_min_max(origin, Vec2::new(origin.x + size.x, origin.y + size.y));
        if new_bounds.min != self.bounds.min || new_bounds.max != self.bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if let Some(color) = self.style.background {
            renderer.draw_rect(self.bounds, Some(color), None);
        }

        let Some(source) = self.source else {
            return;
        };
        let Some(info) = renderer.image_info(source.handle) else {
            return;
        };

        match self.style.draw {
            ImageDrawType::Simple(fit) => self.draw_simple(renderer, &info, source, fit),
            ImageDrawType::Filled(fill) => self.draw_filled(renderer, &info, source, fill),
            ImageDrawType::NineSlice(slice) => self.draw_nine_slice(renderer, &info, source, slice),
            ImageDrawType::Tiled(tiling) => self.draw_tiled(renderer, &info, source, tiling),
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
            self.apply_resolved_style(ImageStyle::from_theme(theme));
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

impl crate::widgets::widget::WidgetSurface for Image {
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
}

impl Image {
    fn apply_resolved_style(&mut self, style: ImageStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    /// 接纳已解析的声明式样式并记录其所有权，沿原样式差异检查更新绘制或布局。
    pub(crate) fn set_declarative_style(&mut self, style: ImageStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl ImageStyle {
    /// 只比较影响测量与排列的样式字段，供纯视觉更新保留布局。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.desired_size == other.desired_size
            && self.min_size == other.min_size
            && self.alignment == other.alignment
            && self.draw == other.draw
    }
}

impl Image {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::FontAtlas;
    use crate::image::UiTextureAtlas;

    #[test]
    fn simple_image_renders_quad() {
        let mut atlas = UiTextureAtlas::new(16, 16);
        let pixels = vec![255u8; 4 * 4 * 4];
        let handle = atlas.insert_rgba8(4, 4, &pixels);
        let source = ImageSource::new(handle, Vec2::new(4.0, 4.0));
        let mut image = Image::new(Some(source));
        image.layout(Vec2::ZERO, Vec2::new(32.0, 32.0));

        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, Some(&atlas));
        image.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert_eq!(mesh.indices.len(), 6);
        assert_eq!(mesh.vertices.len(), 4);
        assert!(
            mesh.vertices
                .iter()
                .all(|v| (v.mode - 5.0).abs() < f32::EPSILON)
        );
    }

    #[test]
    fn nine_slice_uses_a_shared_sixteen_vertex_grid() {
        let mut atlas = UiTextureAtlas::new(32, 32);
        let pixels = vec![200u8; 4 * 16 * 16];
        let handle = atlas.insert_rgba8(16, 16, &pixels);
        let source = ImageSource::new(handle, Vec2::new(16.0, 16.0));
        let mut image = Image::new(Some(source));
        let mut style = image.style;
        style.draw = ImageDrawType::NineSlice(ImageNineSlice {
            left: 4.0,
            right: 4.0,
            top: 4.0,
            bottom: 4.0,
            fill_center: true,
        });
        image.style = style;
        image.layout(Vec2::ZERO, Vec2::new(64.0, 64.0));

        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, Some(&atlas));
        image.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert_eq!(mesh.indices.len(), 54);
        assert_eq!(mesh.vertices.len(), 16);
    }

    #[test]
    fn tiled_offset_repeats_with_the_tile_step() {
        let mut atlas = UiTextureAtlas::new(16, 16);
        let pixels = vec![255u8; 4 * 4 * 4];
        let handle = atlas.insert_rgba8(4, 4, &pixels);
        let source = ImageSource::new(handle, Vec2::new(4.0, 4.0));
        let mut image = Image::new(Some(source));
        image.style.draw = ImageDrawType::Tiled(ImageTiling {
            tile_size: Some(Vec2::new(4.0, 4.0)),
            spacing: Vec2::ZERO,
            offset: Vec2::new(-40.0, -40.0),
        });
        image.layout(Vec2::ZERO, Vec2::new(4.0, 4.0));

        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, Some(&atlas));
        image.render(&mut renderer);
        let mesh = renderer.into_mesh();

        assert_eq!(mesh.indices.len(), 6);
        assert_eq!(mesh.vertices.len(), 4);
    }
}
