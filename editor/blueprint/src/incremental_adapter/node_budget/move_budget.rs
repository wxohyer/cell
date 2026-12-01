//! The existing sparse move producer, charged by its selected records and
//! persistent paths. This is only a cost proof; all original move validation,
//! apply, paired Diff and no-op verification continue to execute.
use super::*;
use cell_project::ProjectDomainTransitionUpperBound;
use cell_semantics::SemanticIdentity;

type Upper = cell_project::ProjectDomainTypedActionUpperBound;

fn add(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_add(b)
        .ok_or_else(|| invalid("move cost addition overflow"))
}
fn mul(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_mul(b)
        .ok_or_else(|| invalid("move cost multiplication overflow"))
}
fn total(values: &[u64]) -> Result<u64, ProjectCommandError> {
    values.iter().try_fold(0, |a, b| add(a, *b))
}
fn buffer(bytes: u64) -> Result<u64, ProjectCommandError> {
    add(mul(bytes, 4)?, 256)
}
fn vector<T>(count: u64) -> Result<u64, ProjectCommandError> {
    add(mul(add(mul(count, 4)?, 8)?, size_of::<T>() as u64)?, 256)
}
fn tree<K, V>(count: u64) -> Result<u64, ProjectCommandError> {
    let node = (11 * (size_of::<K>() + size_of::<V>()) + 12 * size_of::<usize>() + 256) as u64;
    add(mul(count, node)?, 256)
}

#[derive(Clone, Copy)]
struct RefCost {
    native: u64,
    wire: u64,
}
fn reference_cost(reference: &SemanticRef) -> Result<Option<RefCost>, ProjectCommandError> {
    let SemanticIdentity::DocumentPath { path, .. } = &reference.identity else {
        return Ok(None);
    };
    let text = add(
        reference.kind.as_str().len() as u64,
        path.as_str().len() as u64,
    )?;
    Ok(Some(RefCost {
        native: total(&[size_of::<SemanticRef>() as u64, mul(text, 2)?, 256])?,
        // All escaping is bounded without invoking SemanticPath's allocating
        // serde(into=String). Document identity and fixed JSON keys are separate.
        wire: add(mul(text, 6)?, 256)?,
    }))
}
fn path<'a>(state: &Working, reference: &'a SemanticRef) -> Option<&'a str> {
    let SemanticIdentity::DocumentPath { document, path } = &reference.identity else {
        return None;
    };
    if *document != state.base.asset.into_raw() {
        return None;
    }
    let mut parts = path.as_str().split('/');
    if parts.next() != Some("behavior")
        || fee_id(parts.next()?, "bpdefinition:")
            != Some(state.base.document.definition().id.into_raw())
    {
        return None;
    }
    Some(path.as_str())
}
fn argument<'a>(request: &'a SemanticActionRequest, name: &str) -> Option<&'a SemanticValue> {
    request
        .arguments
        .iter()
        .find(|(key, _)| key.as_str() == name)
        .map(|(_, value)| value)
}
fn point(values: &[SemanticValue]) -> Option<[f64; 2]> {
    let [SemanticValue::Number(x), SemanticValue::Number(y)] = values else {
        return None;
    };
    let point = [*x, *y];
    point
        .iter()
        .all(|v| v.is_finite() && v.abs() <= 10_000_000.)
        .then_some(point)
}

