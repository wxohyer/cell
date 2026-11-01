//! The accepted Working root owns these current collections. Base retains only
//! the immutable original/canonical source; all current readers and materializers
//! go through this root, including after a topology transition rebuilt it.
use super::*;
use blueprint_definition::{EventHandlerDeclaration, EventId, GroupPin, HandlerId};
type Comments = PersistentAuthorMap<PresentationId, CommentBox>;
type GroupPins = PersistentAuthorMap<PresentationId, Vec<GroupPin>>;
#[derive(Clone)]
pub(super) struct CurrentMembers {
    comments: PersistentAuthorMap<GraphId, Comments>,
    group_pins: PersistentAuthorMap<GraphId, GroupPins>,
    events: ordered_members::OrderedMembers<EventId, EventDeclaration>,
    handlers: ordered_members::OrderedMembers<HandlerId, EventHandlerDeclaration>,
    pub(super) references: node_indexes::ReverseReferences,
    retained_native: u64,
}
impl CurrentMembers {
    pub(super) fn cold(definition: &BlueprintDefinition) -> Result<Self, ProjectCommandError> {
        let mut current = Self {
            comments: Default::default(),
            group_pins: Default::default(),
            events: Default::default(),
            handlers: Default::default(),
            references: node_indexes::ReverseReferences::cold(definition),
            retained_native: 0,
        };
        let mut native = 0;
        for graph in &definition.graphs {
            let mut comments = Comments::default();
            let mut pins = GroupPins::default();
            for (id, value) in &graph.data.presentation.comments {
                comments = comments.inserted(*id, value.clone()).0;
                native = node_budget::sum(&[native, node_budget::native(value, true)?])?;
            }
            for (id, value) in &graph.data.presentation.group_pins {
                pins = pins.inserted(*id, value.clone()).0;
                native = node_budget::sum(&[native, node_budget::native(value, false)?])?;
            }
            native = node_budget::sum(&[
                native,
                node_budget::map::<PresentationId, CommentBox>(comments.len())?,
                node_budget::map::<PresentationId, Vec<GroupPin>>(pins.len())?,
            ])?;
            current.comments = current.comments.inserted(graph.id, comments).0;
            current.group_pins = current.group_pins.inserted(graph.id, pins).0;
        }
        for event in &definition.events {
            current.events = current
                .events
                .append_new(
                    event.id,
                    Arc::new(event.clone()),
                    MemberBudget::UNRESTRICTED,
                )
                .map_err(|_| invalid("current event identity/order"))?
                .0;
            native = node_budget::sum(&[native, node_budget::native(event, true)?])?;
        }
        for handler in &definition.handlers {
            current.handlers = current
                .handlers
                .append_new(
                    handler.id,
                    Arc::new(handler.clone()),
                    MemberBudget::UNRESTRICTED,
                )
                .map_err(|_| invalid("current handler identity/order"))?
                .0;
            native = node_budget::sum(&[native, node_budget::native(handler, true)?])?;
        }
        current.retained_native = node_budget::sum(&[
            native,
            current.references.retained_native()?,
            node_budget::map::<GraphId, Comments>(current.comments.len())?,
            node_budget::map::<GraphId, GroupPins>(current.group_pins.len())?,
            node_budget::map::<EventId, ordered_members::Slot<EventId, EventDeclaration>>(
                current.events.len(),
            )?,
            node_budget::map::<HandlerId, ordered_members::Slot<HandlerId, EventHandlerDeclaration>>(
                current.handlers.len(),
            )?,
            std::mem::size_of::<Self>() as u64 + 256,
        ])?;
        Ok(current)
    }
    pub(super) fn retained_native(&self) -> u64 {
        self.retained_native
    }
    pub(super) fn comments(&self, graph: GraphId) -> &Comments {
        self.comments.get(&graph).expect("current graph comments")
    }
    pub(super) fn group_pins(&self, graph: GraphId) -> &GroupPins {
        self.group_pins
            .get(&graph)
            .expect("current graph group Pins")
    }
    pub(super) fn events(&self) -> impl Clone + ExactSizeIterator<Item = &EventDeclaration> {
        self.events.iter().map(|(_, v)| v)
    }
    pub(super) fn handlers(
        &self,
    ) -> impl Clone + ExactSizeIterator<Item = &EventHandlerDeclaration> {
        self.handlers.iter().map(|(_, v)| v)
    }
    pub(super) fn install_graph(&self, graph: GraphId, data: &mut GraphData) {
        data.presentation.comments = self
            .comments(graph)
            .iter()
            .map(|(id, c)| (*id, c.clone()))
            .collect();
        data.presentation.group_pins = self
            .group_pins(graph)
            .iter()
            .map(|(id, p)| (*id, p.clone()))
            .collect();
    }
    pub(super) fn install(&self, definition: &mut BlueprintDefinition) {
        definition.events = self.events().cloned().collect();
        definition.handlers = self.handlers().cloned().collect();
        for graph in &mut definition.graphs {
            self.install_graph(graph.id, &mut graph.data);
        }
    }
    pub(super) fn exact_original(&self, definition: &BlueprintDefinition) -> bool {
        self.events().eq(definition.events.iter())
            && self.handlers().eq(definition.handlers.iter())
            && definition.graphs.iter().all(|g| {
                let comments = self.comments(g.id);
                let pins = self.group_pins(g.id);
                comments.len() == g.data.presentation.comments.len()
                    && comments.iter().all(|(id, c)| {
                        g.data
                            .presentation
                            .comments
                            .get(id)
                            .is_some_and(|before| exact_json_eq(before, c))
                    })
                    && pins.iter().eq(g.data.presentation.group_pins.iter())
            })
    }
}
/// Raw lexical counts cover only the current attachment subtrees, before DTO
/// decoding. Ordinary NodeData/Pin arrays do not become phantom attachments.
/// Missing/default empty graph containers use the existing graph-cap contract.
pub(super) fn opening_upper(
    items: u64,
    strings: u64,
    nodes: u64,
) -> Result<(u64, u64), ProjectCommandError> {
    let per_item = node_budget::sum(&[
        node_indexes::reference_item_upper()?,
        node_budget::map::<PresentationId, CommentBox>(1)?,
        node_budget::map::<PresentationId, Vec<GroupPin>>(1)?,
        node_budget::map::<EventId, ordered_members::Slot<EventId, EventDeclaration>>(1)?,
        node_budget::map::<HandlerId, ordered_members::Slot<HandlerId, EventHandlerDeclaration>>(
            1,
        )?,
    ])?;
    let graph_roots = node_budget::sum(&[
        node_budget::map::<GraphId, Comments>(DefinitionLimits::default().graphs)?,
        node_budget::map::<GraphId, GroupPins>(DefinitionLimits::default().graphs)?,
    ])?;
    let slots = nodes
        .checked_mul(node_budget::map::<
            NodeId,
            ordered_members::Slot<NodeId, NodeImage>,
        >(1)?)
        .ok_or_else(|| invalid("current linked node layout upper"))?;
    let resident = node_budget::sum(&[
        items
            .checked_mul(per_item)
            .ok_or_else(|| invalid("current member layout upper"))?,
        strings
            .checked_mul(2)
            .ok_or_else(|| invalid("current member text upper"))?,
        slots,
        graph_roots,
    ])?;
    let count = items
        .checked_add(nodes)
        .ok_or_else(|| invalid("current member count upper"))?;
    let height = 2 * u64::from(u64::BITS - count.saturating_add(1).max(1).leading_zeros()) + 2;
    // At most three COW slot/neighbor updates per linked insertion; insertion
    // can build h+6 branch nodes. This prepays intermediate paths as well as
    // final retained nodes; no private pool or retry credit is introduced.
    let paths = resident
        .checked_mul(3 * (height + 6))
        .ok_or_else(|| invalid("current root COW construction upper"))?;
    Ok((resident, paths))
}
