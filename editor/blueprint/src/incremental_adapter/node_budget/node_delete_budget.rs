//! Local deletion reserves from accepted source numbers and borrowed input shape.
//! No planner, owning DTO, BTree selection, candidate or full document is built here.
use super::super::current_members::DeleteAuxMutations;
use super::super::node_indexes::AttachmentRef;
use super::super::wire_state::{self, EdgeKey};
use super::*;
use blueprint_definition::{EventHandlerDeclaration, EventId, HandlerId, PortId, SignatureShape};
use cell_project::{
    ProjectDomainTransitionUpperBound, ProjectDomainTypedActionUpperBound as Upper,
};
use cell_semantics::{SemanticIdentity, SemanticName};

fn add(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_add(b)
        .ok_or_else(|| invalid("delete fee addition overflow"))
}
fn mul(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_mul(b)
        .ok_or_else(|| invalid("delete fee multiplication overflow"))
}
fn width(n: u64) -> Result<usize, ProjectCommandError> {
    usize::try_from(n).map_err(|_| invalid("delete fee count width"))
}
/// Rust BTree B=6: shallow node slots and allocator overhead are separate from
/// the owned values/strings and the persistent COW paths charged below.
fn tree<K, V>(n: u64) -> Result<u64, ProjectCommandError> {
    if n == 0 {
        return Ok(0);
    }
    mul(
        1 + (n - 1) / 5,
        (11 * (size_of::<K>() + size_of::<V>()) + 12 * size_of::<usize>() + 256) as u64,
    )
}
fn string(n: usize) -> Result<u64, ProjectCommandError> {
    add(n as u64, 64)
}
fn reference_native(r: &SemanticRef) -> Result<u64, ProjectCommandError> {
    let more = match &r.identity {
        SemanticIdentity::Persistent { .. } => 0,
        SemanticIdentity::Runtime { local, .. } => string(local.len())?,
        SemanticIdentity::DocumentPath { path, .. } => string(path.as_str().len())?,
    };
    sum(&[
        size_of::<SemanticRef>() as u64 + 128,
        string(r.kind.as_str().len())?,
        more,
    ])
}
fn semantic_value_native(v: &SemanticValue, depth: usize) -> Result<u64, ProjectCommandError> {
    if depth > 64 {
        return Err(invalid("delete request depth"));
    }
    let more = match v {
        SemanticValue::Text(text) => string(text.len())?,
        SemanticValue::Reference(reference) => reference_native(reference)?,
        SemanticValue::List(items) => {
            let mut bytes = add(
                256,
                mul(items.len() as u64, size_of::<SemanticValue>() as u64)?,
            )?;
            for item in items {
                bytes = add(bytes, semantic_value_native(item, depth + 1)?)?;
            }
            bytes
        }
        SemanticValue::Object(items) => {
            let mut bytes = tree::<SemanticName, SemanticValue>(items.len() as u64)?;
            for (key, item) in items {
                bytes = sum(&[
                    bytes,
                    string(key.as_str().len())?,
                    semantic_value_native(item, depth + 1)?,
                ])?;
            }
            bytes
        }
        _ => 0,
    };
    add(size_of::<SemanticValue>() as u64 + 64, more)
}
fn request_native(r: &SemanticActionRequest) -> Result<u64, ProjectCommandError> {
    let mut bytes = sum(&[
        size_of::<SemanticActionRequest>() as u64 + 256,
        reference_native(&r.target)?,
        string(r.operation.as_str().len())?,
        tree::<SemanticName, SemanticValue>(r.arguments.len() as u64)?,
    ])?;
    for (key, value) in &r.arguments {
        bytes = sum(&[
            bytes,
            string(key.as_str().len())?,
            semantic_value_native(value, 0)?,
        ])?;
    }
    Ok(bytes)
}
fn supported(state: &Working) -> bool {
    state.indexed_definition()
}
#[derive(Default)]
struct Shape {
    nodes: u64,
    pins: u64,
    edges: u64,
    routes: u64,
    aux_rows: u64,
    body_native: u64,
    retained_payload: u64,
    body_compact: u64,
    row_native: u64,
    row_compact: u64,
    row_work: u64,
    route_native: u64,
    route_compact: u64,
    signature_work: u64,
    restored_groups: u64,
    restored_max_group_members: u64,
    restored_max_members: u64,
    restored_node_refs: u64,
    consumer_stage: u64,
    consumer_work: u64,
    mutations: DeleteAuxMutations,
    presentations: u64,
    parameter_roles: u64,
    reference_updates: u64,
    source_work: u64,
}
/// Fixed numeric receipt for the Native QA window; no profiling/logging or
/// allocation occurs in the production upper visitor.
#[cfg(all(test, not(target_arch = "wasm32")))]
#[derive(Clone, Copy, Serialize)]
struct Components {
    layout_dto_stage: u64,
    codec_stage: u64,
    ordered_cow: u64,
    wire_cow: u64,
    auxiliary_cow: u64,
    identity_cow: u64,
    reference_count_cow: u64,
    outer_cow: u64,
    validation_stage: u64,
    consumer_stage: u64,
    scratch_stage: u64,
    total_stage: u64,
    source_plans: u64,
    source_guard_work: u64,
    nodes: u64,
    pins: u64,
    edges: u64,
    routes: u64,
    auxiliary_rows: u64,
    node_locator_add: usize,
    node_locator_remove: usize,
    pin_locator_add: usize,
    pin_locator_remove: usize,
    parent_locator_add: usize,
    parent_locator_remove: usize,
}
#[cfg(all(test, not(target_arch = "wasm32")))]
std::thread_local! {static COMPONENTS:std::cell::Cell<Option<Components>>=const{std::cell::Cell::new(None)};}
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(super) fn components_for_test() -> serde_json::Value {
    COMPONENTS.with(|slot| serde_json::to_value(slot.take()).expect("numeric delete components"))
}
fn levels(n: u64) -> u64 {
    u64::from(u64::BITS - n.saturating_add(1).leading_zeros()) + 1
}
fn signature_source_work(
    source: super::super::current_members::SourceLookupSummary,
) -> Result<u64, ProjectCommandError> {
    // The current lookup visits immutable source records, checks each selected
    // parameter contract, and compares borrowed names/types. It allocates no
    // event set or parameter DTO; charge its actual cached comparison widths.
    sum(&[
        source.lookup_work,
        mul(source.sources, 256)?,
        mul(source.parameters, 256)?,
        mul(source.comparison_bytes, 8)?,
    ])
}
fn pin_rows(
    state: &Working,
    shape: SignatureShape,
) -> Result<(u64, u64, u64), ProjectCommandError> {
    let env = state
        .base
        .environment
        .as_ref()
        .ok_or_else(|| invalid("delete fee row environment absent"))?;
    let (node, pin, doc) = property_growth::context(state)?;
    let rows = env
        .pin_schema()
        .signature_direction_upper(
            shape.pins,
            shape.inputs,
            shape.outputs,
            shape.id_bytes,
            add(shape.id_bytes, shape.label_bytes)?,
            node,
            pin,
            doc,
        )
        .map_err(invalid)?;
    Ok((rows.native_bytes, rows.compact_bytes, rows.work_units))
}
fn current_node(
    state: &Working,
    graph: GraphId,
    id: NodeId,
    c: &mut Shape,
    require_live: bool,
    candidate_node: bool,
) -> Result<(), ProjectCommandError> {
    let Some(image) = state
        .node_tables
        .get(&graph)
        .and_then(|members| members.get(&id))
    else {
        return if require_live {
            Err(invalid("delete fee target is not live"))
        } else {
            Ok(())
        };
    };
    let key = (graph, id);
    let metric = state
        .indexes()
        .record_metrics(key)
        .ok_or_else(|| invalid("delete fee current record missing"))?;
    if candidate_node {
        c.nodes = add(c.nodes, 1)?;
        c.pins = add(c.pins, image.node.pins.len() as u64)?;
        c.presentations = add(c.presentations, u64::from(image.presentation.is_some()))?;
        c.parameter_roles = add(
            c.parameter_roles,
            u64::from(matches!(
                image.node.property,
                NodeProperty::Parameter(Some(_))
            )),
        )?;
    }
    c.body_native = sum(&[
        c.body_native,
        u64::from(metric.native),
        size_of::<NodePresentation>() as u64 + 64,
    ])?;
    c.body_compact = add(c.body_compact, u64::from(metric.compact_bytes.get()))?;
    c.row_native = sum(&[
        c.row_native,
        u64::from(metric.projection.body_native),
        u64::from(metric.projection.geometry_native),
    ])?;
    c.row_compact = add(c.row_compact, u64::from(metric.projection.body_compact))?;
    let source = match &image.node.property {
        NodeProperty::Parameter(Some(port)) => state
            .current_members
            .parameter_source_summary(graph, *port)?,
        _ => state.current_members.entry_source_summary(graph, id)?,
    };
    c.signature_work = add(c.signature_work, signature_source_work(source)?)?;
    let shape = state
        .current_node_signature_lookup(graph, &image.node)?
        .shape(graph, image.node.as_ref().into())
        .map_err(|e| invalid(e.to_string()))?;
    let (native, compact, work) = pin_rows(state, shape)?;
    c.row_native = add(c.row_native, native)?;
    c.row_compact = add(c.row_compact, compact)?;
    c.row_work = sum(&[c.row_work, work, mul(shape.generated_work, 64)?])?;
    let wires = state
        .wires
        .as_ref()
        .ok_or_else(|| invalid("delete fee wire roots absent"))?
        .graph(graph);
    for pin in &image.node.pins {
        for table in [&wires.incoming, &wires.outgoing] {
            if let Some(adj) = table.get(&(id, *pin)) {
                c.source_work = add(
                    c.source_work,
                    mul(add(adj.edges.len() as u64, adj.route_count as u64)?, 256)?,
                )?;
                c.route_native = add(c.route_native, adj.route_native_bytes)?;
                c.route_compact = add(c.route_compact, adj.route_encoded_bytes as u64)?;
            }
        }
    }
    Ok(())
}

