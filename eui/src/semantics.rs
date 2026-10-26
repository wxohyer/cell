//! 独立于平台辅助功能 API 的可执行辅助技术请求。
use crate::WidgetId;
mod bounded;
pub use bounded::*;

/// 辅助技术动作的无载荷分类，用于声明能力和生成分发回执。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SemanticsActionKind {
    Focus,
    Activate,
    SetValue,
    SetTextSelection,
    Expand,
    Collapse,
    Dismiss,
    ScrollIntoView,
    ShowContextMenu,
}

/// 平台无关的辅助技术操作载荷；由 Scene 通过正式输入/焦点路径执行。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SemanticsAction {
    Focus,
    Activate,
    SetValue(String),
    /// UTF-8 字节偏移；平台适配器负责转换各自的字符索引。
    SetTextSelection {
        anchor: usize,
        focus: usize,
    },
    Expand,
    Collapse,
    Dismiss,
    ScrollIntoView,
    ShowContextMenu,
}
impl SemanticsAction {
    pub fn kind(&self) -> SemanticsActionKind {
        match self {
            Self::Focus => SemanticsActionKind::Focus,
            Self::Activate => SemanticsActionKind::Activate,
            Self::SetValue(_) => SemanticsActionKind::SetValue,
            Self::SetTextSelection { .. } => SemanticsActionKind::SetTextSelection,
            Self::Expand => SemanticsActionKind::Expand,
            Self::Collapse => SemanticsActionKind::Collapse,
            Self::Dismiss => SemanticsActionKind::Dismiss,
            Self::ScrollIntoView => SemanticsActionKind::ScrollIntoView,
            Self::ShowContextMenu => SemanticsActionKind::ShowContextMenu,
        }
    }
}
/// 以稳定 WidgetId 定位目标的一次辅助技术动作请求。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SemanticsActionRequest {
    pub target: WidgetId,
    pub action: SemanticsAction,
}

/// 带稳定 key 的虚拟子节点身份，作用域限定在拥有它的控件内。
pub fn virtual_semantics_id(owner: WidgetId, key: &str) -> WidgetId {
    uuid::Uuid::new_v5(&owner, key.as_bytes())
}

/// 排队的语义动作及可选实时保护/回执；出队时才完成授权和分发状态。
pub(crate) struct QueuedSemanticsAction {
    pub request: SemanticsActionRequest,
    pub guarded: Option<(GuardedSemanticsAction, SemanticsDispatchTicket)>,
}
impl QueuedSemanticsAction {
    pub fn plain(request: SemanticsActionRequest) -> Self {
        Self {
            request,
            guarded: None,
        }
    }
    pub fn reject(&self, reason: SemanticsRejection) {
        if let Some((_, ticket)) = &self.guarded {
            ticket.finish(SemanticsDispatchStatus::Rejected(reason));
        }
    }
}
impl Drop for QueuedSemanticsAction {
    fn drop(&mut self) {
        if let Some((_, ticket)) = &self.guarded {
            ticket.cancel();
        }
    }
}
