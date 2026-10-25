//! 从已接受且精确授权的所属根取得的只读几何切片。
use crate::blueprint_actions::BlueprintEditContext;
use blueprint_editor::{CollapsedGroup, NodeId, NodePresentation, PresentationId};
use math::Vec2;

/// 单节点位置、尺寸及可选展示记录的精确前后像。
#[derive(Clone, Debug)]
pub struct BlueprintGeometryNodePatch {
    pub id: NodeId,
    pub before_position: Vec2,
    pub before_size: Vec2,
    pub before_presentation: Option<NodePresentation>,
    pub after_position: Vec2,
    pub after_size: Vec2,
    pub after_presentation: Option<NodePresentation>,
}
/// 单个折叠组的完整前后几何记录。
#[derive(Clone, Debug)]
pub struct BlueprintGeometryGroupPatch {
    pub id: PresentationId,
    pub before: CollapsedGroup,
    pub after: CollapsedGroup,
}
/// 已接受几何变化的有界展示切片，绑定原来源及前后编辑游标和根身份。
#[derive(Clone, Debug)]
pub struct BlueprintGeometryReceipt {
    pub before: BlueprintEditContext,
    pub after: BlueprintEditContext,
    pub nodes: Vec<BlueprintGeometryNodePatch>,
    pub groups: Vec<BlueprintGeometryGroupPatch>,
    pub before_source: std::sync::Weak<blueprint_editor::BlueprintEditor>,
    pub from: cell_project::ProjectEditCursor,
    pub to: cell_project::ProjectEditCursor,
    pub root: cell_project::ProjectDocumentRootId,
}