fn selected(
    asset: AssetId,
    request: &SemanticActionRequest,
    id: NodeId,
) -> Result<bool, ProjectCommandError> {
    let mut yes = false;
    super::super::node_delete::visit_request_targets(asset, request, |candidate| {
        yes |= candidate == id;
        Ok(())
    })?;
    Ok(yes)
}
fn surviving_members(
    state: &Working,
    request: &SemanticActionRequest,
    members: &[NodeId],
) -> Result<usize, ProjectCommandError> {
    let mut count = 0usize;
    for id in members {
        if !selected(state.base.asset, request, *id)? {
            count = count
                .checked_add(1)
                .ok_or_else(|| invalid("delete member count overflow"))?;
        }
    }
    Ok(count)
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum FeeRow {
    Comment(PresentationId),
    Group(PresentationId),
    GroupPins(PresentationId),
    Event(EventId),
    Handler(HandlerId),
}
fn visit_prepare_rows(
    state: &Working,
    graph: GraphId,
    request: &SemanticActionRequest,
    mut visit: impl FnMut(FeeRow) -> Result<(), ProjectCommandError>,
) -> Result<(), ProjectCommandError> {
    let groups = state
        .groups
        .get(&graph)
        .ok_or_else(|| invalid("delete fee groups absent"))?;
    super::super::node_delete::visit_request_targets(state.base.asset, request, |node| {
        if let Some(refs) = state.current_members.references.node_refs((graph, node)) {
            refs.try_visit_borrowed(|reference, _| {
                match reference {
                    AttachmentRef::Comment(id) => visit(FeeRow::Comment(*id))?,
                    AttachmentRef::Group(id) => {
                        visit(FeeRow::Group(*id))?;
                        let group = groups
                            .get(id)
                            .ok_or_else(|| invalid("delete fee group locator stale"))?;
                        if surviving_members(state, request, &group.members)? == 0 {
                            if let Some(children) =
                                state.current_members.references.group_children(graph, *id)
                            {
                                children
                                    .try_visit_borrowed(|child, _| visit(FeeRow::Group(*child)))?;
                            }
                            if state.current_members.group_pins(graph).get(id).is_some() {
                                visit(FeeRow::GroupPins(*id))?;
                            }
                        }
                    }
                    AttachmentRef::GroupPin(id, _) => visit(FeeRow::GroupPins(*id))?,
                    AttachmentRef::Handler(id) => visit(FeeRow::Handler(*id))?,
                    AttachmentRef::EventEntry(id) => visit(FeeRow::Event(*id))?,
                }
                Ok(())
            })?;
        }
        Ok(())
    })?;
    state
        .current_members
        .empty_group_pins(graph)
        .try_visit_borrowed(|id, _| visit(FeeRow::GroupPins(*id)))
}
fn add_count(target: &mut usize, n: usize) -> Result<(), ProjectCommandError> {
    *target = target
        .checked_add(n)
        .ok_or_else(|| invalid("delete candidate edit count overflow"))?;
    Ok(())
}
fn prepare_aux_row(
    state: &Working,
    graph: GraphId,
    request: &SemanticActionRequest,
    row: FeeRow,
    c: &mut Shape,
) -> Result<(), ProjectCommandError> {
    let m = &mut c.mutations;
    let metric = match row {
        FeeRow::Comment(id) => {
            let before = state
                .current_members
                .comments(graph)
                .get(&id)
                .ok_or_else(|| invalid("delete comment fee missing"))?;
            let after = surviving_members(state, request, &before.members)?;
            add_count(&mut m.comments, 1)?;
            add_count(&mut m.node_ref_remove, before.members.len())?;
            add_count(&mut m.node_ref_add, after)?;
            c.reference_updates = add(c.reference_updates, (before.members.len() + after) as u64)?;
            state.current_members.comment_metrics(graph, id)
        }
        FeeRow::Group(id) => {
            let groups = state.groups.get(&graph).unwrap();
            let before = groups
                .get(&id)
                .ok_or_else(|| invalid("delete group fee missing"))?;
            let after = surviving_members(state, request, &before.members)?;
            let parent_removed = if let Some(parent) = before.parent {
                let parent = groups
                    .get(&parent)
                    .ok_or_else(|| invalid("delete group parent fee missing"))?;
                surviving_members(state, request, &parent.members)? == 0
            } else {
                false
            };
            if after == before.members.len() && !parent_removed {
                return Ok(());
            }
            if after == 0 {
                add_count(&mut m.groups_remove, 1)?;
            } else {
                add_count(&mut m.groups_replace, 1)?;
            }
            if after != before.members.len() {
                add_count(&mut m.node_ref_remove, before.members.len())?;
                add_count(&mut m.node_ref_add, after)?;
            }
            // The count index intentionally rewrites every old/new member even
            // for a parent-only change; the reverse locator skips equal lists.
            c.reference_updates = add(c.reference_updates, (before.members.len() + after) as u64)?;
            if before.parent.is_some() && (after == 0 || parent_removed) {
                add_count(&mut m.parent_ref_remove, 1)?;
            }
            state.current_members.group_metrics(graph, id)
        }
        FeeRow::GroupPins(id) => {
            let before = state
                .current_members
                .group_pins(graph)
                .get(&id)
                .ok_or_else(|| invalid("delete group Pin fee missing"))?;
            let mut after = 0usize;
            for pin in before {
                if !selected(state.base.asset, request, pin.node)? {
                    after = after
                        .checked_add(1)
                        .ok_or_else(|| invalid("delete Pin count overflow"))?;
                }
            }
            let group = state
                .groups
                .get(&graph)
                .unwrap()
                .get(&id)
                .ok_or_else(|| invalid("delete group Pin group fee missing"))?;
            if surviving_members(state, request, &group.members)? == 0 {
                after = 0;
            }
            if after == 0 {
                add_count(&mut m.group_pins_remove, 1)?;
            } else {
                add_count(&mut m.group_pins_replace, 1)?;
            }
            add_count(&mut m.node_ref_remove, before.len())?;
            add_count(&mut m.node_ref_add, after)?;
            add_count(&mut m.pin_ref_remove, before.len())?;
            add_count(&mut m.pin_ref_add, after)?;
            c.reference_updates = add(c.reference_updates, (before.len() + after) as u64)?;
            if before.is_empty() {
                add_count(&mut m.empty_remove, 1)?;
            }
            state.current_members.group_pin_metrics(graph, id)
        }
        FeeRow::Event(id) => {
            let event = state
                .current_members
                .event(id)
                .ok_or_else(|| invalid("delete event fee missing"))?;
            add_count(&mut m.events, 1)?;
            add_count(&mut m.node_ref_remove, usize::from(event.entry.is_some()))?;
            c.reference_updates = add(c.reference_updates, u64::from(event.entry.is_some()))?;
            state.current_members.event_metrics(id)
        }
        FeeRow::Handler(id) => {
            add_count(&mut m.handlers_retire, 1)?;
            add_count(&mut m.node_ref_remove, 1)?;
            c.reference_updates = add(c.reference_updates, 1)?;
            state.current_members.handler_metrics(id)
        }
    }
    .ok_or_else(|| invalid("delete actual auxiliary metric absent"))?;
    c.aux_rows = add(c.aux_rows, 1)?;
    // Source before + filtered after DTOs both exist; their size is not a
    // mutation count. Keep both layout/codec contributions separately paid.
    c.body_native = add(c.body_native, mul(metric.native, 2)?)?;
    c.body_compact = add(c.body_compact, mul(metric.compact, 2)?)?;
    c.source_work = add(c.source_work, mul(add(metric.entries, 1)?, 256)?)?;
    Ok(())
}
fn prepare_closure(
    state: &Working,
    graph: GraphId,
    request: &SemanticActionRequest,
    wire: u64,
    c: &mut Shape,
) -> Result<(), ProjectCommandError> {
    let mut candidates = 0u64;
    let mut row_entries = 0u64;
    visit_prepare_rows(state, graph, request, |_| {
        candidates = add(candidates, 1)?;
        Ok(())
    })?;
    let mut position = 0u64;
    visit_prepare_rows(state, graph, request, |row| {
        let mut scan = 0u64;
        let mut earlier = false;
        visit_prepare_rows(state, graph, request, |other| {
            earlier |= scan < position && other == row;
            scan = add(scan, 1)?;
            Ok(())
        })?;
        position = add(position, 1)?;
        if !earlier {
            let previous = c.source_work;
            prepare_aux_row(state, graph, request, row, c)?;
            row_entries = add(
                row_entries,
                c.source_work
                    .checked_sub(previous)
                    .ok_or_else(|| invalid("delete source work count differs"))?
                    / 256,
            )?;
        }
        Ok(())
    })?;
    let wires = state
        .wires
        .as_ref()
        .ok_or_else(|| invalid("delete fee wires absent"))?
        .graph(graph);
    super::super::node_delete::visit_unique_request_targets(state.base.asset, request, |id| {
        let image = state
            .node_tables
            .get(&graph)
            .unwrap()
            .get(&id)
            .ok_or_else(|| invalid("delete source fee node missing"))?;
        for pin in &image.node.pins {
            for (incoming, table) in [(false, &wires.outgoing), (true, &wires.incoming)] {
                if let Some(adj) = table.get(&(id, *pin)) {
                    adj.edges.try_visit_borrowed(|key, _| {
                        if incoming && selected(state.base.asset, request, key.from_node)? {
                            return Ok(());
                        }
                        c.edges = add(c.edges, 1)?;
                        if let Some(route) = wires.edge_route.get(key) {
                            let route = wires
                                .routes
                                .get(route)
                                .ok_or_else(|| invalid("delete route fee locator stale"))?;
                            c.routes = add(c.routes, 1)?;
                            c.route_native = add(c.route_native, native(route, true)?)?;
                            c.route_compact = add(c.route_compact, compact_count(route)?)?;
                        }
                        Ok(())
                    })?;
                }
            }
        }
        Ok(())
    })?;
    c.reference_updates = add(c.reference_updates, mul(add(c.edges, c.routes)?, 2)?)?;
    // First-occurrence discovery borrows existing locators; repeated discovery
    // still pays request/member comparison work, never a second mutation.
    c.source_work = add(
        c.source_work,
        mul(
            mul(add(candidates, 1)?, add(candidates, row_entries)?)?,
            mul(add(wire, 256)?, 8)?,
        )?,
    )?;
    Ok(())
}

/// The surviving consumer is not deleted and must not inflate deletion counts.
/// Its actual record and current-source recipe still bound emitted Pin checks.
fn consumer_validation(
    state: &Working,
    graph: GraphId,
    port: PortId,
    id: NodeId,
    shape: SignatureShape,
    c: &mut Shape,
) -> Result<(), ProjectCommandError> {
    let record = state
        .indexes()
        .record_metrics((graph, id))
        .ok_or_else(|| invalid("delete parameter consumer metric absent"))?;
    let sources = state
        .current_members
        .parameter_source_summary(graph, port)?;
    let env = state
        .base
        .environment
        .as_ref()
        .ok_or_else(|| invalid("delete consumer signature environment absent"))?;
    let emitted = env
        .pin_definition_schema()
        .author_upper(shape.pins, shape.id_bytes, shape.label_bytes)
        .map_err(invalid)?;
    let (row_native, _, row_work) = pin_rows(state, shape)?;
    c.consumer_stage = sum(&[
        c.consumer_stage,
        u64::from(record.native),
        u64::from(record.projection.body_native),
        u64::from(record.projection.geometry_native),
        emitted,
        row_native,
    ])?;
    c.consumer_work = sum(&[
        c.consumer_work,
        signature_source_work(sources)?,
        row_work,
        mul(shape.generated_work, 64)?,
        mul(emitted, 3)?,
    ])?;
    Ok(())
}

/// Numeric closure reservation includes consumers that selection filtering
/// skips later. Their index/source visits still occur, but no output Pin check
/// or owning record is fabricated for those deleted consumers.
fn event_consumer_query_upper(
    state: &Working,
    graph: GraphId,
    event: EventId,
    selection_work: u64,
    c: &mut Shape,
) -> Result<(), ProjectCommandError> {
    let event = state
        .current_members
        .event(event)
        .ok_or_else(|| invalid("delete consumer event source absent"))?;
    c.consumer_work = add(
        c.consumer_work,
        mul(add(event.parameters.len() as u64, 1)?, 256)?,
    )?;
    for parameter in &event.parameters {
        let consumers = state
            .indexes()
            .parameter_consumer_summary(graph, parameter.id)?;
        let source = state
            .current_members
            .parameter_source_summary(graph, parameter.id)?;
        let per_consumer = sum(&[
            signature_source_work(source)?,
            // Each declared source filters current graph membership against
            // the same original selection. Duplicate request identities are
            // compared by the borrowed O(n^2) visitor, never an uncharged set.
            mul(source.sources, selection_work)?,
            selection_work,
            mul(add(consumers.height as u64, 1)?, 256)?,
        ])?;
        c.consumer_work = sum(&[
            c.consumer_work,
            consumers.lookup_work,
            mul(consumers.count, per_consumer)?,
        ])?;
    }
    Ok(())
}

fn prepare_consumer_upper(
    state: &Working,
    graph: GraphId,
    request: &SemanticActionRequest,
    wire: u64,
    c: &mut Shape,
) -> Result<(), ProjectCommandError> {
    let mut references = 0u64;
    let mut selected_locators = 0u64;
    super::super::node_delete::visit_request_targets(state.base.asset, request, |id| {
        references = add(references, 1)?;
        selected_locators = add(
            selected_locators,
            state
                .current_members
                .references
                .node_refs_summary((graph, id))?
                .count,
        )?;
        Ok(())
    })?;
    // Every dedup pass scans the actual borrowed request once. Wire plus the
    // typed reference count bounds UUID/path comparison work, not allocation.
    let scan = sum(&[wire, mul(references, 256)?, 256])?;
    let dedup = mul(mul(add(references, 1)?, scan)?, 8)?;
    let lookup_height = sum(&[
        state.current_members.references.node_ref_lookup_height() as u64,
        mul(
            levels(add(
                state.current_members.handlers_len() as u64,
                references,
            )?),
            2,
        )?,
        8,
    ])?;
    let selected_source_work = mul(mul(add(selected_locators, 1)?, lookup_height)?, 256)?;
    let selection_work = add(dedup, selected_source_work)?;
    c.consumer_work = add(c.consumer_work, selection_work)?;
    super::super::node_delete::visit_request_targets(state.base.asset, request, |id| {
        if let Some(refs) = state.current_members.references.node_refs((graph, id)) {
            refs.try_visit_borrowed(|reference, _| {
                if let super::super::node_indexes::AttachmentRef::Handler(id) = reference {
                    let handler = state
                        .current_members
                        .handler(*id)
                        .ok_or_else(|| invalid("delete consumer handler source stale"))?;
                    event_consumer_query_upper(state, graph, handler.event, selection_work, c)?;
                }
                Ok(())
            })?;
        }
        Ok(())
    })?;
    // This performs the same candidate-source filtering as the actual output
    // rule. A survivor whose last handler is removed fails this upper query;
    // interface-backed or other remaining handlers keep their original rules.
    state.visit_delete_request_parameter_consumers(graph, request, |port, id, shape| {
        consumer_validation(state, graph, port, id, shape, c)
    })
}
/// The output validator touches changed rows, their parent chains and the
/// groups sharing any changed-group member. All cardinalities below are from
/// current numeric roots or actual incoming record arrays, never before_*.
fn attachment_validation_upper(
    state: &Working,
    graph: GraphId,
    c: &Shape,
    reverse: bool,
) -> Result<(u64, u64), ProjectCommandError> {
    let groups = state
        .groups
        .get(&graph)
        .ok_or_else(|| invalid("delete validation group source absent"))?;
    let group_count = add(groups.len() as u64, c.restored_groups)?;
    let depth = add(group_count, 1)?;
    let max_group = state
        .current_members
        .max_group_metrics()
        .entries
        .max(c.restored_max_group_members);
    let max_members = state
        .current_members
        .max_row_metrics()
        .entries
        .max(c.restored_max_members)
        .max(max_group);
    let row_count = c.aux_rows;
    let memberships = mul(row_count, max_members)?;
    // A restored row may add one or more locators to a node. The structural
    // input visitor already counted every member/Pin, including restored rows
    // absent from the current after root. Conservatively retain duplicates.
    // Forward filtering never adds a node membership. For inverse validation,
    // actual incoming before/after member/Pin rows bound additions. Reusing the
    // COW-operation allowance here would multiply a conservative path credit
    // into a fictitious peer fanout rather than describing author references.
    let node_refs = add(
        state.current_members.references.max_node_refs() as u64,
        c.restored_node_refs,
    )?;
    let peer_candidates = mul(mul(row_count, max_group)?, node_refs)?;
    let identity_height = state.indexes().identity_lookup_height() as u64;
    let member_height = state
        .node_tables
        .get(&graph)
        .ok_or_else(|| invalid("delete validation members absent"))?
        .lookup_height() as u64;
    // Use the actual source roots. Each restored key may add at most one
    // level; no COW-byte quotient or payload-provided height is consulted.
    let node_height = sum(&[
        state.node_tables.height() as u64,
        member_height,
        identity_height,
        if reverse { add(c.nodes, c.pins)? } else { 0 },
    ])?;
    let group_height = add(groups.height() as u64, c.mutations.groups_insert as u64)?;
    let refs_height = add(
        state.current_members.references.node_ref_lookup_height() as u64,
        mul(levels(node_refs), 2)?,
    )?;
    let membership_square = mul(max_group, max_group)?;
    let row_work = sum(&[
        // Exact comment/group members, live Pin identity lookups and sorted
        // duplicate sets; groupPin membership uses the actual group Vec rule.
        mul(
            memberships,
            mul(add(node_height, levels(max_members))?, 256)?,
        )?,
        mul(memberships, mul(add(max_group, node_height)?, 128)?)?,
        // validate_group_row: parent set, group lookup and member containment
        // for each actual ancestor. The validator's loop cap is group_count+1.
        mul(
            row_count,
            mul(
                depth,
                sum(&[
                    mul(membership_square, 128)?,
                    mul(add(group_height, levels(depth))?, 256)?,
                ])?,
            )?,
        )?,
        // Peer discovery walks each member's exact node locator rows; pair
        // overlap compares membership then both bounded ancestor chains.
        mul(
            mul(row_count, max_group)?,
            mul(add(node_refs, refs_height)?, 256)?,
        )?,
        mul(
            peer_candidates,
            sum(&[
                mul(membership_square, 128)?,
                mul(mul(depth, group_height)?, 512)?,
            ])?,
        )?,
        // Event/handler provenance and current entry checks use retained rows.
        mul(row_count, mul(add(node_height, group_height)?, 512)?)?,
    ])?;
    let stage = sum(&[
        // The affected-group set persists while each pure validator builds its
        // own member/Pin uniqueness and ancestor sets. These are Rust BTree
        // node layouts, not a JSON-byte multiplier or a persistent-root fee.
        tree::<PresentationId, ()>(row_count)?,
        mul(row_count, tree::<NodeId, ()>(max_members)?)?,
        mul(
            row_count,
            tree::<blueprint_definition::GroupPin, ()>(max_members)?,
        )?,
        mul(row_count, tree::<PresentationId, ()>(depth)?)?,
        mul(row_count, (4 * size_of::<usize>() + 128) as u64)?,
    ])?;
    Ok((stage, row_work))
}
fn combine(
    state: &Working,
    graph: GraphId,
    c: Shape,
    input_native: u64,
    wire: u64,
    reverse: bool,
    source_plans: u64,
) -> Result<ProjectDomainTransitionUpperBound, ProjectCommandError> {
    let (validation_stage, validation_work) =
        attachment_validation_upper(state, graph, &c, reverse)?;
    let nodes = width(c.nodes)?;
    let pins = width(c.pins)?;
    let refs = width(c.reference_updates)?;
    let wires = state
        .wires
        .as_ref()
        .ok_or_else(|| invalid("delete fee wire source absent"))?;
    let graph_wires = wires.graph(graph);
    let members = state
        .node_tables
        .get(&graph)
        .ok_or_else(|| invalid("delete fee graph absent"))?;
    let member_paths = members
        .deletion_mutation_upper(
            if reverse { 0 } else { nodes },
            if reverse { nodes } else { 0 },
            0,
        )
        .map_err(|_| invalid("node paths overflow"))?;
    let wire_paths = graph_wires
        .patch_paths_upper(width(c.edges)?, width(c.routes)?, 0, reverse)?
        .checked_add(wires.graph_path_upper(graph)?)
        .map_err(|_| invalid("delete wire paths overflow"))?;
    let auxiliary_paths = state
        .current_members
        .delete_mutation_paths_upper(graph, &c.mutations)?;
    let reference_paths = state.indexes().reference_paths_upper(refs)?;
    let identity_paths = state.indexes().delete_identity_paths_upper(
        nodes,
        pins,
        width(c.presentations)?,
        width(c.parameter_roles)?,
        reverse,
    )?;
    let group_root = state
        .groups
        .get(&graph)
        .ok_or_else(|| invalid("delete group fee root absent"))?;
    // apply_node_delete installs each graph-level root once, even when its
    // inner map shares unchanged payloads. Changed-node keys are edited once
    // per target; their current dirty/base branch may insert or remove.
    let mut outer_paths = wire_state::map_operations_upper(&state.node_tables, 0, 1, 0)?;
    for part in [
        wire_state::map_edit_upper(&state.changed_nodes, nodes)?,
        wire_state::map_operations_upper(
            group_root,
            c.mutations.groups_insert,
            c.mutations.groups_replace,
            c.mutations.groups_remove,
        )?,
        wire_state::map_operations_upper(&state.groups, 0, 1, 0)?,
    ] {
        outer_paths = outer_paths
            .checked_add(part)
            .map_err(|_| invalid("delete outer paths overflow"))?;
    }
    let mut paths = member_paths;
    for part in [
        wire_paths,
        auxiliary_paths,
        reference_paths,
        identity_paths,
        outer_paths,
    ] {
        paths = paths
            .checked_add(part)
            .map_err(|_| invalid("delete combined COW upper"))?;
    }
    let slots = sum(&[
        tree::<NodeId, ()>(mul(c.nodes, 8)?)?,
        tree::<EdgeKey, ()>(mul(c.edges, 6)?)?,
        tree::<PresentationId, ()>(mul(c.aux_rows, 8)?)?,
        tree::<EventId, ()>(mul(c.aux_rows, 4)?)?,
        tree::<HandlerId, ()>(mul(c.aux_rows, 4)?)?,
        mul(
            c.nodes,
            (size_of::<super::super::node_delete::NodeRun>()
                + size_of::<super::super::node_delete::DeleteNodeImage>()
                + 128) as u64,
        )?,
        mul(
            c.aux_rows,
            (size_of::<EventHandlerDeclaration>() + 4 * size_of::<usize>() + 128) as u64,
        )?,
        mul(
            c.edges,
            (size_of::<ConnectionData>() + 2 * size_of::<EdgeKey>() + 128) as u64,
        )?,
    ])?;
    // These factors count the simultaneous original/candidate, plan/DTO clone,
    // exact-comparison serializer, forward/reverse rows and replay verification.
    // Their source terms are native layouts and schema measurements, not JSON
    // bytes rebranded as process memory.
    // The single-plan persistent reducer does not build either semantic
    // Diff. Its projection metric is a borrowed count; native typed values
    // and exact source comparison buffers have their own charges.
    let emits_diffs = source_plans == 2;
    let row_layout = mul(c.row_native, 8)?;
    let row_text = mul(c.row_compact, 16)?;
    let owned = sum(&[
        mul(c.body_native, 12)?,
        if emits_diffs { row_layout } else { 0 },
        mul(c.route_native, 12)?,
        mul(input_native, 6)?,
        mul(slots, 8)?,
    ])?;
    // Two nested record-string encodings, both Diff directions, and owning
    // Value/canonical comparison buffers. Compact source is separately measured.
    let codec = mul(
        sum(&[
            wire,
            c.body_compact,
            if emits_diffs { c.row_compact } else { 0 },
            c.route_compact,
        ])?,
        16,
    )?;
    let staged = sum(&[
        owned,
        codec,
        // Exactly one candidate mutation is performed by prepare, forward
        // replay or inverse replay. Their additional plans only read roots and
        // build DTOs; those layouts remain in owned/codec/source terms above.
        paths.staged_shallow_bytes,
        // Forward/private candidates, inverse restoration and original-plan
        // replay use the same output-rule scratch reservation.
        mul(validation_stage, 4)?,
        mul(c.consumer_stage, 4)?,
        32768,
    ])?;
    let items = sum(&[
        c.nodes,
        c.pins,
        c.edges,
        c.routes,
        c.aux_rows,
        c.reference_updates,
    ])?;
    let levels = u64::from(u64::BITS - items.saturating_add(1).leading_zeros());
    let source_work = state
        .signature_metrics
        .as_ref()
        .ok_or_else(|| invalid("delete signature source missing"))?
        .library_creation_source_native();
    // Before any owning source plan, the transition checks borrowed coverage.
    // Missing rows stop at the first uncovered source; matched source fields
    // are bounded by incoming layouts. Key searches are quadratic in paid
    // rows/refs, while large row text is compared only at matching identities.
    let guard_span = add(items, 1)?;
    let guard_height = sum(&[
        state.node_tables.height() as u64,
        members.lookup_height() as u64,
        state.current_members.references.source_lookup_height() as u64,
        group_root.height() as u64,
        state.current_members.comments(graph).height() as u64,
        state.current_members.group_pins(graph).height() as u64,
        state.current_members.handler_members().lookup_height() as u64,
        state.current_members.event_lookup_height() as u64,
    ])?;
    let source_guard_work = sum(&[
        mul(mul(guard_span, add(guard_span, guard_height)?)?, 256)?,
        mul(
            mul(
                add(mul(c.nodes, 2)?, 2)?,
                sum(&[c.body_native, c.route_native, input_native])?,
            )?,
            3,
        )?,
    ])?;
    #[cfg(all(test, not(target_arch = "wasm32")))]
    COMPONENTS.with(|slot| {
        slot.set(Some(Components {
            layout_dto_stage: owned,
            codec_stage: codec,
            ordered_cow: member_paths.staged_shallow_bytes,
            wire_cow: wire_paths.staged_shallow_bytes,
            auxiliary_cow: auxiliary_paths.staged_shallow_bytes,
            identity_cow: identity_paths.staged_shallow_bytes,
            reference_count_cow: reference_paths.staged_shallow_bytes,
            outer_cow: outer_paths.staged_shallow_bytes,
            validation_stage: validation_stage * 4,
            consumer_stage: c.consumer_stage * 4,
            scratch_stage: 32768,
            total_stage: staged,
            source_plans,
            source_guard_work,
            nodes: c.nodes,
            pins: c.pins,
            edges: c.edges,
            routes: c.routes,
            auxiliary_rows: c.aux_rows,
            node_locator_add: c.mutations.node_ref_add,
            node_locator_remove: c.mutations.node_ref_remove,
            pin_locator_add: c.mutations.pin_ref_add,
            pin_locator_remove: c.mutations.pin_ref_remove,
            parent_locator_add: c.mutations.parent_ref_add,
            parent_locator_remove: c.mutations.parent_ref_remove,
        }))
    });
    let peak = Upper {
        staged_bytes: staged,
        resident_bytes: staged,
        work_units: sum(&[
            mul(
                if emits_diffs {
                    staged
                } else {
                    sum(&[staged, row_layout, row_text])?
                },
                3,
            )?,
            mul(c.row_work, 8)?,
            mul(mul(items, levels + 1)?, 1024)?,
            mul(source_work, 8)?,
            mul(c.signature_work, 8)?,
            mul(validation_work, 4)?,
            mul(c.consumer_work, 4)?,
            mul(c.source_work, add(source_plans, 1)?)?,
            source_guard_work,
        ])?,
    };
    // One mutation installs these paths and the direction's replacement
    // values. Forward retirement shares the old Node/handler Arcs. Source
    // plans, serializers, validation and semantic rows all drop here.
    let retained = sum(&[
        paths.retained_shallow_bytes,
        c.retained_payload,
        caller_arc_shallow::<Working>()?,
    ])?;
    Ok(ProjectDomainTransitionUpperBound {
        peak,
        retained_resident_bytes: Some(retained.min(peak.resident_bytes)),
    })
}

pub(super) fn prepare(
    state: &Working,
    request: &SemanticActionRequest,
    wire: u64,
) -> Result<Option<Upper>, ProjectCommandError> {
    if !matches!(
        request.operation.as_str(),
        "blueprint.node_delete" | "blueprint.nodes_delete"
    ) {
        return Ok(None);
    }
    if !supported(state) {
        return Ok(None);
    }
    let target = super::super::node_delete::borrowed_request_graph(state.base.asset, request)?;
    let GraphTarget::Definition { graph, definition } = target;
    if definition != state.base.document.definition().id {
        return Err(invalid("delete fee Definition differs"));
    }
    let mut c = Shape::default();
    super::super::node_delete::visit_unique_request_targets(state.base.asset, request, |id| {
        current_node(state, graph, id, &mut c, true, true)
    })?;
    prepare_closure(state, graph, request, wire, &mut c)?;
    prepare_consumer_upper(state, graph, request, wire, &mut c)?;
    Ok(Some(
        combine(state, graph, c, request_native(request)?, wire, false, 2)?.peak,
    ))
}

fn array<'a>(
    value: &'a serde_json::Value,
    key: &str,
) -> Result<&'a [serde_json::Value], ProjectCommandError> {
    value
        .get(key)
        .and_then(serde_json::Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| invalid(format!("delete replay {key} array missing")))
}
fn raw_node(
    state: &Working,
    graph: GraphId,
    node: &serde_json::Value,
    c: &mut Shape,
    reverse: bool,
) -> Result<(), ProjectCommandError> {
    let object = node
        .as_object()
        .ok_or_else(|| invalid("delete replay NodeData must be object"))?;
    let field = |name: &str| {
        object
            .get(name)
            .ok_or_else(|| invalid(format!("delete replay node {name} missing")))
    };
    let id = field("id")?
        .as_str()
        .ok_or_else(|| invalid("delete replay NodeId header"))?
        .parse::<NodeId>()
        .map_err(|_| invalid("delete replay NodeId"))?;
    current_node(state, graph, id, c, false, false)?;
    let template =
        NodeTemplate::deserialize(field("template")?).map_err(|e| invalid(e.to_string()))?;
    let pins = array(node, "pins")?;
    let dynamic = match node.get("dynamic_pins") {
        // Match the current author codec's skip-empty/default policy. Explicit
        // null or a different shape is still rejected before owned decoding.
        None => &[][..],
        Some(value) => value
            .as_array()
            .map(Vec::as_slice)
            .ok_or_else(|| invalid("delete replay dynamic_pins array differs"))?,
    };
    let property = field("property")?;
    // A cold after-root has no live node/entry mapping. Parameter declarations
    // remain immutable and their numeric index still bounds current source
    // filtering, even if the graph's source counters are currently zero.
    if property.get("kind").and_then(serde_json::Value::as_str) == Some("parameter") {
        if let Some(port) = property.get("value").and_then(serde_json::Value::as_str) {
            let port = port
                .parse::<blueprint_definition::PortId>()
                .map_err(|_| invalid("delete replay parameter source identity"))?;
            c.signature_work = add(
                c.signature_work,
                signature_source_work(
                    state
                        .current_members
                        .parameter_source_summary(graph, port)?,
                )?,
            )?;
        }
    }
    let title = field("title")?
        .as_str()
        .ok_or_else(|| invalid("delete replay title header"))?;
    let env = state
        .base
        .environment
        .as_ref()
        .ok_or_else(|| invalid("delete replay row environment absent"))?;
    let mut rows = crate::node_row_schema_plan::RawRowAggregate::default();
    env.record_schemas()
        .fold(
            crate::node_row_schema_plan::RawNodeRowShape {
                template,
                title_utf8: title.len() as u64,
                property: schema_raw_shape(property)?,
                record: schema_raw_shape(node)?,
                dynamic_pins: dynamic.len() as u64,
                persistent_pins: pins.len() as u64,
                record_sequence: false,
                property_sequence: property.is_array(),
            },
            &mut rows,
            |_| Ok::<_, ProjectCommandError>(()),
        )
        .map_err(super::super::node_projection_metrics::row_error)?;
    c.nodes = add(c.nodes, 1)?;
    c.pins = add(c.pins, pins.len() as u64)?;
    c.parameter_roles = add(
        c.parameter_roles,
        u64::from(
            property.get("kind").and_then(serde_json::Value::as_str) == Some("parameter")
                && property
                    .get("value")
                    .is_some_and(serde_json::Value::is_string),
        ),
    )?;
    c.row_native = add(c.row_native, rows.native)?;
    c.row_compact = add(c.row_compact, rows.compact)?;
    c.row_work = sum(&[c.row_work, rows.measurement_work, rows.materialize_work])?;
    let body = native(node, true)?;
    c.body_native = sum(&[c.body_native, body, size_of::<NodeData>() as u64 + 256])?;
    if reverse {
        c.retained_payload = sum(&[
            c.retained_payload,
            mul(body, 2)?,
            caller_arc_shallow::<NodeData>()?,
            caller_arc_shallow::<NodeImage>()?,
        ])?;
    }
    c.body_compact = add(c.body_compact, rows.record_canonical)?;
    // Actual dynamic strings plus the original template descriptor cover labels
    // that are not repeated in a static NodeData. Generated numeric suffixes are
    // bounded by the machine integer width; no template-name fee switch exists.
    let mut ids = 0u64;
    let mut labels = 0u64;
    for pin in dynamic {
        ids = add(
            ids,
            pin.get("id")
                .and_then(serde_json::Value::as_str)
                .map_or(0, str::len) as u64,
        )?;
        labels = add(
            labels,
            pin.get("label")
                .and_then(serde_json::Value::as_str)
                .map_or(0, str::len) as u64,
        )?;
    }
    let static_id = template
        .pins()
        .iter()
        .map(|p| p.id.len())
        .max()
        .unwrap_or(0) as u64;
    let static_label = template
        .pins()
        .iter()
        .map(|p| p.label.len())
        .max()
        .unwrap_or(0) as u64;
    ids = add(ids, mul(pins.len() as u64, add(static_id, 64)?)?)?;
    labels = add(labels, mul(pins.len() as u64, add(static_label, 64)?)?)?;
    // The larger all-input/all-output schema projection bounds any actual
    // direction split without trusting a declared direction/count summary.
    let n = pins.len().max(dynamic.len()) as u64;
    let a = pin_rows(
        state,
        SignatureShape {
            pins: n,
            inputs: n,
            outputs: 0,
            id_bytes: ids,
            label_bytes: labels,
            generated_work: 0,
        },
    )?;
    let b = pin_rows(
        state,
        SignatureShape {
            pins: n,
            inputs: 0,
            outputs: n,
            id_bytes: ids,
            label_bytes: labels,
            generated_work: 0,
        },
    )?;
    c.row_native = add(c.row_native, a.0.max(b.0))?;
    c.row_compact = add(c.row_compact, a.1.max(b.1))?;
    c.row_work = add(c.row_work, a.2.max(b.2))?;
    Ok(())
}

