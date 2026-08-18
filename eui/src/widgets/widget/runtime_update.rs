//! Type-erased interaction output shared by every retained widget.

use crate::widgets::UiAction;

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
    RadioButton,
    InputNumber,
    Select,
    SegmentedControl,
    Slider,
    Switch,
    TextInput,
    Popover,
    Popconfirm,
    ScrollView,
}

/// Widget-owned result of one retained interaction update.
#[derive(Clone, Debug, Default)]
pub struct WidgetUpdate {
    pub actions: Vec<UiAction>,
    pub focus_requested: bool,
    pub clipboard_text: Option<String>,
}

impl WidgetUpdate {
    pub fn with_action(mut self, action: UiAction) -> Self {
        self.actions.push(action);
        self
    }
}
