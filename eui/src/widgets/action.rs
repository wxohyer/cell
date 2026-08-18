//! Widget-independent application actions emitted by [`super::UiFrame`].

use super::WidgetId;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiActionKind {
    Pressed,
    Released,
    Activated,
    ValueChanged,
    Incremented,
    Decremented,
    SelectionChanged,
    Opened,
    Closed,
    Submitted,
    Cleared,
    Confirmed,
    Cancelled,
    Dismissed,
    Moved,
    Resized,
    Expanded,
    Collapsed,
    Custom,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UiActionValue {
    None,
    Bool(bool),
    Number(f64),
    Index(usize),
    Selection {
        index: usize,
        key: Option<UiSelectionKey>,
    },
    Text(String),
    Widget(WidgetId),
}

/// Stable application identity attached to a selection action.
#[derive(Clone, Debug, PartialEq)]
pub enum UiSelectionKey {
    Text(String),
    StableId(Uuid),
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiAction {
    pub source: WidgetId,
    pub kind: UiActionKind,
    pub value: UiActionValue,
}

impl UiAction {
    pub fn new(source: WidgetId, kind: UiActionKind) -> Self {
        Self {
            source,
            kind,
            value: UiActionValue::None,
        }
    }

    pub fn with_value(mut self, value: UiActionValue) -> Self {
        self.value = value;
        self
    }
}
