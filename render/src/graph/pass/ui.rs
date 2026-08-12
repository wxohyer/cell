use crate::core::context::RenderContext;
use crate::graph::RenderPassNode;
use crate::scene::Scene;
use crate::ui::surface::UiSurface;

pub struct UiPass;

impl Default for UiPass {
    fn default() -> Self {
        Self::new()
    }
}

impl UiPass {
    pub fn new() -> Self {
        Self
    }
}

impl RenderPassNode for UiPass {
    fn run(&mut self, ctx: &mut RenderContext, _scene: &Scene, ui: &UiSurface) {
        ui.render(ctx);
    }
}
