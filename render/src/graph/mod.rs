pub mod pass;

use crate::core::context::RenderContext;
use crate::scene::Scene;
use crate::ui::surface::UiSurface;

pub struct RenderGraph {
    pub nodes: Vec<Box<dyn RenderPassNode>>,
}

impl RenderGraph {
    pub fn new() -> Self {
        Self { nodes: Vec::new() }
    }

    pub fn add_node<N>(&mut self, node: N)
    where
        N: RenderPassNode + 'static,
    {
        self.nodes.push(Box::new(node));
    }

    pub fn execute(
        &mut self,
        ctx: &mut RenderContext,
        scene: &Scene,
        ui: &UiSurface,
    ) {
        for node in self.nodes.iter_mut() {
            node.run(ctx, scene, ui);
        }
    }
}

pub trait RenderPassNode: Send {
    fn run(&mut self, ctx: &mut RenderContext, scene: &Scene, ui: &UiSurface);
}
