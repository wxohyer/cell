//! Read-only raster preview surface for image assets. Pixels are a disposable projection cache.

use crate::project_controller::ImageRaster;
use eui::layout::LayoutSupport;
use eui::{
    LayoutConstraints, Renderer, Theme, Widget, WidgetId, WidgetInvalidation, WidgetSemantics,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use std::sync::Arc;
use uuid::Uuid;

#[derive(Clone)]
struct PreviewImage {
    raster: ImageRaster,
    source_size: (u32, u32),
}

/// A centered, read-only image canvas. Its zoom is view state, never project state.
pub struct ImagePreviewCanvas {
    id: WidgetId,
    image: Option<PreviewImage>,
    message: String,
    zoom: f32,
    bounds: Rect,
    dirty: bool,
    layout_dirty: bool,
}

impl ImagePreviewCanvas {
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            image: None,
            message: "正在读取图片…".into(),
            zoom: 1.0,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn set_image(&mut self, raster: ImageRaster, source_size: (u32, u32)) {
        let changed = self.image.as_ref().is_none_or(|current| {
            current.raster.width != raster.width
                || current.raster.height != raster.height
                || !Arc::ptr_eq(&current.raster.pixels, &raster.pixels)
                || current.source_size != source_size
        });
        if changed {
            self.image = Some(PreviewImage {
                raster,
                source_size,
            });
            self.message.clear();
            self.dirty = true;
        }
    }

    pub fn set_error(&mut self, message: impl Into<String>) {
        let message = message.into();
        if self.image.is_none() && self.message != message {
            self.message = message;
            self.dirty = true;
        }
    }

    pub fn zoom_in(&mut self) {
        self.set_zoom(self.zoom * 1.25);
    }

    pub fn zoom_out(&mut self) {
        self.set_zoom(self.zoom / 1.25);
    }

    pub fn reset_original_size(&mut self) {
        self.set_zoom(1.0);
    }

    fn set_zoom(&mut self, zoom: f32) {
        let zoom = zoom.clamp(0.05, 16.0);
        if (self.zoom - zoom).abs() > f32::EPSILON {
            self.zoom = zoom;
            self.dirty = true;
        }
    }

    fn image_bounds(&self, image: &PreviewImage) -> Rect {
        let (width, height) = image.source_size;
        let size = Vec2::new(width as f32, height as f32) * self.zoom;
        let size = Vec2::new(
            size.x.min(self.bounds.width() * 16.0),
            size.y.min(self.bounds.height() * 16.0),
        );
        let center = (self.bounds.min + self.bounds.max) * 0.5;
        Rect::from_min_max(center - size * 0.5, center + size * 0.5)
    }
}

impl Default for ImagePreviewCanvas {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for ImagePreviewCanvas {
    fn layout_support(&self) -> LayoutSupport {
        LayoutSupport::Slot
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(640.0, 420.0)
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(self.preferred_size())
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + max_size);
        self.layout_dirty = false;
        self.dirty = true;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(self.bounds, Some(Color32::from_rgb(25, 27, 31)), None);
        let Some(image) = &self.image else {
            renderer.draw_text(
                self.bounds.min + Vec2::new(18.0, 22.0),
                &self.message,
                Color32::from_rgb(162, 168, 178),
                12.0,
                Some((self.bounds.width() - 36.0).max(0.0)),
            );
            return;
        };
        let image_bounds = self.image_bounds(image);
        renderer.draw_rounded_rect(
            Rect::from_min_max(
                image_bounds.min - Vec2::splat(1.0),
                image_bounds.max + Vec2::splat(1.0),
            ),
            CornerRadii::same(2.0),
            Some(Color32::from_rgb(53, 57, 65)),
            None,
        );
        renderer.draw_raster(
            &image.raster.pixels,
            image.raster.width,
            image.raster.height,
            image_bounds,
            Color32::white(),
        );
        let status = format!(
            "{} × {}  ·  {}%",
            image.source_size.0,
            image.source_size.1,
            (self.zoom * 100.0).round() as u32
        );
        renderer.draw_text(
            self.bounds.min + Vec2::new(12.0, 18.0),
            &status,
            Color32::from_rgb(180, 185, 194),
            11.0,
            None,
        );
    }

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(eui::SemanticsRole::Group).with_label("Image preview")
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
    }

    fn apply_theme(&mut self, _theme: &Theme) {
        self.dirty = true;
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}
