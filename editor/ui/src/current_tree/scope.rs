//! Allocation-free preflight over references in the paid request. Every
//! subtree total comes from the validated source, even for a deep retirement.
use super::measure::Weight;
use super::*;
use cell_semantics::{SemanticRef, SemanticValue as V};
#[derive(Default)]
pub(crate) struct TreeScope {
    pub(crate) nodes: u64,
    pub(crate) edges: u64,
    pub(crate) record_bytes: u64,
    pub(crate) work: u64,
    pub(crate) ancestors: usize,
}
pub(super) fn lookup(
    root: &UiOwningWorking,
    r: &SemanticRef,
) -> Result<UiNodeId, ProjectCommandError> {
    effect::widget_id(root.asset, r)
        .filter(|id| root.tree.weights.get(id).is_some())
        .ok_or_else(|| invalid("missing current widget scope"))
}
impl CurrentTreeIndex {
    pub(crate) fn depth(&self, child: UiNodeId) -> usize {
        // Read the actual parent chain. Reparenting never rebases per-node
        // absolute depths in the moved subtree.
        std::iter::successors(self.parent(child), |&p| self.parent(p)).count()
    }
    fn weight(&self, id: UiNodeId) -> NodeWeights {
        *self.weights.get(&id).expect("validated UI source")
    }
}
impl TreeScope {
    fn edit(
        &mut self,
        tree: &CurrentTreeIndex,
        id: UiNodeId,
    ) -> Result<UiNodeId, ProjectCommandError> {
        let edge = tree
            .placement(id)
            .ok_or_else(|| invalid("root lacks incoming edge"))?;
        self.record_bytes +=
            2048 + (tree.weight(id).own.bytes + tree.weight(edge.parent).own.bytes) as u64;
        self.edges += 1;
        self.ancestors += 2 * tree.depth(id);
        Ok(edge.parent)
    }
    fn retire(&mut self, tree: &CurrentTreeIndex, id: UiNodeId) -> Result<(), ProjectCommandError> {
        let parent = tree
            .parent(id)
            .ok_or_else(|| invalid("cannot retire UI root"))?;
        let w = tree.weight(id).subtree;
        self.nodes += w.nodes as u64;
        self.edges += w.nodes as u64;
        self.record_bytes += (w.bytes + w.nodes * 1024 + tree.weight(parent).own.bytes) as u64;
        self.ancestors +=
            w.nodes * (tree.depth(id) + w.nodes - 1).min(LayoutBudget::default().max_depth) * 2;
        Ok(())
    }
}
impl TreePlan {
    pub(crate) fn scope(
        root: &UiOwningWorking,
        r: &SemanticActionRequest,
    ) -> Result<TreeScope, ProjectCommandError> {
        let mut scope = TreeScope::default();
        let target = lookup(root, &r.target)?;
        let tree = &root.tree;
        let w = tree.weight(target);
        match r.operation.as_str() {
            "ui.widget_create" | "ui.widget_replace_content" => {
                let parent = root.raw_node(target).expect("validated scope");
                let (name_bytes, default_name) = match r.arguments.get("ui.name") {
                    Some(V::Text(v)) => (v.len(), false),
                    _ => (64, true),
                };
                let single = match r.arguments.get("ui.widget_kind") {
                    Some(V::Text(v)) => cell_ui_eui::with_author_registry(|reg| {
                        crate::layout_document::author_widget_tag_ref(reg, v)
                            .and_then(|tag| reg.descriptor_ref(tag))
                            .is_none_or(|d| {
                                d.child_policy == eui::declarative::WidgetChildPolicy::Single
                            })
                    }),
                    _ => true,
                };
                let born = 1 + usize::from(single);
                scope.nodes = born as u64;
                scope.edges = born as u64;
                scope.record_bytes = (w.own.bytes + 1024 + born * 1024 + 6 * name_bytes) as u64;
                scope.ancestors = born * (tree.depth(target) + 2) * 2;
                if default_name || single {
                    scope.work += root.names.len() as u64 * (1 + u64::from(single));
                }
                let replace = r.operation.as_str() == "ui.widget_replace_content";
                if !replace
                    && !r.arguments.contains_key("ui.slot")
                    && cell_ui_eui::with_author_registry(|reg| {
                        reg.layout_descriptor(&parent.tag)
                            .is_some_and(|d| d.child_slot == eui::declarative::SlotParentKind::Grid)
                    })
                {
                    scope.work += tree.degree(target) as u64;
                }
                if replace {
                    // Only content containers accept replace; a valid one has
                    // zero or one child. No sibling scan before admission.
                    if tree.degree(target) > 1 {
                        return Err(invalid("replacement requires a content container"));
                    }
                    if let Some(link) = tree.children(target).next() {
                        scope.retire(tree, link.child)?;
                    }
                }
            }
            "ui.widget_delete" => match r.arguments.get("ui.nodes") {
                None => scope.retire(tree, target)?,
                Some(V::List(list)) if !list.is_empty() => {
                    for value in list {
                        let V::Reference(r) = value else {
                            return Err(invalid("invalid UI deletion reference"));
                        };
                        scope.retire(tree, lookup(root, r)?)?;
                    }
                    // Repeated/overlapping selection retires each record once.
                    let Weight { nodes, bytes, .. } = tree.weight(root.root()).subtree;
                    scope.nodes = scope.nodes.min(nodes as u64);
                    scope.edges = scope.edges.min(nodes as u64);
                    scope.record_bytes = scope.record_bytes.min((2 * bytes + 1024 * nodes) as u64);
                    scope.ancestors = scope
                        .ancestors
                        .min(nodes * LayoutBudget::default().max_depth * 2);
                }
                _ => return Err(invalid("invalid UI deletion selection")),
            },
            "ui.widget_reparent" | "ui.widget_reorder" => {
                let old = scope.edit(tree, target)?;
                let parent = if r.operation.as_str() == "ui.widget_reparent" {
                    let Some(V::Reference(r)) = r.arguments.get("ui.parent") else {
                        return Err(invalid("missing UI parent"));
                    };
                    let parent = lookup(root, r)?;
                    scope.record_bytes += tree.weight(parent).own.bytes as u64;
                    scope.work += w.subtree.nodes as u64;
                    scope.ancestors += tree.depth(parent) + 1;
                    parent
                } else {
                    old
                };
                scope.work += tree.degree(parent) as u64;
            }
            "ui.layout_set" => match r.arguments.get("ui.edits") {
                None => {
                    scope.edit(tree, target)?;
                }
                Some(V::List(list)) => {
                    for v in list {
                        let V::Object(o) = v else {
                            return Err(invalid("invalid UI layout edit"));
                        };
                        let Some(V::Reference(r)) = o.get("ui.node") else {
                            return Err(invalid("missing layout edit widget"));
                        };
                        scope.edit(tree, lookup(root, r)?)?;
                    }
                }
                _ => return Err(invalid("invalid UI layout selection")),
            },
            _ => return Err(invalid("unknown UI tree scope")),
        }
        scope.work = (1 + scope.work + scope.ancestors as u64 + scope.nodes + scope.edges)
            * (1 + tree.edges.height().max(root.names.height()) as u64);
        Ok(scope)
    }
}

