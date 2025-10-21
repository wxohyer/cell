use math::{Rect, Vec2};
use uuid::Uuid;

use crate::image::ImageBrush;
use crate::renderer::Renderer;

use super::widget::{Widget, WidgetId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageContentFit {
    Stretch,
    Contain,
    Cover,
    FitWidth,
    FitHeight,
    None,
}

#[derive(Clone, Debug)]
pub struct ImageStyle {
    pub brush: ImageBrush,
    pub content_fit: ImageContentFit,
    pub alignment: Vec2,
    pub desired_size: Option<Vec2>,
}

impl ImageStyle {
    pub fn new(brush: ImageBrush) -> Self {
        Self {
            brush,
            content_fit: ImageContentFit::Stretch,
            alignment: Vec2::new(0.5, 0.5),
            desired_size: None,
        }
    }

    pub fn with_content_fit(mut self, fit: ImageContentFit) -> Self {
        self.content_fit = fit;
        self
    }

    pub fn with_alignment(mut self, alignment: Vec2) -> Self {
        self.alignment = Vec2::new(alignment.x.clamp(0.0, 1.0), alignment.y.clamp(0.0, 1.0));
        self
    }

    pub fn with_desired_size(mut self, size: impl Into<Option<Vec2>>) -> Self {
        self.desired_size = size.into();
        self
    }
}

impl From<ImageBrush> for ImageStyle {
    fn from(brush: ImageBrush) -> Self {
        Self::new(brush)
    }
}

pub struct Image {
    id: WidgetId,
    style: ImageStyle,
    bounds: Rect,
    draw_rect: Rect,
    dirty: bool,
}

impl Image {
    pub fn new(style: impl Into<ImageStyle>) -> Self {
        let style = style.into();
        Self {
            id: Uuid::new_v4(),
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            draw_rect: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
        }
    }

    pub fn style(&self) -> &ImageStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut ImageStyle {
        self.dirty = true;
        &mut self.style
    }

    pub fn draw_rect(&self) -> Rect {
        self.draw_rect
    }

    fn reference_size(&self) -> Vec2 {
        self.style
            .brush
            .reference_size
            .unwrap_or_else(|| Vec2::splat(1.0))
    }

    fn compute_outer_size(&self, available: Vec2) -> Vec2 {
        let base = self
            .style
            .desired_size
            .unwrap_or_else(|| self.reference_size());
        let mut size = match self.style.content_fit {
            ImageContentFit::Stretch | ImageContentFit::Contain | ImageContentFit::Cover => {
                Vec2::new(available.x.max(0.0), available.y.max(0.0))
            }
            ImageContentFit::FitWidth => {
                let image = self.reference_size();
                if image.x <= f32::EPSILON {
                    Vec2::new(available.x.max(0.0), available.y.max(0.0))
                } else {
                    let scale = available.x.max(0.0) / image.x;
                    Vec2::new(
                        available.x.max(0.0),
                        (image.y * scale).clamp(0.0, available.y),
                    )
                }
            }
            ImageContentFit::FitHeight => {
                let image = self.reference_size();
                if image.y <= f32::EPSILON {
                    Vec2::new(available.x.max(0.0), available.y.max(0.0))
                } else {
                    let scale = available.y.max(0.0) / image.y;
                    Vec2::new(
                        (image.x * scale).clamp(0.0, available.x),
                        available.y.max(0.0),
                    )
                }
            }
            ImageContentFit::None => Vec2::new(
                base.x.min(available.x).max(0.0),
                base.y.min(available.y).max(0.0),
            ),
        };

        if let Some(desired) = self.style.desired_size {
            size.x = size.x.min(desired.x);
            size.y = size.y.min(desired.y);
        }

        Vec2::new(size.x.max(0.0), size.y.max(0.0))
    }

    fn compute_draw_rect(&self, outer: Rect) -> Rect {
        let outer_size = outer.size();
        let image_size = self.reference_size();
        if outer_size.x <= f32::EPSILON || outer_size.y <= f32::EPSILON {
            return outer;
        }

        let actual_size = match self.style.content_fit {
            ImageContentFit::Stretch | ImageContentFit::FitWidth | ImageContentFit::FitHeight => {
                outer_size
            }
            ImageContentFit::Contain => {
                let scale_x = if image_size.x > 0.0 {
                    outer_size.x / image_size.x
                } else {
                    1.0
                };
                let scale_y = if image_size.y > 0.0 {
                    outer_size.y / image_size.y
                } else {
                    1.0
                };
                let scale = scale_x.min(scale_y);
                Vec2::new(image_size.x * scale, image_size.y * scale)
            }
            ImageContentFit::Cover => {
                let scale_x = if image_size.x > 0.0 {
                    outer_size.x / image_size.x
                } else {
                    1.0
                };
                let scale_y = if image_size.y > 0.0 {
                    outer_size.y / image_size.y
                } else {
                    1.0
                };
                let scale = scale_x.max(scale_y);
                Vec2::new(image_size.x * scale, image_size.y * scale)
            }
            ImageContentFit::None => Vec2::new(
                image_size.x.min(outer_size.x),
                image_size.y.min(outer_size.y),
            ),
        };

        let alignment = Vec2::new(
            self.style.alignment.x.clamp(0.0, 1.0),
            self.style.alignment.y.clamp(0.0, 1.0),
        );
        let offset = Vec2::new(
            (outer_size.x - actual_size.x) * alignment.x,
            (outer_size.y - actual_size.y) * alignment.y,
        );
        let min = Vec2::new(outer.min.x + offset.x, outer.min.y + offset.y);
        Rect::from_min_max(min, Vec2::new(min.x + actual_size.x, min.y + actual_size.y))
    }
}

impl Widget for Image {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.style
            .desired_size
            .or(self.style.brush.reference_size)
            .unwrap_or_else(|| self.reference_size())
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let available = Vec2::new(max_size.x.max(0.0), max_size.y.max(0.0));
        let outer_size = self.compute_outer_size(available);
        let new_bounds = Rect::from_min_max(
            origin,
            Vec2::new(origin.x + outer_size.x, origin.y + outer_size.y),
        );
        let new_draw = self.compute_draw_rect(new_bounds);
        if self.bounds.min != new_bounds.min
            || self.bounds.max != new_bounds.max
            || self.draw_rect.min != new_draw.min
            || self.draw_rect.max != new_draw.max
        {
            self.bounds = new_bounds;
            self.draw_rect = new_draw;
            self.dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.bounds.width() <= f32::EPSILON || self.bounds.height() <= f32::EPSILON {
            return;
        }
        renderer.push_clip(self.bounds);
        renderer.draw_image(self.draw_rect, &self.style.brush);
        renderer.pop_clip();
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::ImageAtlas;

    fn solid_pixels(width: u32, height: u32) -> Vec<u8> {
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        for chunk in pixels.chunks_exact_mut(4) {
            chunk.copy_from_slice(&[255, 255, 255, 255]);
        }
        pixels
    }

    #[test]
    fn preferred_size_uses_reference_size() {
        let mut atlas = ImageAtlas::new();
        let region = atlas.add_image(64, 32, &solid_pixels(64, 32));
        let image = Image::new(ImageStyle::new(ImageBrush::new(region)));
        assert_eq!(image.preferred_size(), Vec2::new(64.0, 32.0));
    }

    #[test]
    fn contain_fit_centers_image() {
        let mut atlas = ImageAtlas::new();
        let region = atlas.add_image(100, 50, &solid_pixels(100, 50));
        let mut image = Image::new(
            ImageStyle::new(ImageBrush::new(region)).with_content_fit(ImageContentFit::Contain),
        );
        image.mark_clean();
        image.layout(Vec2::ZERO, Vec2::new(200.0, 200.0));
        assert!(image.is_dirty());
        let draw = image.draw_rect();
        assert_eq!(draw.width(), 200.0);
        assert_eq!(draw.height(), 100.0);
        assert_eq!(draw.min.y, 50.0);
    }

    #[test]
    fn cover_fit_scales_beyond_bounds() {
        let mut atlas = ImageAtlas::new();
        let region = atlas.add_image(50, 100, &solid_pixels(50, 100));
        let mut style =
            ImageStyle::new(ImageBrush::new(region)).with_content_fit(ImageContentFit::Cover);
        style.alignment = Vec2::new(0.5, 0.5);
        let mut image = Image::new(style);
        image.layout(Vec2::ZERO, Vec2::new(200.0, 200.0));
        let draw = image.draw_rect();
        assert!(draw.width() >= 200.0);
        assert!(draw.height() >= 200.0);
    }
}
