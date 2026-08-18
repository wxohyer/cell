//! Type-erased interaction output shared by every retained widget.

use crate::widgets::{CursorIcon, UiAction};

/// Semantic role used by runtime services and compatibility adapters.
///
/// This is intentionally independent from a widget's concrete Rust type. New
/// controls can participate in the scene protocol without adding another
/// downcast branch to `UiScene`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WidgetRole {
    #[default]
    Generic,
    Button,
    Checkbox,
    Collapse,
    RadioButton,
    InputNumber,
    TimePicker,
    DatePicker,
    Select,
    SegmentedControl,
    Slider,
    Switch,
    TextInput,
    Popover,
    Popconfirm,
    Dropdown,
    ContextMenu,
    ColorPicker,
    Menu,
    TabView,
    ListView,
    TreeView,
    Message,
    DockPanel,
    Inspector,
    Window,
    Modal,
    ScrollView,
}

/// Selects the input path used by a widget during the compatibility migration.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WidgetEventMode {
    /// Adapts each routed event to the legacy [`super::WidgetInteraction`] API.
    /// The scene no longer synthesizes one full-tree interaction snapshot per frame.
    #[default]
    LegacyInteraction,
    /// Consumes input exclusively through routed [`super::UiEvent`] callbacks.
    Routed,
}

/// Widget-owned result of one retained interaction update.
#[derive(Clone, Debug, Default)]
pub struct WidgetUpdate {
    pub actions: Vec<UiAction>,
    pub focus_requested: bool,
    pub clipboard_text: Option<String>,
    /// Requests a second layout pass after interaction changed preferred sizes.
    pub layout_requested: bool,
    /// Platform cursor requested by the widget under the current pointer.
    pub cursor_icon: Option<CursorIcon>,
}

impl WidgetUpdate {
    pub fn with_action(mut self, action: UiAction) -> Self {
        self.actions.push(action);
        self
    }
}
