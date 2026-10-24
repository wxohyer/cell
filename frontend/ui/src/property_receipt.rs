//! Exact accepted node slices for the disposable retained presentation.
//! ProjectSession remains the source of author revisions and every subsequent write.
use cell_project::ProjectRevision;
use db::{AssetId, ProjectId};
use ui_editor::layout_document::UiLayoutNode;

#[derive(Clone, Debug)]
pub struct UiPropertyNodePatch {
    pub before: UiLayoutNode,
    pub after: UiLayoutNode,
}

#[derive(Clone, Debug)]
pub struct UiPropertyReceipt {
    pub project: ProjectId,
    pub asset: AssetId,
    pub project_revision: ProjectRevision,
    pub before_revision: u64,
    pub after_revision: u64,
    pub before_cursor: cell_project::ProjectEditCursor,
    pub after_cursor: cell_project::ProjectEditCursor,
    pub nodes: Vec<UiPropertyNodePatch>,
}
