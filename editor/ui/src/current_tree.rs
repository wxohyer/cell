//! Current UI topology. Node fields and parent-owned child links have distinct
//! stable addresses. A sibling insertion copies only its adjacent links and AVL paths.
use super::*;
use crate::layout_document::{ChildLink, StoredSlot};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
#[path = "current_tree/plan.rs"]
mod plan;
pub(crate) use plan::TreePlan;
#[path = "current_tree/measure.rs"]
mod measure;
#[path = "current_tree/scope.rs"]
mod scope;
pub(crate) use scope::TreeScope;
#[path = "current_tree/validation_cost.rs"]
mod validation_cost;
use measure::NodeWeights;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EdgePlacement {
    pub(crate) parent: UiNodeId,
    #[serde(deserialize_with = "required_option")]
    pub(crate) previous: Option<UiNodeId>,
    #[serde(deserialize_with = "required_option")]
    pub(crate) next: Option<UiNodeId>,
    pub(crate) link: ChildLink,
}
// A missing exact image/anchor is a malformed record; explicit null is valid.
fn required_option<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    Option::deserialize(d)
}
#[derive(Clone, Default)]
struct Children {
    first: Option<UiNodeId>,
    last: Option<UiNodeId>,
    count: usize,
    projection: Option<Arc<OnceLock<UiLayoutNode>>>,
}

