//! Widget-independent application actions emitted by [`super::UiFrame`].

use super::WidgetId;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiActionKind {
    Pressed,
    Released,
    Activated,
    ContextRequested,
    /// A retained value editing lease began. It carries no author modification.
    EditStarted,
    /// The retained value lease confirmed its final value after all updates.
    EditConfirmed,
    /// The retained value lease was cancelled; pending updates must be discarded.
    EditCancelled,
    ValueChanged,
    Incremented,
    Decremented,
    SelectionChanged,
    Highlighted,
    Opened,
    Closed,
    CloseRequested,
    Submitted,
    Cleared,
    Confirmed,
    Cancelled,
    Dismissed,
    Completed,
    ViewChanged,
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
    /// Ordered numeric interval, preserving range semantics across bindings.
    Range {
        start: f64,
        end: f64,
    },
    Index(usize),
    Selection {
        index: usize,
        key: Option<UiSelectionKey>,
    },
    SelectionSet {
        keys: Vec<UiSelectionKey>,
        primary: Option<UiSelectionKey>,
    },
    Item {
        index: usize,
        id: Uuid,
        key: Option<String>,
    },
    Expansion {
        key: String,
        active_keys: Vec<String>,
    },
    Time {
        hour: u8,
        minute: u8,
        second: u8,
    },
    Date {
        year: u16,
        month: u8,
        day: u8,
    },
    CalendarPanel {
        year: u16,
        month: u8,
    },
    Color {
        rgba: [u8; 4],
        source: Option<UiColorSource>,
    },
    Message {
        id: u64,
        key: Option<String>,
        reason: Option<UiCloseReason>,
    },
    Property {
        key: String,
        value: UiPropertyValue,
    },
    DockSize {
        region: UiDockRegion,
        size: f32,
    },
    /// Ordered logical-pixel pane sizes. This is retained layout output, not a
    /// generic UiValue array or an author document write.
    Splitter {
        separator: usize,
        sizes: Vec<f32>,
        collapsed: Vec<bool>,
    },
    OpenSource(UiOpenSource),
    Text(String),
    Widget(WidgetId),
}

/// Stable application identity attached to a selection action.
#[derive(Clone, Debug, PartialEq)]
pub enum UiSelectionKey {
    Text(String),
    StableId(Uuid),
}

/// Widget-independent source of an overlay open-state transition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiOpenSource {
    Trigger,
    Content,
    Outside,
    Escape,
    Programmatic,
}

/// Semantic part of a color editor that produced a value change.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiColorSource {
    Palette,
    Hue,
    Alpha,
    Format,
    Preset(usize),
    Clear,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiCloseReason {
    Expired,
    Dismissed,
    Evicted,
    Destroyed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiDockRegion {
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UiPropertyValue {
    Text(String),
    Number(f64),
    Boolean(bool),
    Vector2([f64; 2]),
    Vector3([f64; 3]),
    Choice {
        selected: usize,
        options: Vec<String>,
    },
    ReadOnly(String),
}

#[derive(Clone, PartialEq)]
pub struct UiAction {
    pub source: WidgetId,
    pub kind: UiActionKind,
    pub value: UiActionValue,
    /// Trusted business code can read `value`; diagnostics and external observers must redact it.
    pub sensitive: bool,
}

impl UiAction {
    pub fn new(source: WidgetId, kind: UiActionKind) -> Self {
        Self {
            source,
            kind,
            value: UiActionValue::None,
            sensitive: false,
        }
    }

    pub fn with_sensitive(mut self, sensitive: bool) -> Self {
        self.sensitive = sensitive;
        self
    }

    pub fn with_value(mut self, value: UiActionValue) -> Self {
        self.value = value;
        self
    }
}

impl std::fmt::Debug for UiAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut debug = f.debug_struct("UiAction");
        debug
            .field("source", &self.source)
            .field("kind", &self.kind);
        if self.sensitive {
            debug.field("value", &"<redacted>");
        } else {
            debug.field("value", &self.value);
        }
        debug.field("sensitive", &self.sensitive).finish()
    }
}
