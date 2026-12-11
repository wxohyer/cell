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

/// 判断 `candidate` 是否为 `ancestor` 本身或其后代（带步数上限防异常环死循环）。
fn is_self_or_descendant(
    document: &SceneDocument,
    candidate: SceneEntityId,
    ancestor: SceneEntityId,
) -> bool {
    let mut current = Some(candidate);
    let max_steps = document.entities.len().saturating_add(1);
    for _ in 0..max_steps {
        let Some(id) = current else {
            return false;
        };
        if id == ancestor {
            return true;
        }
        current = document.entities.get(&id).and_then(|entity| entity.parent);
    }
    false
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
    if let Some(parent_id) = parent
        && is_self_or_descendant(document, parent_id, source)
    {
        return None;
    }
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
    if reorder {
        let old_index = siblings.iter().position(|id| *id == source)?;
        if old_index < index {
            index -= 1;
        }
        if old_index == index {
            return None;
        }
    }
    Some(SceneHierarchyMove {
        source,
        parent,
        index,
        reorder,
    })
}

/// 多实体原子层级拖放的纯规划结果。
/// `index` 为移除拖拽源之前在目标兄弟列表中的基准插入位置（与 `scene.entities_reparent` 合同一致）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneHierarchyBatchMove {
    pub sources: Vec<SceneEntityId>,
    pub parent: Option<SceneEntityId>,
    pub index: usize,
}

fn filter_top_level_drop_sources(
    document: &SceneDocument,
    sources: &[SceneEntityId],
) -> Vec<SceneEntityId> {
    let mut unique = Vec::new();
    for &id in sources {
        if document.entities.contains_key(&id) && !unique.contains(&id) {
            unique.push(id);
        }
    }
    // 剔除其祖先也在本次拖拽集合中的实体，避免父子节点重复移动。
    unique
        .iter()
        .copied()
        .filter(|&id| {
            !unique
                .iter()
                .any(|&other| other != id && is_self_or_descendant(document, id, other))
        })
        .collect()
}

/// 规划多实体原子层级拖放：过滤被选中的子孙节点，若目标落在任意源子树内则整体拒绝。
pub fn plan_drop_batch(
    document: &SceneDocument,
    sources: &[SceneEntityId],
    target: SceneEntityId,
    placement: HierarchyPlacement,
) -> Option<SceneHierarchyBatchMove> {
    let top_level = filter_top_level_drop_sources(document, sources);
    if top_level.is_empty() || top_level.contains(&target) {
        return None;
    }
    let parent = if placement == HierarchyPlacement::Inside {
        Some(target)
    } else {
        document.entities.get(&target)?.parent
    };
    if parent.is_some_and(|parent_id| {
        top_level
            .iter()
            .any(|&src| is_self_or_descendant(document, parent_id, src))
    }) {
        return None;
    }
    let siblings = match parent {
        Some(id) => &document.entities.get(&id)?.children,
        None => &document.roots,
    };
    let index = if placement == HierarchyPlacement::Inside {
        siblings.len()
    } else {
        siblings.iter().position(|id| *id == target)?
            + usize::from(placement == HierarchyPlacement::After)
    };
    Some(SceneHierarchyBatchMove {
        sources: top_level,
        parent,
        index,
    })
}

/// 过滤被选中的子孙节点，仅保留顶层拖拽源，并按顺序规划多实体层级拖放。
/// 若目标父级落在任意拖拽源的子树内，则整体拒绝（返回空列表）。
pub fn plan_drop_many(
    document: &SceneDocument,
    sources: &[SceneEntityId],
    target: SceneEntityId,
    placement: HierarchyPlacement,
) -> Vec<SceneHierarchyMove> {
    let Some(batch) = plan_drop_batch(document, sources, target, placement) else {
        return Vec::new();
    };
    batch
        .sources
        .into_iter()
        .filter_map(|source| plan_drop(document, source, target, placement))
        .collect()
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

    #[test]
    fn plan_drop_rejects_descendant_cycles_and_noop_reorders() {
        let mut ids = cell_id::SystemIdGenerator;
        let mut document = SceneDocument::new("CycleGuard");
        let root_a = document.create_entity(&mut ids, None, "A").unwrap();
        let child_a1 = document.create_entity(&mut ids, Some(root_a), "A1").unwrap();
        let grandchild = document
            .create_entity(&mut ids, Some(child_a1), "A1a")
            .unwrap();
        let root_b = document.create_entity(&mut ids, None, "B").unwrap();
        let root_c = document.create_entity(&mut ids, None, "C").unwrap();

        // 拖到自己的直接子节点或孙节点内部/前后均须被提前拦截
        assert!(plan_drop(&document, root_a, child_a1, HierarchyPlacement::Inside).is_none());
        assert!(plan_drop(&document, root_a, grandchild, HierarchyPlacement::Inside).is_none());
        assert!(plan_drop(&document, root_a, grandchild, HierarchyPlacement::Before).is_none());
        assert!(plan_drop(&document, root_a, grandchild, HierarchyPlacement::After).is_none());

        // 同父级无变化位置（A 已经在 B 之前，拖到 B 之前为无操作）应返回 None
        assert!(plan_drop(&document, root_a, root_b, HierarchyPlacement::Before).is_none());
        // 拖到 B 之后则有效
        let valid = plan_drop(&document, root_a, root_b, HierarchyPlacement::After).unwrap();
        assert!(valid.reorder);
        assert_eq!(valid.index, 1);

        // 多选拖拽：同时选中 root_a 与其子节点 child_a1 拖入 root_b，只保留顶层 root_a
        let many = plan_drop_many(
            &document,
            &[root_a, child_a1],
            root_b,
            HierarchyPlacement::Inside,
        );
        assert_eq!(many.len(), 1);
        assert_eq!(many[0].source, root_a);
        assert_eq!(many[0].parent, Some(root_b));

        // 批量规划：选中 [root_a, root_b] 拖到 root_c 之后，返回原始基准插入索引 3
        let batch = plan_drop_batch(
            &document,
            &[root_a, child_a1, root_b],
            root_c,
            HierarchyPlacement::After,
        )
        .unwrap();
        assert_eq!(batch.sources, vec![root_a, root_b]);
        assert_eq!(batch.parent, None);
        assert_eq!(batch.index, 3);

        // 多选拖拽到任意源的后代时整体拒绝
        assert!(
            plan_drop_batch(
                &document,
                &[root_a, root_b],
                grandchild,
                HierarchyPlacement::Inside
            )
            .is_none()
        );
        assert!(
            plan_drop_many(
                &document,
                &[root_a, root_b],
                grandchild,
                HierarchyPlacement::Inside
            )
            .is_empty()
        );
    }
}
