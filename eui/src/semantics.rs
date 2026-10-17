//! Executable accessibility requests independent of a platform accessibility API.
use crate::WidgetId;
mod bounded;
pub use bounded::*;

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SemanticsAction {
    Focus,
    Activate,
    SetValue(String),
    /// UTF-8 byte offsets; platform adapters convert their character indices.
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SemanticsActionRequest {
    pub target: WidgetId,
    pub action: SemanticsAction,
}

/// Stable identity for a keyed virtual child; it is scoped to its owning widget.
pub fn virtual_semantics_id(owner: WidgetId, key: &str) -> WidgetId {
    uuid::Uuid::new_v5(&owner, key.as_bytes())
}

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