enum Selection<'a> {
    One(&'a SemanticRef, [f64; 2]),
    Many(&'a [SemanticValue], &'a [SemanticValue]),
}
impl<'a> Selection<'a> {
    fn len(&self) -> usize {
        match self {
            Self::One(..) => 1,
            Self::Many(nodes, _) => nodes.len(),
        }
    }
    fn at(&self, index: usize) -> Option<(&'a SemanticRef, [f64; 2])> {
        match self {
            Self::One(reference, position) => (index == 0).then_some((*reference, *position)),
            Self::Many(nodes, positions) => {
                let SemanticValue::Reference(reference) = nodes.get(index)? else {
                    return None;
                };
                let SemanticValue::List(values) = positions.get(index)? else {
                    return None;
                };
                Some((reference.as_ref(), point(values)?))
            }
        }
    }
}
fn selection(request: &SemanticActionRequest) -> Option<Selection<'_>> {
    if request.dry_run || request.expected_revision.is_none() || request.arguments.len() != 2 {
        return None;
    }
    match request.operation.as_str() {
        "blueprint.node_move" => {
            let (SemanticValue::Number(x), SemanticValue::Number(y)) = (
                argument(request, "blueprint.position_x")?,
                argument(request, "blueprint.position_y")?,
            ) else {
                return None;
            };
            let position = [*x, *y];
            position
                .iter()
                .all(|v| v.is_finite() && v.abs() <= 10_000_000.)
                .then_some(Selection::One(&request.target, position))
        }
        "blueprint.nodes_move" => {
            let (SemanticValue::List(nodes), SemanticValue::List(positions)) = (
                argument(request, "blueprint.nodes")?,
                argument(request, "blueprint.positions")?,
            ) else {
                return None;
            };
            (!nodes.is_empty()
                && nodes.len() <= DefinitionLimits::default().nodes
                && nodes.len() == positions.len())
            .then_some(Selection::Many(nodes, positions))
        }
        _ => None,
    }
}

// NodeImage::eq compares presentation before touching NodeData. With changed
// payload Arcs, only a provably different resulting presentation excludes an
// unmeasured serialization of a possibly much larger initial NodeData.
fn avoids_initial_payload_compare(
    state: &Working,
    key: NodeKey,
    image: &NodeImage,
    after: &NodePresentation,
) -> bool {
    let Some(base) = state.base_image(key) else {
        return true;
    };
    if Arc::ptr_eq(&base.node, &image.node) {
        return true;
    }
    let Some(before) = &base.presentation else {
        return true;
    };
    before
        .position
        .iter()
        .chain(&before.size)
        .all(|v| v.is_finite())
        && (before.position.map(f32::to_bits) != after.position.map(f32::to_bits)
            || before.size.map(f32::to_bits) != after.size.map(f32::to_bits))
}

// A size edit shares the same presentation record, member paths and receipt
// shape as a one-node move, with no group or graph planner.
pub(super) fn prepare_resize(
    state: &Working,
    request: &SemanticActionRequest,
    wire: u64,
) -> Result<Option<Upper>, ProjectCommandError> {
    if !state.indexed_definition()
        || request.operation.as_str() != "blueprint.property_set"
        || request.dry_run
        || request.expected_revision.is_none()
        || request.arguments.len() != 2
        || request.target.kind.as_str() != "blueprint.node"
    {
        return Ok(None);
    }
    let Some(SemanticValue::Text(property)) = argument(request, "blueprint.property_name") else {
        return Ok(None);
    };
    let Some(axis) = crate::project_adapter::node_dimension(property) else {
        return Ok(None);
    };
    let Some(value) = argument(request, "blueprint.property_value")
        .and_then(crate::project_adapter::node_dimension_value)
    else {
        return Ok(None);
    };
    let Some(key) = path(state, &request.target).and_then(cost_key) else {
        return Ok(None);
    };
    let Some(image) = state
        .node_tables
        .get(&key.0)
        .and_then(|members| members.get(&key.1))
    else {
        return Ok(None);
    };
    let Some(target) = reference_cost(&request.target)? else {
        return Ok(None);
    };
    let mut after = image
        .presentation
        .clone()
        .unwrap_or_else(|| NodePresentation::for_node(&image.node, [0., 0.]));
    if after.size[axis] != value {
        after.size[axis] = value;
        if !avoids_initial_payload_compare(state, key, image, &after) {
            return Ok(None);
        }
    }
    let paths = total(&[
        state.common_field_paths_upper(key)?.staged_shallow_bytes,
        state
            .indexes()
            .presentation_path_upper(key.0)?
            .staged_shallow_bytes,
        caller_arc_shallow::<Working>()?,
        caller_arc_shallow::<NodeImage>()?,
    ])?;
    let (stage, work) = move_envelope(
        1,
        target,
        target.native,
        target.wire,
        0,
        paths,
        0,
        wire,
        state.base.document.definition().graphs.len(),
    )?;
    let shell = cell_project::project_domain_delta_shell_upper_bound(
        "cell.blueprint",
        PROGRAM_SCHEMA,
        4096,
    )?;
    Ok(Some(Upper {
        work_units: add(work, shell)?,
        staged_bytes: add(stage, shell)?,
        resident_bytes: add(stage, shell)?,
    }))
}

