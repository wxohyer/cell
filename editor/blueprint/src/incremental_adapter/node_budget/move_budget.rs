//! The existing sparse move producer, charged by its selected records and
//! persistent paths. This is only a cost proof; all original move validation,
//! apply, paired Diff and no-op verification continue to execute.
use super::*;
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

/// A borrowed preflight over the actual selected references. Missing cached
/// source facts, group movement, or any unproved request shape keeps the old
/// generic upper. Returning Some never admits the request's semantics.
pub(super) fn prepare(
    state: &Working,
    request: &SemanticActionRequest,
    wire: u64,
) -> Result<Option<Upper>, ProjectCommandError> {
    if state.schema != PROGRAM_SCHEMA || !matches!(state.base.document, Document::Program(_)) {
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
        mul(state.base.document.definition().graphs.len() as u64, 4096)?,
    ])?;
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
