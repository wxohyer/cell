//! Recipe Raster orchestration reuses ModelPreview and the existing static renderer.
use crate::{
    model_preview::{ModelPreview, ModelPreviewSource},
    render_recipe_data::{RecipePreviewData, RecipePreviewKey},
};
use cell_graphics::paint_image::ExternalImageId;
use eui_winit::UiGpuFrame;
use math::Rect;
use std::sync::Arc;
#[derive(Default)]
pub struct RenderRecipePreview {
    model: ModelPreview,
    data: Option<Arc<RecipePreviewData>>,
    accepted: Option<RecipePreviewKey>,
    rendered: Option<RecipePreviewKey>,
    error: Option<String>,
    pending_clear: bool,
}
impl RenderRecipePreview {
    pub fn set_data(&mut self, data: Option<Arc<RecipePreviewData>>) {
        if let Some((old, new)) = self.data.as_ref().zip(data.as_ref()) {
            if old.key() == new.key()
                && (old.definition() != new.definition()
                    || old.definition().settings.camera.origin.map(f64::to_bits)
                        != new.definition().settings.camera.origin.map(f64::to_bits))
            {
                self.invalidate("相同预览键携带不同配方候选，已退休输出");
                return;
            }
        }
        let unchanged = self
            .data
            .as_ref()
            .zip(data.as_ref())
            .is_some_and(|(a, b)| Arc::ptr_eq(a, b));
        if unchanged {
            return;
        }
        let source_changed = self.data.as_ref().zip(data.as_ref()).is_none_or(|(a, b)| {
            !Arc::ptr_eq(a.model(), b.model())
                || a.key().version.project != b.key().version.project
                || a.key().version.project_revision != b.key().version.project_revision
                || a.key().lease != b.key().lease
                || a.key().baseline != b.key().baseline
        });
        if source_changed {
            self.model.clear_resources();
        }
        self.data = data;
        self.accepted = self.data.as_ref().map(|d| d.key().clone());
        self.rendered = None;
        self.error = None;
        self.pending_clear = true;
    }
    pub fn invalidate(&mut self, reason: impl Into<String>) {
        self.set_data(None);
        self.error = Some(reason.into());
        self.pending_clear = true;
        self.model.clear_resources();
    }
    pub fn key(&self) -> Option<&RecipePreviewKey> {
        self.accepted.as_ref()
    }
    pub fn rendered_key(&self) -> Option<&RecipePreviewKey> {
        self.rendered.as_ref()
    }
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    pub fn encode(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        image: ExternalImageId,
        bounds: Rect,
    ) -> Result<(), String> {
        if self.pending_clear {
            frame.images.unregister(image);
            self.pending_clear = false;
        }
        let Some(data) = &self.data else {
            frame.images.unregister(image);
            return Ok(());
        };
        let settings = match data.raster_settings() {
            Ok(s) => s,
            Err(e) => {
                frame.images.unregister(image);
                self.error = Some(e.clone());
                self.model.clear_resources();
                return Err(e);
            }
        };
        self.model.set_recipe_raster(Some(settings))?;
        let result = self.model.encode(
            frame,
            image,
            bounds,
            Some(ModelPreviewSource::Mesh(data.model())),
            None,
        );
        if let Err(e) = &result {
            self.error = Some(e.clone());
            self.rendered = None;
            frame.images.unregister(image);
        } else if self.model.output_ready() && frame.images.get(image).is_some() {
            self.rendered = Some(data.key().clone());
            self.error = None;
        }
        result
    }
    pub fn cpu_preparation_pending(&self) -> bool {
        self.model.cpu_preparation_pending()
    }
    pub fn budget_deferred(&self) -> bool {
        self.model.budget_deferred()
    }
    pub fn suspend_gpu_preparation(&mut self) {
        self.model.suspend_gpu_preparation();
    }
}
#[cfg(test)]
#[path = "render_recipe_preview_tests.rs"]
mod tests;
