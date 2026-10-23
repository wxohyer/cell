use input::UiModifiers;
use math::Vec2;

use crate::widgets::focus::FocusOrigin;

use super::{pointer_event::PointerEvent, widget_id::WidgetId};

/// Platform-independent keys that have retained-UI semantics.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiKey {
    Escape,
    Enter,
    Space,
    Backspace,
    Delete,
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    ArrowDown,
    Home,
    End,
    PageUp,
    PageDown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UiKeyEvent {
    pub key: UiKey,
    pub repeat_count: u32,
    pub modifiers: UiModifiers,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiWheelEvent {
    pub position: Vec2,
    pub delta: Vec2,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UiTextEvent {
    pub text: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UiImeEvent {
    pub preedit: String,
    pub cursor: Option<(usize, usize)>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiFocusEventKind {
    In,
    Out,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UiFocusEvent {
    pub kind: UiFocusEventKind,
    pub origin: FocusOrigin,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiCommand {
    SelectAll,
    Copy,
    Cut,
    Paste,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UiCommandEvent {
    pub command: UiCommand,
    /// Text supplied by the host for Paste; other commands leave this empty.
    pub text: Option<String>,
}

/// UI 事件类型的统一枚举。
#[derive(Clone, Debug, PartialEq)]
pub enum UiEventKind {
    Pointer(PointerEvent),
    Wheel(UiWheelEvent),
    /// Semantic zoom anchored at a logical-pixel position; factor must be finite and positive.
    Zoom {
        position: Vec2,
        factor: f64,
    },
    /// Device-independent keyboard-focus traversal, delegated before the outer ring.
    FocusNavigation(input::UiFocusNavigation),
    Key(UiKeyEvent),
    /// Ordered character edges, named-key releases and Enter/Space repeat metadata.
    /// Named key-down activation remains on Key. Text editing remains on Text/IME;
    /// domain use cases must not consume these low-level UI notifications.
    KeyState {
        key: input::UiInputKey,
        pressed: bool,
        repeat: bool,
        modifiers: UiModifiers,
    },
    Modifiers(UiModifiers),
    Text(UiTextEvent),
    Ime(UiImeEvent),
    Focus(UiFocusEvent),
    Command(UiCommandEvent),
}

/// UI 事件对象，记录事件类型与目标控件。
#[derive(Clone, Debug, PartialEq)]
pub struct UiEvent {
    pub kind: UiEventKind,
    pub target: WidgetId,
}
