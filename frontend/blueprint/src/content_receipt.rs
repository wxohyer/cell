//! Fixed-signature node content projected from one accepted owning-root lease.
use crate::blueprint_actions::BlueprintEditContext;
use blueprint_editor::{BlueprintNode, NodeId, NodeProperty};

/// Compare the persisted scalar image, including the sign of floating zero.
/// Numeric PartialEq is insufficient for an accepted author-source proof.
pub fn property_image_matches(a: &NodeProperty, b: &NodeProperty) -> bool {
    serde_json::to_string(a)
        .ok()
        .zip(serde_json::to_string(b).ok())
        .is_some_and(|(a, b)| a == b)
}
#[derive(Clone, Debug)]
pub struct BlueprintContentNodePatch {
    pub id: NodeId,
    pub title: Option<(String, String)>,
    pub enabled: Option<(bool, bool)>,
    pub property: Option<(NodeProperty, NodeProperty)>,
}
impl BlueprintContentNodePatch {
    pub fn matches_before(&self, node: &BlueprintNode) -> bool {
        node.id == self.id
            && self.title.as_ref().is_none_or(|(v, _)| node.title == *v)
            && self.enabled.is_none_or(|(v, _)| node.enabled == v)
            && self
                .property
                .as_ref()
                .is_none_or(|(v, _)| property_image_matches(&node.property, v))
    }
    pub fn matches_after(&self, node: &BlueprintNode) -> bool {
        node.id == self.id
            && self.title.as_ref().is_none_or(|(_, v)| node.title == *v)
            && self.enabled.is_none_or(|(_, v)| node.enabled == v)
            && self
                .property
                .as_ref()
                .is_none_or(|(_, v)| property_image_matches(&node.property, v))
    }
    pub fn apply(&self, node: &mut BlueprintNode) {
        if let Some((_, value)) = &self.title {
            node.title = value.clone();
        }
        if let Some((_, value)) = self.enabled {
            node.enabled = value;
        }
        if let Some((_, value)) = &self.property {
            node.property = value.clone();
        }
    }
}
#[derive(Clone, Debug)]
pub struct BlueprintContentReceipt {
    pub before: BlueprintEditContext,
    pub after: BlueprintEditContext,
    pub nodes: Vec<BlueprintContentNodePatch>,
    pub before_source: std::sync::Weak<blueprint_editor::BlueprintEditor>,
    pub from: cell_project::ProjectEditCursor,
    pub to: cell_project::ProjectEditCursor,
    pub root: cell_project::ProjectDocumentRootId,
}
