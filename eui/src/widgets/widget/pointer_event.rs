use math::Vec2;

/// 指针事件的具体类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerEventKind {
    Down,
    Up,
    Move,
    /// The active pointer stream ended without a matching pointer-up.
    Cancel,
}

/// 指针事件负载，描述鼠标或触摸的细节。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerEvent {
    pub kind: PointerEventKind,
    pub position: Vec2,
    pub pressed: bool,
}
