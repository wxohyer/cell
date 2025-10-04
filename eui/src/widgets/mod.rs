mod button;
mod panel;
mod text;

use std::any::Any;

use math::{Mesh, Rect, Vec2};
use uuid::Uuid;

use crate::renderer::Renderer;

pub use button::{Button, ButtonEvent, ButtonStyle};
pub use panel::{Panel, PanelStyle};
pub use text::{Text, TextStyle};

pub type WidgetId = Uuid;

pub trait Widget: Any {
    fn id(&self) -> WidgetId;
    fn preferred_size(&self) -> Vec2;
    fn layout(&mut self, origin: Vec2, max_size: Vec2);
    fn bounds(&self) -> Rect;
    fn render(&self, renderer: &mut Renderer);
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

pub type WidgetRef = Box<dyn Widget>;

pub struct UiScene {
    root: Panel,
}

impl UiScene {
    pub fn new(root: Panel) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &Panel {
        &self.root
    }

    pub fn root_mut(&mut self) -> &mut Panel {
        &mut self.root
    }

    pub fn render(&mut self, size: Vec2) -> Mesh {
        self.root.layout(Vec2::new(0.0, 0.0), size);
        let mut renderer = Renderer::new();
        self.root.render(&mut renderer);
        renderer.into_mesh()
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PointerState {
    pub position: Vec2,
    pub pressed: bool,
    pub released: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct WidgetInteraction {
    pub pointer: Option<PointerState>,
    pub focus: bool,
    /// Activation triggered by keyboard/gamepad (e.g. Space/Enter)
    pub activate: bool,
}

pub(crate) fn estimate_text_size(text: &str, font_size: f32) -> Vec2 {
    let advance = font_size * 0.6;
    let line_height = font_size * 1.2;

    let mut max_width: f32 = 0.0;
    let mut current_width: f32 = 0.0;
    let mut lines = 1;

    for ch in text.chars() {
        if ch == '\n' {
            max_width = max_width.max(current_width);
            current_width = 0.0;
            lines += 1;
        } else {
            current_width += advance;
        }
    }

    max_width = max_width.max(current_width);
    let height = lines as f32 * line_height;
    Vec2::new(max_width, height)
}
