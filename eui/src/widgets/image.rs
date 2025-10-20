use std::sync::Arc;

use math::{Color32, Rect, UiImageData, Vec2};
use uuid::Uuid;

use crate::renderer::Renderer;

use super::widget::{Widget, WidgetId};

/// 表示一张纹理及其采样区域。
#[derive(Clone, Debug)]
pub struct ImageBrush {
    image: Arc<UiImageData>,
    uv_min: Vec2,
    uv_max: Vec2,
}

impl ImageBrush {
    /// 使用整张纹理创建画刷。
    pub fn new(image: Arc<UiImageData>) -> Self {
        Self {
            image,
            uv_min: Vec2::ZERO,
            uv_max: Vec2::new(1.0, 1.0),
        }
    }

    /// 使用指定 UV 范围创建画刷。
    pub fn with_uv(image: Arc<UiImageData>, uv_min: Vec2, uv_max: Vec2) -> Self {
        let (min, max) = normalize_uv(uv_min, uv_max);
        Self {
            image,
            uv_min: min,
            uv_max: max,
        }
    }

    /// 根据像素坐标的矩形区域创建画刷，坐标以左下角为原点。
    pub fn with_pixel_rect(image: Arc<UiImageData>, rect: Rect) -> Self {
        let inv_size = Vec2::new(
            if image.width() == 0 { 0.0 } else { 1.0 / image.width() as f32 },
            if image.height() == 0 { 0.0 } else { 1.0 / image.height() as f32 },
        );
        let uv_min = Vec2::new(rect.min.x * inv_size.x, rect.min.y * inv_size.y);
        let uv_max = Vec2::new(rect.max.x * inv_size.x, rect.max.y * inv_size.y);
        Self::with_uv(image, uv_min, uv_max)
    }

    /// 返回画刷对应的纹理。
    pub fn image(&self) -> Arc<UiImageData> {
        self.image.clone()
    }

    /// 设置新的纹理。
    pub fn set_image(&mut self, image: Arc<UiImageData>) {
        self.image = image;
    }

    /// 返回 UV 左下角坐标。
    pub fn uv_min(&self) -> Vec2 {
        self.uv_min
    }

    /// 返回 UV 右上角坐标。
    pub fn uv_max(&self) -> Vec2 {
        self.uv_max
    }

    /// 更新 UV 采样区域。
    pub fn set_uv_rect(&mut self, uv_min: Vec2, uv_max: Vec2) {
        let (min, max) = normalize_uv(uv_min, uv_max);
        self.uv_min = min;
        self.uv_max = max;
    }

    /// 使用像素坐标更新采样区域，坐标以左下角为原点。
    pub fn set_pixel_rect(&mut self, rect: Rect) {
        let inv_size = Vec2::new(
            if self.image.width() == 0 {
                0.0
            } else {
                1.0 / self.image.width() as f32
            },
            if self.image.height() == 0 {
                0.0
            } else {
                1.0 / self.image.height() as f32
            },
        );
        let (min, max) = normalize_uv(
            Vec2::new(rect.min.x * inv_size.x, rect.min.y * inv_size.y),
            Vec2::new(rect.max.x * inv_size.x, rect.max.y * inv_size.y),
        );
        self.uv_min = min;
        self.uv_max = max;
    }

    /// 获取当前采样区域的像素尺寸。
    pub fn size(&self) -> Vec2 {
        let scale = Vec2::new(
            (self.uv_max.x - self.uv_min.x).clamp(0.0, 1.0),
            (self.uv_max.y - self.uv_min.y).clamp(0.0, 1.0),
        );
        Vec2::new(
            self.image.width() as f32 * scale.x,
            self.image.height() as f32 * scale.y,
        )
    }
}

/// 控制 Image 控件的外观属性。
#[derive(Clone, Copy, Debug)]
pub struct ImageStyle {
    /// 整体的颜色与透明度乘子。
    pub tint: Color32,
    /// 期望的尺寸；未设置时使用图像原始大小。
    pub desired_size: Option<Vec2>,
}

impl Default for ImageStyle {
    fn default() -> Self {
        Self {
            tint: Color32::white(),
            desired_size: None,
        }
    }
}

/// 显示一张静态图片的基础控件，参考 UMG `UIImage`。
pub struct Image {
    id: WidgetId,
    brush: ImageBrush,
    style: ImageStyle,
    bounds: Rect,
    dirty: bool,
}

impl Image {
    /// 使用默认样式创建图片控件。
    pub fn new(brush: ImageBrush) -> Self {
        Self::with_style(brush, ImageStyle::default())
    }

    /// 使用指定样式创建图片控件。
    pub fn with_style(brush: ImageBrush, style: ImageStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            brush,
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
        }
    }

    /// 当前使用的画刷。
    pub fn brush(&self) -> &ImageBrush {
        &self.brush
    }

    /// 更新画刷并标记脏。
    pub fn set_brush(&mut self, brush: ImageBrush) {
        self.brush = brush;
        self.dirty = true;
    }

    /// 返回样式。
    pub fn style(&self) -> &ImageStyle {
        &self.style
    }

    /// 可变访问样式，并标记控件需重新绘制。
    pub fn style_mut(&mut self) -> &mut ImageStyle {
        self.dirty = true;
        &mut self.style
    }

    /// 设置期望尺寸。
    pub fn set_desired_size(&mut self, size: Option<Vec2>) {
        if self.style.desired_size != size {
            self.style.desired_size = size;
            self.dirty = true;
        }
    }

    /// 设置颜色乘子。
    pub fn set_tint(&mut self, tint: Color32) {
        if self.style.tint != tint {
            self.style.tint = tint;
            self.dirty = true;
        }
    }

    fn preferred_dimensions(&self) -> Vec2 {
        if let Some(size) = self.style.desired_size {
            return Vec2::new(size.x.max(0.0), size.y.max(0.0));
        }
        self.brush.size()
    }
}

impl Widget for Image {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.preferred_dimensions()
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let mut size = self.preferred_dimensions();
        size.x = size.x.min(max_size.x.max(0.0));
        size.y = size.y.min(max_size.y.max(0.0));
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
        let size = Vec2::new(
            self.bounds.max.x - self.bounds.min.x,
            self.bounds.max.y - self.bounds.min.y,
        );
        if size.x <= 0.0 || size.y <= 0.0 {
            return;
        }
        renderer.draw_image(
            self.bounds,
            self.brush.image(),
            self.brush.uv_min(),
            self.brush.uv_max(),
            self.style.tint,
        );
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

fn normalize_uv(mut min: Vec2, mut max: Vec2) -> (Vec2, Vec2) {
    if min.x > max.x {
        std::mem::swap(&mut min.x, &mut max.x);
    }
    if min.y > max.y {
        std::mem::swap(&mut min.y, &mut max.y);
    }
    min.x = min.x.clamp(0.0, 1.0);
    min.y = min.y.clamp(0.0, 1.0);
    max.x = max.x.clamp(0.0, 1.0);
    max.y = max.y.clamp(0.0, 1.0);
    (min, max)
}
