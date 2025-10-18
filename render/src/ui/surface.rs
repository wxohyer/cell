use math::{Color32, Rect, UiMesh, UiMeshBuilder, Vec2, Vec4};
use wgpu::{Queue, SurfaceError, TextureFormat};

use crate::core::context::RenderContext;

use super::batch::{QuadCommand, UiBatch};
use super::renderer::UiRenderer;
use eui::SharedFontAtlas;

/// Aggregates immediate-mode UI commands and forwards them to [`UiRenderer`].
pub struct UiSurface {
    pub renderer: UiRenderer,
    pub batch: UiBatch,
    pub viewport: Vec2,
    mesh: UiMesh,
}

impl UiSurface {
    pub fn new(
        device: &wgpu::Device,
        queue: &Queue,
        format: TextureFormat,
        width: f32,
        height: f32,
        font_atlas: SharedFontAtlas,
    ) -> Self {
        Self {
            renderer: UiRenderer::new(
                device,
                queue,
                format,
                width as u32,
                height as u32,
                font_atlas,
            ),
            batch: UiBatch::default(),
            viewport: Vec2::new(width, height),
            mesh: UiMesh::default(),
        }
    }

    pub fn resize(&mut self, queue: &Queue, width: f32, height: f32) {
        self.viewport = Vec2::new(width, height);
        self.renderer.resize(
            queue,
            width.max(1.0).round() as u32,
            height.max(1.0).round() as u32,
        );
    }

    pub fn clear(&mut self) {
        self.batch.clear();
        self.mesh = UiMesh::default();
    }

    pub fn draw_rect(&mut self, min: Vec2, max: Vec2, color: Vec4) {
        self.batch.push_quad(QuadCommand {
            rect_min: min,
            rect_max: max,
            color,
        });
    }

    pub fn prepare(&mut self) {
        if self.batch.quads.is_empty() {
            return;
        }

        let mut builder = UiMeshBuilder::new();
        for quad in &self.batch.quads {
            let rect = Rect::from_min_max(quad.rect_min, quad.rect_max);
            let color = float4_to_color32(quad.color);
            builder.add_rect(rect, Some(color), None);
        }
        self.mesh = builder.finish();
        self.batch.clear();
    }

    pub fn render(&mut self, ctx: &RenderContext) -> Result<(), SurfaceError> {
        let mesh = std::mem::take(&mut self.mesh);
        self.renderer.render(ctx, mesh)
    }
}

fn float4_to_color32(color: Vec4) -> Color32 {
    let r = (color.x.clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (color.y.clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (color.z.clamp(0.0, 1.0) * 255.0).round() as u8;
    let a = (color.w.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(r, g, b, a)
}
