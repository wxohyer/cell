//! Shared author values and runtime structural contracts. No Widget state is stored.
use crate::{StoredSlot, UiNodeId, UiPublicSlotId, UiResourceInstance};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutBudget {
    pub max_bytes: usize,
    pub max_nodes: usize,
    pub max_depth: usize,
    pub max_text_bytes: usize,
    pub max_attributes_per_node: usize,
}
impl Default for LayoutBudget {
    fn default() -> Self {
        Self {
            max_bytes: 8 * 1024 * 1024,
            max_nodes: 10_000,
            max_depth: 128,
            max_text_bytes: 4 * 1024 * 1024,
            max_attributes_per_node: 128,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChildLink {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_slot: Option<UiPublicSlotId>,
    pub child: UiNodeId,
    pub slot: StoredSlot,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, bound(deserialize = "R: Deserialize<'de>"))]
pub struct UiLayoutNode<R> {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_instance: Option<UiResourceInstance<R>>,
    pub id: UiNodeId,
    pub tag: String,
    pub name: String,
    pub text: String,
    pub visible: bool,
    #[serde(deserialize_with = "crate::resource::unique_map")]
    pub attributes: BTreeMap<String, String>,
    pub children: Vec<ChildLink>,
}
impl<R> UiLayoutNode<R> {
    pub fn new(tag: impl Into<String>) -> Self {
        Self::new_with_id(tag, SystemIdGenerator.generate())
    }

    /// 使用调用方已分配的持久身份构造节点，不产生额外随机身份。
    pub fn new_with_id(tag: impl Into<String>, id: UiNodeId) -> Self {
        let tag = tag.into();
        Self {
            id,
            resource_instance: None,
            name: format!("{}-{id}", tag.to_ascii_lowercase()),
            tag,
            text: String::new(),
            visible: true,
            attributes: BTreeMap::new(),
            children: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum UiBehaviorTarget {
    Widget { node: UiNodeId },
}
impl UiBehaviorTarget {
    pub fn node(&self) -> UiNodeId {
        match *self {
            Self::Widget { node } => node,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn node_codec_rejects_duplicate_attributes_and_unknown_fields() {
        let node: UiLayoutNode<String> = UiLayoutNode::new("Label");
        let wire = serde_json::to_string(&node).unwrap();
        let duplicate = wire.replace(
            "\"attributes\":{}",
            "\"attributes\":{\"a\":\"1\",\"a\":\"2\"}",
        );
        assert_ne!(wire, duplicate);
        assert!(serde_json::from_str::<UiLayoutNode<String>>(&duplicate).is_err());
        let unknown = wire.replacen('{', "{\"unexpected\":true,", 1);
        assert!(serde_json::from_str::<UiLayoutNode<String>>(&unknown).is_err());
        let decoded: UiLayoutNode<String> = serde_json::from_str(&wire).unwrap();
        assert_eq!(decoded, node);
        assert_eq!(serde_json::to_string(&decoded).unwrap(), wire);
    }
}
