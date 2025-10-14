pub mod font;
pub mod frame;
pub mod layout;
pub mod renderer;
pub mod runtime;
pub mod style;
pub mod widgets;

pub use font::{FontAtlas, SharedFontAtlas};
pub use frame::{Frame, Margin, Shadow};
pub use renderer::{Renderer, StrokeStyle};
pub use runtime::UiRuntime;
pub use style::{FrameVisuals, Spacing as FrameSpacing, Style};
pub use widgets::{
    Button, ButtonEvent, ButtonStyle, Canvas, CanvasTransform, Checkbox, CheckboxEvent,
    CheckboxStyle, CheckboxVisual, ColorPicker, ColorPickerEvent, ColorPickerPart,
    ColorPickerStyle, ContextMenu, ContextMenuEvent, ContextMenuStyle, CursorIcon, FrameContainer,
    GridPanel, HBox, Label, LabelStyle, ListItem, ListItemId, ListView, ListViewEvent,
    ListViewStyle, MenuItem, MenuItemId, Modal, ModalEvent, ModalStyle, Panel, PointerState,
    ProgressBar, ProgressBarStyle, RadioButton, RadioButtonEvent, RadioButtonStyle, RadioVisual,
    RetainerPanel, RetainerUpdateMode, SegmentId, SegmentItem, SegmentVisual, SegmentVisualSet,
    SegmentedControl, SegmentedEvent, SegmentedStyle, SizeBox, Slider, SliderResponse, SliderStyle,
    Text, TextEditState, TextInput, TextInputEvent, TextInputStyle, TextStyle, TreeNode,
    TreeNodeId, TreeView, TreeViewEvent, TreeViewStyle, UiFrame, UiInput, UiScene,
    UniformGridPanel, VBox, Widget, WidgetId, WidgetInteraction, WidgetRef, Window, WindowEvent,
    WindowStyle, WrapBox,
};

#[cfg(test)]
mod tests {
    use math::Vec2;

    use super::*;

    #[test]
    fn scene_produces_mesh_geometry() {
        let mut root = Panel::new();
        root.push(Text::new("Status: Ready", TextStyle::default()));
        root.push(Button::new("Launch"));

        let mut scene = UiScene::new(root);
        let mesh = scene.render(Vec2::new(320.0, 240.0));
        assert!(!mesh.vertices.is_empty());
    }
}