pub(super) fn wire_id(
    value: &serde_json::Value,
    key: &str,
) -> Result<UiNodeId, ProjectCommandError> {
    value
        .get(key)
        .and_then(|v| v.as_str())
        .and_then(effect::canonical_id)
        .ok_or_else(|| invalid("invalid UI tree record address"))
}
pub(super) fn wire_steps(
    records: &serde_json::Value,
) -> Result<&[serde_json::Value], ProjectCommandError> {
    records
        .get("steps")
        .and_then(|s| s.as_array())
        .map(Vec::as_slice)
        .ok_or_else(|| invalid("missing UI tree steps"))
}
impl TreePlan {
    /// Only cached owner fields and the paid wire are inspected. Inserted
    /// parents may themselves be in this batch. Bound their depth by the
    /// deepest existing endpoint plus the number of fresh edge records.
    pub(crate) fn transition_scope(
        root: &UiOwningWorking,
        records: &serde_json::Value,
        reverse: bool,
    ) -> Result<TreeScope, ProjectCommandError> {
        let mut scope = TreeScope::default();
        let mut deepest = 0;
        let mut born_edges = 0;
        let tree = &root.tree;
        let (old, new) = if reverse {
            ("after", "before")
        } else {
            ("before", "after")
        };
        for step in wire_steps(records)? {
            match step.get("kind").and_then(|v| v.as_str()) {
                Some("node") => {
                    scope.nodes += 1;
                    let id = wire_id(step, "id")?;
                    if let Some(w) = tree.weights.get(&id) {
                        scope.record_bytes += w.own.bytes as u64;
                    }
                }
                Some("edge") => {
                    scope.edges += 1;
                    let id = wire_id(step, "child")?;
                    let before = step
                        .get(old)
                        .ok_or_else(|| invalid("missing UI edge image"))?;
                    let after = step
                        .get(new)
                        .ok_or_else(|| invalid("missing UI edge image"))?;
                    if before.is_null() {
                        born_edges += 1;
                    }
                    for image in [before, after] {
                        if image.is_null() {
                            continue;
                        }
                        let parent = wire_id(image, "parent")?;
                        if let Some(w) = tree.weights.get(&parent) {
                            deepest = deepest.max(tree.depth(parent) + 1);
                            scope.record_bytes += w.own.bytes as u64;
                        }
                    }
                    if let Some(w) = tree.weights.get(&id) {
                        scope.record_bytes += w.own.bytes as u64;
                        if before.get("parent") != after.get("parent") && !after.is_null() {
                            scope.work += w.subtree.nodes as u64;
                        }
                    }
                    scope.record_bytes += 2048;
                }
                _ => return Err(invalid("unknown UI tree step")),
            }
        }
        // Multiple known-parent moves can lengthen the path as well; the
        // canonical producer emits one such move per reparent operation.
        let height = (deepest + born_edges).min(LayoutBudget::default().max_depth);
        scope.ancestors += (scope.nodes as usize + 2 * scope.edges as usize) * (height + 1);
        scope.work += (1 + scope.ancestors as u64 + scope.nodes + scope.edges)
            * (1 + tree.edges.height() as u64);
        Ok(scope)
    }
}