#[derive(Clone, Default)]
pub(crate) struct CurrentTreeIndex {
    edges: Map<UiNodeId, EdgePlacement>,
    weights: Map<UiNodeId, NodeWeights>,
    dock_count: usize,
    grid_count: usize,
    projected_payload: usize,
    projected_parents: usize,
    projected_links: usize,
    parents: Map<UiNodeId, Children>,
    occupied: Map<(UiNodeId, Cell), usize>,
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Cell {
    Grid(u16, u16),
    Dock(cell_ui::StoredDockRegion),
}
impl Cell {
    fn of(slot: StoredSlot) -> Option<Self> {
        match slot {
            StoredSlot::Grid { row, column, .. } => Some(Self::Grid(row, column)),
            StoredSlot::Dock { region, .. } => Some(Self::Dock(region)),
            _ => None,
        }
    }
}
pub(super) fn node_shell(node: &UiLayoutNode) -> UiLayoutNode {
    UiLayoutNode {
        id: node.id,
        name: node.name.clone(),
        tag: node.tag.clone(),
        visible: node.visible,
        text: node.text.clone(),
        attributes: node.attributes.clone(),
        resource_instance: node.resource_instance.clone(),
        children: Vec::new(),
    }
}
impl CurrentTreeIndex {
    pub(crate) fn open(doc: &LayoutDocument) -> Self {
        let mut index = Self::default();
        for (id, node) in &doc.nodes {
            if node.children.is_empty() {
                continue;
            }
            let children = Children {
                first: node.children.first().map(|l| l.child),
                last: node.children.last().map(|l| l.child),
                count: node.children.len(),
                projection: None,
            };
            index.parents = index.parents.inserted(*id, children).0;
            for (i, link) in node.children.iter().enumerate() {
                let edge = EdgePlacement {
                    parent: *id,
                    previous: i.checked_sub(1).map(|p| node.children[p].child),
                    next: node.children.get(i + 1).map(|l| l.child),
                    link: *link,
                };
                index.edges = index.edges.inserted(link.child, edge).0;
                index.count_cell(edge, true);
            }
        }
        index.build_weights(doc);
        index
    }
    pub(crate) fn placement(&self, child: UiNodeId) -> Option<&EdgePlacement> {
        self.edges.get(&child)
    }
    pub(crate) fn parent(&self, child: UiNodeId) -> Option<UiNodeId> {
        self.placement(child).map(|e| e.parent)
    }
    pub(crate) fn degree(&self, parent: UiNodeId) -> usize {
        self.parents.get(&parent).map_or(0, |p| p.count)
    }
    pub(crate) fn children(&self, parent: UiNodeId) -> impl Iterator<Item = ChildLink> + '_ {
        let first = self.parents.get(&parent).and_then(|p| p.first);
        std::iter::successors(first, |child| self.edges.get(child).and_then(|e| e.next)).map(
            |child| {
                self.edges
                    .get(&child)
                    .expect("current child membership")
                    .link
            },
        )
    }
    fn reset_projection(&mut self, parent: UiNodeId, children: &mut Children) {
        if children.projection.is_none() {
            self.projected_payload += self.weights.get(&parent).map_or(0, |w| w.own.native);
            self.projected_parents += 1;
        } else {
            self.projected_links -= self
                .parents
                .get(&parent)
                .expect("existing projected parent")
                .count;
        }
        self.projected_links += children.count;
        children.projection = Some(Arc::new(OnceLock::new()));
    }
    fn retire_parent(&mut self, id: UiNodeId) {
        if let Some(parent) = self.parents.get(&id).filter(|p| p.projection.is_some()) {
            self.projected_parents -= 1;
            self.projected_links -= parent.count;
            // replace_fields has already retired the old row payload.
        }
        self.parents = self.parents.removed(&id).0;
    }
    pub(crate) fn invalidate_node(&mut self, id: UiNodeId) {
        if let Some(mut children) = self
            .parents
            .get(&id)
            .filter(|p| p.count > 0 || p.projection.is_some())
            .cloned()
        {
            self.reset_projection(id, &mut children);
            self.parents = self.parents.inserted(id, children).0;
        }
    }
    /// Short-lived projections in preflight/validation never fill a retained cache.
    pub(crate) fn borrow_or_project<'a>(
        &'a self,
        raw: &'a UiLayoutNode,
    ) -> std::borrow::Cow<'a, UiLayoutNode> {
        let Some(cache) = self
            .parents
            .get(&raw.id)
            .and_then(|p| p.projection.as_ref())
        else {
            return std::borrow::Cow::Borrowed(raw);
        };
        if let Some(node) = cache.get() {
            return std::borrow::Cow::Borrowed(node);
        }
        let mut node = node_shell(raw);
        node.children = self.children(raw.id).collect();
        std::borrow::Cow::Owned(node)
    }
    #[cfg(test)]
    pub(crate) fn projected_rows(&self) -> usize {
        self.parents
            .iter()
            .filter(|(_, p)| p.projection.as_ref().is_some_and(|c| c.get().is_some()))
            .count()
    }
    pub(crate) fn project_node<'a>(&'a self, raw: &'a UiLayoutNode) -> &'a UiLayoutNode {
        let Some(cell) = self
            .parents
            .get(&raw.id)
            .and_then(|p| p.projection.as_ref())
        else {
            return raw;
        };
        cell.get_or_init(|| {
            let mut node = node_shell(raw);
            node.children = self.children(raw.id).collect();
            node
        })
    }
    fn count_cell(&mut self, edge: EdgePlacement, add: bool) {
        let counter = match edge.link.slot {
            StoredSlot::Dock { .. } => &mut self.dock_count,
            StoredSlot::Grid { .. } => &mut self.grid_count,
            _ => return,
        };
        if add {
            *counter += 1
        } else {
            *counter -= 1
        }
        let Some(cell) = Cell::of(edge.link.slot) else {
            return;
        };
        let key = (edge.parent, cell);
        let count = self.occupied.get(&key).copied().unwrap_or(0);
        self.occupied = if add {
            self.occupied.inserted(key, count + 1).0
        } else if count <= 1 {
            self.occupied.removed(&key).0
        } else {
            self.occupied.inserted(key, count - 1).0
        };
    }
    fn neighbor(&mut self, id: Option<UiNodeId>, update: impl FnOnce(&mut EdgePlacement)) {
        if let Some(id) = id {
            let mut edge = *self.edges.get(&id).expect("validated sibling");
            update(&mut edge);
            self.edges = self.edges.inserted(id, edge).0;
        }
    }
    fn detach(&mut self, edge: EdgePlacement) {
        let mut children = self
            .parents
            .get(&edge.parent)
            .expect("current parent")
            .clone();
        self.neighbor(edge.previous, |e| e.next = edge.next);
        self.neighbor(edge.next, |e| e.previous = edge.previous);
        if edge.previous.is_none() {
            children.first = edge.next;
        }
        if edge.next.is_none() {
            children.last = edge.previous;
        }
        children.count -= 1;
        self.reset_projection(edge.parent, &mut children);
        self.parents = self.parents.inserted(edge.parent, children).0;
        self.edges = self.edges.removed(&edge.link.child).0;
        self.count_cell(edge, false);
    }
    fn attach(&mut self, edge: EdgePlacement) -> Result<(), ProjectCommandError> {
        let mut ancestor = Some(edge.parent);
        let mut depth = 0;
        while let Some(id) = ancestor {
            if id == edge.link.child || depth >= LayoutBudget::default().max_depth {
                return Err(invalid("UI edge would create a cycle or exceed depth"));
            }
            depth += 1;
            ancestor = self.parent(id);
        }
        let mut children = self.parents.get(&edge.parent).cloned().unwrap_or_default();
        let anchored_prev = match edge.previous {
            Some(id) => self
                .edges
                .get(&id)
                .is_some_and(|e| e.parent == edge.parent && e.next == edge.next),
            None => children.first == edge.next,
        };
        let anchored_next = match edge.next {
            Some(id) => self
                .edges
                .get(&id)
                .is_some_and(|e| e.parent == edge.parent && e.previous == edge.previous),
            None => children.last == edge.previous,
        };
        if !anchored_prev || !anchored_next || self.edges.get(&edge.link.child).is_some() {
            return Err(invalid("UI child placement anchors differ"));
        }
        self.neighbor(edge.previous, |e| e.next = Some(edge.link.child));
        self.neighbor(edge.next, |e| e.previous = Some(edge.link.child));
        if edge.previous.is_none() {
            children.first = Some(edge.link.child);
        }
        if edge.next.is_none() {
            children.last = Some(edge.link.child);
        }
        children.count += 1;
        self.reset_projection(edge.parent, &mut children);
        self.parents = self.parents.inserted(edge.parent, children).0;
        self.edges = self.edges.inserted(edge.link.child, edge).0;
        self.count_cell(edge, true);
        Ok(())
    }
    fn at(
        &self,
        parent: UiNodeId,
        index: usize,
        link: ChildLink,
    ) -> Result<EdgePlacement, ProjectCommandError> {
        let children = self.parents.get(&parent);
        let count = children.map_or(0, |p| p.count);
        if index > count {
            return Err(invalid("UI final child index exceeds count"));
        }
        let (previous, next) = if index == count {
            (children.and_then(|p| p.last), None)
        } else {
            let next = self
                .children(parent)
                .nth(index)
                .expect("current child count")
                .child;
            (
                self.edges.get(&next).expect("current link").previous,
                Some(next),
            )
        };
        Ok(EdgePlacement {
            parent,
            previous,
            next,
            link,
        })
    }
    fn default_slot(&self, parent: &UiLayoutNode) -> Result<StoredSlot, ProjectCommandError> {
        let default = cell_ui_eui::with_author_registry(|registry| {
            crate::layout_document::default_slot(registry, &parent.tag)
        })
        .map_err(validation_error)?;
        match default {
            StoredSlot::Grid { .. } => {
                let columns = if parent.tag == "UniformGridPanel" {
                    parent
                        .attributes
                        .get("columns")
                        .and_then(|c| c.parse::<u32>().ok())
                        .unwrap_or(1)
                } else {
                    1
                };
                if !(1..=65536).contains(&columns) {
                    return Err(invalid("invalid UniformGrid columns"));
                }
                for index in 0..=self.degree(parent.id) as u32 {
                    let Ok(row) = u16::try_from(index / columns) else {
                        break;
                    };
                    let column = (index % columns) as u16;
                    if self
                        .occupied
                        .get(&(parent.id, Cell::Grid(row, column)))
                        .is_none()
                    {
                        return Ok(StoredSlot::grid(row, column));
                    }
                }
                Err(invalid("no available default grid position"))
            }
            StoredSlot::Dock { .. } => {
                use cell_ui::StoredDockRegion::*;
                [Center, Top, Bottom, Left, Right]
                    .into_iter()
                    .find(|r| self.occupied.get(&(parent.id, Cell::Dock(*r))).is_none())
                    .map(StoredSlot::dock)
                    .ok_or_else(|| invalid("all Dock regions are occupied"))
            }
            _ => Ok(default),
        }
    }
}