fn restored_event_source_upper(
    state: &Working,
    patch: &serde_json::Value,
) -> Result<u64, ProjectCommandError> {
    let mut sources = 0u64;
    let mut parameters = 0u64;
    let mut comparison_bytes = 0u64;
    let mut source = |id: &serde_json::Value| -> Result<(), ProjectCommandError> {
        let id = id
            .as_str()
            .ok_or_else(|| invalid("delete replay event source header"))?
            .parse::<EventId>()
            .map_err(|_| invalid("delete replay event source identity"))?;
        let row = state
            .current_members
            .event_metrics(id)
            .ok_or_else(|| invalid("delete replay retained event source absent"))?;
        sources = add(sources, 1)?;
        parameters = add(parameters, row.entries)?;
        comparison_bytes = add(comparison_bytes, row.compact)?;
        Ok(())
    };
    // Repeated sources are charged repeatedly here; canonical plan creation
    // later deduplicates the actual records after the original A reservation.
    for row in array(patch, "events")? {
        source(
            row.get("id")
                .ok_or_else(|| invalid("delete replay event row ID absent"))?,
        )?;
    }
    for run in array(patch, "handler_runs")? {
        for handler in array(run, "handlers")? {
            source(
                handler
                    .get("event")
                    .ok_or_else(|| invalid("delete replay handler event absent"))?,
            )?;
        }
    }
    let counts = sum(&[
        state.current_members.events_len() as u64,
        state.current_members.handlers_len() as u64,
        sources,
    ])?;
    let height = add(mul(levels(counts), 6)?, 16)?;
    signature_source_work(super::super::current_members::SourceLookupSummary {
        sources,
        parameters,
        comparison_bytes,
        lookup_work: mul(mul(add(sources, 1)?, height)?, 256)?,
    })
}

