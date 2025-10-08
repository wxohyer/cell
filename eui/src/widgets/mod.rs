//! UI 控件模块：包含基础控件、容器以及场景封装
pub mod button;
pub mod checkbox;
pub mod color_picker;
pub mod context_menu;
pub mod label;
pub mod list;
pub mod panel;
pub mod progress_bar;
pub mod radio_button;
pub mod scene;
pub mod segmented;
pub mod slider;
pub mod tree;
pub mod text;
pub mod text_input;
pub mod widget;
pub mod window;

pub use button::{Button, ButtonEvent, ButtonStyle};
pub use checkbox::{Checkbox, CheckboxEvent, CheckboxStyle, CheckboxVisual};
pub use color_picker::{ColorPicker, ColorPickerEvent, ColorPickerPart, ColorPickerStyle};
pub use context_menu::{ContextMenu, ContextMenuEvent, ContextMenuStyle, MenuItem, MenuItemId};
pub use label::{Label, LabelStyle};
pub use list::{ListItem, ListItemId, ListView, ListViewEvent, ListViewStyle};
pub use panel::{Panel, PanelStyle};
pub use progress_bar::{ProgressBar, ProgressBarStyle};
pub use radio_button::{RadioButton, RadioButtonEvent, RadioButtonStyle, RadioVisual};
pub use scene::{UiEventRecord, UiFrame, UiInput, UiScene};
pub use segmented::{
    SegmentId, SegmentItem, SegmentVisual, SegmentVisualSet, SegmentedControl, SegmentedEvent,
    SegmentedStyle,
};
pub use slider::{Slider, SliderResponse, SliderStyle};
pub use tree::{TreeNode, TreeNodeId, TreeView, TreeViewEvent, TreeViewStyle};
pub use text::{Text, TextStyle};
pub use text_input::{TextInput, TextInputEvent, TextInputStyle};
pub use widget::{
    EventContext, PointerEvent, PointerEventKind, PointerState, TextEditState, UiEvent,
    UiEventKind, UiEventPhase, Widget, WidgetId, WidgetInteraction, WidgetRef,
};
pub use window::{Window, WindowEvent, WindowStyle};
