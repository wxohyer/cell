use math::core::{Vec2, Vec4};

use crate::core::context::RenderContext;

use super::batch::{QuadCommand, UiBatch};
use super::renderer::UiRenderer;

/// Aggregates UI commands for a frame and owns the renderer instance.
pub struct UiSurface {
    pub renderer: UiRenderer,
    pub batch: UiBatch,
    pub viewport: Vec2,
}

impl UiSurface {
    pub fn new(width: f32, height: f32) -> Self {
        Self {
            renderer: UiRenderer::new(),
            batch: UiBatch::default(),
            viewport: Vec2::new(width, height),
        }
    }

    pub fn resize(&mut self, width: f32, height: f32) {
        self.viewport = Vec2::new(width, height);
        self.renderer.needs_pipeline_rebuild = true;
    }

    pub fn clear(&mut self) {
        self.batch.clear();
    }

    pub fn draw_rect(&mut self, min: Vec2, max: Vec2, color: Vec4) {
        self.batch.push_quad(QuadCommand {
            rect_min: min,
            rect_max: max,
            color,
        });
    }

    pub fn prepare(&mut self, ctx: &RenderContext) {
        self.renderer.prepare(ctx);
    }

    pub fn render(&self, ctx: &RenderContext) {
        self.renderer.render(ctx, &self.batch);
    }
}
