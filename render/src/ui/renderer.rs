use crate::core::context::RenderContext;

use super::batch::UiBatch;

/// Renderer responsible for translating UI batches into GPU draw calls.
///
/// The implementation is intentionally lightweight for now – only tracking
/// whether the renderer needs to rebuild pipelines. Integrating actual GPU
/// logic can be done incrementally.
#[derive(Default)]
pub struct UiRenderer {
    pub needs_pipeline_rebuild: bool,
}

impl UiRenderer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn prepare(&mut self, _ctx: &RenderContext) {
        // Placeholder for pipeline / buffer uploads.
        if self.needs_pipeline_rebuild {
            self.needs_pipeline_rebuild = false;
        }
    }

    pub fn render(&self, _ctx: &RenderContext, _batch: &UiBatch) {
        // Actual draw submission will be implemented in the future.
    }
}
