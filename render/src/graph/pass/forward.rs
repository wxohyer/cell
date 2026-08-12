use crate::core::context::RenderContext;
use crate::graph::RenderPassNode;
use crate::scene::Scene;
use crate::ui::surface::UiSurface;

/// Placeholder forward rendering pass. In the future this will submit actual
/// draw calls for 3D meshes. For now it only exists to show where such logic
/// should live.
pub struct ForwardPass;

impl Default for ForwardPass {
    fn default() -> Self {
        Self::new()
    }
}

impl ForwardPass {
    pub fn new() -> Self {
        Self
    }
}

impl RenderPassNode for ForwardPass {
    fn run(&mut self, _ctx: &mut RenderContext, _scene: &Scene, _ui: &UiSurface) {
        // TODO: implement 3D drawing.
    }
}
