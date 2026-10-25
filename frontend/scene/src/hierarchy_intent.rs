//! 根据已授权、不可变的文档视图规划 Scene 层级拖放。
use cell_3d::document::{SceneDocument, SceneEntityId};
use editor_ui_shared::hierarchy_intent::HierarchyPlacement;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// 层级拖放的纯规划结果，描述源实体、新父级及移除源后的顺序，不直接写文档。
pub struct SceneHierarchyMove {
    pub source: SceneEntityId,
    pub parent: Option<SceneEntityId>,
    /// 从原兄弟集合移除源节点后计算的插入索引。
    pub index: usize,
    pub reorder: bool,
}

pub fn plan_drop(
    document: &SceneDocument,
    source: SceneEntityId,
    target: SceneEntityId,
    placement: HierarchyPlacement,
) -> Option<SceneHierarchyMove> {
    if source == target {
        return None;
    }
    let old_parent = document.entities.get(&source)?.parent;
    let parent = if placement == HierarchyPlacement::Inside {
        Some(target)
    } else {
        document.entities.get(&target)?.parent
    };
    let siblings = match parent {
        Some(id) => &document.entities.get(&id)?.children,
        None => &document.roots,
    };
    let mut index = if placement == HierarchyPlacement::Inside {
        siblings.len()
    } else {
        siblings.iter().position(|id| *id == target)?
            + usize::from(placement == HierarchyPlacement::After)
    };
    let reorder = old_parent == parent;
    if reorder && siblings.iter().position(|id| *id == source)? < index {
        index -= 1;
    }
    Some(SceneHierarchyMove {
        source,
        parent,
        index,
        reorder,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_parent_and_nested_drops_use_post_removal_indices() {
        let mut ids = cell_id::SystemIdGenerator;
        let mut document = SceneDocument::new("Hierarchy");
        let first = document.create_entity(&mut ids, None, "First").unwrap();
        let middle = document.create_entity(&mut ids, None, "Middle").unwrap();
        let last = document.create_entity(&mut ids, None, "Last").unwrap();
        let reorder = plan_drop(&document, first, last, HierarchyPlacement::After).unwrap();
        assert_eq!(reorder.parent, None);
        assert_eq!(reorder.index, 2);
        assert!(reorder.reorder);
        document.reorder(first, reorder.index).unwrap();
        assert_eq!(document.roots, [middle, last, first]);

        let nested = plan_drop(&document, middle, first, HierarchyPlacement::Inside).unwrap();
        assert_eq!(nested.parent, Some(first));
        assert_eq!(nested.index, 0);
        assert!(!nested.reorder);
        document
            .reparent(middle, nested.parent, nested.index)
            .unwrap();
        assert_eq!(document.entities[&middle].parent, Some(first));
        assert!(plan_drop(&document, first, first, HierarchyPlacement::Inside).is_none());
    }
}
