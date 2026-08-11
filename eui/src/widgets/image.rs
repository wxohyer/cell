//! 图片控件和绘制策略，包括拉伸、适配、平铺与九宫格。

use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use crate::image::{ImageHandle, ImageInfo};
use crate::renderer::Renderer;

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

/// 九宫格图片的边框厚度。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageNineSlice {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
    pub fill_center: bool,
}

impl ImageNineSlice {
    pub fn new(left: f32, right: f32, top: f32, bottom: f32) -> Self {
        Self {
            left,
            right,
            top,
            bottom,
            fill_center: true,
        }
    }
}

impl Default for ImageNineSlice {
    fn default() -> Self {
        Self {
            left: 0.0,
            right: 0.0,
            top: 0.0,
            bottom: 0.0,
            fill_center: true,
        }
    }
}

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
#[derive(Clone, Copy, Debug)]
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
    pub fn new(handle: ImageHandle, size: Vec2) -> Self {
        Self {
            handle,
            size,
            flip_x: false,
            flip_y: false,
        }
    }

    pub fn flipped_x(mut self) -> Self {
        self.flip_x = !self.flip_x;
        self
    }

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
    dirty: bool,
}

impl Image {
    pub fn new(source: Option<ImageSource>) -> Self {
        Self {
            id: Uuid::new_v4(),
            source,
            style: ImageStyle::default(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
        }
    }

    pub fn with_style(source: Option<ImageSource>, style: ImageStyle) -> Self {
        Self {
            style,
            ..Self::new(source)
        }
    }

    pub fn set_source(&mut self, source: Option<ImageSource>) {
        if self.source != source {
            self.source = source;
            self.dirty = true;
        }
    }

    pub fn style(&self) -> &ImageStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut ImageStyle {
        self.dirty = true;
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
        let bounds = self.bounds;
        let size = Vec2::new(bounds.max.x - bounds.min.x, bounds.max.y - bounds.min.y);
        if size.x <= 0.0 || size.y <= 0.0 {
            return;
        }

        let mut left = slice.left.max(0.0);
        let mut right = slice.right.max(0.0);
        let mut top = slice.top.max(0.0);
        let mut bottom = slice.bottom.max(0.0);
        let horizontal = (left + right).max(1.0);
        let vertical = (top + bottom).max(1.0);

        if size.x < horizontal {
            let scale = size.x / horizontal;
            left *= scale;
            right *= scale;
        }
        if size.y < vertical {
            let scale = size.y / vertical;
            top *= scale;
            bottom *= scale;
        }

        let base_u = [info.uv_min.x, info.uv_max.x];
        let base_v = [info.uv_min.y, info.uv_max.y];
        let uv_width = base_u[1] - base_u[0];
        let uv_height = base_v[1] - base_v[0];

        let image_width = info.size.x.max(1.0);
        let image_height = info.size.y.max(1.0);

        let uv_left = uv_width * (slice.left / image_width);
        let uv_right = uv_width * (slice.right / image_width);
        let uv_top = uv_height * (slice.top / image_height);
        let uv_bottom = uv_height * (slice.bottom / image_height);

        let mut cols = [
            bounds.min.x,
            bounds.min.x + left,
            bounds.max.x - right,
            bounds.max.x,
        ];
        let mut rows = [
            bounds.min.y,
            bounds.min.y + top,
            bounds.max.y - bottom,
            bounds.max.y,
        ];

        let mut u = [
            base_u[0],
            base_u[0] + uv_left,
            base_u[1] - uv_right,
            base_u[1],
        ];
        let mut v = [
            base_v[0],
            base_v[0] + uv_top,
            base_v[1] - uv_bottom,
            base_v[1],
        ];

        if source.flip_x {
            u.reverse();
            cols.reverse();
        }
        if source.flip_y {
            v.reverse();
            rows.reverse();
        }

        for row in 0..3 {
            for col in 0..3 {
                if row == 1 && col == 1 && !slice.fill_center {
                    continue;
                }
                let rect = Rect::from_min_max(
                    Vec2::new(cols[col], rows[row]),
                    Vec2::new(cols[col + 1], rows[row + 1]),
                );
                if rect.max.x <= rect.min.x || rect.max.y <= rect.min.y {
                    continue;
                }
                let uv_min = Vec2::new(u[col], v[row]);
                let uv_max = Vec2::new(u[col + 1], v[row + 1]);
                renderer.draw_image_quad(rect, uv_min, uv_max, self.style.tint);
            }
        }
    }

    fn draw_tiled(
        &self,
        renderer: &mut Renderer,
        info: &ImageInfo,
        source: ImageSource,
        tiling: ImageTiling,
    ) {
        let bounds = self.bounds;
        let bounds_width = bounds.max.x - bounds.min.x;
        let bounds_height = bounds.max.y - bounds.min.y;
        if bounds_width <= 0.0 || bounds_height <= 0.0 {
            return;
        }

        let tile_size = tiling.tile_size.unwrap_or_else(|| source.size);
        if tile_size.x <= 0.0 || tile_size.y <= 0.0 {
            return;
        }
        let step_x = tile_size.x + tiling.spacing.x;
        let step_y = tile_size.y + tiling.spacing.y;
        if step_x <= 0.0 || step_y <= 0.0 {
            return;
        }

        let start_x = bounds.min.x - tiling.offset.x.rem_euclid(step_x);
        let start_y = bounds.min.y - tiling.offset.y.rem_euclid(step_y);

        let base_u_min = info.uv_min.x;
        let base_u_max = info.uv_max.x;
        let base_v_min = info.uv_min.y;
        let base_v_max = info.uv_max.y;
        let uv_width = base_u_max - base_u_min;
        let uv_height = base_v_max - base_v_min;

        let mut y = start_y;
        while y < bounds.max.y {
            let tile_bottom = y;
            let tile_top = y + tile_size.y;
            let draw_min_y = tile_bottom.max(bounds.min.y);
            let draw_max_y = tile_top.min(bounds.max.y);
            if draw_max_y <= draw_min_y {
                y += step_y;
                continue;
            }
            let v_start = ((draw_min_y - tile_bottom) / tile_size.y).clamp(0.0, 1.0);
            let v_end = ((draw_max_y - tile_bottom) / tile_size.y).clamp(0.0, 1.0);

            let mut x = start_x;
            while x < bounds.max.x {
                let tile_left = x;
                let tile_right = x + tile_size.x;
                let draw_min_x = tile_left.max(bounds.min.x);
                let draw_max_x = tile_right.min(bounds.max.x);
                if draw_max_x <= draw_min_x {
                    x += step_x;
                    continue;
                }
                let u_start = ((draw_min_x - tile_left) / tile_size.x).clamp(0.0, 1.0);
                let u_end = ((draw_max_x - tile_left) / tile_size.x).clamp(0.0, 1.0);

                let mut u_min = base_u_min + uv_width * u_start;
                let mut u_max = base_u_min + uv_width * u_end;
                let mut v_min = base_v_min + uv_height * v_start;
                let mut v_max = base_v_min + uv_height * v_end;

                if source.flip_x {
                    std::mem::swap(&mut u_min, &mut u_max);
                }
                if source.flip_y {
                    std::mem::swap(&mut v_min, &mut v_max);
                }

                let rect = Rect::from_min_max(
                    Vec2::new(draw_min_x, draw_min_y),
                    Vec2::new(draw_max_x, draw_max_y),
                );
                renderer.draw_image_quad(
                    rect,
                    Vec2::new(u_min, v_min),
                    Vec2::new(u_max, v_max),
                    self.style.tint,
                );

                x += step_x;
            }

            y += step_y;
        }
    }
}

impl Widget for Image {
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

    fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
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
    fn nine_slice_generates_multiple_quads() {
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
        assert_eq!(mesh.vertices.len(), 36);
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
