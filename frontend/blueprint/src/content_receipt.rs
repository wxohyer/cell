//! 从唯一已接受且精确授权的所属根投影固定签名节点内容。
use crate::blueprint_actions::BlueprintEditContext;
use blueprint_editor::{BlueprintNode, NodeId, NodeProperty};

/// 比较持久标量映像，包括浮点零的符号；普通数值 PartialEq 不足以证明作者来源一致。
pub fn property_image_matches(a: &NodeProperty, b: &NodeProperty) -> bool {
    serde_json::to_string(a)
        .ok()
        .zip(serde_json::to_string(b).ok())
        .is_some_and(|(a, b)| a == b)
}
/// 固定签名节点的标题、启用和属性前后像，仅供精确展示补丁。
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
/// 已接受内容变化的前后上下文、编辑游标和根身份，绑定旧展示弱来源。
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