fn raw_handler_id(row: &serde_json::Value) -> Result<HandlerId, ProjectCommandError> {
    row.get("id")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| invalid("delete consumer handler ID header absent"))?
        .parse()
        .map_err(|_| invalid("delete consumer handler ID differs"))
}
fn raw_handler_event(row: &serde_json::Value) -> Result<EventId, ProjectCommandError> {
    row.get("event")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| invalid("delete consumer event ID header absent"))?
        .parse()
        .map_err(|_| invalid("delete consumer event ID differs"))
}
fn raw_selects_node(patch: &serde_json::Value, id: NodeId) -> Result<bool, ProjectCommandError> {
    let mut selected = false;
    for run in array(patch, "node_runs")? {
        for image in array(run, "nodes")? {
            let candidate = image
                .get("node")
                .and_then(|node| node.get("id"))
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| invalid("delete consumer selection NodeId header absent"))?
                .parse::<NodeId>()
                .map_err(|_| invalid("delete consumer selection NodeId differs"))?;
            selected |= candidate == id;
        }
    }
    Ok(selected)
}
/// One actual event's removed sources. Duplicates are rejected with a borrowed
/// quadratic comparison rather than used to subtract permission/source credit.
fn raw_removed_handlers(
    state: &Working,
    graph: GraphId,
    patch: &serde_json::Value,
    event: EventId,
) -> Result<u64, ProjectCommandError> {
    let mut count = 0u64;
    for run in array(patch, "handler_runs")? {
        for row in array(run, "handlers")? {
            if raw_handler_event(row)? != event {
                continue;
            }
            let id = raw_handler_id(row)?;
            let original = state
                .current_members
                .handler(id)
                .ok_or_else(|| invalid("delete consumer original handler is not live"))?;
            if original.event != event || original.graph != graph {
                return Err(invalid("delete consumer original handler scope differs"));
            }
            let mut occurrences = 0u64;
            for other_run in array(patch, "handler_runs")? {
                for other in array(other_run, "handlers")? {
                    if raw_handler_id(other)? == id {
                        occurrences = add(occurrences, 1)?;
                    }
                }
            }
            if occurrences != 1 {
                return Err(invalid("delete consumer handler repeats"));
            }
            count = add(count, 1)?;
        }
    }
    Ok(count)
}
fn transition_consumer_upper(
    state: &Working,
    graph: GraphId,
    patch: &serde_json::Value,
    wire: u64,
    reverse: bool,
    c: &mut Shape,
) -> Result<(), ProjectCommandError> {
    let mut handlers = 0u64;
    let mut selected_nodes = 0u64;
    for run in array(patch, "handler_runs")? {
        handlers = add(handlers, array(run, "handlers")?.len() as u64)?;
    }
    for run in array(patch, "node_runs")? {
        selected_nodes = add(selected_nodes, array(run, "nodes")?.len() as u64)?;
    }
    let scans = sum(&[wire, mul(add(handlers, selected_nodes)?, 256)?, 256])?;
    // One full input scan for selection, and h+1 header scans for duplicate
    // handler identity comparisons in each candidate source query.
    let selection_work = mul(mul(add(handlers, 2)?, scans)?, 8)?;
    c.consumer_work = add(c.consumer_work, selection_work)?;
    for run in array(patch, "handler_runs")? {
        for handler in array(run, "handlers")? {
            let event = raw_handler_event(handler)?;
            event_consumer_query_upper(state, graph, event, selection_work, c)?;
            state.visit_event_parameter_consumers(graph, event, |port, id| {
                if raw_selects_node(patch, id)? {
                    return Ok(());
                }
                let image = state
                    .node_tables
                    .get(&graph)
                    .and_then(|members| members.get(&id))
                    .ok_or_else(|| invalid("delete current parameter consumer is not live"))?;
                let shape = if reverse {
                    // The current after-state is already valid; adding its
                    // original immutable handlers cannot remove a source.
                    // Deleted consumers not live here are separately paid by
                    // raw_node and restored_event_source_upper below.
                    state
                        .current_node_signature_lookup(graph, &image.node)?
                        .shape(graph, image.node.as_ref().into())
                        .map_err(|error| invalid(error.to_string()))?
                } else {
                    state.delete_candidate_parameter_shape(graph, port, id, |source| {
                        let remaining = state
                            .current_members
                            .graph_event_source_count(graph, source)
                            .checked_sub(raw_removed_handlers(state, graph, patch, source)?)
                            .ok_or_else(|| invalid("delete candidate handler sources underflow"))?;
                        Ok(remaining != 0)
                    })?
                };
                consumer_validation(state, graph, port, id, shape, c)
            })?;
        }
    }
    Ok(())
}