impl TreeScope {
    /// Read each selected root once. A selected ancestor subsumes the nested
    /// selection even when the request lists descendants first.
    pub(crate) fn copy_sources(
        root: &UiOwningWorking,
        request: &SemanticActionRequest,
    ) -> Result<BTreeSet<UiNodeId>, ProjectCommandError> {
        let target = lookup(root, &request.target)?;
        let mut ids = BTreeSet::new();
        if request.operation.as_str() == "ui.widget_paste" {
            let Some(V::Reference(source)) = request.arguments.get("ui.source") else {
                return Err(invalid("missing UI paste source"));
            };
            ids.insert(lookup(root, source)?);
        } else {
            match (
                request.arguments.get("ui.nodes"),
                request.arguments.get("ui.edits"),
            ) {
                (None, None) => {
                    ids.insert(target);
                }
                (Some(V::List(rows)), None) | (None, Some(V::List(rows))) => {
                    let edits = request.arguments.contains_key("ui.edits");
                    for row in rows {
                        let reference = match row {
                            V::Reference(r) if !edits => r,
                            V::Object(fields) if edits => {
                                let Some(V::Reference(r)) = fields.get("ui.node") else {
                                    return Err(invalid("missing UI duplicate edit widget"));
                                };
                                r
                            }
                            _ => return Err(invalid("invalid UI duplicate entry")),
                        };
                        ids.insert(lookup(root, reference)?);
                    }
                }
                _ => return Err(invalid("invalid UI duplicate selection")),
            }
        }
        ids.remove(&root.root());
        if ids.is_empty() {
            return Err(invalid("copy requires non-root widgets"));
        }
        Ok(ids
            .iter()
            .copied()
            .filter(|id| {
                !std::iter::successors(root.tree.parent(*id), |p| root.tree.parent(*p))
                    .any(|p| ids.contains(&p))
            })
            .collect())
    }
    pub(crate) fn copy_destination(&mut self, root: &UiOwningWorking, parent: UiNodeId) {
        let tree = &root.tree;
        self.record_bytes += tree.weight(parent).own.bytes as u64;
        // Destination placement and source order inspect sibling identities,
        // never the siblings' fields or descendant records.
        for p in std::iter::successors(Some(parent), |id| tree.parent(*id)) {
            self.work += 1 + tree.degree(p) as u64;
        }
    }
}
