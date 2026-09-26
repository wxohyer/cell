//! Scene entity tree projection for the shared hierarchy Widget.
use std::collections::{BTreeMap, BTreeSet};

use cell_3d::document::SceneDocument;
use eui::{IconRef, TreeNode, TreeNodeIcon};

pub fn roots(document: &SceneDocument) -> Vec<TreeNode> {
    let mut stack: Vec<_> = document.roots.iter().rev().map(|id| (*id, false)).collect();
    let mut visited = BTreeSet::new();
    let mut built = BTreeMap::new();
    while let Some((id, exit)) = stack.pop() {
        let Some(entity) = document.entities.get(&id) else {
            continue;
        };
        if exit {
            let mut node = TreeNode::new(&entity.name)
                .with_key(id.to_string())
                .with_icon(TreeNodeIcon::reference(IconRef::from_static(
                    "cell/resources/component",
                )));
            node.children = entity
                .children
                .iter()
                .filter_map(|id| built.remove(id))
                .collect();
            built.insert(id, node);
        } else if visited.insert(id) {
            stack.push((id, true));
            stack.extend(entity.children.iter().rev().map(|id| (*id, false)));
        }
    }
    document
        .roots
        .iter()
        .filter_map(|id| built.remove(id))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roots_preserve_author_order_and_child_identity() {
        let mut ids = cell_id::SystemIdGenerator;
        let mut document = SceneDocument::new("Hierarchy");
        let first = document.create_entity(&mut ids, None, "First").unwrap();
        let child = document
            .create_entity(&mut ids, Some(first), "Child")
            .unwrap();
        let second = document.create_entity(&mut ids, None, "Second").unwrap();
        let nodes = roots(&document);
        assert_eq!(
            nodes
                .iter()
                .map(|node| node.key.clone())
                .collect::<Vec<_>>(),
            vec![first.to_string(), second.to_string()]
        );
        assert_eq!(nodes[0].children[0].key, child.to_string());
    }
}
