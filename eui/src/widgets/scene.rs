use std::cell::RefCell;
use std::rc::Rc;

use math::{UiMesh, Vec2};

use super::widget::Widget;
use crate::font::{FontAtlas, SharedFontAtlas};
use crate::renderer::Renderer;

use super::panel::Panel;

/// UI 场景：保存根节点和共享字体图集，负责驱动布局与绘制
pub struct UiScene {
    root: Panel,
    font: SharedFontAtlas,
}

impl UiScene {
    /// 使用默认字体创建场景
    pub fn new(root: Panel) -> Self {
        Self::with_shared_font(root, FontAtlas::default_shared())
    }

    /// 传入独立字体实例创建场景
    pub fn with_font(root: Panel, font: FontAtlas) -> Self {
        Self::with_shared_font(root, Rc::new(RefCell::new(font)))
    }

    /// 传入共享字体（常用于多场景共用）
    pub fn with_shared_font(root: Panel, font: SharedFontAtlas) -> Self {
        Self { root, font }
    }

    pub fn root(&self) -> &Panel {
        &self.root
    }

    pub fn root_mut(&mut self) -> &mut Panel {
        &mut self.root
    }

    pub fn font_atlas(&self) -> SharedFontAtlas {
        self.font.clone()
    }

    /// 运行一次布局，并返回最终合成好的 Mesh
    pub fn render(&mut self, size: Vec2) -> UiMesh {
        self.root.layout(Vec2::new(0.0, 0.0), size);
        let mut font = self.font.borrow_mut();
        let mut renderer = Renderer::new(&mut font);
        self.root.render(&mut renderer);
        renderer.into_mesh()
    }
}
