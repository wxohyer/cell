//! Exact semantic node slices for the UI's disposable inline Blueprint image.
use ui_editor::blueprint_incremental::{DefinitionId, GraphId, NodeData};
#[derive(Clone, Debug)]
pub struct UiEmbeddedContentNodePatch {
    pub before: NodeData,
    pub after: NodeData,
}
#[derive(Clone, Debug)]
pub struct UiEmbeddedContentReceipt {
    pub project: db::ProjectId,
    pub asset: db::AssetId,
    pub project_revision: cell_project::ProjectRevision,
    pub before_revision: u64,
    pub after_revision: u64,
    pub before_cursor: cell_project::ProjectEditCursor,
    pub after_cursor: cell_project::ProjectEditCursor,
    pub definition: DefinitionId,
    pub graph: GraphId,
    pub nodes: Vec<UiEmbeddedContentNodePatch>,
}
