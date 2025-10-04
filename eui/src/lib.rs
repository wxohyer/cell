pub mod font;
pub mod renderer;
pub mod widgets;

pub use font::{FontAtlas, SharedFontAtlas};
pub use renderer::{Renderer, StrokeStyle};
pub use widgets::{
    Button, ButtonEvent, ButtonStyle, Panel, PanelStyle, PointerState, Text, TextStyle, UiScene,
    Widget, WidgetId, WidgetInteraction,
};

#[cfg(test)]
mod tests {
    use math::Vec2;

    use super::*;

    #[test]
    fn scene_produces_mesh_geometry() {
        let mut root = Panel::new(PanelStyle::default());
        root.push(Text::new("Status: Ready", TextStyle::default()));
        root.push(Button::new("Launch"));

        let mut scene = UiScene::new(root);
        let mesh = scene.render(Vec2::new(320.0, 240.0));
        assert!(!mesh.vertices.is_empty());
    }
}
