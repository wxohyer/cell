use input::UiModifiers;
use math::Vec2;

/// 指针事件的具体类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerEventKind {
    /// 指针进入此控件的命中路径。
    Enter,
    /// 指针离开此控件的命中路径。
    Leave,
    Down,
    Up,
    Move,
    /// 活动指针流在没有对应 Up 的情况下终止。
    Cancel,
}

pub use input::{
    UiPointerId as PointerId, UiPointerMeta as PointerMeta, UiPointerSource as PointerSource,
};

/// 平台无关的指针按钮分类。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointerButton {
    #[default]
    Primary,
    Secondary,
    Middle,
    Back,
    Forward,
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
