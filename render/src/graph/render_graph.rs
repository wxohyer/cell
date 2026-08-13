use crate::core::context::RenderContext;
use crate::scene::Scene;
use crate::ui::surface::UiSurface;

/// 渲染图结构，按顺序执行多个渲染节点。
pub struct RenderGraph {
    /// 节点列表，按添加顺序执行。
    pub nodes: Vec<Box<dyn RenderPassNode>>,
}

impl Default for RenderGraph {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderGraph {
    /// 创建空的渲染图。
    pub fn new() -> Self {
        Self { nodes: Vec::new() }
    }

    /// 添加一个渲染节点。
    pub fn add_node<N>(&mut self, node: N)
    where
        N: RenderPassNode + 'static,
    {
        self.nodes.push(Box::new(node));
    }

    /// 执行渲染流程，依次调用所有节点。
    pub fn execute(&mut self, ctx: &mut RenderContext, scene: &Scene, ui: &UiSurface) {
        for node in self.nodes.iter_mut() {
            node.run(ctx, scene, ui);
        }
    }
}

/// 渲染节点接口，定义实际的绘制逻辑。
pub trait RenderPassNode: Send {
    fn run(&mut self, ctx: &mut RenderContext, scene: &Scene, ui: &UiSurface);
}
