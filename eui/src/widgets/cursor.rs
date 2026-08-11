/// 鼠标光标的预设形状枚举，用于指示可执行的操作类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorIcon {
    Default,
    EwResize,
    NsResize,
    NeswResize,
    NwseResize,
}
