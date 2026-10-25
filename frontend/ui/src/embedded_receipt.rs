//! 将精确语义节点切片同步到 UI 内联蓝图的可丢弃展示副本。
use ui_editor::blueprint_incremental::{DefinitionId, GraphId, NodeData};
#[derive(Clone, Debug)]
/// 内联蓝图节点的修改前后值；正式作者状态由 ProjectSession 管理。
pub struct UiEmbeddedContentNodePatch {
    pub before: NodeData,
    pub after: NodeData,
}
#[derive(Clone, Debug)]
/// 绑定项目、资产、定义、图与前后编辑游标的内联内容回执。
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
