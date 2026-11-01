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
    pub(super) fn cold(definition: &BlueprintDefinition) -> Self {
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
        result
    }
    pub(super) fn node_refs(&self, key: NodeKey) -> Option<&Refs> {
        self.nodes.get(&key)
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
    pub(super) fn retained_native(&self) -> Result<u64, ProjectCommandError> {
        let mut bytes = node_budget::sum(&[
            node_budget::map::<NodeKey, Refs>(self.nodes.len())?,
            node_budget::map::<(GraphId, NodeId, BlueprintPinId), PinRefs>(self.pins.len())?,
            node_budget::map::<(GraphId, PresentationId), PinRefs>(self.groups.len())?,
        ])?;
        for (_, refs) in self.nodes.iter() {
            bytes = node_budget::sum(&[bytes, node_budget::map::<AttachmentRef, ()>(refs.len())?])?;
        }
        for (_, refs) in self.pins.iter() {
            bytes =
                node_budget::sum(&[bytes, node_budget::map::<PresentationId, ()>(refs.len())?])?;
        }
        for (_, refs) in self.groups.iter() {
            bytes =
                node_budget::sum(&[bytes, node_budget::map::<PresentationId, ()>(refs.len())?])?;
        }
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
