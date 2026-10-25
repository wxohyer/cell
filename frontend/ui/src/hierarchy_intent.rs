//! 根据不可变的 UI 作者布局文档规划层级拖放意图。
use editor_ui_shared::hierarchy_intent::HierarchyPlacement;
#[allow(unused_imports)]
use ui_editor::layout_document::IntoStoredSlot;
use ui_editor::{UiNodeId, layout_document::LayoutDocument};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// 层级移动计划；只描述目标位置，不直接修改作者文档。
pub struct UiHierarchyMove {
    pub source: UiNodeId,
    pub parent: UiNodeId,
    /// 从原兄弟列表移除源节点后计算的插入索引。
    pub index: usize,
    pub reorder: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiDropDecision {
    RootCannotMove,
    Move(UiHierarchyMove),
}

/// 根据放置位置规划同父重排或重新设父级；最终领域校验与执行交给正式命令。
pub fn plan_drop(
    document: &LayoutDocument,
    source: UiNodeId,
    target: UiNodeId,
    placement: HierarchyPlacement,
) -> Option<UiDropDecision> {
    if source == target {
        return None;
    }
    if source == document.root {
        return Some(UiDropDecision::RootCannotMove);
    }
    let old_parent = document.parent_of(source)?;
    let parent = if placement == HierarchyPlacement::Inside {
        target
    } else {
        document.parent_of(target)?
    };
    let children = &document.node(parent)?.children;
    let mut index = if placement == HierarchyPlacement::Inside {
        children.len()
    } else {
        children.iter().position(|child| child.child == target)?
            + usize::from(placement == HierarchyPlacement::After)
    };
    let reorder = old_parent == parent;
    if reorder && children.iter().position(|child| child.child == source)? < index {
        index -= 1;
    }
    Some(UiDropDecision::Move(UiHierarchyMove {
        source,
        parent,
        index,
        reorder,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{WidgetFactoryRegistry, layout::AnchorSlot};
    use ui_editor::layout_document::{LayoutBudget, UiLayoutNode};

    #[test]
    fn reorder_then_reparent_uses_author_child_order() {
        let registry = WidgetFactoryRegistry::new();
        let mut doc = LayoutDocument::new("Hierarchy", UiLayoutNode::new("AnchorPanel"));
        let first = doc
            .add_node(
                doc.root,
                0,
                UiLayoutNode::new("Button"),
                AnchorSlot::default().into_stored(),
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        let second = doc
            .add_node(
                doc.root,
                1,
                UiLayoutNode::new("Button"),
                AnchorSlot::default().into_stored(),
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        let third = doc
            .add_node(
                doc.root,
                2,
                UiLayoutNode::new("Button"),
                AnchorSlot::default().into_stored(),
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        let group = doc
            .add_node(
                doc.root,
                3,
                UiLayoutNode::new("VBox"),
                AnchorSlot::default().into_stored(),
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        assert_eq!(
            plan_drop(&doc, first, third, HierarchyPlacement::After),
            Some(UiDropDecision::Move(UiHierarchyMove {
                source: first,
                parent: doc.root,
                index: 2,
                reorder: true,
            }))
        );
        assert_eq!(
            plan_drop(&doc, doc.root, second, HierarchyPlacement::Before),
            Some(UiDropDecision::RootCannotMove)
        );
        assert_eq!(
            plan_drop(&doc, second, group, HierarchyPlacement::Inside),
            Some(UiDropDecision::Move(UiHierarchyMove {
                source: second,
                parent: group,
                index: 0,
                reorder: false,
            }))
        );
        assert!(plan_drop(&doc, first, first, HierarchyPlacement::Inside).is_none());
    }
}