impl CurrentTreeIndex {
    pub(crate) fn grid_edges(&self) -> usize {
        self.grid_count
    }
    /// Current independently owned node Arcs, actual name keys and the
    /// dynamic shell payload reachable from this root's lazy projection cells.
    /// Cold baseline nodes have zero overlay ownership until explicitly edited.
    pub(crate) fn current_node_native(&self, root: UiNodeId) -> u64 {
        self.weights.get(&root).map_or(0, |w| {
            (w.subtree.owned + w.subtree.name_native + self.projected_payload) as u64
        })
    }
    /// Called after the cold slot/curve/Definition handles have been moved to
    /// their respective owners. Keep counting the original baseline even if a
    /// subsequent edit retires every original widget.
    pub(crate) fn baseline_native(
        &self,
        doc: &LayoutDocument,
        refs: &[ProjectDomainAssetReference],
    ) -> u64 {
        let nodes = self.weights.get(&doc.root).expect("validated root").subtree;
        let public = measure::btree::<cell_ui::UiPublicSlotId, cell_ui::UiPublicSlot>(
            doc.public_slots.len(),
        ) + doc
            .public_slots
            .values()
            .map(|s| s.name.capacity() + 32)
            .sum::<usize>();
        let references = 4 * refs.len() * std::mem::size_of::<ProjectDomainAssetReference>()
            + refs
                .iter()
                .map(|r| {
                    if let Some(db::AssetKind::Custom(k)) = &r.expected_kind {
                        k.capacity() + 32
                    } else {
                        0
                    }
                })
                .sum::<usize>();
        (std::mem::size_of::<LayoutDocument>()
            + 192
            + doc.title.capacity()
            + doc.stylesheet.capacity()
            + doc.schema_id.capacity()
            + measure::btree::<UiNodeId, UiLayoutNode>(doc.nodes.len())
            + nodes.native
            + public
            + references
            + doc
                .nodes
                .values()
                .map(|n| n.children.capacity() * std::mem::size_of::<ChildLink>())
                .sum::<usize>()) as u64
    }
    pub(crate) fn rendered_nodes(&self, root: UiNodeId) -> usize {
        self.weights
            .get(&root)
            .map_or(0, |w| w.subtree.nodes + w.subtree.hidden + self.dock_count)
    }
    pub(crate) fn input_shape(
        &self,
        id: UiNodeId,
    ) -> Option<eui::declarative::AuthoringInputShape> {
        self.weights.get(&id).map(|w| w.shape)
    }
    pub(crate) fn field_change_upper(
        &self,
        id: UiNodeId,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        let paths = self
            .weights
            .operations_upper(0, self.depth(id) + 1, 0)
            .map_err(|_| budget("UI field path budget"))?;
        if self
            .parents
            .get(&id)
            .is_some_and(|p| p.count > 0 || p.projection.is_some())
        {
            let mut sum = paths
                .checked_add(
                    self.parents
                        .operations_upper(0, 1, 0)
                        .map_err(|_| budget("UI projection path budget"))?,
                )
                .map_err(|_| budget("UI field path budget overflow"))?;
            let cell = std::mem::size_of::<OnceLock<UiLayoutNode>>() as u64 + 96;
            sum.staged_shallow_bytes += cell;
            sum.retained_shallow_bytes += cell;
            Ok(sum)
        } else {
            Ok(paths)
        }
    }
    /// Every valid wire has nodes-1 edges, at most that many parent headers
    /// and occupied Grid/Dock keys, plus one current fee row per node.
    /// A cold root holds one live map payload per key; intermediate paths
    /// built while inserting earlier rows have already dropped.
    pub(crate) fn cache_live_upper(n: usize) -> Result<u64, ProjectCommandError> {
        fn unit<K, V>() -> Result<u64, ProjectCommandError> {
            Ok(Map::<K, V>::default()
                .insert_value_upper()
                .map_err(|_| budget("UI live map extent overflow"))?
                .retained_shallow_bytes)
        }
        let edges = n.saturating_sub(1) as u64;
        Ok(n as u64 * unit::<UiNodeId, NodeWeights>()?
            + edges
                * (unit::<UiNodeId, EdgePlacement>()?
                    + unit::<UiNodeId, Children>()?
                    + unit::<(UiNodeId, Cell), usize>()?))
    }
    pub(crate) fn cache_opening_upper(
        count: usize,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        let edges = count.saturating_sub(1);
        Map::<UiNodeId, EdgePlacement>::default()
            .insert_values_upper(edges)
            .and_then(|v| {
                v.checked_add(Map::<UiNodeId, Children>::default().insert_values_upper(edges)?)
            })
            .and_then(|v| {
                v.checked_add(Map::<(UiNodeId, Cell), usize>::default().insert_values_upper(edges)?)
            })
            .and_then(|v| {
                v.checked_add(Map::<UiNodeId, NodeWeights>::default().insert_values_upper(count)?)
            })
            .map_err(|_| budget("UI tree opening path budget"))
    }
    /// One directional apply. Preparation, exact-cause re-planning and inverse
    /// apply are charged separately by the owning caller. Each link mutation
    /// may detach and reinsert, updating two neighbors at each endpoint.
    pub(crate) fn mutation_upper(
        &self,
        nodes: usize,
        edges: usize,
        ancestors: usize,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        let overflow = || budget("UI tree path allocation bound overflow");
        let twice = edges.checked_mul(2).ok_or_else(overflow)?;
        let parent_writes = twice.checked_add(nodes).ok_or_else(overflow)?;
        let edge_writes = edges.checked_mul(4).ok_or_else(overflow)?;
        let branch = self
            .edges
            .operations_upper(edges, edge_writes, edges)
            .and_then(|a| a.checked_add(self.parents.operations_upper(parent_writes, 0, nodes)?))
            .and_then(|a| a.checked_add(self.occupied.operations_upper(twice, 0, twice)?))
            .and_then(|a| a.checked_add(self.weights.operations_upper(nodes, ancestors, nodes)?))
            .map_err(|_| overflow())?;
        // One lazily-filled OnceLock allocation per updated parent. Heap data
        // in a projected row belongs to the authorized read/retained root.
        let cache =
            parent_writes as u64 * (std::mem::size_of::<OnceLock<UiLayoutNode>>() as u64 + 96);
        let mut upper = branch;
        upper.staged_shallow_bytes = upper
            .staged_shallow_bytes
            .checked_add(cache)
            .ok_or_else(overflow)?;
        upper.retained_shallow_bytes = upper
            .retained_shallow_bytes
            .checked_add(cache)
            .ok_or_else(overflow)?;
        Ok(upper)
    }
    /// Final path-copy allocations that can still be reachable from a single
    /// destination tree. Rebalancing temporaries and successive versions of
    /// the same slot paid during staging cannot all survive. Branch allocations
    /// and value owners are capped separately: copying a path shares the
    /// untouched value Arc, even when that path acquired a new branch.
    pub(crate) fn final_mutation_upper(
        &self,
        nodes: usize,
        edges: usize,
        ancestors: usize,
    ) -> Result<u64, ProjectCommandError> {
        fn one<K, V>(
            map: &Map<K, V>,
            ins: usize,
            repl: usize,
            remove: usize,
            touched: usize,
        ) -> Result<u64, ProjectCommandError> {
            let overflow = || budget("UI retained path overflow");
            let edit = map
                .operations_upper(ins, repl, remove)
                .map_err(|_| overflow())?;
            let bytes = Map::<K, V>::default()
                .insert_value_upper()
                .map_err(|_| overflow())?
                .retained_shallow_bytes;
            let branch = Map::<K, V>::default()
                .insert_arc_upper()
                .map_err(|_| overflow())?
                .retained_shallow_bytes;
            let len = map.len().checked_add(ins).ok_or_else(overflow)?;
            let branches = edit.branch_allocations.min(len) as u64;
            let owners = edit.owned_value_allocations.min(touched).min(len) as u64;
            branches
                .checked_mul(branch)
                .and_then(|n| n.checked_add(owners.checked_mul(bytes.checked_sub(branch)?)?))
                .ok_or_else(overflow)
        }
        let twice = edges
            .checked_mul(2)
            .ok_or_else(|| budget("UI tree retained count overflow"))?;
        let parents = twice + nodes;
        let edges_fee = one(&self.edges, edges, 4 * edges, edges, 5 * edges)?;
        let parent_fee = one(&self.parents, parents, 0, nodes, parents)?;
        let cells = one(&self.occupied, twice, 0, twice, twice)?;
        let weights = one(&self.weights, nodes, ancestors, nodes, nodes + ancestors)?;
        let caches = (parents.min(self.parents.len() + edges) as u64)
            * (std::mem::size_of::<OnceLock<UiLayoutNode>>() as u64 + 96);
        Ok(edges_fee + parent_fee + cells + weights + caches)
    }
    /// Current slots, payloads, all parent projection cells and potential child
    /// buffers, including Vec growth. Dynamic field strings/instance data in a
    /// lazily projected row are separately covered by the owning body upper.
    pub(crate) fn retained_upper(&self) -> Result<u64, ProjectCommandError> {
        fn map<K, V>(m: &Map<K, V>) -> Result<u64, ProjectCommandError> {
            let one = Map::<K, V>::default()
                .insert_value_upper()
                .map_err(|_| budget("UI tree slot bound overflow"))?;
            one.retained_shallow_bytes
                .checked_mul(m.len() as u64)
                .ok_or_else(|| budget("UI tree retained overflow"))
        }
        let cells = self.projected_parents as u64
            * (std::mem::size_of::<OnceLock<UiLayoutNode>>() as u64 + 96);
        let links = (2 * self.projected_links
            + 4 * self.projected_parents.min(self.projected_links)) as u64
            * std::mem::size_of::<ChildLink>() as u64;
        Ok(map(&self.edges)?
            + map(&self.parents)?
            + map(&self.occupied)?
            + map(&self.weights)?
            + cells
            + links)
    }
}

#[cfg(test)]
#[path = "current_tree/tests.rs"]
mod tests;