fn raw_aux_mutations(
    name: &str,
    row: &serde_json::Value,
    reverse: bool,
    c: &mut Shape,
) -> Result<(), ProjectCommandError> {
    let old = row
        .get("before")
        .ok_or_else(|| invalid("delete before row missing"))?;
    let new = row
        .get("after")
        .ok_or_else(|| invalid("delete after row missing"))?;
    let (before, after) = if reverse { (new, old) } else { (old, new) };
    let members = |value: &serde_json::Value| {
        value
            .get("members")
            .and_then(serde_json::Value::as_array)
            .map_or(0, Vec::len)
    };
    let from = members(before);
    let to = members(after);
    let parent =
        |value: &serde_json::Value| value.get("parent").is_some_and(|value| !value.is_null());
    let entry = |value: &serde_json::Value| {
        usize::from(value.get("entry").is_some_and(|value| !value.is_null()))
    };
    let m = &mut c.mutations;
    match name {
        "comments" => {
            add_count(&mut m.comments, 1)?;
            if before.get("members") != after.get("members") {
                add_count(&mut m.node_ref_remove, from)?;
                add_count(&mut m.node_ref_add, to)?;
            }
            c.reference_updates = add(c.reference_updates, add(from as u64, to as u64)?)?;
        }
        "groups" => {
            if before.is_null() {
                add_count(&mut m.groups_insert, 1)?;
            } else if after.is_null() {
                add_count(&mut m.groups_remove, 1)?;
            } else {
                add_count(&mut m.groups_replace, 1)?;
            }
            if before.get("members") != after.get("members") {
                add_count(&mut m.node_ref_remove, from)?;
                add_count(&mut m.node_ref_add, to)?;
            }
            c.reference_updates = add(c.reference_updates, add(from as u64, to as u64)?)?;
            if before.get("parent") != after.get("parent") {
                add_count(&mut m.parent_ref_remove, usize::from(parent(before)))?;
                add_count(&mut m.parent_ref_add, usize::from(parent(after)))?;
            }
        }
        "group_pins" => {
            if before.is_null() {
                add_count(&mut m.group_pins_insert, 1)?;
            } else if after.is_null() {
                add_count(&mut m.group_pins_remove, 1)?;
            } else {
                add_count(&mut m.group_pins_replace, 1)?;
            }
            let from = before.as_array().map_or(0, Vec::len);
            let to = after.as_array().map_or(0, Vec::len);
            add_count(&mut m.node_ref_remove, from)?;
            add_count(&mut m.node_ref_add, to)?;
            add_count(&mut m.pin_ref_remove, from)?;
            add_count(&mut m.pin_ref_add, to)?;
            c.reference_updates = add(c.reference_updates, add(from as u64, to as u64)?)?;
            let from_empty = before.as_array().is_some_and(Vec::is_empty);
            let to_empty = after.as_array().is_some_and(Vec::is_empty);
            if from_empty != to_empty {
                add_count(&mut m.empty_remove, usize::from(from_empty))?;
                add_count(&mut m.empty_insert, usize::from(to_empty))?;
            }
        }
        "events" => {
            add_count(&mut m.events, 1)?;
            if before.get("entry") != after.get("entry") {
                add_count(&mut m.node_ref_remove, entry(before))?;
                add_count(&mut m.node_ref_add, entry(after))?;
            }
            c.reference_updates = add(
                c.reference_updates,
                add(entry(before) as u64, entry(after) as u64)?,
            )?;
        }
        _ => return Err(invalid("delete unknown auxiliary role")),
    }
    Ok(())
}

