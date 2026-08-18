//! Widget-independent application actions emitted by [`super::UiFrame`].

use super::WidgetId;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiActionKind {
    Pressed,
    Released,
    Activated,
    ValueChanged,
    SelectionChanged,
    Opened,
    Closed,
    Submitted,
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
    Text(String),
    Widget(WidgetId),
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
