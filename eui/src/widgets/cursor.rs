/// 鼠标光标的预设形状枚举，用于指示可执行的操作类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorIcon {
    Default,
    /// 可用动作或其可点击标签。
    Pointer,
    /// 已捕获指针的拖动状态，区别于仅选中或悬停。
    Grabbing,
    /// 视图内的框选操作。
    Crosshair,
    /// 保留式 UI 界面在指针位置绘制自定义光标。
    Hidden,
    /// 文本插入和选区使用的工字光标。
    Text,
    /// 数值拖动的无分隔线水平双箭头。
    HorizontalScrub,
    EwResize,
    NsResize,
    NeswResize,
    NwseResize,
}
