/// 鼠标光标的预设形状枚举，用于指示可执行的操作类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorIcon {
    Default,
    /// An enabled action or its clickable label.
    Pointer,
    /// A captured drag, as opposed to a merely selected or hovered item.
    Grabbing,
    /// View-local rectangle selection.
    Crosshair,
    /// A retained UI surface renders a custom cursor at its pointer position.
    Hidden,
    EwResize,
    NsResize,
    NeswResize,
    NwseResize,
}