pub(super) fn transition(
    state: &Working,
    raw: &serde_json::Value,
    wire: u64,
    reverse: bool,
) -> Result<Option<ProjectDomainTransitionUpperBound>, ProjectCommandError> {
    let Some(patch) = raw.get("node_delete") else {
        return Ok(None);
    };
    if !supported(state) {
        return Err(invalid("delete replay requires current Program"));
    }
    let graph = raw
        .get("graph")
        .and_then(|v| v.get("identity"))
        .and_then(|v| v.get("path"))
        .and_then(serde_json::Value::as_str)
        .and_then(cost_graph)
        .ok_or_else(|| invalid("delete replay graph header"))?;
    if state.node_tables.get(&graph).is_none() {
        return Err(invalid("delete replay current graph absent"));
    }
    let mut c = Shape::default();
    for run in array(patch, "node_runs")? {
        for image in array(run, "nodes")? {
            c.presentations = add(
                c.presentations,
                u64::from(
                    image
                        .get("presentation")
                        .is_some_and(|value| !value.is_null()),
                ),
            )?;
            raw_node(
                state,
                graph,
                image
                    .get("node")
                    .ok_or_else(|| invalid("delete replay node image missing"))?,
                &mut c,
                reverse,
            )?;
        }
    }
    let removal = patch
        .get("wires")
        .ok_or_else(|| invalid("delete replay wires absent"))?;
    for run in array(removal, "runs")? {
        c.edges = add(c.edges, array(run, "edges")?.len() as u64)?;
    }
    let routes = array(removal, "routes")?;
    c.routes = add(c.routes, routes.len() as u64)?;
    c.route_native = add(c.route_native, native(routes, true)?)?;
    if reverse {
        for route in routes {
            c.retained_payload = add(
                c.retained_payload,
                super::super::wire_patch::route_value_native(route)?,
            )?;
        }
    }
    c.route_compact = add(c.route_compact, compact_count(routes)?)?;
    for name in ["comments", "groups", "group_pins", "events"] {
        let rows = array(patch, name)?;
        c.aux_rows = add(c.aux_rows, rows.len() as u64)?;
        for row in rows {
            c.body_native = add(c.body_native, native(row, true)?)?;
            c.body_compact = add(c.body_compact, compact_count(row)?)?;
            // JSON DTO inspection remains paid, but geometry and ordinary
            // syntax fields never become author-reference/COW mutations.
            let shape = json_owning::measure(row)?;
            c.source_work = add(
                c.source_work,
                mul(add(shape.list_elements, shape.entries)?, 256)?,
            )?;
            raw_aux_mutations(name, row, reverse, &mut c)?;
            let replacement = &row[if reverse { "before" } else { "after" }];
            if !replacement.is_null() {
                // The target row replaces one owning Value-shaped record.
                // Arc/map shells live in the separately priced COW paths.
                c.retained_payload = add(c.retained_payload, mul(native(replacement, true)?, 2)?)?;
            }
            for side in ["before", "after"] {
                if let Some(value) = row.get(side) {
                    let members = value
                        .get("members")
                        .and_then(serde_json::Value::as_array)
                        .map_or(0, Vec::len) as u64;
                    let pins = value.as_array().map_or(0, Vec::len) as u64;
                    c.restored_max_members = c.restored_max_members.max(members).max(pins);
                    if name == "groups" {
                        c.restored_max_group_members = c.restored_max_group_members.max(members);
                    }
                }
            }
        }
    }
    for run in array(patch, "handler_runs")? {
        let handlers = array(run, "handlers")?;
        c.aux_rows = add(c.aux_rows, handlers.len() as u64)?;
        if reverse {
            add_count(&mut c.mutations.handlers_restore, handlers.len())?;
            add_count(&mut c.mutations.node_ref_add, handlers.len())?;
        } else {
            add_count(&mut c.mutations.handlers_retire, handlers.len())?;
            add_count(&mut c.mutations.node_ref_remove, handlers.len())?;
        }
        c.reference_updates = add(c.reference_updates, handlers.len() as u64)?;
        let handler_native = native(handlers, true)?;
        c.body_native = add(c.body_native, handler_native)?;
        if reverse {
            c.retained_payload = sum(&[
                c.retained_payload,
                mul(handler_native, 2)?,
                mul(
                    handlers.len() as u64,
                    caller_arc_shallow::<EventHandlerDeclaration>()?,
                )?,
            ])?;
        }
        c.body_compact = add(c.body_compact, compact_count(handlers)?)?;
    }
    c.reference_updates = add(c.reference_updates, mul(add(c.edges, c.routes)?, 2)?)?;
    c.restored_groups = c.mutations.groups_insert as u64;
    c.restored_node_refs = c.mutations.node_ref_add as u64;
    transition_consumer_upper(state, graph, patch, wire, reverse, &mut c)?;
    // Restoring a handler/event can restore a source for every deleted target.
    // Bound comparisons against the actual immutable event records, including
    // after-cold missing mappings, before constructing the private candidate.
    c.signature_work = add(
        c.signature_work,
        mul(c.nodes, restored_event_source_upper(state, patch)?)?,
    )?;
    // Entry lookups also walk non-event node locators before filtering them.
    // The input structure bounds additions that are absent from this after root.
    c.signature_work = add(
        c.signature_work,
        mul(
            mul(c.nodes, c.reference_updates)?,
            mul(add(levels(add(c.nodes, c.reference_updates)?), 8)?, 512)?,
        )?,
    )?;
    // Shape visitors above borrow all input, including old records that are no
    // longer resident after cold deletion. Both owning Value clones and the
    // typed decoder therefore remain paid even in the inverse direction.
    Ok(Some(combine(
        state,
        graph,
        c,
        native(raw, true)?,
        wire,
        reverse,
        1,
    )?))
}