/// A borrowed preflight over the actual selected references. Missing cached
/// source facts, group movement, or any unproved request shape keeps the old
/// generic upper. Returning Some never admits the request's semantics.
pub(super) fn prepare(
    state: &Working,
    request: &SemanticActionRequest,
    wire: u64,
) -> Result<Option<Upper>, ProjectCommandError> {
    if !state.indexed_definition() {
        return Ok(None);
    }
    let Some(indexes) = &state.node_indexes else {
        return Ok(None);
    };
    let Some(selected) = selection(request) else {
        return Ok(None);
    };
    let Some(target_path) = path(state, &request.target) else {
        return Ok(None);
    };
    let graph = match &selected {
        Selection::One(..) if request.target.kind.as_str() == "blueprint.node" => {
            cost_key(target_path).map(|key| key.0)
        }
        Selection::Many(..) if request.target.kind.as_str() == "blueprint.graph" => {
            cost_graph(target_path)
        }
        _ => None,
    };
    let Some(graph) = graph else {
        return Ok(None);
    };
    let Some(groups) = state.groups.get(&graph) else {
        return Ok(None);
    };
    if !groups.is_empty() {
        return Ok(None);
    }
    let Some(members) = state.node_tables.get(&graph) else {
        return Ok(None);
    };
    let Some(target) = reference_cost(&request.target)? else {
        return Ok(None);
    };
    let count = selected.len() as u64;
    let mut payload = 0;
    let mut pins = 0;
    let mut dynamic = 0;
    let mut refs = 0;
    let mut ref_wire = 0;
    let mut paths = 0;
    for at in 0..selected.len() {
        let Some((reference, position)) = selected.at(at) else {
            return Ok(None);
        };
        if reference.kind.as_str() != "blueprint.node" {
            return Ok(None);
        }
        let Some(key) = path(state, reference).and_then(cost_key) else {
            return Ok(None);
        };
        if key.0 != graph {
            return Ok(None);
        }
        let Some(image) = members.get(&key.1) else {
            return Ok(None);
        };
        let Some(record) = indexes.record_metrics(key) else {
            return Ok(None);
        };
        if record.native == 0 || record.projection.body_compact == 0 {
            return Ok(None);
        }
        let appearance = image
            .presentation
            .clone()
            .unwrap_or_else(|| NodePresentation::for_node(&image.node, [0., 0.]));
        let after = NodePresentation {
            position: [position[0] as f32, position[1] as f32],
            size: appearance.size,
        };
        if !avoids_initial_payload_compare(state, key, image, &after) {
            return Ok(None);
        }
        let Some(reference) = reference_cost(reference)? else {
            return Ok(None);
        };
        payload = add(payload, u64::from(record.native))?;
        pins = add(pins, image.node.pins.len() as u64)?;
        dynamic = add(dynamic, image.node.dynamic_pins.len() as u64)?;
        refs = add(refs, reference.native)?;
        ref_wire = add(ref_wire, reference.wire)?;
        // Presentation keeps the same NodeData Arc: no payload/Pin map edit.
        // Member and outer graph keys already exist, so their heights stay put.
        paths = total(&[
            paths,
            members
                .replace_upper(&key.1)
                .map_err(|_| invalid("move member path missing"))?
                .staged_shallow_bytes,
            state
                .node_tables
                .replace_value_upper(&graph)
                .map_err(|_| invalid("move graph path missing"))?
                .staged_shallow_bytes,
            caller_arc_shallow::<NodeImage>()?,
            if image.presentation.is_none() {
                indexes.presentation_path_upper(graph)?.staged_shallow_bytes
            } else {
                0
            },
        ])?;
    }
    // Each operation may insert, replace, or remove a dirty key. The existing
    // map query caps growth by the AVL cardinality invariant and includes the
    // six constructors per removal level. Summing insert and remove covers
    // either actual path, including a mixed batch that crosses a tree height.
    let dirty = super::super::wire_state::map_operations_upper(
        &state.changed_nodes,
        selected.len(),
        0,
        selected.len(),
    )?;
    paths = add(paths, dirty.staged_shallow_bytes)?;

    // One planner clones each selected NodeData into NodeView and then into
    // GraphData. Its own seen/retain/validation sets and two presentation maps
    // are independent allocations. SDK/local property validation uses only
    // these touched payloads; no unselected author body is traversed.
    let planner = total(&[
        // Two owning clones, with their native projections counted twice.
        // Local property validation borrows payload; its sets are below.
        mul(payload, 4)?,
        vector::<BlueprintNode>(count)?,
        vector::<NodeData>(count)?,
        vector::<(NodeId, math::Vec2)>(count)?,
        mul(tree::<NodeId, NodePresentation>(count)?, 2)?,
        mul(tree::<NodeId, ()>(count)?, 4)?,
        tree::<NodeId, &NodeData>(count)?,
        tree::<NodeId, [f32; 2]>(count)?,
        tree::<&BlueprintPinId, ()>(pins)?,
        tree::<BlueprintPinId, ()>(pins)?,
        tree::<&str, ()>(dynamic)?,
        caller_arc_shallow::<Working>()?,
        (size_of::<BlueprintEditor>() + size_of::<GraphData>() + 256) as u64,
    ])?;
    let (stage, work) = move_envelope(
        count,
        target,
        refs,
        ref_wire,
        payload,
        paths,
        planner,
        wire,
        state.base.document.definition().graphs.len(),
    )?;
    // For these two operations the generic route charges at least four times
    // the owning source on both allocation axes and another 16 * wire of work.
    // The same Core shell is added to every axis below and on the old route.
    // A deliberately conservative selected proof must not enlarge admission:
    // when any axis cannot improve that existing lower bound, retain the old
    // route. This also keeps large all-node batches on their original bound.
    let generic_allocation = mul(state.retained_native, 4)?;
    let generic_work = add(generic_allocation, mul(wire, 16)?)?;
    if stage > generic_allocation || work > generic_work {
        return Ok(None);
    }
    let shell = cell_project::project_domain_delta_shell_upper_bound(
        "cell.blueprint",
        PROGRAM_SCHEMA,
        4096,
    )?;
    Ok(Some(Upper {
        work_units: add(work, shell)?,
        staged_bytes: add(stage, shell)?,
        // Conservatively retain the whole selected preparation allocation.
        // Core's original peak admission and post-call settlement are unchanged.
        resident_bytes: add(stage, shell)?,
    }))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "move_budget_allocation_tests.rs"]
