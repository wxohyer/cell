//! Prepared UI data and shared structural validation.
//!
//! A runtime tree has no editor selection, ProjectSession, Widget, undo history or
//! author Blueprint body. Domain bindings/programs are supplied by the Player.
//! EUI validates widget, style and numeric Slot semantics at the adapter boundary.
use crate::{LayoutBudget, UiLayoutNode, UiNodeId, UiPublicSlot, UiPublicSlotId};
use std::collections::{BTreeMap, BTreeSet};

/// Platform-neutral tree after publication has resolved its resource references.
/// The strict publication wire is owned by `runtime_codec`, separately from author data.
#[derive(Clone, Debug, PartialEq)]
pub struct UiRuntimeData<R> {
    pub plot_curves: Vec<crate::plot::PlotCurveBinding>,
    pub property_bindings: Vec<crate::binding::UiPropertyBinding>,
    pub root: UiNodeId,
    pub nodes: BTreeMap<UiNodeId, UiLayoutNode<R>>,
    pub stylesheet: String,
    pub public_slots: BTreeMap<UiPublicSlotId, UiPublicSlot>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiStructureError {
    pub field: &'static str,
    pub reason: String,
}
impl std::fmt::Display for UiStructureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.field, self.reason)
    }
}
impl std::error::Error for UiStructureError {}
pub(crate) fn error(field: &'static str, reason: impl Into<String>) -> UiStructureError {
    UiStructureError {
        field,
        reason: reason.into(),
    }
}

/// The common rooted-tree identity and text budget contract. This deliberately
/// does not duplicate EUI widget descriptors, CSS or layout constraint rules.
pub fn validate_structure<R>(
    root: UiNodeId,
    nodes: &BTreeMap<UiNodeId, UiLayoutNode<R>>,
    title: &str,
    stylesheet: &str,
    budget: LayoutBudget,
) -> Result<(), UiStructureError> {
    if nodes.is_empty() || nodes.len() > budget.max_nodes {
        return Err(error("nodes", "node budget exceeded or empty graph"));
    }
    if !nodes.contains_key(&root) {
        return Err(error("root", "root does not exist"));
    }
    let mut text_bytes = title
        .len()
        .checked_add(stylesheet.len())
        .ok_or_else(|| error("text", "text budget overflow"))?;
    if text_bytes > budget.max_text_bytes {
        return Err(error("text", "text budget exceeded"));
    }
    let mut parents = BTreeSet::new();
    let mut names = BTreeSet::new();
    let mut edges = 0usize;
    for (id, node) in nodes {
        if *id != node.id {
            return Err(error("node.id", "map key differs from node identity"));
        }
        if node.name.is_empty() || !names.insert(node.name.as_str()) {
            return Err(error(
                "node.name",
                "author names must be nonempty and unique",
            ));
        }
        if node.attributes.len() > budget.max_attributes_per_node {
            return Err(error("attributes", "attribute budget exceeded"));
        }
        for length in [node.tag.len(), node.name.len(), node.text.len()]
            .into_iter()
            .chain(node.attributes.iter().flat_map(|(k, v)| [k.len(), v.len()]))
        {
            text_bytes = text_bytes
                .checked_add(length)
                .ok_or_else(|| error("text", "text budget overflow"))?;
            if text_bytes > budget.max_text_bytes {
                return Err(error("text", "text budget exceeded"));
            }
        }
        edges = edges
            .checked_add(node.children.len())
            .ok_or_else(|| error("children", "edge budget overflow"))?;
        if edges >= nodes.len() {
            return Err(error("children", "too many edges for a single rooted tree"));
        }
        for link in &node.children {
            if link.child == root {
                return Err(error("root", "root cannot have an incoming slot"));
            }
            if !nodes.contains_key(&link.child) {
                return Err(error("children", "child identity does not exist"));
            }
            if !parents.insert(link.child) {
                return Err(error("children", "child has multiple incoming edges"));
            }
        }
    }
    if edges != nodes.len() - 1 {
        return Err(error("children", "orphan nodes are not allowed"));
    }
    let mut visited = BTreeSet::new();
    let mut pending = vec![(root, 0usize)];
    while let Some((id, depth)) = pending.pop() {
        if depth > budget.max_depth {
            return Err(error("children", "tree depth budget exceeded"));
        }
        if !visited.insert(id) {
            return Err(error("children", "cycle detected"));
        }
        for link in nodes[&id].children.iter().rev() {
            pending.push((link.child, depth + 1));
        }
    }
    if visited.len() != nodes.len() {
        return Err(error("children", "unreachable cycle or orphan"));
    }
    Ok(())
}
impl<R> UiRuntimeData<R> {
    /// Converts only resource identities. All persisted UI identity, appearance,
    /// caller topology and constructor contracts remain intact.
    pub fn try_map_resources<S, E>(
        &self,
        mut map: impl FnMut(&R) -> Result<S, E>,
    ) -> Result<UiRuntimeData<S>, E> {
        let nodes = self
            .nodes
            .iter()
            .map(|(id, node)| {
                let resource_instance = node
                    .resource_instance
                    .as_ref()
                    .map(|instance| {
                        Ok::<_, E>(crate::UiResourceInstance {
                            instance: instance.instance,
                            resource: map(&instance.resource)?,
                            properties: instance.properties.clone(),
                        })
                    })
                    .transpose()?;
                Ok((
                    *id,
                    UiLayoutNode {
                        id: node.id,
                        resource_instance,
                        tag: node.tag.clone(),
                        name: node.name.clone(),
                        text: node.text.clone(),
                        visible: node.visible,
                        attributes: node.attributes.clone(),
                        children: node.children.clone(),
                    },
                ))
            })
            .collect::<Result<_, E>>()?;
        Ok(UiRuntimeData {
            plot_curves: self.plot_curves.clone(),
            property_bindings: self.property_bindings.clone(),
            root: self.root,
            nodes,
            stylesheet: self.stylesheet.clone(),
            public_slots: self.public_slots.clone(),
        })
    }
    pub fn validate_structure(&self, budget: LayoutBudget) -> Result<(), UiStructureError> {
        validate_structure(self.root, &self.nodes, "", &self.stylesheet, budget)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChildLink, StoredSlot};