/// Extra canonical-record witnesses emitted by an owning host. Use the same
/// incoming-reference closure as deletion but only read cached byte counts.
/// Duplicate references intentionally overpay and require no temporary set.
pub(in crate::program_adapter::incremental) fn delete_witness_shape(
    state: &Working,
    request: &SemanticActionRequest,
    _wire: u64,
) -> Result<BlueprintDefinitionWitnessShape, ProjectCommandError> {
    use BlueprintDefinitionRecordKey as K;
    let GraphTarget::Definition { graph, .. } =
        super::super::node_delete::borrowed_request_graph(state.base.asset, request)?;
    let cache = state
        .witness_shapes
        .as_ref()
        .ok_or_else(|| invalid("missing Definition witness index"))?;
    let mut sum = BlueprintDefinitionWitnessShape::default();
    let mut charge = |key, factor| -> Result<(), ProjectCommandError> {
        if let Some(shape) = cache.get(&key) {
            sum = sum.checked_add(shape.scaled(factor)?)?;
        }
        Ok(())
    };
    let wires = state
        .wires
        .as_ref()
        .and_then(|w| w.graph_if_present(graph))
        .ok_or_else(|| invalid("missing witness wire graph"))?;
    super::super::node_delete::visit_request_targets(state.base.asset, request, |id| {
        charge(K::Node(graph, id), 1)?;
        charge(K::Presentation(graph, id), 1)?;
        let n = state
            .node_tables
            .get(&graph)
            .and_then(|r| r.get(&id))
            .ok_or_else(|| invalid("missing witness node"))?;
        for pin in &n.node.pins {
            for map in [&wires.incoming, &wires.outgoing] {
                if let Some(adj) = map.get(&(id, *pin)) {
                    adj.edges.try_visit_borrowed(|k, _| {
                        charge(
                            K::Wire(graph, k.from_node, k.from_pin, k.to_node, k.to_pin),
                            1,
                        )?;
                        if let Some(id) = wires.edge_route.get(k) {
                            charge(K::Route(graph, *id), 1)?;
                        }
                        Ok::<_, ProjectCommandError>(())
                    })?;
                }
            }
        }
        Ok(())
    })?;
    visit_prepare_rows(state, graph, request, |row| {
        charge(
            match row {
                FeeRow::Event(id) => K::Event(id),
                FeeRow::Handler(id) => K::Handler(id),
                FeeRow::Comment(id) => K::Comment(graph, id),
                FeeRow::Group(id) => K::Group(graph, id),
                FeeRow::GroupPins(id) => K::GroupPins(graph, id),
            },
            2,
        )
    })?;
    Ok(sum)
}
