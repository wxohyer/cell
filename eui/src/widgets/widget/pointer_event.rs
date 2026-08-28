use input::UiModifiers;
use math::Vec2;

/// 指针事件的具体类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerEventKind {
    /// The pointer entered this widget's hit-test path.
    Enter,
    /// The pointer left this widget's hit-test path.
    Leave,
    Down,
    Up,
    Move,
    /// The active pointer stream ended without a matching pointer-up.
    Cancel,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointerButton {
    #[default]
    Primary,
    Secondary,
}

/// 指针事件负载，描述鼠标或触摸的细节。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerEvent {
    pub kind: PointerEventKind,
    pub button: PointerButton,
    pub position: Vec2,
    pub pressed: bool,
    pub modifiers: UiModifiers,
}
