//! UI hierarchy drops resolved against an immutable author layout document.
use editor_ui_shared::hierarchy_intent::HierarchyPlacement;
#[allow(unused_imports)]
use ui_editor::layout_document::IntoStoredSlot;
use ui_editor::{UiNodeId, layout_document::LayoutDocument};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiHierarchyMove {
    pub source: UiNodeId,
    pub parent: UiNodeId,
    /// Index after removing the source from its former siblings.
    pub index: usize,
    pub reorder: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiDropDecision {
    RootCannotMove,
    Move(UiHierarchyMove),
}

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