    fn tree() -> UiRuntimeData<()> {
        let mut root = UiLayoutNode::new("OverlayPanel");
        let child = UiLayoutNode::new("Label");
        root.children.push(ChildLink {
            public_slot: None,
            child: child.id,
            slot: StoredSlot::grid(0, 0),
        });
        UiRuntimeData {
            root: root.id,
            nodes: BTreeMap::from([(root.id, root), (child.id, child)]),
            stylesheet: String::new(),
            public_slots: BTreeMap::new(),
            plot_curves: vec![],
            property_bindings: vec![],
        }
    }

    #[test]
    fn rejects_identity_topology_and_budgets_without_eui() {
        let original = tree();
        assert!(original.validate_structure(LayoutBudget::default()).is_ok());
        let child = original.nodes[&original.root].children[0].child;
        let mut wrong = original.clone();
        wrong.nodes.get_mut(&child).unwrap().id = wrong.root;
        assert_eq!(
            wrong
                .validate_structure(Default::default())
                .unwrap_err()
                .field,
            "node.id"
        );
        let mut orphan = original.clone();
        orphan.nodes.get_mut(&orphan.root).unwrap().children.clear();
        assert_eq!(
            orphan
                .validate_structure(Default::default())
                .unwrap_err()
                .field,
            "children"
        );
        let mut cyclic = original.clone();
        cyclic.nodes.get_mut(&cyclic.root).unwrap().children[0].child = cyclic.root;
        assert_eq!(
            cyclic
                .validate_structure(Default::default())
                .unwrap_err()
                .field,
            "root"
        );
        assert!(
            original
                .validate_structure(LayoutBudget {
                    max_depth: 0,
                    ..Default::default()
                })
                .is_err()
        );
        assert!(
            original
                .validate_structure(LayoutBudget {
                    max_text_bytes: 1,
                    ..Default::default()
                })
                .is_err()
        );
    }

    #[test]
    fn rejects_disconnected_cycle_even_with_tree_edge_count() {
        let mut root: UiLayoutNode<()> = UiLayoutNode::new("OverlayPanel");
        root.name = "root".into();
        let mut a = UiLayoutNode::new("OverlayPanel");
        let mut b = UiLayoutNode::new("OverlayPanel");
        a.children.push(ChildLink {
            public_slot: None,
            child: b.id,
            slot: StoredSlot::grid(0, 0),
        });
        b.children.push(ChildLink {
            public_slot: None,
            child: a.id,
            slot: StoredSlot::grid(0, 0),
        });
        let root_id = root.id;
        let nodes = BTreeMap::from([(root.id, root), (a.id, a), (b.id, b)]);
        assert_eq!(
            validate_structure(root_id, &nodes, "", "", Default::default())
                .unwrap_err()
                .reason,
            "unreachable cycle or orphan"
        );
    }
}
