//! Exact derived attachment locators. Wires keep their existing Pin adjacency /
//! EdgeKey-route roots; no second edge body or author ordering lives here.
use super::*;
use blueprint_definition::{BlueprintPinId, EventId, HandlerId};
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum AttachmentRef {
    Comment(PresentationId),
    Group(PresentationId),
    GroupPin(PresentationId, BlueprintPinId),
    Handler(HandlerId),
    EventEntry(EventId),
}
type Refs = PersistentAuthorMap<AttachmentRef, ()>;
type PinRefs = PersistentAuthorMap<PresentationId, ()>;
#[derive(Clone, Default)]
pub(super) struct ReverseReferences {
    nodes: PersistentAuthorMap<NodeKey, Refs>,
    pins: PersistentAuthorMap<(GraphId, NodeId, BlueprintPinId), PinRefs>,
    groups: PersistentAuthorMap<(GraphId, PresentationId), PinRefs>,
    nested_native: u64,
    max_node_height: usize,
    max_node_len: usize,
    max_pin_height: usize,
    max_pin_len: usize,
    max_group_height: usize,
    max_group_len: usize,
}
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct LocatorMetrics {
    pub(super) count: u64,
    pub(super) height: usize,
    pub(super) native: u64,
}
impl ReverseReferences {
    fn node(&mut self, key: NodeKey, reference: AttachmentRef) {
        let refs = self
            .nodes
            .get(&key)
            .cloned()
            .unwrap_or_default()
            .inserted(reference, ())
            .0;
        self.nodes = self.nodes.inserted(key, refs).0;
    }
    pub(super) fn cold(definition: &BlueprintDefinition) -> Result<Self, ProjectCommandError> {
        let mut result = Self::default();
        for graph in &definition.graphs {
            for (id, comment) in &graph.data.presentation.comments {
                for node in &comment.members {
                    result.node((graph.id, *node), AttachmentRef::Comment(*id));
                }
            }
            for (id, group) in &graph.data.presentation.groups {
                for node in &group.members {
                    result.node((graph.id, *node), AttachmentRef::Group(*id));
                }
                if let Some(parent) = group.parent {
                    let key = (graph.id, parent);
                    let children = result
                        .groups
                        .get(&key)
                        .cloned()
                        .unwrap_or_default()
                        .inserted(*id, ())
                        .0;
                    result.groups = result.groups.inserted(key, children).0;
                }
            }
            for (id, pins) in &graph.data.presentation.group_pins {
                for pin in pins {
                    result.node((graph.id, pin.node), AttachmentRef::GroupPin(*id, pin.pin));
                    let key = (graph.id, pin.node, pin.pin);
                    let refs = result
                        .pins
                        .get(&key)
                        .cloned()
                        .unwrap_or_default()
                        .inserted(*id, ())
                        .0;
                    result.pins = result.pins.inserted(key, refs).0;
                }
            }
        }
        for handler in &definition.handlers {
            result.node(
                (handler.graph, handler.entry),
                AttachmentRef::Handler(handler.id),
            );
        }
        if let Some(graph) = definition.main_event_graph {
            for event in &definition.events {
                if let Some(node) = event.entry {
                    result.node((graph, node), AttachmentRef::EventEntry(event.id));
                }
            }
        }
        for (_, refs) in result.nodes.iter() {
            result.max_node_height = result.max_node_height.max(refs.height());
            result.max_node_len = result.max_node_len.max(refs.len());
            result.nested_native = node_budget::sum(&[
                result.nested_native,
                node_budget::map::<AttachmentRef, ()>(refs.len())?,
            ])?;
        }
        for (_, refs) in result.pins.iter() {
            result.max_pin_height = result.max_pin_height.max(refs.height());
            result.max_pin_len = result.max_pin_len.max(refs.len());
            result.nested_native = node_budget::sum(&[
                result.nested_native,
                node_budget::map::<PresentationId, ()>(refs.len())?,
            ])?;
        }
        for (_, refs) in result.groups.iter() {
            result.max_group_height = result.max_group_height.max(refs.height());
            result.max_group_len = result.max_group_len.max(refs.len());
            result.nested_native = node_budget::sum(&[
                result.nested_native,
                node_budget::map::<PresentationId, ()>(refs.len())?,
            ])?;
        }
        Ok(result)
    }
    pub(super) fn node_refs(&self, key: NodeKey) -> Option<&Refs> {
        self.nodes.get(&key)
    }
    pub(super) fn node_ref_lookup_height(&self) -> usize {
        self.nodes.height()
    }
    pub(super) fn source_lookup_height(&self) -> usize {
        self.nodes
            .height()
            .max(self.pins.height())
            .max(self.groups.height())
            .saturating_add(
                self.max_node_height
                    .max(self.max_pin_height)
                    .max(self.max_group_height),
            )
    }
    pub(super) fn max_group_children(&self) -> usize {
        self.max_group_len
    }
    pub(super) fn max_node_refs(&self) -> usize {
        self.max_node_len
    }
    pub(super) fn pin_refs(
        &self,
        graph: GraphId,
        node: NodeId,
        pin: BlueprintPinId,
    ) -> Option<&PinRefs> {
        self.pins.get(&(graph, node, pin))
    }
    pub(super) fn group_children(&self, graph: GraphId, group: PresentationId) -> Option<&PinRefs> {
        self.groups.get(&(graph, group))
    }
    pub(super) fn replace_group_pin_row(
        &self,
        graph: GraphId,
        group: PresentationId,
        before: &[blueprint_definition::GroupPin],
        after: &[blueprint_definition::GroupPin],
    ) -> Result<(Self, CollectionEditStats), ProjectCommandError> {
        let mut next = self.clone();
        let mut work = CollectionEditStats::default();
        for (pins, adding) in [(before, false), (after, true)] {
            for pin in pins {
                let key = (graph, pin.node);
                let reference = AttachmentRef::GroupPin(group, pin.pin);
                let old = next.nodes.get(&key).cloned().unwrap_or_default();
                let (refs, a) = if adding {
                    old.inserted(reference, ())
                } else {
                    if old.get(&reference).is_none() {
                        return Err(invalid("group Pin node locator missing"));
                    }
                    old.removed(&reference)
                };
                next.max_node_height = next.max_node_height.max(refs.height());
                next.max_node_len = next.max_node_len.max(refs.len());
                next.nested_native = next
                    .nested_native
                    .checked_sub(node_budget::map::<AttachmentRef, ()>(old.len())?)
                    .and_then(|n| {
                        n.checked_add(node_budget::map::<AttachmentRef, ()>(refs.len()).ok()?)
                    })
                    .ok_or_else(|| invalid("group Pin locator native overflow"))?;
                let (nodes, b) = if refs.is_empty() {
                    next.nodes.removed(&key)
                } else {
                    next.nodes.inserted(key, refs)
                };
                next.nodes = nodes;
                let pin_key = (graph, pin.node, pin.pin);
                let old = next.pins.get(&pin_key).cloned().unwrap_or_default();
                let (refs, c) = if adding {
                    old.inserted(group, ())
                } else {
                    if old.get(&group).is_none() {
                        return Err(invalid("group Pin exact locator missing"));
                    }
                    old.removed(&group)
                };
                next.max_pin_height = next.max_pin_height.max(refs.height());
                next.max_pin_len = next.max_pin_len.max(refs.len());
                next.nested_native = next
                    .nested_native
                    .checked_sub(node_budget::map::<PresentationId, ()>(old.len())?)
                    .and_then(|n| {
                        n.checked_add(node_budget::map::<PresentationId, ()>(refs.len()).ok()?)
                    })
                    .ok_or_else(|| invalid("group Pin locator native overflow"))?;
                let (pins, d) = if refs.is_empty() {
                    next.pins.removed(&pin_key)
                } else {
                    next.pins.inserted(pin_key, refs)
                };
                next.pins = pins;
                work = work
                    .checked_add(a)
                    .and_then(|w| w.checked_add(b))
                    .and_then(|w| w.checked_add(c))
                    .and_then(|w| w.checked_add(d))
                    .map_err(|_| invalid("group Pin locator work overflow"))?;
            }
        }
        Ok((next, work))
    }
    pub(super) fn group_pin_paths_upper(
        &self,
        updates: usize,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        let mut upper = wire_state::map_edit_upper(&self.nodes, updates)?;
        for part in [
            wire_state::map_edit_upper(&self.pins, updates)?,
            wire_state::map_operations_at::<AttachmentRef, ()>(
                self.max_node_height,
                self.max_node_len,
                updates,
                updates,
                updates,
            )?,
            wire_state::map_operations_at::<PresentationId, ()>(
                self.max_pin_height,
                self.max_pin_len,
                updates,
                updates,
                updates,
            )?,
        ] {
            upper = upper
                .checked_add(part)
                .map_err(|_| invalid("group Pin path bound overflow"))?;
        }
        Ok(upper)
    }
    pub(super) fn group_pin_lookup_work(&self, entries: u64) -> Result<u64, ProjectCommandError> {
        entries
            .checked_mul(
                (self.nodes.height()
                    + self.max_node_height
                    + self.pins.height()
                    + self.max_pin_height
                    + 8) as u64,
            )
            .and_then(|n| n.checked_mul(256))
            .ok_or_else(|| invalid("group Pin lookup upper overflow"))
    }
    /// Numeric source facts; callers reserve closure lookup before enumeration.
    pub(super) fn node_refs_summary(
        &self,
        key: NodeKey,
    ) -> Result<LocatorMetrics, ProjectCommandError> {
        let refs = self.nodes.get(&key);
        Ok(LocatorMetrics {
            count: refs.map_or(0, |r| r.len()) as u64,
            height: refs.map_or(0, |r| r.height()),
            native: node_budget::map::<AttachmentRef, ()>(refs.map_or(0, |r| r.len()))?,
        })
    }
    pub(super) fn group_children_summary(
        &self,
        graph: GraphId,
        group: PresentationId,
    ) -> Result<LocatorMetrics, ProjectCommandError> {
        let refs = self.groups.get(&(graph, group));
        Ok(LocatorMetrics {
            count: refs.map_or(0, |r| r.len()) as u64,
            height: refs.map_or(0, |r| r.height()),
            native: node_budget::map::<PresentationId, ()>(refs.map_or(0, |r| r.len()))?,
        })
    }
    pub(super) fn replace_node_row(
        &self,
        graph: GraphId,
        reference: AttachmentRef,
        before: &[NodeId],
        after: &[NodeId],
    ) -> Result<(Self, CollectionEditStats), ProjectCommandError> {
        if before == after {
            return Ok((self.clone(), Default::default()));
        }
        let mut next = self.clone();
        let mut work = CollectionEditStats::default();
        for (nodes, adding) in [(before, false), (after, true)] {
            for node in nodes {
                let key = (graph, *node);
                let old = next.nodes.get(&key).cloned().unwrap_or_default();
                if old.get(&reference).is_some() == adding {
                    return Err(invalid("current attachment exact node locator differs"));
                }
                let (refs, a) = if adding {
                    old.inserted(reference, ())
                } else {
                    old.removed(&reference)
                };
                next.max_node_height = next.max_node_height.max(refs.height());
                next.max_node_len = next.max_node_len.max(refs.len());
                next.nested_native = next
                    .nested_native
                    .checked_sub(node_budget::map::<AttachmentRef, ()>(old.len())?)
                    .and_then(|n| {
                        n.checked_add(node_budget::map::<AttachmentRef, ()>(refs.len()).ok()?)
                    })
                    .ok_or_else(|| invalid("attachment locator native overflow"))?;
                let (root, b) = if refs.is_empty() {
                    next.nodes.removed(&key)
                } else {
                    next.nodes.inserted(key, refs)
                };
                next.nodes = root;
                work = work
                    .checked_add(a)
                    .and_then(|w| w.checked_add(b))
                    .map_err(|_| invalid("attachment locator work overflow"))?;
            }
        }
        Ok((next, work))
    }
    pub(super) fn replace_group_parent(
        &self,
        graph: GraphId,
        group: PresentationId,
        before: Option<PresentationId>,
        after: Option<PresentationId>,
    ) -> Result<(Self, CollectionEditStats), ProjectCommandError> {
        if before == after {
            return Ok((self.clone(), Default::default()));
        }
        let mut next = self.clone();
        let mut work = CollectionEditStats::default();
        for (parent, adding) in [(before, false), (after, true)] {
            let Some(parent) = parent else {
                continue;
            };
            let key = (graph, parent);
            let old = next.groups.get(&key).cloned().unwrap_or_default();
            if old.get(&group).is_some() == adding {
                return Err(invalid("current exact group parent locator differs"));
            }
            let (refs, a) = if adding {
                old.inserted(group, ())
            } else {
                old.removed(&group)
            };
            next.max_group_height = next.max_group_height.max(refs.height());
            next.max_group_len = next.max_group_len.max(refs.len());
            next.nested_native = next
                .nested_native
                .checked_sub(node_budget::map::<PresentationId, ()>(old.len())?)
                .and_then(|n| {
                    n.checked_add(node_budget::map::<PresentationId, ()>(refs.len()).ok()?)
                })
                .ok_or_else(|| invalid("parent locator native overflow"))?;
            let (root, b) = if refs.is_empty() {
                next.groups.removed(&key)
            } else {
                next.groups.inserted(key, refs)
            };
            next.groups = root;
            work = work
                .checked_add(a)
                .and_then(|w| w.checked_add(b))
                .map_err(|_| invalid("parent locator work overflow"))?;
        }
        Ok((next, work))
    }
    pub(super) fn node_mutation_paths_after_growth(
        &self,
        added: usize,
        removed: usize,
        prior: usize,
    ) -> Result<u64, ProjectCommandError> {
        let heights = |height: usize, len: usize| {
            height
                .checked_add(prior)
                .zip(len.checked_add(prior))
                .ok_or_else(|| invalid("declaration reverse reference extent overflow"))
        };
        let (height, len) = heights(self.nodes.height(), self.nodes.len())?;
        let replacements = added
            .checked_add(removed)
            .ok_or_else(|| invalid("declaration reverse reference count overflow"))?;
        let outer = wire_state::map_operations_at::<NodeKey, Refs>(
            height,
            len,
            added,
            replacements,
            removed,
        )?;
        let (height, len) = heights(self.max_node_height, self.max_node_len)?;
        let inner =
            wire_state::map_operations_at::<AttachmentRef, ()>(height, len, added, 0, removed)?;
        Ok(outer
            .checked_add(inner)
            .map_err(|_| invalid("declaration reference allocation overflow"))?
            .retained_shallow_bytes)
    }
    pub(super) fn delete_mutation_paths_upper(
        &self,
        n: &super::current_members::DeleteAuxMutations,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        use blueprint_definition::author_collections::CollectionAllocationUpper as Upper;
        let mut total = Upper::default();
        let mut append = |part: Result<Upper, ProjectCommandError>| {
            total = total
                .checked_add(part?)
                .map_err(|_| invalid("delete reverse reference paths overflow"))?;
            Ok::<_, ProjectCommandError>(())
        };
        // One member edit changes its inner set and the corresponding outer
        // bucket. An outer removal may instead replace a nonempty bucket.
        append(wire_state::map_operations_upper(
            &self.nodes,
            n.node_ref_add,
            n.node_ref_add
                .checked_add(n.node_ref_remove)
                .ok_or_else(|| invalid("node reference edits overflow"))?,
            n.node_ref_remove,
        ))?;
        append(wire_state::map_operations_at::<AttachmentRef, ()>(
            self.max_node_height,
            self.max_node_len,
            n.node_ref_add,
            0,
            n.node_ref_remove,
        ))?;
        append(wire_state::map_operations_upper(
            &self.pins,
            n.pin_ref_add,
            n.pin_ref_add
                .checked_add(n.pin_ref_remove)
                .ok_or_else(|| invalid("Pin reference edits overflow"))?,
            n.pin_ref_remove,
        ))?;
        append(wire_state::map_operations_at::<PresentationId, ()>(
            self.max_pin_height,
            self.max_pin_len,
            n.pin_ref_add,
            0,
            n.pin_ref_remove,
        ))?;
        append(wire_state::map_operations_upper(
            &self.groups,
            n.parent_ref_add,
            n.parent_ref_add
                .checked_add(n.parent_ref_remove)
                .ok_or_else(|| invalid("parent reference edits overflow"))?,
            n.parent_ref_remove,
        ))?;
        append(wire_state::map_operations_at::<PresentationId, ()>(
            self.max_group_height,
            self.max_group_len,
            n.parent_ref_add,
            0,
            n.parent_ref_remove,
        ))?;
        Ok(total)
    }
    pub(super) fn retained_native(&self) -> Result<u64, ProjectCommandError> {
        let mut bytes = node_budget::sum(&[
            node_budget::map::<NodeKey, Refs>(self.nodes.len())?,
            node_budget::map::<(GraphId, NodeId, BlueprintPinId), PinRefs>(self.pins.len())?,
            node_budget::map::<(GraphId, PresentationId), PinRefs>(self.groups.len())?,
        ])?;
        bytes = node_budget::sum(&[bytes, self.nested_native])?;
        Ok(bytes)
    }
}
/// Per actual attachment item: the worst case creates all three locator pairs
/// (node, Pin, parent-group). This is a type/layout bound, never a node profile.
pub(super) fn reference_item_upper() -> Result<u64, ProjectCommandError> {
    node_budget::sum(&[
        node_budget::map::<NodeKey, Refs>(1)?,
        node_budget::map::<AttachmentRef, ()>(1)?,
        node_budget::map::<(GraphId, NodeId, BlueprintPinId), PinRefs>(1)?,
        node_budget::map::<(GraphId, PresentationId), PinRefs>(1)?,
        node_budget::map::<PresentationId, ()>(2)?,
    ])
}