mod move_budget_allocation_tests;

// A successful presentation-only batch shares NodeData and keeps only its
// member, graph, presentation-count and dirty paths. Batches with group moves
// have additional owned geometry and metadata and keep the full reservation.
fn move_envelope(
    count: u64,
    target: RefCost,
    refs: u64,
    ref_wire: u64,
    payload: u64,
    paths: u64,
    planner: u64,
    wire: u64,
    graph_count: usize,
) -> Result<(u64, u64), ProjectCommandError> {
    // Each move emits at most x, y, and exact presentation PropertyChanged in
    // each direction. It does not emit whole SemanticNode rows.
    const PRESENTATION_WIRE: u64 = 128;
    let delta_wire = total(&[
        256,
        target.wire,
        ref_wire,
        mul(count, 128 + 2 * PRESENTATION_WIRE)?,
    ])?;
    let paired_wire = total(&[
        256,
        mul(ref_wire, 6)?,
        mul(count, 6 * (512 + 12 * PRESENTATION_WIRE))?,
    ])?;
    let json_maps = add(3, mul(count, 5)?)?;
    let delta_json = total(&[
        tree::<String, serde_json::Value>(json_maps)?,
        mul(delta_wire, 2)?,
        mul(count, mul(vector::<serde_json::Value>(2)?, 4)?)?,
        vector::<serde_json::Value>(count)?,
        mul(add(24, mul(count, 32)?)?, 32)?,
    ])?;
    let diffs = total(&[
        mul(vector::<SemanticChange>(mul(count, 3)?)?, 2)?,
        mul(refs, 6)?,
        mul(count, 6 * (size_of::<SemanticValue>() as u64 * 2 + 256))?,
        mul(count, 4 * (2 * PRESENTATION_WIRE + 32))?,
        (2 * size_of::<SemanticDiff>() + 256) as u64,
    ])?;
    let request_native = total(&[
        size_of::<SemanticActionRequest>() as u64 + 512,
        target.native,
        refs,
        tree::<cell_semantics::SemanticName, SemanticValue>(2)?,
        mul(vector::<SemanticValue>(count)?, 2)?,
        mul(vector::<SemanticValue>(2)?, count)?,
    ])?;
    let prepare_local = total(&[
        vector::<SemanticRef>(count)?,
        vector::<[f64; 2]>(count)?,
        vector::<MoveDelta>(count)?,
        mul(tree::<NodeId, ()>(count)?, 2)?,
        mul(refs, 24)?, // cloned targets and allocating SemanticPath serde adapters
        request_native,
        delta_json,
        diffs,
        mul(buffer(delta_wire)?, 2)?, // prepare and apply batch-size checks
        buffer(paired_wire)?,
        buffer(add(ref_wire, mul(count, 128 + 2 * PRESENTATION_WIRE)?)?)?,
        mul(mul(buffer(PRESENTATION_WIRE)?, 12)?, count)?,
        paths,
        size_of::<ProjectDomainDeltaResult>() as u64 + 256,
    ])?;
    // prepare_moves calls the planner itself and again from apply_moves.
    // A batch no-op repeats the complete preparation before exact comparison.
    let stage = total(&[
        mul(prepare_local, 2)?,
        mul(planner, 4)?,
        mul(buffer(delta_wire)?, 2)?,
    ])?;
    // Core's retained validator uses a u64 source-count upper for each Ref:
    // at most 64 lookup levels, eleven 16-byte comparisons, then four passes.
    // Bound that scalar contract by its type width, not unrelated payload bytes.
    let retained_lookup = mul(add(count, 1)?, u64::from(u64::BITS) * 11 * 16 * 4)?;
    let work = total(&[
        mul(stage, 4)?,
        mul(total(&[delta_wire, paired_wire, payload])?, 32)?,
        mul(wire, 64)?,
        retained_lookup,
        mul(graph_count as u64, 4096)?,
    ])?;
    Ok((stage, work))
}
pub(super) fn transition_retained(
    state: &Working,
    delta: &serde_json::Value,
    moves: &[serde_json::Value],
) -> Result<Option<u64>, ProjectCommandError> {
    if delta
        .get("groups")
        .is_some_and(|rows| !rows.as_array().is_some_and(Vec::is_empty))
    {
        return Ok(None);
    }
    let dirty = super::super::wire_state::map_edit_upper(&state.changed_nodes, moves.len())?;
    let mut retained = add(
        dirty.retained_shallow_bytes,
        caller_arc_shallow::<Working>()?,
    )?;
    for movement in moves {
        let Some(key) = movement.get("target").and_then(value_key) else {
            return Ok(None);
        };
        if state
            .node_tables
            .get(&key.0)
            .and_then(|members| members.get(&key.1))
            .is_none()
        {
            return Ok(None);
        }
        // Membership and count keys already exist, so sequential replacement
        // cannot grow either tree. The dirty bound separately includes growth.
        let member = state.existing_member_paths_upper(key)?;
        let presentation = if movement["before"].is_null() {
            state
                .indexes()
                .presentation_path_upper(key.0)?
                .retained_shallow_bytes
        } else {
            0
        };
        retained = total(&[
            retained,
            member.retained_shallow_bytes,
            presentation,
            caller_arc_shallow::<NodeImage>()?,
        ])?;
    }
    Ok(Some(retained))
}

