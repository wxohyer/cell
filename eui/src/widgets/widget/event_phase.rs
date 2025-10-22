/// UI 事件在节点树上的传播阶段。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiEventPhase {
    /// 捕获阶段：自根节点向目标控件传递事件。
    Capture,
    /// 目标阶段：在实际命中的控件上触发事件。
    Target,
    /// 冒泡阶段：自目标控件的父节点向上冒泡至根节点。
    Bubble,
}
