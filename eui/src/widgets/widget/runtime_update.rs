//! Type-erased interaction output shared by every retained widget.

use crate::widgets::{CursorIcon, UiAction};

/// Widget-owned result of one retained interaction update.
#[derive(Clone, Debug, Default)]
pub struct WidgetUpdate {
    pub actions: Vec<UiAction>,
    pub focus_requested: bool,
    pub clipboard_text: Option<String>,
    pub clipboard_intents: Vec<crate::ClipboardIntent>,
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
