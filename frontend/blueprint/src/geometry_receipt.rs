//! Read-only geometry slices from an accepted, exactly authorized owning root.
use crate::blueprint_actions::BlueprintEditContext;
use blueprint_editor::{CollapsedGroup, NodeId, NodePresentation, PresentationId};
use math::Vec2;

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
#[derive(Clone, Debug)]
pub struct BlueprintGeometryGroupPatch {
    pub id: PresentationId,
    pub before: CollapsedGroup,
    pub after: CollapsedGroup,
}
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
