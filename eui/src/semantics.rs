//! Executable accessibility requests independent of a platform accessibility API.
use crate::WidgetId;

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
