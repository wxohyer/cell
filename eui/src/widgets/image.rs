use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId};
use crate::renderer::{ImageSource, Renderer, StrokeStyle};

/// 显示 RGBA 贴图的基础控件，参考 UMG 中的 `UIImage`。
#[derive(Clone, Debug)]
pub struct Image {
    id: WidgetId,
    source: ImageSource,
    uv_min: Vec2,
    uv_max: Vec2,
    desired_size: Option<Vec2>,
    style: ImageStyle,
    bounds: Rect,
    dirty: bool,
}

impl Image {
    pub fn new(source: ImageSource) -> Self {
        Self::with_style(source, ImageStyle::default())
    }

    pub fn with_style(source: ImageSource, style: ImageStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            source,
            uv_min: Vec2::ZERO,
            uv_max: Vec2::splat(1.0),
            desired_size: None,
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
        }
    }

    /// 指定渲染时使用的 UV 区域。
    pub fn set_uv(&mut self, uv_min: Vec2, uv_max: Vec2) {
        if self.uv_min != uv_min || self.uv_max != uv_max {
            self.uv_min = uv_min;
            self.uv_max = uv_max;
            self.dirty = true;
        }
    }

    /// 指定控件的期望尺寸，不包含内边距。
    pub fn set_desired_size(&mut self, size: Option<Vec2>) {
        if self.desired_size != size {
            self.desired_size = size;
            self.dirty = true;
        }
    }

    /// 设置图像颜色调制。
    pub fn set_tint(&mut self, tint: Color32) {
        if self.style.tint != tint {
            self.style.tint = tint;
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
        if let Some(size) = self.desired_size {
            return size;
        }
        let (width, height) = self.source.dimensions();
        let uv_size = Vec2::new(
            (self.uv_max.x - self.uv_min.x).abs(),
            (self.uv_max.y - self.uv_min.y).abs(),
        );
        Vec2::new(width as f32 * uv_size.x, height as f32 * uv_size.y)
    }

    fn content_rect(&self) -> Rect {
        let padding = self.style.padding;
        let mut min = Vec2::new(self.bounds.min.x + padding.x, self.bounds.min.y + padding.y);
        let max = Vec2::new(self.bounds.max.x - padding.x, self.bounds.max.y - padding.y);
        if min.x > max.x {
            min.x = max.x;
        }
        if min.y > max.y {
            min.y = max.y;
        }
        Rect::from_min_max(min, max)
    }
}

impl Widget for Image {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        let mut size = self.preferred_content_size();
        let padding = self.style.padding * 2.0;
        size.x += padding.x;
        size.y += padding.y;
        size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let mut size = self.preferred_size();
        size.x = size.x.min(max_size.x);
        size.y = size.y.min(max_size.y);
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
        if let Some(background) = self.style.background {
            let stroke = self
                .style
                .border_color
                .map(|color| StrokeStyle::new(color, self.style.border_width));
            renderer.draw_rect(self.bounds, Some(background), stroke);
        } else if let Some(color) = self.style.border_color {
            renderer.draw_rect(
                self.bounds,
                None,
                Some(StrokeStyle::new(color, self.style.border_width)),
            );
        }

        let image_rect = self.content_rect();
        renderer.draw_image(
            image_rect,
            &self.source,
            self.uv_min,
            self.uv_max,
            self.style.tint,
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageStyle {
    pub tint: Color32,
    pub background: Option<Color32>,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub padding: Vec2,
}

impl Default for ImageStyle {
    fn default() -> Self {
        Self {
            tint: Color32::white(),
            background: None,
            border_color: None,
            border_width: 0.0,
            padding: Vec2::ZERO,
        }
    }
}