#[derive(Default)]
struct InlineMoves {
    count: usize,
    compare_bytes: u64,
    groups: BlueprintDefinitionWitnessShape,
    refs: u64,
    ref_wire: u64,
    lookup: u64,
}
fn path_at<K, V>(
    old_len: usize,
    old_height: usize,
    growth: usize,
    insert: usize,
    replace: usize,
    remove: usize,
) -> Result<u64, ProjectCommandError> {
    let len = old_len
        .checked_add(growth)
        .ok_or_else(|| invalid("move path width overflow"))?;
    let height = old_height
        .checked_add(growth)
        .ok_or_else(|| invalid("move path growth overflow"))?
        .min(2 * (usize::BITS - len.max(1).leading_zeros()) as usize + 2);
    Ok(
        PersistentAuthorMap::<K, V>::operations_at_upper(height, len, insert, replace, remove)
            .map_err(|_| invalid("move allocation path overflow"))?
            .staged_shallow_bytes,
    )
}
impl InlineMoves {
    fn observe(
        &mut self,
        state: &Working,
        g: GraphId,
        id: NodeId,
        total_count: usize,
        position: Option<[f32; 2]>,
    ) -> Result<(), ProjectCommandError> {
        let image = state
            .node_tables
            .get(&g)
            .and_then(|m| m.get(&id))
            .ok_or_else(|| invalid("move source member missing"))?;
        self.count = self
            .count
            .checked_add(1)
            .ok_or_else(|| invalid("move row count overflow"))?;
        let base = state.base_image((g, id));
        if base.is_some_and(|base| {
            !Arc::ptr_eq(&base.node, &image.node)
                && position
                    .is_none_or(|p| base.presentation.as_ref().is_none_or(|v| v.position == p))
        }) {
            // NodeImage equality serializes the initial NodeData only when its
            // structural equality is already proven. Both canonical spellings
            // then have equal shape (numeric signed zero may add one byte).
            self.compare_bytes = add(
                self.compare_bytes,
                state
                    .indexes()
                    .node_compact_bytes((g, id))
                    .ok_or_else(|| invalid("move source metric absent"))? as u64,
            )?;
        }
        if let Some(refs) = state.current_members.references.node_refs((g, id)) {
            self.lookup = add(self.lookup, refs.len() as u64)?;
            refs.try_visit_borrowed(|r, _| -> Result<(), ProjectCommandError> {
                let node_indexes::AttachmentRef::Group(key) = r else {
                    return Ok(());
                };
                let row = state
                    .graph_groups(g)
                    .get(key)
                    .ok_or_else(|| invalid("move group source absent"))?;
                if row.members.first() == Some(&id) && row.members.len() <= total_count {
                    let shape = state
                        .witness_shapes
                        .as_ref()
                        .and_then(|m| m.get(&BlueprintDefinitionRecordKey::Group(g, *key)))
                        .ok_or_else(|| invalid("move group shape missing"))?;
                    self.groups = self.groups.checked_add(shape)?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }
    fn finish(
        self,
        state: &Working,
        g: GraphId,
        growth: usize,
        wire: u64,
        prepare: bool,
    ) -> Result<ProjectDomainTransitionUpperBound, ProjectCommandError> {
        let n = self.count;
        let count = n as u64;
        let group_count =
            usize::try_from(self.groups.records).map_err(|_| invalid("move group width"))?;
        let members = state
            .node_tables
            .get(&g)
            .ok_or_else(|| invalid("missing move members"))?;
        let groups = state.graph_groups(g);
        let shallow = total(&[
            path_at::<NodeId, ordered_members::Slot<NodeId, NodeImage>>(
                members.slot_count(),
                members.lookup_height(),
                growth,
                0,
                n,
                0,
            )?,
            path_at::<GraphId, NodeMembers>(
                state.node_tables.len(),
                state.node_tables.height(),
                growth,
                0,
                n,
                0,
            )?,
            path_at::<NodeKey, ()>(
                state.changed_nodes.len(),
                state.changed_nodes.height(),
                growth,
                n,
                0,
                n,
            )?,
            path_at::<GraphId, usize>(
                state.node_tables.len(),
                state.node_tables.height(),
                growth,
                0,
                n,
                0,
            )?,
            mul(count, caller_arc_shallow::<NodeImage>()?)?,
            path_at::<PresentationId, CollapsedGroup>(
                groups.len(),
                groups.height(),
                growth,
                0,
                group_count,
                0,
            )?,
            path_at::<GraphId, PersistentAuthorMap<PresentationId, CollapsedGroup>>(
                state.groups.len(),
                state.groups.height(),
                growth,
                0,
                group_count,
                0,
            )?,
            state
                .current_members
                .move_group_paths(growth, group_count)?,
            caller_arc_shallow::<Working>()?,
        ])?;
        let group_native = if group_count != 0 {
            super::sequence_shape_native(self.groups)?
        } else {
            0
        };
        // Two returned group images; independent expected/original planners,
        // row metric visitor, paired records and current group value install.
        let group_stage = if group_count != 0 {
            total(&[
                mul(group_native, 12)?,
                mul(self.groups.compact_bytes, 32)?,
                mul(self.groups.records, 4096)?,
            ])?
        } else {
            0
        };
        let planner = total(&[
            tree::<NodeId, [f32; 2]>(count)?,
            tree::<PresentationId, &CollapsedGroup>(group_count as u64)?,
            vector::<GroupMoveDelta>(group_count as u64)?,
            mul(self.compare_bytes, 8)?,
            group_stage,
        ])?;
        let target = canonical_ref_cost(false)?;
        let node_ref = canonical_ref_cost(true)?;
        let refs = self.refs.max(mul(count, node_ref.native)?);
        let ref_wire = self.ref_wire.max(mul(count, node_ref.wire)?);
        let (stage, work) = if prepare {
            move_envelope(
                count,
                target,
                refs,
                ref_wire,
                self.compare_bytes,
                shallow,
                planner,
                wire,
                state
                    .headers
                    .as_ref()
                    .expect("indexed headers")
                    .graphs
                    .len(),
            )?
        } else {
            // Forward prepares one exact group translation. Reverse additionally
            // reconstructs the original groups before applying the same proof.
            let decode = total(&[
                mul(wire, 6)?,
                mul(refs, 4)?,
                vector::<MoveDelta>(count)?,
                vector::<GroupMoveDelta>(group_count as u64)?,
            ])?;
            let stage = total(&[mul(planner, 2)?, mul(shallow, 2)?, decode, buffer(wire)?])?;
            (
                stage,
                total(&[mul(stage, 4)?, mul(wire, 16)?, mul(self.compare_bytes, 8)?])?,
            )
        };
        let visits = mul(
            add(self.lookup, add(count, self.groups.items)?)?,
            mul(64, 128)?,
        )?;
        let retained = total(&[shallow, group_native])?;
        Ok(ProjectDomainTransitionUpperBound {
            peak: Upper {
                work_units: add(work, visits)?,
                staged_bytes: stage,
                resident_bytes: if prepare { stage } else { retained },
            },
            retained_resident_bytes: (!prepare).then_some(retained),
        })
    }
}
/// The graph/node refs are canonical typed paths, measured without constructing
/// a dummy identity or allocating a path during preflight.
fn canonical_ref_cost(node: bool) -> Result<RefCost, ProjectCommandError> {
    let width = |prefix: &str| prefix.len() + 1 + 36;
    let path =
        "behavior/".len() + width(DefinitionId::PREFIX) + "/graphs/".len() + width(GraphId::PREFIX);
    let text = if node {
        path + "/nodes/".len() + width(NodeId::PREFIX) + "blueprint.node".len()
    } else {
        path + "blueprint.graph".len()
    } as u64;
    Ok(RefCost {
        native: total(&[size_of::<SemanticRef>() as u64, mul(text, 2)?, 256])?,
        wire: add(mul(text, 6)?, 256)?,
    })
}
pub(in crate::program_adapter::incremental) fn inline_prepare(
    state: &Working,
    r: &SemanticActionRequest,
    wire: u64,
) -> Result<Upper, ProjectCommandError> {
    let selected = selection(r).ok_or_else(|| invalid("invalid move argument shape"))?;
    let graph = match &selected {
        Selection::One(..) => path(state, &r.target).and_then(cost_key).map(|k| k.0),
        Selection::Many(..) => path(state, &r.target).and_then(cost_graph),
    }
    .ok_or_else(|| invalid("invalid complete move target"))?;
    let mut rows = InlineMoves::default();
    for at in 0..selected.len() {
        let (reference, point) = selected
            .at(at)
            .ok_or_else(|| invalid("invalid selected position"))?;
        let (g, id) = path(state, reference)
            .and_then(cost_key)
            .filter(|(g, _)| *g == graph)
            .ok_or_else(|| invalid("move selection scope differs"))?;
        let c = reference_cost(reference)?.ok_or_else(|| invalid("move ref cost absent"))?;
        rows.refs = add(rows.refs, c.native)?;
        rows.ref_wire = add(rows.ref_wire, c.wire)?;
        rows.observe(state, g, id, selected.len(), Some(point.map(|v| v as f32)))?;
    }
    Ok(rows.finish(state, graph, 0, wire, true)?.peak)
}
pub(in crate::program_adapter::incremental) fn inline_transition(
    state: &Working,
    d: &serde_json::Value,
    wire: u64,
) -> Result<ProjectDomainTransitionUpperBound, ProjectCommandError> {
    let graph = d
        .get("graph")
        .and_then(|v| fee_field(v, "identity", 1))
        .and_then(|v| fee_field(v, "path", 2))
        .and_then(|v| v.as_str())
        .and_then(cost_graph)
        .ok_or_else(|| invalid("move graph absent"))?;
    let moves = d
        .get("moves")
        .and_then(|v| v.as_array())
        .ok_or_else(|| invalid("move rows missing"))?;
    if moves.is_empty() || moves.len() > DefinitionLimits::default().nodes {
        return Err(invalid("move row budget exceeded"));
    }
    let mut rows = InlineMoves::default();
    for m in moves {
        let (_, id) = m
            .get("target")
            .and_then(value_key)
            .filter(|(g, _)| *g == graph)
            .ok_or_else(|| invalid("invalid move node"))?;
        rows.observe(state, graph, id, moves.len(), None)?;
    }
    rows.finish(state, graph, 0, wire, false)
}
impl BlueprintWorkingDefinition {
    pub fn sequence_move_kernel_upper(
        &self,
        g: GraphId,
        growth: usize,
        selected: usize,
        row: BlueprintDefinitionWitnessShape,
        _family: u64,
        pins: usize,
        incident: BlueprintDefinitionWitnessShape,
        input: BlueprintDefinitionWitnessShape,
        prepare: bool,
    ) -> Result<ProjectDomainTransitionUpperBound, ProjectCommandError> {
        let scope = InlineMoves {
            count: selected,
            compare_bytes: row.compact_bytes,
            groups: incident,
            refs: 0,
            ref_wire: 0,
            lookup: incident
                .records
                .checked_add(pins as u64)
                .ok_or_else(|| invalid("move lookup upper overflow"))?,
        };
        scope.finish(&self.state, g, growth, input.compact_bytes, prepare)
    }
}
