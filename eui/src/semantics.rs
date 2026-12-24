//! 独立于平台辅助功能 API 的可执行辅助技术请求。
use crate::WidgetId;
mod bounded;
pub use bounded::*;

/// A live association with a mounted Label, optionally qualified by a component name.
/// Does not keep the caption widget alive or route input via its ID.
#[derive(Clone, Debug)]
pub struct FieldLabel {
    caption: std::sync::Weak<std::sync::RwLock<String>>,
    component: &'static str,
}
impl FieldLabel {
    pub(crate) fn new(caption: &std::sync::Arc<std::sync::RwLock<String>>) -> Self {
        Self {
            caption: std::sync::Arc::downgrade(caption),
            component: "",
        }
    }
    pub fn with_component(mut self, component: &'static str) -> Self {
        self.component = component;
        self
    }
    /// Resolve the current displayed caption within the caller’s snapshot budget.
    pub fn name(
        &self,
        budget: &mut SemanticsBudget,
    ) -> Result<Option<String>, SemanticsSnapshotError> {
        let Some(caption) = self.caption.upgrade() else {
            return Ok(None);
        };
        let caption = caption.read().unwrap_or_else(|err| err.into_inner());
        if caption.is_empty() {
            return Ok(None);
        }
        budget.copy_name(&caption, self.component).map(Some)
    }
}

/// 语义树查询过滤条件，供 Agent 与无头测试按稳定标识、角色、文案或值定位节点。
#[derive(Clone, Copy, Debug, Default)]
pub struct SemanticsQuery<'a> {
    pub test_id: Option<&'a str>,
    pub role: Option<crate::widgets::widget::SemanticsRole>,
    pub label_contains: Option<&'a str>,
    pub value_equals: Option<&'a str>,
    pub enabled_only: bool,
}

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
