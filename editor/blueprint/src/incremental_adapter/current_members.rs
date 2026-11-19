//! The accepted Working root owns these current collections. Base retains only
//! the immutable original/canonical source; all current readers and materializers
//! go through this root, including after a topology transition rebuilt it.
use super::ordered_members::MemberStatus;
use super::*;
use blueprint_definition::{EventHandlerDeclaration, EventId, GroupPin, HandlerId, PortId};
type Comments = PersistentAuthorMap<PresentationId, CommentBox>;
type GroupPins = PersistentAuthorMap<PresentationId, Vec<GroupPin>>;
type EmptyRows = PersistentAuthorMap<PresentationId, ()>;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct RowMetrics {
    pub(super) native: u64,
    pub(super) compact: u64,
    pub(super) entries: u64,
}
impl RowMetrics {
    fn measured<T: ?Sized + Serialize>(
        value: &T,
        strings: bool,
        entries: usize,
    ) -> Result<Self, ProjectCommandError> {
        Ok(Self {
            native: node_budget::native(value, strings)?,
            compact: node_budget::compact_count(value)?,
            entries: entries as u64,
        })
    }
    fn cover(self, other: Self) -> Self {
        Self {
            native: self.native.max(other.native),
            compact: self.compact.max(other.compact),
            entries: self.entries.max(other.entries),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum AuxKey {
    Comment(GraphId, PresentationId),
    Group(GraphId, PresentationId),
    GroupPins(GraphId, PresentationId),
    Event(EventId),
    Handler(HandlerId),
}
/// Borrowed source-query work upper; acquiring this value performs no heap allocation.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct SourceLookupSummary {
    pub(super) sources: u64,
    pub(super) parameters: u64,
    pub(super) comparison_bytes: u64,
    pub(super) lookup_work: u64,
}
#[derive(Clone, Default)]
struct DeclaredParameterSources {
    events: PersistentAuthorMap<EventId, ()>,
    summary: SourceLookupSummary,
}
#[derive(Clone, Copy)]
struct GraphAuxMetrics {
    fixed_text: u64,
    group_pins: usize,
}
/// Counts of actual candidate mutations, separate from DTO/JSON inspection.
/// Reference rows are rewritten as remove-all-before then add-all-after.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct DeleteAuxMutations {
    pub(super) comments: usize,
    pub(super) groups_insert: usize,
    pub(super) groups_replace: usize,
    pub(super) groups_remove: usize,
    pub(super) group_pins_insert: usize,
    pub(super) group_pins_replace: usize,
    pub(super) group_pins_remove: usize,
    pub(super) events: usize,
    pub(super) handlers_retire: usize,
    pub(super) handlers_restore: usize,
    pub(super) node_ref_add: usize,
    pub(super) node_ref_remove: usize,
    pub(super) pin_ref_add: usize,
    pub(super) pin_ref_remove: usize,
    pub(super) parent_ref_add: usize,
    pub(super) parent_ref_remove: usize,
    pub(super) empty_insert: usize,
    pub(super) empty_remove: usize,
}
#[derive(Clone)]
pub(super) struct CurrentMembers {
    comments: PersistentAuthorMap<GraphId, Comments>,
    empty_group_pins: PersistentAuthorMap<GraphId, EmptyRows>,
    metrics: PersistentAuthorMap<AuxKey, RowMetrics>,
    max_group_metrics: RowMetrics,
    max_row_metrics: RowMetrics,
    parameter_metrics: PersistentAuthorMap<EventId, RowMetrics>,
    max_parameter_metrics: RowMetrics,
    parameter_sources: PersistentAuthorMap<PortId, DeclaredParameterSources>,
    parameter_sources_nested_native: u64,
    graph_event_counts: PersistentAuthorMap<(GraphId, EventId), u64>,
    main_event_graph: Option<GraphId>,
    group_pins: PersistentAuthorMap<GraphId, GroupPins>,
    events: ordered_members::OrderedMembers<EventId, EventDeclaration>,
    handlers: ordered_members::OrderedMembers<HandlerId, EventHandlerDeclaration>,
    fixed_presentation_text: PersistentAuthorMap<GraphId, GraphAuxMetrics>,
    pub(super) references: node_indexes::ReverseReferences,
    retained_native: u64,
}
impl CurrentMembers {
    pub(super) fn cold(definition: &BlueprintDefinition) -> Result<Self, ProjectCommandError> {
        let mut current = Self {
            comments: Default::default(),
            empty_group_pins: Default::default(),
            metrics: Default::default(),
            max_group_metrics: Default::default(),
            max_row_metrics: Default::default(),
            parameter_metrics: Default::default(),
            max_parameter_metrics: Default::default(),
            parameter_sources: Default::default(),
            parameter_sources_nested_native: 0,
            graph_event_counts: Default::default(),
            main_event_graph: definition.main_event_graph,
            group_pins: Default::default(),
            events: Default::default(),
            handlers: Default::default(),
            fixed_presentation_text: Default::default(),
            references: node_indexes::ReverseReferences::cold(definition)?,
            retained_native: 0,
        };
        let mut native = 0;
        for graph in &definition.graphs {
            let fixed = graph
                .data
                .presentation
                .comments
                .values()
                .map(|c| c.title.len() as u64)
                .chain(
                    graph
                        .data
                        .presentation
                        .groups
                        .values()
                        .map(|g| g.title.len() as u64),
                )
                .try_fold(0u64, |n, l| {
                    n.checked_add(l)
                        .ok_or_else(|| invalid("presentation text source overflow"))
                })?;
            current.fixed_presentation_text = current
                .fixed_presentation_text
                .inserted(
                    graph.id,
                    GraphAuxMetrics {
                        fixed_text: fixed,
                        group_pins: graph
                            .data
                            .presentation
                            .group_pins
                            .values()
                            .map(Vec::len)
                            .sum(),
                    },
                )
                .0;
            let mut comments = Comments::default();
            let mut pins = GroupPins::default();
            let mut empty = EmptyRows::default();
            for (id, group) in &graph.data.presentation.groups {
                let metric = RowMetrics::measured(group, true, group.members.len())?;
                current.max_group_metrics = current.max_group_metrics.cover(metric);
                current.metrics = current
                    .metrics
                    .inserted(AuxKey::Group(graph.id, *id), metric)
                    .0;
            }
            for (id, value) in &graph.data.presentation.comments {
                comments = comments.inserted(*id, value.clone()).0;
                current.metrics = current
                    .metrics
                    .inserted(
                        AuxKey::Comment(graph.id, *id),
                        RowMetrics::measured(value, true, value.members.len())?,
                    )
                    .0;
                native = node_budget::sum(&[native, node_budget::native(value, true)?])?;
            }
            for (id, value) in &graph.data.presentation.group_pins {
                pins = pins.inserted(*id, value.clone()).0;
                current.metrics = current
                    .metrics
                    .inserted(
                        AuxKey::GroupPins(graph.id, *id),
                        RowMetrics::measured(value, false, value.len())?,
                    )
                    .0;
                if value.is_empty() {
                    empty = empty.inserted(*id, ()).0;
                }
                native = node_budget::sum(&[native, node_budget::native(value, false)?])?;
            }
            native = node_budget::sum(&[
                native,
                node_budget::map::<PresentationId, CommentBox>(comments.len())?,
                node_budget::map::<PresentationId, Vec<GroupPin>>(pins.len())?,
            ])?;
            native =
                node_budget::sum(&[native, node_budget::map::<PresentationId, ()>(empty.len())?])?;
            current.empty_group_pins = current.empty_group_pins.inserted(graph.id, empty).0;
            current.comments = current.comments.inserted(graph.id, comments).0;
            current.group_pins = current.group_pins.inserted(graph.id, pins).0;
        }
        for event in &definition.events {
            current.metrics = current
                .metrics
                .inserted(
                    AuxKey::Event(event.id),
                    RowMetrics::measured(event, true, event.parameters.len())?,
                )
                .0;
            let parameter_metric =
                RowMetrics::measured(&event.parameters, true, event.parameters.len())?;
            current.parameter_metrics = current
                .parameter_metrics
                .inserted(event.id, parameter_metric)
                .0;
            current.max_parameter_metrics = current.max_parameter_metrics.cover(parameter_metric);
            for parameter in &event.parameters {
                let old = current
                    .parameter_sources
                    .get(&parameter.id)
                    .cloned()
                    .unwrap_or_default();
                if old.events.get(&event.id).is_some() {
                    return Err(invalid("current event repeats a parameter identity"));
                }
                let (events, _) = old.events.inserted(event.id, ());
                let mut summary = old.summary;
                summary.sources = summary
                    .sources
                    .checked_add(1)
                    .ok_or_else(|| invalid("parameter source count overflow"))?;
                summary.parameters = summary
                    .parameters
                    .checked_add(parameter_metric.entries)
                    .ok_or_else(|| invalid("parameter source comparison count overflow"))?;
                summary.comparison_bytes = summary
                    .comparison_bytes
                    .checked_add(parameter_metric.compact)
                    .ok_or_else(|| invalid("parameter source comparison bytes overflow"))?;
                current.parameter_sources_nested_native = current
                    .parameter_sources_nested_native
                    .checked_sub(node_budget::map::<EventId, ()>(old.events.len())?)
                    .and_then(|n| {
                        n.checked_add(node_budget::map::<EventId, ()>(events.len()).ok()?)
                    })
                    .ok_or_else(|| invalid("declared parameter source native overflow"))?;
                current.parameter_sources = current
                    .parameter_sources
                    .inserted(parameter.id, DeclaredParameterSources { events, summary })
                    .0;
            }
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
            current.metrics = current
                .metrics
                .inserted(
                    AuxKey::Handler(handler.id),
                    RowMetrics::measured(handler, true, 1)?,
                )
                .0;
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
        for handler in &definition.handlers {
            if current.events.get(&handler.event).is_none() {
                return Err(invalid("current handler event source missing"));
            }
            current = current
                .change_graph_event_source(handler.graph, handler.event, true)?
                .0;
        }
        // A retained event.entry contributes to BeginPlay entry lookup, while
        // the original SignatureLookup::parameter graph scope is handler-only.

        current.retained_native = node_budget::sum(&[
            native,
            current.references.retained_native()?,
            current.parameter_index_native()?,
            node_budget::map::<AuxKey, RowMetrics>(current.metrics.len())?,
            node_budget::map::<GraphId, EmptyRows>(current.empty_group_pins.len())?,
            node_budget::map::<GraphId, GraphAuxMetrics>(current.fixed_presentation_text.len())?,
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
    pub(super) fn add_empty_graph(&mut self, id: GraphId) -> Result<(), ProjectCommandError> {
        if self.comments.get(&id).is_some() {
            return Err(invalid("graph metadata already exists"));
        }
        self.fixed_presentation_text = self
            .fixed_presentation_text
            .inserted(
                id,
                GraphAuxMetrics {
                    fixed_text: 0,
                    group_pins: 0,
                },
            )
            .0;
        self.empty_group_pins = self.empty_group_pins.inserted(id, Default::default()).0;
        self.comments = self.comments.inserted(id, Default::default()).0;
        self.group_pins = self.group_pins.inserted(id, Default::default()).0;
        self.retained_native = node_budget::sum(&[
            self.retained_native,
            node_budget::map::<GraphId, EmptyRows>(1)?,
            node_budget::map::<GraphId, GraphAuxMetrics>(1)?,
            node_budget::map::<GraphId, Comments>(1)?,
            node_budget::map::<GraphId, GroupPins>(1)?,
        ])?;
        Ok(())
    }
    pub(super) fn set_main_event_graph(&mut self, id: Option<GraphId>) {
        self.main_event_graph = id;
    }
    pub(super) fn fixed_presentation_text(&self, graph: GraphId) -> u64 {
        self.fixed_presentation_text
            .get(&graph)
            .map_or(0, |m| m.fixed_text)
    }
    pub(super) fn group_pin_count(&self, graph: GraphId) -> usize {
        self.fixed_presentation_text
            .get(&graph)
            .map_or(0, |m| m.group_pins)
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
    pub(super) fn group_pin_paths_upper(
        &self,
        graph: GraphId,
        rows: usize,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        let mut upper = wire_state::map_edit_upper(self.group_pins(graph), rows)?;
        for part in [
            wire_state::map_operations_at::<GraphId, GroupPins>(
                self.group_pins.height(),
                self.group_pins.len(),
                0,
                rows,
                0,
            )?,
            wire_state::map_operations_at::<GraphId, GraphAuxMetrics>(
                self.fixed_presentation_text.height(),
                self.fixed_presentation_text.len(),
                0,
                rows,
                0,
            )?,
            wire_state::map_edit_upper(&self.metrics, rows)?,
            wire_state::map_edit_upper(self.empty_group_pins(graph), rows)?,
            wire_state::map_operations_at::<GraphId, EmptyRows>(
                self.empty_group_pins.height(),
                self.empty_group_pins.len(),
                0,
                rows,
                0,
            )?,
        ] {
            upper = upper
                .checked_add(part)
                .map_err(|_| invalid("group Pin graph path overflow"))?;
        }
        Ok(upper)
    }
    pub(super) fn replace_group_pins(
        &self,
        graph: GraphId,
        group: PresentationId,
        expected: Option<&[GroupPin]>,
        replacement: Option<&[GroupPin]>,
    ) -> Result<(Self, CollectionEditStats), ProjectCommandError> {
        self.replace_group_pins_exact(graph, group, expected, replacement, false)
    }
    pub(super) fn replace_group_pins_exact(
        &self,
        graph: GraphId,
        group: PresentationId,
        expected: Option<&[GroupPin]>,
        replacement: Option<&[GroupPin]>,
        allow_empty: bool,
    ) -> Result<(Self, CollectionEditStats), ProjectCommandError> {
        let old = self.group_pins(graph);
        if old.get(&group).map(Vec::as_slice) != expected {
            return Err(invalid("current group Pin row differs"));
        }
        if !allow_empty && replacement.is_some_and(|p| p.is_empty()) {
            return Err(invalid("retired group Pin row must be absent"));
        }
        let before_native = old
            .get(&group)
            .map_or(Ok(0), |v| node_budget::native(v, false))?;
        let replacement_owned = replacement.map(|v| v.to_vec());
        let after_native = replacement_owned
            .as_ref()
            .map_or(Ok(0), |v| node_budget::native(v, false))?;
        let (members, a) = match replacement_owned {
            Some(v) => old.inserted(group, v),
            None => old.removed(&group),
        };
        let (references, b) = self.references.replace_group_pin_row(
            graph,
            group,
            expected.unwrap_or(&[]),
            replacement.unwrap_or(&[]),
        )?;
        let mut next = self.clone();
        next.retained_native = self
            .retained_native
            .checked_sub(before_native)
            .and_then(|n| {
                n.checked_sub(node_budget::map::<PresentationId, Vec<GroupPin>>(old.len()).ok()?)
            })
            .and_then(|n| n.checked_sub(self.references.retained_native().ok()?))
            .and_then(|n| n.checked_add(after_native))
            .and_then(|n| {
                n.checked_add(
                    node_budget::map::<PresentationId, Vec<GroupPin>>(members.len()).ok()?,
                )
            })
            .and_then(|n| n.checked_add(references.retained_native().ok()?))
            .ok_or_else(|| invalid("current group Pin native overflow"))?;
        let (root, c) = self.group_pins.inserted(graph, members);
        next.group_pins = root;
        let mut metrics = *self
            .fixed_presentation_text
            .get(&graph)
            .ok_or_else(|| invalid("current graph aux source missing"))?;
        metrics.group_pins = metrics
            .group_pins
            .checked_sub(expected.map_or(0, |p| p.len()))
            .and_then(|n| n.checked_add(replacement.map_or(0, |p| p.len())))
            .ok_or_else(|| invalid("current group Pin count overflow"))?;
        let (counts, d) = self.fixed_presentation_text.inserted(graph, metrics);
        next.fixed_presentation_text = counts;
        next.references = references;
        let (next, e) = next.replace_metric(
            AuxKey::GroupPins(graph, group),
            next.group_pins(graph)
                .get(&group)
                .map(|v| RowMetrics::measured(v, false, v.len()))
                .transpose()?,
        )?;
        let (next, f) =
            next.replace_empty_row(graph, group, replacement.is_some_and(|v| v.is_empty()))?;
        let work = a
            .checked_add(e)
            .and_then(|w| w.checked_add(f))
            .and_then(|w| w.checked_add(b))
            .and_then(|w| w.checked_add(c))
            .and_then(|w| w.checked_add(d))
            .map_err(|_| invalid("current group Pin work overflow"))?;
        Ok((next, work))
    }
    fn parameter_index_native(&self) -> Result<u64, ProjectCommandError> {
        node_budget::sum(&[
            node_budget::map::<EventId, RowMetrics>(self.parameter_metrics.len())?,
            node_budget::map::<PortId, DeclaredParameterSources>(self.parameter_sources.len())?,
            self.parameter_sources_nested_native,
            node_budget::map::<(GraphId, EventId), u64>(self.graph_event_counts.len())?,
        ])
    }
    /// Counter updates follow actual handlers and retained main-canvas entry links.
    /// Declarations are immutable in this operation; this update never crosses
    /// handlers with all parameters and creates only one COW counter path.
    fn change_graph_event_source(
        &self,
        graph: GraphId,
        event: EventId,
        adding: bool,
    ) -> Result<(Self, CollectionEditStats), ProjectCommandError> {
        if self.events.get(&event).is_none() {
            return Err(invalid("current graph event declaration missing"));
        }
        let key = (graph, event);
        let before = self.graph_event_counts.get(&key).copied().unwrap_or(0);
        let after = if adding {
            before.checked_add(1)
        } else {
            before.checked_sub(1)
        }
        .ok_or_else(|| invalid("current graph event refcount differs"))?;
        let (counts, work) = if after == 0 {
            self.graph_event_counts.removed(&key)
        } else {
            self.graph_event_counts.inserted(key, after)
        };
        let mut next = self.clone();
        next.retained_native = self
            .retained_native
            .checked_sub(node_budget::map::<(GraphId, EventId), u64>(
                self.graph_event_counts.len(),
            )?)
            .and_then(|n| {
                n.checked_add(node_budget::map::<(GraphId, EventId), u64>(counts.len()).ok()?)
            })
            .ok_or_else(|| invalid("current graph event counter native overflow"))?;
        next.graph_event_counts = counts;
        Ok((next, work))
    }
    pub(super) fn entry_source_summary(
        &self,
        graph: GraphId,
        node: NodeId,
    ) -> Result<SourceLookupSummary, ProjectCommandError> {
        let refs = self.references.node_refs_summary((graph, node))?;
        let parameters = refs
            .count
            .checked_mul(self.max_parameter_metrics.entries)
            .ok_or_else(|| invalid("entry parameter comparison upper overflow"))?;
        let comparison_bytes = refs
            .count
            .checked_mul(self.max_parameter_metrics.compact)
            .ok_or_else(|| invalid("entry parameter byte upper overflow"))?;
        let height = self
            .references
            .node_ref_lookup_height()
            .checked_add(refs.height)
            .and_then(|n| n.checked_add(self.events.lookup_height()))
            .and_then(|n| n.checked_add(self.handlers.lookup_height()))
            .and_then(|n| n.checked_add(self.graph_event_counts.height()))
            .and_then(|n| n.checked_add(8))
            .ok_or_else(|| invalid("entry source lookup height overflow"))?;
        let lookup_work = refs
            .count
            .checked_add(1)
            .and_then(|n| n.checked_mul(height as u64))
            .and_then(|n| n.checked_mul(256))
            .ok_or_else(|| invalid("entry source lookup work overflow"))?;
        Ok(SourceLookupSummary {
            sources: refs.count,
            parameters,
            comparison_bytes,
            lookup_work,
        })
    }
    pub(super) fn parameter_source_summary(
        &self,
        _graph: GraphId,
        port: PortId,
    ) -> Result<SourceLookupSummary, ProjectCommandError> {
        let row = self.parameter_sources.get(&port);
        let mut summary = row.map_or(SourceLookupSummary::default(), |row| row.summary);
        if row.is_some_and(|row| row.summary.sources != row.events.len() as u64) {
            return Err(invalid("declared parameter source summary differs"));
        }
        // All declaration sources form a conservative query upper. The visitor
        // below filters each by the current graph counter without allocation.
        let height = self
            .parameter_sources
            .height()
            .checked_add(row.map_or(0, |row| row.events.height()))
            .and_then(|n| n.checked_add(self.graph_event_counts.height()))
            .and_then(|n| n.checked_add(self.events.lookup_height()))
            .and_then(|n| n.checked_add(8))
            .ok_or_else(|| invalid("parameter source lookup height overflow"))?;
        summary.lookup_work = summary
            .sources
            .checked_add(1)
            .and_then(|n| n.checked_mul(height as u64))
            .and_then(|n| n.checked_mul(256))
            .ok_or_else(|| invalid("parameter source lookup work overflow"))?;
        Ok(summary)
    }
    pub(super) fn visit_entry_event_sources<'a>(
        &'a self,
        graph: GraphId,
        node: NodeId,
        mut visit: impl FnMut(&'a EventDeclaration) -> Result<(), ProjectCommandError>,
    ) -> Result<(), ProjectCommandError> {
        let Some(refs) = self.references.node_refs((graph, node)) else {
            return Ok(());
        };
        refs.try_visit_borrowed(|reference, _| {
            let event = match reference {
                node_indexes::AttachmentRef::Handler(id) => {
                    let handler = self
                        .handlers
                        .get(id)
                        .ok_or_else(|| invalid("current entry handler locator stale"))?;
                    if handler.graph != graph || handler.entry != node {
                        return Err(invalid("current entry handler scope differs"));
                    }
                    self.events
                        .get(&handler.event)
                        .ok_or_else(|| invalid("current entry handler event missing"))?
                }
                node_indexes::AttachmentRef::EventEntry(id) => {
                    let event = self
                        .events
                        .get(id)
                        .ok_or_else(|| invalid("current entry event locator stale"))?;
                    if self.main_event_graph != Some(graph) || event.entry != Some(node) {
                        return Err(invalid("current event entry scope differs"));
                    }
                    event
                }
                _ => return Ok(()),
            };
            visit(event)
        })
    }
    pub(super) fn visit_parameter_event_sources<'a>(
        &'a self,
        graph: GraphId,
        port: PortId,
        mut visit: impl FnMut(&'a EventDeclaration) -> Result<(), ProjectCommandError>,
    ) -> Result<(), ProjectCommandError> {
        let Some(row) = self.parameter_sources.get(&port) else {
            return Ok(());
        };
        row.events.try_visit_borrowed(|event, _| {
            let Some(count) = self.graph_event_counts.get(&(graph, *event)) else {
                return Ok(());
            };
            if *count == 0 {
                return Err(invalid("current graph parameter event count is zero"));
            }
            let event = self
                .events
                .get(event)
                .ok_or_else(|| invalid("current parameter declaration missing"))?;
            visit(event)
        })
    }
    pub(super) fn graph_event_source_count(&self, graph: GraphId, event: EventId) -> u64 {
        self.graph_event_counts
            .get(&(graph, event))
            .copied()
            .unwrap_or(0)
    }
    pub(super) fn event(&self, id: blueprint_definition::EventId) -> Option<&EventDeclaration> {
        self.events.get(&id)
    }
    pub(super) fn handler(
        &self,
        id: blueprint_definition::HandlerId,
    ) -> Option<&EventHandlerDeclaration> {
        self.handlers.get(&id)
    }
    pub(super) fn event_members(
        &self,
    ) -> &ordered_members::OrderedMembers<EventId, EventDeclaration> {
        &self.events
    }
    pub(super) fn handler_members(
        &self,
    ) -> &ordered_members::OrderedMembers<HandlerId, EventHandlerDeclaration> {
        &self.handlers
    }
    pub(super) fn events_len(&self) -> usize {
        self.events.len()
    }
    pub(super) fn event_lookup_height(&self) -> usize {
        self.events.lookup_height()
    }
    pub(super) fn handlers_len(&self) -> usize {
        self.handlers.len()
    }
    pub(super) fn empty_group_pins(&self, graph: GraphId) -> &EmptyRows {
        self.empty_group_pins
            .get(&graph)
            .expect("current empty group Pin root")
    }
    pub(super) fn comment_metrics(&self, graph: GraphId, id: PresentationId) -> Option<RowMetrics> {
        self.metrics.get(&AuxKey::Comment(graph, id)).copied()
    }
    pub(super) fn group_metrics(&self, graph: GraphId, id: PresentationId) -> Option<RowMetrics> {
        self.metrics.get(&AuxKey::Group(graph, id)).copied()
    }
    pub(super) fn group_pin_metrics(
        &self,
        graph: GraphId,
        id: PresentationId,
    ) -> Option<RowMetrics> {
        self.metrics.get(&AuxKey::GroupPins(graph, id)).copied()
    }
    pub(super) fn event_metrics(&self, id: EventId) -> Option<RowMetrics> {
        self.metrics.get(&AuxKey::Event(id)).copied()
    }
    pub(super) fn handler_metrics(&self, id: HandlerId) -> Option<RowMetrics> {
        self.metrics.get(&AuxKey::Handler(id)).copied()
    }
    /// Historical maximum is a conservative source-built upper, never payload credit.
    pub(super) fn max_row_metrics(&self) -> RowMetrics {
        self.max_row_metrics
    }
    pub(super) fn max_group_metrics(&self) -> RowMetrics {
        self.max_group_metrics
    }
    fn replace_metric(
        &self,
        key: AuxKey,
        value: Option<RowMetrics>,
    ) -> Result<(Self, CollectionEditStats), ProjectCommandError> {
        if self.metrics.get(&key).copied() == value {
            return Ok((self.clone(), Default::default()));
        }
        let (metrics, work) = match value {
            Some(value) => self.metrics.inserted(key, value),
            None => self.metrics.removed(&key),
        };
        let mut next = self.clone();
        next.retained_native = self
            .retained_native
            .checked_sub(node_budget::map::<AuxKey, RowMetrics>(self.metrics.len())?)
            .and_then(|n| {
                n.checked_add(node_budget::map::<AuxKey, RowMetrics>(metrics.len()).ok()?)
            })
            .ok_or_else(|| invalid("current aux metric native overflow"))?;
        next.metrics = metrics;
        if let Some(value) = value {
            next.max_row_metrics = next.max_row_metrics.cover(value);
        }
        if matches!(key, AuxKey::Group(..)) {
            if let Some(value) = value {
                next.max_group_metrics = next.max_group_metrics.cover(value);
            }
        }
        Ok((next, work))
    }
    fn replace_empty_row(
        &self,
        graph: GraphId,
        id: PresentationId,
        empty: bool,
    ) -> Result<(Self, CollectionEditStats), ProjectCommandError> {
        let old = self.empty_group_pins(graph);
        if old.get(&id).is_some() == empty {
            return Ok((self.clone(), Default::default()));
        }
        let (rows, a) = if empty {
            old.inserted(id, ())
        } else {
            old.removed(&id)
        };
        let mut next = self.clone();
        next.retained_native = self
            .retained_native
            .checked_sub(node_budget::map::<PresentationId, ()>(old.len())?)
            .and_then(|n| n.checked_add(node_budget::map::<PresentationId, ()>(rows.len()).ok()?))
            .ok_or_else(|| invalid("empty group Pin index native overflow"))?;
        let (root, b) = self.empty_group_pins.inserted(graph, rows);
        next.empty_group_pins = root;
        Ok((
            next,
            a.checked_add(b)
                .map_err(|_| invalid("empty group Pin index work overflow"))?,
        ))
    }
    fn replace_references(
        &mut self,
        references: node_indexes::ReverseReferences,
    ) -> Result<(), ProjectCommandError> {
        self.retained_native = self
            .retained_native
            .checked_sub(self.references.retained_native()?)
            .and_then(|n| n.checked_add(references.retained_native().ok()?))
            .ok_or_else(|| invalid("current attachment locator native overflow"))?;
        self.references = references;
        Ok(())
    }
    fn replace_fixed_text(
        &mut self,
        graph: GraphId,
        before: usize,
        after: usize,
    ) -> Result<CollectionEditStats, ProjectCommandError> {
        let mut metric = *self
            .fixed_presentation_text
            .get(&graph)
            .ok_or_else(|| invalid("current graph aux source missing"))?;
        metric.fixed_text = metric
            .fixed_text
            .checked_sub(before as u64)
            .and_then(|n| n.checked_add(after as u64))
            .ok_or_else(|| invalid("current presentation text overflow"))?;
        let (root, work) = self.fixed_presentation_text.inserted(graph, metric);
        self.fixed_presentation_text = root;
        Ok(work)
    }
    pub(super) fn replace_comment(
        &self,
        graph: GraphId,
        id: PresentationId,
        before: &CommentBox,
        after: &CommentBox,
    ) -> Result<(Self, CollectionEditStats), ProjectCommandError> {
        self.edit_comment(graph, id, Some(before), Some(after))
    }
    pub(super) fn edit_comment(
        &self,
        graph: GraphId,
        id: PresentationId,
        before: Option<&CommentBox>,
        after: Option<&CommentBox>,
    ) -> Result<(Self, CollectionEditStats), ProjectCommandError> {
        let rows = self.comments(graph);
        if before.into_iter().chain(after).any(|v| v.id != id)
            || !exact_json_eq(&rows.get(&id), &before)
        {
            return Err(invalid("current exact comment differs"));
        }
        let old = self.comment_metrics(graph, id).map_or(0, |v| v.native);
        let metric = after
            .map(|v| RowMetrics::measured(v, true, v.members.len()))
            .transpose()?;
        let old_table = node_budget::map::<PresentationId, CommentBox>(rows.len())?;
        let (rows, a) = match after {
            Some(v) => rows.inserted(id, v.clone()),
            None => rows.removed(&id),
        };
        let new_table = node_budget::map::<PresentationId, CommentBox>(rows.len())?;
        let (root, b) = self.comments.inserted(graph, rows);
        let (refs, c) = self.references.replace_node_row(
            graph,
            node_indexes::AttachmentRef::Comment(id),
            before.map_or(&[][..], |v| v.members.as_slice()),
            after.map_or(&[][..], |v| v.members.as_slice()),
        )?;
        let mut next = self.clone();
        next.comments = root;
        next.retained_native = node_budget::sum(&[
            next.retained_native
                .checked_sub(old)
                .and_then(|n| n.checked_sub(old_table))
                .ok_or_else(|| invalid("comment native underflow"))?,
            new_table,
            metric.map_or(0, |v| v.native),
        ])?;
        next.replace_references(refs)?;
        let d = next.replace_fixed_text(
            graph,
            before.map_or(0, |v| v.title.len()),
            after.map_or(0, |v| v.title.len()),
        )?;
        let (next, e) = next.replace_metric(AuxKey::Comment(graph, id), metric)?;
        Ok((
            next,
            [a, b, c, d, e]
                .into_iter()
                .try_fold(CollectionEditStats::default(), |s, t| s.checked_add(t))
                .map_err(|_| invalid("comment path count overflow"))?,
        ))
    }
    pub(super) fn replace_group_metadata(
        &self,
        graph: GraphId,
        id: PresentationId,
        before: Option<&CollapsedGroup>,
        after: Option<&CollapsedGroup>,
    ) -> Result<(Self, CollectionEditStats), ProjectCommandError> {
        if before.is_some_and(|v| v.id != id) || after.is_some_and(|v| v.id != id) {
            return Err(invalid("group metadata identity differs"));
        }
        let old_metric = before
            .map(|v| RowMetrics::measured(v, true, v.members.len()))
            .transpose()?;
        if old_metric != self.group_metrics(graph, id) {
            return Err(invalid("current group metric differs"));
        }
        let new_metric = after
            .map(|v| RowMetrics::measured(v, true, v.members.len()))
            .transpose()?;
        let (references, a) = self.references.replace_node_row(
            graph,
            node_indexes::AttachmentRef::Group(id),
            before.map_or(&[], |v| v.members.as_slice()),
            after.map_or(&[], |v| v.members.as_slice()),
        )?;
        let (references, b) = references.replace_group_parent(
            graph,
            id,
            before.and_then(|v| v.parent),
            after.and_then(|v| v.parent),
        )?;
        let mut next = self.clone();
        next.replace_references(references)?;
        let c = next.replace_fixed_text(
            graph,
            before.map_or(0, |v| v.title.len()),
            after.map_or(0, |v| v.title.len()),
        )?;
        let (next, d) = next.replace_metric(AuxKey::Group(graph, id), new_metric)?;
        Ok((
            next,
            a.checked_add(b)
                .and_then(|w| w.checked_add(c))
                .and_then(|w| w.checked_add(d))
                .map_err(|_| invalid("group metadata update work overflow"))?,
        ))
    }
    /// Install the sources used by event/parameter lookups without visiting
    /// unrelated declarations. Retired events keep their own payload metric.
    pub(super) fn edit_event(
        &mut self,
        id: EventId,
        before: Option<&EventDeclaration>,
        after: Option<&EventDeclaration>,
        previous: Option<EventId>,
        next: Option<EventId>,
    ) -> Result<(), ProjectCommandError> {
        let known = self.events.known(&id).is_some();
        let old_parameter_native = self.parameter_index_native()?;
        for (row, add) in [(before, false), (after, true)] {
            let Some(row) = row else { continue };
            if row.id != id {
                return Err(invalid("event row identity differs"));
            }
            let metric = RowMetrics::measured(&row.parameters, true, row.parameters.len())?;
            for p in &row.parameters {
                let old = self
                    .parameter_sources
                    .get(&p.id)
                    .cloned()
                    .unwrap_or_default();
                if old.events.get(&id).is_some() == add {
                    return Err(invalid("event parameter source differs"));
                }
                let events = if add {
                    old.events.inserted(id, ()).0
                } else {
                    old.events.removed(&id).0
                };
                let adjust = |value: u64, n: u64| {
                    if add {
                        value.checked_add(n)
                    } else {
                        value.checked_sub(n)
                    }
                };
                let summary = SourceLookupSummary {
                    sources: adjust(old.summary.sources, 1)
                        .ok_or_else(|| invalid("event source count differs"))?,
                    parameters: adjust(old.summary.parameters, metric.entries)
                        .ok_or_else(|| invalid("event parameter count differs"))?,
                    comparison_bytes: adjust(old.summary.comparison_bytes, metric.compact)
                        .ok_or_else(|| invalid("event parameter bytes differ"))?,
                    ..old.summary
                };
                self.parameter_sources_nested_native = self
                    .parameter_sources_nested_native
                    .checked_sub(node_budget::map::<EventId, ()>(old.events.len())?)
                    .and_then(|n| {
                        n.checked_add(node_budget::map::<EventId, ()>(events.len()).ok()?)
                    })
                    .ok_or_else(|| invalid("parameter source allocation differs"))?;
                self.parameter_sources = if events.is_empty() {
                    self.parameter_sources.removed(&p.id).0
                } else {
                    self.parameter_sources
                        .inserted(p.id, DeclaredParameterSources { events, summary })
                        .0
                };
            }
            if add {
                self.max_parameter_metrics = self.max_parameter_metrics.cover(metric);
                self.parameter_metrics = self.parameter_metrics.inserted(id, metric).0;
            } else {
                self.parameter_metrics = self.parameter_metrics.removed(&id).0;
            }
        }
        self.retained_native = self
            .retained_native
            .checked_sub(old_parameter_native)
            .and_then(|n| n.checked_add(self.parameter_index_native().ok()?))
            .ok_or_else(|| invalid("event parameter native overflow"))?;
        let old_metric = self.event_metrics(id);
        let old_entry = before.and_then(|v| v.entry);
        let new_entry = after.and_then(|v| v.entry);
        if old_entry != new_entry {
            let graph = self
                .main_event_graph
                .ok_or_else(|| invalid("event entry has no current main graph"))?;
            let (refs, _) = self.references.replace_node_row(
                graph,
                node_indexes::AttachmentRef::EventEntry(id),
                old_entry.as_slice(),
                new_entry.as_slice(),
            )?;
            self.replace_references(refs)?;
        }
        self.events = match (before, after) {
            (None, Some(row)) => self.events.insert_between(
                id,
                Arc::new(row.clone()),
                previous,
                next,
                MemberBudget::UNRESTRICTED,
            ),
            (Some(row), None) => self
                .events
                .retire_exact(&id, row, MemberBudget::UNRESTRICTED),
            (Some(a), Some(b)) => {
                self.events
                    .replace_exact(&id, a, Arc::new(b.clone()), MemberBudget::UNRESTRICTED)
            }
            (None, None) => return Err(invalid("empty event edit")),
        }
        .map_err(|_| invalid("event source or order differs"))?
        .0;
        if let Some(row) = after {
            let metric = RowMetrics::measured(row, true, row.parameters.len())?;
            let native = self
                .retained_native
                .checked_sub(old_metric.map_or(0, |m| m.native))
                .ok_or_else(|| invalid("event retained allocation differs"))?;
            self.retained_native = node_budget::sum(&[
                native,
                metric.native,
                node_budget::map::<EventId, ordered_members::Slot<EventId, EventDeclaration>>(
                    usize::from(!known),
                )?,
            ])?;
            *self = self.replace_metric(AuxKey::Event(id), Some(metric))?.0;
        }
        Ok(())
    }
    pub(super) fn edit_handler(
        &mut self,
        id: HandlerId,
        before: Option<&EventHandlerDeclaration>,
        after: Option<&EventHandlerDeclaration>,
        previous: Option<HandlerId>,
        next: Option<HandlerId>,
    ) -> Result<(), ProjectCommandError> {
        if let (Some(a), Some(b)) = (before, after) {
            if a.id != id || b.id != id {
                return Err(invalid("handler source identity differs"));
            }
            let old_metric = self
                .handler_metrics(id)
                .ok_or_else(|| invalid("handler source metric absent"))?;
            self.handlers = self
                .handlers
                .replace_exact(&id, a, Arc::new(b.clone()), MemberBudget::UNRESTRICTED)
                .map_err(|_| invalid("handler exact replacement differs"))?
                .0;
            for (row, add) in [(a, false), (b, true)] {
                let entry = Some(row.entry);
                let (old, new) = if add { (None, entry) } else { (entry, None) };
                let (refs, _) = self.references.replace_node_row(
                    row.graph,
                    node_indexes::AttachmentRef::Handler(id),
                    old.as_slice(),
                    new.as_slice(),
                )?;
                self.replace_references(refs)?;
                *self = self.change_graph_event_source(row.graph, row.event, add)?.0;
            }
            let metric = RowMetrics::measured(b, true, 1)?;
            self.retained_native = self
                .retained_native
                .checked_sub(old_metric.native)
                .and_then(|n| n.checked_add(metric.native))
                .ok_or_else(|| invalid("handler replacement native overflow"))?;
            *self = self.replace_metric(AuxKey::Handler(id), Some(metric))?.0;
        } else if let Some(row) = before {
            *self = self.retire_handler(id, row)?.0;
        } else if let Some(row) = after {
            *self = self.restore_handler(id, row, previous, next)?.0;
        } else {
            return Err(invalid("empty handler edit"));
        }
        Ok(())
    }
    pub(super) fn replace_event(
        &self,
        graph: GraphId,
        id: EventId,
        before: &EventDeclaration,
        after: &EventDeclaration,
    ) -> Result<(Self, CollectionEditStats), ProjectCommandError> {
        if before.id != id
            || after.id != id
            || self
                .events
                .get(&id)
                .is_none_or(|v| !exact_json_eq(v, before))
        {
            return Err(invalid("current exact event differs"));
        }
        if before.host_event != after.host_event
            || before.name != after.name
            || before.parameters != after.parameters
        {
            return Err(invalid(
                "current entry update cannot change event declaration parameters/source",
            ));
        }
        if before.entry != after.entry && self.main_event_graph != Some(graph) {
            return Err(invalid("current event entry graph differs"));
        }
        let old_metric = self
            .event_metrics(id)
            .ok_or_else(|| invalid("current event metric missing"))?;
        let metric = RowMetrics::measured(after, true, after.parameters.len())?;
        let (events, a) = self
            .events
            .replace_exact(
                &id,
                before,
                Arc::new(after.clone()),
                MemberBudget::UNRESTRICTED,
            )
            .map_err(|_| invalid("current event replace differs"))?;
        let (references, b) = self.references.replace_node_row(
            graph,
            node_indexes::AttachmentRef::EventEntry(id),
            before.entry.as_slice(),
            after.entry.as_slice(),
        )?;
        let mut next = self.clone();
        next.events = events;
        next.replace_references(references)?;
        let source_work = CollectionEditStats::default();
        next.retained_native = next
            .retained_native
            .checked_sub(old_metric.native)
            .and_then(|n| n.checked_add(metric.native))
            .ok_or_else(|| invalid("current event native overflow"))?;
        let (next, c) = next.replace_metric(AuxKey::Event(id), Some(metric))?;
        Ok((
            next,
            a.checked_add(b)
                .and_then(|w| w.checked_add(c))
                .and_then(|w| w.checked_add(source_work))
                .map_err(|_| invalid("event update work overflow"))?,
        ))
    }
    pub(super) fn retire_handler(
        &self,
        id: HandlerId,
        expected: &EventHandlerDeclaration,
    ) -> Result<(Self, CollectionEditStats), ProjectCommandError> {
        if expected.id != id
            || self
                .handlers
                .get(&id)
                .is_none_or(|v| !exact_json_eq(v, expected))
        {
            return Err(invalid("current exact handler differs"));
        }
        let (handlers, a) = self
            .handlers
            .retire_exact(&id, expected, MemberBudget::UNRESTRICTED)
            .map_err(|_| invalid("current handler retirement differs"))?;
        let (references, b) = self.references.replace_node_row(
            expected.graph,
            node_indexes::AttachmentRef::Handler(id),
            &[expected.entry],
            &[],
        )?;
        let mut next = self.clone();
        next.handlers = handlers;
        next.replace_references(references)?;
        let (next, source_work) =
            next.change_graph_event_source(expected.graph, expected.event, false)?;
        // OrderedMembers retains the exact retired payload and slot, so it remains charged.
        Ok((
            next,
            a.checked_add(b)
                .and_then(|w| w.checked_add(source_work))
                .map_err(|_| invalid("handler retirement work overflow"))?,
        ))
    }
    pub(super) fn restore_handler(
        &self,
        id: HandlerId,
        expected: &EventHandlerDeclaration,
        left: Option<HandlerId>,
        right: Option<HandlerId>,
    ) -> Result<(Self, CollectionEditStats), ProjectCommandError> {
        if expected.id != id || self.handlers.get(&id).is_some() {
            return Err(invalid("restored handler identity differs"));
        }
        let metric = RowMetrics::measured(expected, true, 1)?;
        if self.handler_metrics(id).is_some_and(|old| old != metric) {
            return Err(invalid("restored handler metric differs"));
        }
        let missing = self.handlers.status(&id) == MemberStatus::Missing;
        let (handlers, a) = self
            .handlers
            .insert_between(
                id,
                Arc::new(expected.clone()),
                left,
                right,
                MemberBudget::UNRESTRICTED,
            )
            .map_err(|_| invalid("handler exact restoration/order differs"))?;
        let (references, b) = self.references.replace_node_row(
            expected.graph,
            node_indexes::AttachmentRef::Handler(id),
            &[],
            &[expected.entry],
        )?;
        let mut next = self.clone();
        next.replace_references(references)?;
        if missing {
            next.retained_native = node_budget::sum(&[
                next.retained_native
                    .checked_sub(node_budget::map::<
                        HandlerId,
                        ordered_members::Slot<HandlerId, EventHandlerDeclaration>,
                    >(self.handlers.slot_count())?)
                    .ok_or_else(|| invalid("handler native underflow"))?,
                metric.native,
                node_budget::map::<
                    HandlerId,
                    ordered_members::Slot<HandlerId, EventHandlerDeclaration>,
                >(handlers.slot_count())?,
            ])?;
        }
        next.handlers = handlers;
        let (next, source_work) =
            next.change_graph_event_source(expected.graph, expected.event, true)?;
        let (next, c) = next.replace_metric(AuxKey::Handler(id), Some(metric))?;
        Ok((
            next,
            a.checked_add(b)
                .and_then(|w| w.checked_add(c))
                .and_then(|w| w.checked_add(source_work))
                .map_err(|_| invalid("handler restoration work overflow"))?,
        ))
    }
    pub(super) fn delete_mutation_paths_upper(
        &self,
        graph: GraphId,
        n: &DeleteAuxMutations,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        use blueprint_definition::author_collections::CollectionAllocationUpper as Upper;
        let mut result = Upper::default();
        let mut append = |part: Result<Upper, ProjectCommandError>| {
            result = result
                .checked_add(part?)
                .map_err(|_| invalid("delete auxiliary paths overflow"))?;
            Ok::<_, ProjectCommandError>(())
        };
        let gp = n
            .group_pins_insert
            .checked_add(n.group_pins_replace)
            .and_then(|v| v.checked_add(n.group_pins_remove))
            .ok_or_else(|| invalid("delete group Pin row count overflow"))?;
        let groups = n
            .groups_insert
            .checked_add(n.groups_replace)
            .and_then(|v| v.checked_add(n.groups_remove))
            .ok_or_else(|| invalid("delete group row count overflow"))?;
        append(wire_state::map_operations_upper(
            self.comments(graph),
            0,
            n.comments,
            0,
        ))?;
        append(wire_state::map_operations_upper(
            &self.comments,
            0,
            n.comments,
            0,
        ))?;
        append(wire_state::map_operations_upper(
            self.group_pins(graph),
            n.group_pins_insert,
            n.group_pins_replace,
            n.group_pins_remove,
        ))?;
        append(wire_state::map_operations_upper(&self.group_pins, 0, gp, 0))?;
        let fixed = n
            .comments
            .checked_add(groups)
            .and_then(|v| v.checked_add(gp))
            .ok_or_else(|| invalid("delete fixed metadata count overflow"))?;
        append(wire_state::map_operations_upper(
            &self.fixed_presentation_text,
            0,
            fixed,
            0,
        ))?;
        let metric_insert = n
            .groups_insert
            .checked_add(n.group_pins_insert)
            .and_then(|v| v.checked_add(n.handlers_restore))
            .ok_or_else(|| invalid("delete metric insert overflow"))?;
        let metric_replace = n
            .comments
            .checked_add(n.groups_replace)
            .and_then(|v| v.checked_add(n.group_pins_replace))
            .and_then(|v| v.checked_add(n.events))
            .and_then(|v| v.checked_add(n.handlers_restore))
            .ok_or_else(|| invalid("delete metric replace overflow"))?;
        let metric_remove = n
            .groups_remove
            .checked_add(n.group_pins_remove)
            .ok_or_else(|| invalid("delete metric removal overflow"))?;
        // Restored handlers may have retained or cold-missing metrics; only
        // this actual metric root pays the two possible insertion branches.
        append(wire_state::map_operations_upper(
            &self.metrics,
            metric_insert,
            metric_replace,
            metric_remove,
        ))?;
        append(wire_state::map_operations_upper(
            self.empty_group_pins(graph),
            n.empty_insert,
            0,
            n.empty_remove,
        ))?;
        append(wire_state::map_operations_upper(
            &self.empty_group_pins,
            0,
            n.empty_insert
                .checked_add(n.empty_remove)
                .ok_or_else(|| invalid("delete empty index edits overflow"))?,
            0,
        ))?;
        append(
            self.events
                .deletion_mutation_upper(0, 0, n.events)
                .map_err(|_| invalid("event path upper overflow")),
        )?;
        append(
            self.handlers
                .deletion_mutation_upper(n.handlers_retire, n.handlers_restore, 0)
                .map_err(|_| invalid("handler path upper overflow")),
        )?;
        // Removing the last handler removes its graph counter; otherwise it
        // replaces it. A restored counter can be absent or already live.
        append(wire_state::map_operations_upper(
            &self.graph_event_counts,
            n.handlers_restore,
            n.handlers_restore
                .checked_add(n.handlers_retire)
                .ok_or_else(|| invalid("delete handler count edits overflow"))?,
            n.handlers_retire,
        ))?;
        append(self.references.delete_mutation_paths_upper(n))?;
        Ok(result)
    }
    pub(super) fn event_handler_metric_paths_after_growth(
        &self,
        puts: usize,
        prior: usize,
    ) -> Result<u64, ProjectCommandError> {
        let heights = |height: usize, len: usize| {
            height
                .checked_add(prior)
                .zip(len.checked_add(prior))
                .ok_or_else(|| invalid("declaration auxiliary metric extent overflow"))
        };
        let (height, len) = heights(self.metrics.height(), self.metrics.len())?;
        Ok(
            wire_state::map_operations_at::<AuxKey, RowMetrics>(height, len, puts, 0, 0)?
                .retained_shallow_bytes,
        )
    }
    pub(super) fn events(&self) -> impl Clone + ExactSizeIterator<Item = &EventDeclaration> {
        self.events.iter().map(|(_, v)| v)
    }
    pub(super) fn handlers(
        &self,
    ) -> impl Clone + ExactSizeIterator<Item = &EventHandlerDeclaration> {
        self.handlers.iter().map(|(_, v)| v)
    }
    pub(super) fn known_handlers(
        &self,
    ) -> impl Iterator<
        Item = (
            HandlerId,
            bool,
            &EventHandlerDeclaration,
            Option<HandlerId>,
            Option<HandlerId>,
        ),
    > {
        self.handlers.known_iter().map(|(id, live, handler)| {
            (
                id,
                live,
                handler,
                *self.handlers.previous(&id).unwrap(),
                *self.handlers.next(&id).unwrap(),
            )
        })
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
    pub(super) fn main_event_graph(&self) -> Option<GraphId> {
        self.main_event_graph
    }
    pub(super) fn install(&self, definition: &mut BlueprintDefinition) {
        definition.main_event_graph = self.main_event_graph;
        definition.events = self.events().cloned().collect();
        definition.handlers = self.handlers().cloned().collect();
        for graph in &mut definition.graphs {
            self.install_graph(graph.id, &mut graph.data);
        }
    }
    pub(super) fn exact_original(&self, definition: &BlueprintDefinition) -> bool {
        self.main_event_graph == definition.main_event_graph
            && self.events().eq(definition.events.iter())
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
        node_budget::map::<AuxKey, RowMetrics>(1)?,
        node_budget::map::<EventId, RowMetrics>(1)?,
        node_budget::map::<PortId, DeclaredParameterSources>(1)?,
        node_budget::map::<EventId, ()>(1)?,
        node_budget::map::<(GraphId, EventId), u64>(1)?,
        node_budget::map::<PresentationId, ()>(1)?,
        node_budget::map::<PresentationId, CommentBox>(1)?,
        node_budget::map::<PresentationId, Vec<GroupPin>>(1)?,
        node_budget::map::<EventId, ordered_members::Slot<EventId, EventDeclaration>>(1)?,
        node_budget::map::<HandlerId, ordered_members::Slot<HandlerId, EventHandlerDeclaration>>(
            1,
        )?,
    ])?;
    let graph_roots = node_budget::sum(&[
        node_budget::map::<GraphId, GraphAuxMetrics>(DefinitionLimits::default().graphs)?,
        node_budget::map::<GraphId, Comments>(DefinitionLimits::default().graphs)?,
        node_budget::map::<GraphId, EmptyRows>(DefinitionLimits::default().graphs)?,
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

#[derive(Clone, Copy, Default)]
pub(super) struct OpeningRows {
    pub graphs: u64,
    pub nodes: u64,
    pub variables: u64,
    pub interfaces: u64,
    pub events: u64,
    pub handlers: u64,
    pub parameters: u64,
}

#[derive(Clone, Copy, Default)]
pub(super) struct OpeningPresentation {
    pub comments: u64,
    pub comment_members: u64,
    pub groups: u64,
    pub group_members: u64,
    pub pin_rows: u64,
    pub exposed_pins: u64,
}

/// The Cold builders insert into initially empty persistent maps. For a
/// collection of nested maps, using their combined insertion count for one
/// tree also bounds every individual tree's height. Owned row buffers and
/// text are covered by the separately prepaid resident/payload term.
pub(super) fn opening_path_stage(
    rows: OpeningRows,
    presentation: OpeningPresentation,
) -> Result<u64, ProjectCommandError> {
    fn paths<K, V>(inserts: u64, replaces: u64) -> Result<u64, ProjectCommandError> {
        let width = |_| invalid("cold current index count width");
        Ok(PersistentAuthorMap::<K, V>::operations_at_upper(
            0,
            0,
            usize::try_from(inserts).map_err(width)?,
            usize::try_from(replaces).map_err(width)?,
            0,
        )
        .map_err(|_| invalid("cold current index paths overflow"))?
        .staged_shallow_bytes)
    }
    fn inserts<K, V>(count: u64) -> Result<u64, ProjectCommandError> {
        paths::<K, V>(count, 0)
    }
    fn owners<T>(count: u64) -> Result<u64, ProjectCommandError> {
        count
            .checked_mul(node_budget::caller_arc_shallow::<T>()?)
            .ok_or_else(|| invalid("cold current row owners overflow"))
    }
    fn ring<K, V>(count: u64) -> Result<u64, ProjectCommandError> {
        // append_new creates a new slot and rewrites the earlier tail.
        node_budget::sum(&[
            paths::<K, ordered_members::Slot<K, V>>(count, count.saturating_sub(1))?,
            owners::<V>(count)?,
        ])
    }
    type GroupRows = PersistentAuthorMap<PresentationId, CollapsedGroup>;
    type NodeRefs = PersistentAuthorMap<node_indexes::AttachmentRef, ()>;
    type GroupPinRefs = PersistentAuthorMap<PresentationId, ()>;
    let aux_rows = node_budget::sum(&[
        rows.events,
        rows.handlers,
        presentation.comments,
        presentation.groups,
        presentation.pin_rows,
    ])?;
    let node_refs = node_budget::sum(&[
        rows.events,
        rows.handlers,
        presentation.comment_members,
        presentation.group_members,
        presentation.exposed_pins,
    ])?;
    // Reference construction uses one forward and one nested insertion for
    // each actual reference. Every group may have a parent and each Pin row
    // may be empty. Outer keys may repeat without increasing their height.
    let reference_iterators =
        node_budget::sum(&[node_refs, presentation.exposed_pins, presentation.groups])?
            .checked_mul(size_of::<usize>() as u64)
            .ok_or_else(|| invalid("cold current reference iterator overflow"))?;
    node_budget::sum(&[
        inserts::<GraphId, NodeMembers>(rows.graphs)?,
        inserts::<GraphId, GroupRows>(rows.graphs)?,
        inserts::<GraphId, Comments>(rows.graphs)?,
        inserts::<GraphId, EmptyRows>(rows.graphs)?,
        inserts::<GraphId, GroupPins>(rows.graphs)?,
        inserts::<GraphId, GraphAuxMetrics>(rows.graphs)?,
        ring::<NodeId, NodeImage>(rows.nodes)?,
        owners::<NodeData>(rows.nodes)?,
        ring::<VariableId, VariableDeclaration>(rows.variables)?,
        inserts::<Arc<str>, VariableId>(rows.variables)?,
        ring::<blueprint_definition::ExportId, InterfaceDeclaration>(rows.interfaces)?,
        inserts::<Arc<str>, blueprint_definition::ExportId>(rows.interfaces)?,
        ring::<EventId, EventDeclaration>(rows.events)?,
        ring::<HandlerId, EventHandlerDeclaration>(rows.handlers)?,
        inserts::<AuxKey, RowMetrics>(aux_rows)?,
        inserts::<PresentationId, CommentBox>(presentation.comments)?,
        inserts::<PresentationId, CollapsedGroup>(presentation.groups)?,
        inserts::<PresentationId, Vec<GroupPin>>(presentation.pin_rows)?,
        inserts::<PresentationId, ()>(presentation.pin_rows)?,
        inserts::<EventId, RowMetrics>(rows.events)?,
        inserts::<PortId, DeclaredParameterSources>(rows.parameters)?,
        inserts::<EventId, ()>(rows.parameters)?,
        inserts::<(GraphId, EventId), u64>(rows.handlers)?,
        inserts::<NodeKey, NodeRefs>(node_refs)?,
        inserts::<node_indexes::AttachmentRef, ()>(node_refs)?,
        inserts::<(GraphId, NodeId, BlueprintPinId), GroupPinRefs>(presentation.exposed_pins)?,
        inserts::<PresentationId, ()>(presentation.exposed_pins)?,
        inserts::<(GraphId, PresentationId), GroupPinRefs>(presentation.groups)?,
        inserts::<PresentationId, ()>(presentation.groups)?,
        reference_iterators,
    ])
}

impl CurrentMembers {
    pub(super) fn move_group_paths(
        &self,
        growth: usize,
        n: usize,
    ) -> Result<u64, ProjectCommandError> {
        fn replaced<K, V>(
            map: &PersistentAuthorMap<K, V>,
            growth: usize,
            n: usize,
        ) -> Result<u64, ProjectCommandError> {
            let len = map
                .len()
                .checked_add(growth)
                .ok_or_else(|| invalid("group table size overflow"))?;
            let height = map
                .height()
                .checked_add(growth)
                .ok_or_else(|| invalid("group table height overflow"))?
                .min(2 * (usize::BITS - len.max(1).leading_zeros()) as usize + 2);
            Ok(
                PersistentAuthorMap::<K, V>::operations_at_upper(height, len, 0, n, 0)
                    .map_err(|_| invalid("group translation path overflow"))?
                    .staged_shallow_bytes,
            )
        }
        node_budget::sum(&[
            replaced(&self.fixed_presentation_text, growth, n)?,
            replaced(&self.metrics, growth, n)?,
        ])
    }
}
