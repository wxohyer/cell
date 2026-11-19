//! PinShape costs come from the actual target, resolved SignatureRecipe, cached
//! Pin adjacency and exact attachment locators. No candidate/graph is built to
//! discover fees. The original caller owns the one cumulative budget.
use super::super::node_indexes::AttachmentRef;
use super::super::wire_state::{self, EdgeKey};
use super::*;
use blueprint_definition::SignatureShape;
use cell_project::{
    ProjectDomainTransitionUpperBound, ProjectDomainTypedActionUpperBound as Upper,
};
use cell_semantics::{SemanticIdentity, SemanticName};
fn add(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_add(b)
        .ok_or_else(|| invalid("PinShape upper addition"))
}
fn mul(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_mul(b)
        .ok_or_else(|| invalid("PinShape upper multiplication"))
}
fn text(n: usize) -> Result<u64, ProjectCommandError> {
    add(n as u64, 64)
}
fn tree<K, V>(n: usize) -> Result<u64, ProjectCommandError> {
    if n == 0 {
        return Ok(0);
    }
    mul(
        1 + (n as u64 - 1) / 5,
        (11 * (size_of::<K>() + size_of::<V>()) + 12 * size_of::<usize>() + 256) as u64,
    )
}
fn ref_native(reference: &SemanticRef) -> Result<u64, ProjectCommandError> {
    let more = match &reference.identity {
        SemanticIdentity::Persistent { .. } => 0,
        SemanticIdentity::Runtime { local, .. } => text(local.len())?,
        SemanticIdentity::DocumentPath { path, .. } => text(path.as_str().len())?,
    };
    sum(&[
        size_of::<SemanticRef>() as u64,
        128,
        text(reference.kind.as_str().len())?,
        more,
    ])
}
fn value_native(value: &SemanticValue, depth: usize) -> Result<u64, ProjectCommandError> {
    if depth > 64 {
        return Err(invalid("PinShape request depth"));
    }
    let owned = match value {
        SemanticValue::Null
        | SemanticValue::Bool(_)
        | SemanticValue::Integer(_)
        | SemanticValue::Number(_) => 0,
        SemanticValue::Text(v) => text(v.len())?,
        SemanticValue::Reference(r) => ref_native(r)?,
        SemanticValue::List(v) => {
            let mut n = add(256, mul(v.len() as u64, size_of::<SemanticValue>() as u64)?)?;
            for item in v {
                n = add(n, value_native(item, depth + 1)?)?;
            }
            n
        }
        SemanticValue::Object(v) => {
            let mut n = tree::<SemanticName, SemanticValue>(v.len())?;
            for (k, item) in v {
                n = add(
                    n,
                    add(text(k.as_str().len())?, value_native(item, depth + 1)?)?,
                )?;
            }
            n
        }
    };
    add(size_of::<SemanticValue>() as u64 + 64, owned)
}
fn request_native(request: &SemanticActionRequest) -> Result<u64, ProjectCommandError> {
    let mut n = sum(&[
        size_of::<SemanticActionRequest>() as u64,
        256,
        ref_native(&request.target)?,
        text(request.operation.as_str().len())?,
        tree::<SemanticName, SemanticValue>(request.arguments.len())?,
    ])?;
    for (k, v) in &request.arguments {
        n = add(n, add(text(k.as_str().len())?, value_native(v, 0)?)?)?;
    }
    Ok(n)
}
fn combined(a: SignatureShape, b: SignatureShape) -> Result<SignatureShape, ProjectCommandError> {
    Ok(SignatureShape {
        pins: add(a.pins, b.pins)?,
        inputs: add(a.inputs, b.inputs)?,
        outputs: add(a.outputs, b.outputs)?,
        id_bytes: add(a.id_bytes, b.id_bytes)?,
        label_bytes: add(a.label_bytes, b.label_bytes)?,
        generated_work: add(a.generated_work, b.generated_work)?,
    })
}
fn supported(state: &Working, operation: &str) -> bool {
    state.indexed_definition()
        && matches!(
            operation,
            "blueprint.property_set" | "blueprint.library_error_mode"
        )
}
fn selection(state: &Working, property: Option<&str>) -> (u64, u64) {
    match property {
        Some("blueprint.collection_count" | "blueprint.arguments") | None => (0, 0),
        Some(p) if crate::author_signature::signature_preserving_property(p) => (0, 0),
        Some("blueprint.comparison" | "blueprint.conversion_type") => (32768, 32768),
        _ => {
            let (base, work) = state
                .signature_metrics
                .as_ref()
                .map_or((0, 0), |s| s.selection_upper());
            let (extra, visits) = state.headers.as_ref().map_or((0, 0), |h| {
                h.identities
                    .selector_growth(state.current_members.handlers_len())
            });
            (base.saturating_add(extra), work.saturating_add(visits))
        }
    }
}
fn selection_for_node(
    state: &Working,
    key: NodeKey,
    property: Option<&str>,
) -> Result<(u64, u64), ProjectCommandError> {
    use crate::inspector_schema::{SymbolChoiceFamily, symbol_choice_family};

    let original = selection(state, property);
    if state.headers.is_none() || property != Some("blueprint.symbol") {
        return Ok(original);
    }
    let Some(node) = state
        .node_tables
        .get(&key.0)
        .and_then(|rows| rows.get(&key.1))
    else {
        return Ok(original);
    };
    if !matches!(
        symbol_choice_family(&node.node.property),
        Some(SymbolChoiceFamily::Scoped(_))
    ) {
        return Ok(original);
    }
    // A scoped Symbol edit preserves the node property family and the
    // declaration sources, including when Undo checks the restored row.
    // Membership traverses the same borrowed rows as Inspector, but only
    // allocates the shallow Working lease and at most one short error.
    // Keep charging the original source traversal and identity comparison work.
    let bytes = add(caller_arc_shallow::<Working>()?, 256)?;
    Ok((bytes.min(original.0), original.1))
}

fn typed_shapes<'a>(
    state: &Working,
    key: NodeKey,
    request: &'a SemanticActionRequest,
) -> Result<(SignatureShape, SignatureShape, Option<&'a str>), ProjectCommandError> {
    let node = &state
        .node_tables
        .get(&key.0)
        .and_then(|m| m.get(&key.1))
        .ok_or_else(|| invalid("PinShape fee target missing"))?
        .node;
    let cache = state
        .signature_metrics
        .as_ref()
        .ok_or_else(|| invalid("PinShape fee signature source missing"))?;
    if !cache.matches_base(&state.base) {
        return Err(invalid("PinShape fee source scope changed"));
    }
    let old = state.shape_for(key.0, node.as_ref().into())?;
    if request.operation.as_str() == "blueprint.library_error_mode" {
        let mode = crate::library_error_authoring::parse_error_mode(
            crate::project_adapter::argument(request, "blueprint.error_mode")?,
        )?;
        return Ok((
            old,
            cache
                .mode_shape(node, mode)
                .map_err(|e| invalid(e.to_string()))?,
            None,
        ));
    }
    let property = crate::project_adapter::argument_text(request, "blueprint.property_name")?;
    let projected = crate::author_signature::project_signature_property(
        node,
        property,
        crate::project_adapter::argument(request, "blueprint.property_value")?,
    )?;
    let new = state.shape_for(key.0, projected.view(node.as_ref().into()))?;
    Ok((old, new, Some(property)))
}
#[derive(Default)]
struct Closure {
    edges: usize,
    routes: usize,
    route_native: u64,
    route_wire: u64,
    groups: usize,
    group_entries: usize,
    group_native: u64,
    group_wire: u64,
}
fn current_closure(state: &Working, key: NodeKey) -> Result<Closure, ProjectCommandError> {
    let node = &state
        .node_tables
        .get(&key.0)
        .and_then(|m| m.get(&key.1))
        .ok_or_else(|| invalid("PinShape current fee node missing"))?
        .node;
    let wires = state
        .wires
        .as_ref()
        .ok_or_else(|| invalid("PinShape current fee wires missing"))?
        .graph(key.0);
    let mut c = Closure::default();
    for pin in &node.pins {
        for map in [&wires.incoming, &wires.outgoing] {
            if let Some(a) = map.get(&(node.id, *pin)) {
                c.edges = c
                    .edges
                    .checked_add(a.edges.len())
                    .ok_or_else(|| invalid("PinShape degree upper overflow"))?;
                c.routes = c
                    .routes
                    .checked_add(a.route_count)
                    .ok_or_else(|| invalid("PinShape route upper overflow"))?;
                c.route_native = add(c.route_native, a.route_native_bytes)?;
                c.route_wire = add(c.route_wire, a.route_encoded_bytes as u64)?;
            }
        }
    }
    if let Some(refs) = state.current_members.references.node_refs(key) {
        let mut previous = None;
        refs.try_visit_borrowed(|r, _| -> Result<(), ProjectCommandError> {
            if let AttachmentRef::GroupPin(group, _) = r {
                if previous != Some(*group) {
                    previous = Some(*group);
                    let pins = state
                        .current_members
                        .group_pins(key.0)
                        .get(group)
                        .ok_or_else(|| invalid("PinShape fee group row locator differs"))?;
                    c.groups = c
                        .groups
                        .checked_add(1)
                        .ok_or_else(|| invalid("PinShape group count overflow"))?;
                    c.group_entries = c
                        .group_entries
                        .checked_add(pins.len())
                        .ok_or_else(|| invalid("PinShape group entries overflow"))?;
                    // A GroupPin is two inline typed IDs. Clone keeps len, not
                    // incoming capacity; the metadata/serde forms have their
                    // separately closed sparse BTree/Vec allowance below.
                    c.group_native = add(
                        c.group_native,
                        add(
                            256,
                            mul(
                                pins.len() as u64,
                                (size_of::<blueprint_definition::GroupPin>() * 4 + 256) as u64,
                            )?,
                        )?,
                    )?;
                    c.group_wire = add(
                        c.group_wire,
                        add(4, mul(pins.len() as u64, 2 * (43 + 16) + 64)?)?,
                    )?;
                }
            }
            Ok(())
        })?;
    }
    Ok(c)
}
fn shape_rows(
    state: &Working,
    shape: SignatureShape,
) -> Result<(u64, u64, u64, u64), ProjectCommandError> {
    let env = state
        .base
        .environment
        .as_ref()
        .ok_or_else(|| invalid("PinShape row environment missing"))?;
    let (node, pin, doc) = property_growth::context(state)?;
    let rows = env
        .pin_schema()
        .signature_direction_upper(
            shape.pins,
            shape.inputs,
            shape.outputs,
            shape.id_bytes,
            add(shape.label_bytes, shape.id_bytes)?,
            node,
            pin,
            doc,
        )
        .map_err(invalid)?;
    let author = env
        .pin_definition_schema()
        .author_upper(shape.pins, shape.id_bytes, shape.label_bytes)
        .map_err(invalid)?;
    let json = env
        .pin_definition_schema()
        .json_upper(shape.pins, shape.id_bytes, shape.label_bytes)
        .map_err(invalid)?;
    Ok((rows.native_bytes, rows.work_units, author, json))
}
enum ResultOwner {
    PreparedDelta,
    WorkingRoot { identity: u64, payload: u64 },
}
fn upper(
    state: &Working,
    key: NodeKey,
    shape: SignatureShape,
    wire: u64,
    request: u64,
    incoming: u64,
    mut c: Closure,
    reverse: bool,
    selector: (u64, u64),
    result_owner: ResultOwner,
) -> Result<ProjectDomainTransitionUpperBound, ProjectCommandError> {
    let (pin_rows, row_work, pin_author, pin_json) = shape_rows(state, shape)?;
    let indexes = state.indexes();
    let raw = indexes
        .node_payload(key)
        .ok_or_else(|| invalid("PinShape target fee missing"))?;
    let source = indexes
        .record_metrics(key)
        .ok_or_else(|| invalid("PinShape target row fee missing"))?;
    let node_row = sum(&[
        source.projection.body_native as u64,
        source.projection.geometry_native as u64,
        request,
        pin_author,
        8192,
    ])?;
    let pins = usize::try_from(shape.pins).map_err(|_| invalid("PinShape fee Pin width"))?;
    let mut paths = state
        .node_tables
        .get(&key.0)
        .unwrap()
        .replace_upper(&key.1)
        .map_err(|_| invalid("PinShape member fee source"))?;
    for part in [
        state
            .node_tables
            .replace_value_upper(&key.0)
            .map_err(|_| invalid("PinShape graph fee source"))?,
        wire_state::map_edit_upper(&state.changed_nodes, 1)?,
        state
            .wires
            .as_ref()
            .unwrap()
            .graph(key.0)
            .patch_paths_upper(c.edges, c.routes, 0, reverse)?,
        state.wires.as_ref().unwrap().graph_path_upper(key.0)?,
        state
            .current_members
            .group_pin_paths_upper(key.0, c.groups)?,
        state.current_members.references.group_pin_paths_upper(
            c.group_entries
                .checked_mul(2)
                .ok_or_else(|| invalid("PinShape reverse path count"))?,
        )?,
        indexes.reference_paths_upper(
            c.edges
                .checked_add(c.routes)
                .and_then(|n| n.checked_mul(2))
                .and_then(|n| n.checked_add(c.group_entries * 2))
                .ok_or_else(|| invalid("PinShape reference path count"))?,
        )?,
    ] {
        paths = paths
            .checked_add(part)
            .map_err(|_| invalid("PinShape combined COW path overflow"))?;
    }
    let identity = indexes.existing_field_paths_upper(pins)?;
    let references = state
        .current_members
        .references
        .group_pin_lookup_work(c.group_entries as u64)?;
    let source_work = state
        .signature_metrics
        .as_ref()
        .unwrap()
        .library_creation_source_native();
    finish_upper(
        shape,
        wire,
        request,
        incoming,
        c,
        selector,
        result_owner,
        raw,
        node_row,
        pin_rows,
        row_work,
        pin_author,
        pin_json,
        paths.staged_shallow_bytes,
        paths.retained_shallow_bytes,
        identity,
        references,
        source_work,
    )
}
fn finish_upper(
    shape: SignatureShape,
    wire: u64,
    request: u64,
    incoming: u64,
    c: Closure,
    selector: (u64, u64),
    result_owner: ResultOwner,
    raw: u64,
    node_row: u64,
    pin_rows: u64,
    row_work: u64,
    pin_author: u64,
    pin_json: u64,
    stage_paths: u64,
    retained_paths: u64,
    identity: u64,
    references: u64,
    source_work: u64,
) -> Result<ProjectDomainTransitionUpperBound, ProjectCommandError> {
    let body = sum(&[raw, mul(request, 2)?, pin_author, incoming, 8192])?;
    let codec = sum(&[
        mul(wire, 16)?,
        incoming,
        pin_json,
        mul(c.group_wire, 4)?,
        mul(c.route_wire, 4)?,
        body,
        32768,
    ])?;
    let closure = sum(&[
        mul(c.edges as u64, 1024)?,
        mul(c.groups as u64, 512)?,
        c.group_native,
        c.route_native,
    ])?;
    // Only the producer materializes Node/Pin semantic rows for the paired
    // Diff. The reducer's measure_body uses the borrowed row counter, while
    // its own typed node, decoder/codec, selection, closure and COW costs
    // remain independent below.
    let paired_rows = sum(&[mul(node_row, 8)?, mul(pin_rows, 8)?])?;
    let receipt = sum(&[
        mul(body, 8)?,
        if matches!(result_owner, ResultOwner::PreparedDelta) {
            paired_rows
        } else {
            0
        },
        mul(codec, 4)?,
        mul(closure, 8)?,
    ])?;
    let native = sum(&[
        receipt,
        mul(selector.0, 3)?,
        mul(stage_paths, 4)?,
        mul(identity, 4)?,
    ])?;
    let resident = match result_owner {
        ResultOwner::PreparedDelta => {
            // prepare_pin_shape returns only the delta Value and paired Diff.
            // Its candidate Working, COW paths, identity indexes and selected
            // signature material drop before returning; noop verification's
            // second candidate also drops inside is_noop_action. All of their
            // overlapping allocations remain in the unchanged stage/work bound.
            // Core's expected_reference charges work/stage, while its native
            // replay retains the paired Diff and this independently sized shell.
            let shell = cell_project::project_domain_delta_shell_upper_bound(
                "cell.blueprint",
                PROGRAM_SCHEMA,
                4096,
            )?;
            // Preserve the prior admission whenever the explicit output proof
            // would not improve it. No transition may use this output-only bound.
            add(receipt, shell)?.min(native)
        }
        ResultOwner::WorkingRoot { .. } => native,
    };
    let pair_sort = add(shape.pins, c.edges as u64 * 4)?;
    let levels = u64::from(u64::BITS - pair_sort.saturating_add(1).leading_zeros());
    let sort = mul(mul(pair_sort, levels + 1)?, 1024)?;
    let square = mul(mul(shape.pins, shape.pins)?, 128)?;
    let peak = Upper {
        work_units: sum(&[
            mul(
                if matches!(result_owner, ResultOwner::WorkingRoot { .. }) {
                    add(native, paired_rows)?
                } else {
                    native
                },
                3,
            )?,
            mul(row_work, 8)?,
            mul(selector.1, 4)?,
            mul(source_work, 8)?,
            square,
            sort,
            references,
            mul(shape.generated_work, 64)?,
        ])?,
        staged_bytes: native,
        resident_bytes: resident,
    };
    let retained_resident_bytes = match result_owner {
        ResultOwner::PreparedDelta => None,
        ResultOwner::WorkingRoot { identity, payload } => Some(
            sum(&[
                retained_paths,
                identity,
                payload,
                caller_arc_shallow::<NodeImage>()?,
                caller_arc_shallow::<crate::NodeData>()?,
                caller_arc_shallow::<Working>()?,
            ])?
            .min(peak.resident_bytes),
        ),
    };
    Ok(ProjectDomainTransitionUpperBound {
        peak,
        retained_resident_bytes,
    })
}
pub(super) fn prepare(
    state: &Working,
    request: &SemanticActionRequest,
    wire: u64,
) -> Result<Option<Upper>, ProjectCommandError> {
    if !supported(state, request.operation.as_str()) {
        return Ok(None);
    }
    let key =
        ref_key(&request.target).ok_or_else(|| invalid("PinShape fee complete target missing"))?;
    let (a, b, property) = typed_shapes(state, key, request)?;
    Ok(Some(
        upper(
            state,
            key,
            combined(a, b)?,
            wire,
            request_native(request)?,
            0,
            if property.is_some_and(crate::author_signature::signature_preserving_property) {
                Closure::default()
            } else {
                current_closure(state, key)?
            },
            false,
            selection_for_node(state, key, property)?,
            ResultOwner::PreparedDelta,
        )?
        .peak,
    ))
}

fn library_header_shape(
    state: &Working,
    raw: &serde_json::Value,
    mode: Option<LibraryErrorMode>,
) -> Result<SignatureShape, ProjectCommandError> {
    let p = raw
        .get("property")
        .and_then(|p| p.get("value"))
        .ok_or_else(|| invalid("PinShape library source header"))?;
    let import = p
        .get("import")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| invalid("PinShape library import header"))?
        .parse::<blueprint_definition::LibraryImportId>()
        .map_err(|_| invalid("PinShape library import identity"))?;
    let function = p
        .get("function_id")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| invalid("PinShape library function header"))?;
    let mode = match mode {
        Some(mode) => mode,
        None => match p.get("error_mode") {
            // Match LibraryCallProperty's current serde default/skip policy.
            // Only absence means default; explicit null/other types stay invalid.
            None => LibraryErrorMode::Propagate,
            Some(serde_json::Value::String(mode)) if mode == "propagate" => {
                LibraryErrorMode::Propagate
            }
            Some(serde_json::Value::String(mode)) if mode == "capture_business" => {
                LibraryErrorMode::CaptureBusiness
            }
            _ => return Err(invalid("PinShape library mode header")),
        },
    };
    state
        .signature_metrics
        .as_ref()
        .ok_or_else(|| invalid("PinShape library signature source"))?
        .library_shape_key(import, function, mode)
        .map_err(|e| invalid(e.to_string()))
}
fn wire_shapes<'a>(
    state: &Working,
    key: NodeKey,
    request: &'a serde_json::Value,
    before: &serde_json::Value,
) -> Result<(SignatureShape, SignatureShape, Option<&'a str>), ProjectCommandError> {
    let current = &state
        .node_tables
        .get(&key.0)
        .and_then(|m| m.get(&key.1))
        .ok_or_else(|| invalid("PinShape current source missing"))?
        .node;
    let operation = request
        .get("operation")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| invalid("PinShape request operation"))?;
    let cache = state
        .signature_metrics
        .as_ref()
        .ok_or_else(|| invalid("PinShape current signature source"))?;
    if !cache.matches_base(&state.base) {
        return Err(invalid("PinShape signature scope changed"));
    }
    if operation == "blueprint.library_error_mode" {
        let mode = match request
            .get("arguments")
            .and_then(|a| a.get("blueprint.error_mode"))
            .and_then(|v| v.get("value"))
            .and_then(serde_json::Value::as_str)
        {
            Some("propagate") => LibraryErrorMode::Propagate,
            Some("capture_business") => LibraryErrorMode::CaptureBusiness,
            _ => return Err(invalid("PinShape requested mode")),
        };
        return Ok((
            library_header_shape(state, before, None)?,
            library_header_shape(state, before, Some(mode))?,
            None,
        ));
    }
    let property = request
        .get("arguments")
        .and_then(|a| a.get("blueprint.property_name"))
        .and_then(|v| v.get("value"))
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| invalid("PinShape property header"))?;
    let value = request
        .get("arguments")
        .and_then(|a| a.get("blueprint.property_value"))
        .ok_or_else(|| invalid("PinShape property value header"))?;
    if !current.template.has_dynamic_signature() {
        let arguments = before
            .get("format_text_arguments")
            .and_then(serde_json::Value::as_u64)
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| invalid("PinShape static layout header"))?;
        let a = cache
            .static_shape(key.1, current.template, arguments)
            .map_err(|e| invalid(e.to_string()))?;
        let after = if property == "blueprint.arguments" {
            let raw = value
                .get("value")
                .and_then(serde_json::Value::as_f64)
                .ok_or_else(|| invalid("PinShape argument count"))?;
            if !raw.is_finite() || raw.fract() != 0. || !(1.0..=8.0).contains(&raw) {
                return Err(invalid("PinShape argument count"));
            }
            raw as usize
        } else {
            arguments
        };
        return Ok((
            a,
            cache
                .static_shape(key.1, current.template, after)
                .map_err(|e| invalid(e.to_string()))?,
            Some(property),
        ));
    }
    if matches!(current.property, NodeProperty::LibraryCall(_))
        && crate::author_signature::signature_preserving_property(property)
    {
        let a = library_header_shape(state, before, None)?;
        return Ok((a, a, Some(property)));
    }
    crate::author_signature::with_wire_signature_views(before, property, value, |a, b| {
        Ok((
            state.shape_for(key.0, a)?,
            state.shape_for(key.0, b)?,
            Some(property),
        ))
    })?
    .ok_or_else(|| invalid("PinShape signature projection unavailable"))
}
pub(super) fn transition(
    state: &Working,
    value: &serde_json::Value,
    wire: u64,
    reverse: bool,
) -> Result<Option<ProjectDomainTransitionUpperBound>, ProjectCommandError> {
    let Some(p) = value.get("pin_shape") else {
        return Ok(None);
    };
    let request = p
        .get("request")
        .ok_or_else(|| invalid("PinShape request missing"))?;
    let operation = request
        .get("operation")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| invalid("PinShape operation missing"))?;
    if !supported(state, operation) {
        return Err(invalid("PinShape source is not current Program"));
    }
    let key = request
        .get("target")
        .and_then(value_key)
        .ok_or_else(|| invalid("PinShape replay target header"))?;
    let before = p
        .get("before")
        .and_then(|v| v.get("node"))
        .ok_or_else(|| invalid("PinShape original node header"))?;
    let (a, b, property) = wire_shapes(state, key, request, before)?;
    let mut c = if property.is_some_and(crate::author_signature::signature_preserving_property) {
        Closure::default()
    } else {
        current_closure(state, key)?
    };
    if let Some(removal) = p.get("removal") {
        let rows = removal
            .get("runs")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| invalid("PinShape removal runs header"))?;
        for row in rows {
            let count = row
                .get("edges")
                .and_then(serde_json::Value::as_array)
                .map_or(0, Vec::len);
            c.edges = c
                .edges
                .checked_add(count)
                .ok_or_else(|| invalid("PinShape replay degree upper"))?;
        }
        c.routes = c
            .routes
            .checked_add(
                removal
                    .get("routes")
                    .and_then(serde_json::Value::as_array)
                    .map_or(0, Vec::len),
            )
            .ok_or_else(|| invalid("PinShape replay route count"))?;
    }
    let groups = p
        .get("group_pins")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| invalid("PinShape group rows header"))?;
    c.groups = c
        .groups
        .checked_add(groups.len())
        .ok_or_else(|| invalid("PinShape replay group count"))?;
    for row in groups {
        for side in ["before", "after"] {
            let count = row
                .get(side)
                .and_then(serde_json::Value::as_array)
                .map_or(0, Vec::len);
            c.group_entries = c
                .group_entries
                .checked_add(count)
                .ok_or_else(|| invalid("PinShape replay group entries"))?;
        }
    }
    // The original Value already owns input bytes. Native sizing borrows it;
    // it cannot omit hostile old layouts/routes/labels just because current is small.
    let incoming = native(value, true)?;
    let before_image = &p["before"];
    let after_image = &p["after"];
    let before_pins = &before_image["node"]["pins"];
    let after_pins = &after_image["node"]["pins"];
    let pin_count = |pins: &serde_json::Value| pins.as_array().map_or(0, Vec::len);
    let side = if reverse { "before" } else { "after" };
    let (old_pins, new_pins) = if reverse {
        (after_pins, before_pins)
    } else {
        (before_pins, after_pins)
    };
    let identity = state.indexes().pin_shape_identity_paths_upper(
        key.0,
        pin_count(old_pins),
        pin_count(new_pins),
        old_pins != new_pins,
        before_image["presentation"].is_null() != after_image["presentation"].is_null(),
    )?;
    // One typed copy of the selected node survives. The owning raw shape
    // charges all its dynamic strings, sequences, and map entries. Group
    // rows are Vec<GroupPin> (two inline IDs), and reverse wires can clone
    // precisely the recorded route values into the returned state.
    let mut payload = mul(native(&p[side]["node"], true)?, 2)?;
    for row in groups {
        if let Some(pins) = row[side].as_array() {
            payload = sum(&[
                payload,
                128,
                mul(
                    pins.len() as u64,
                    size_of::<blueprint_definition::GroupPin>() as u64,
                )?,
            ])?;
        }
    }
    if reverse {
        for route in p["removal"]["routes"].as_array().into_iter().flatten() {
            payload = add(
                payload,
                super::super::wire_patch::route_value_native(route)?,
            )?;
        }
    }
    let mut upper = upper(
        state,
        key,
        combined(a, b)?,
        wire,
        native(request, true)?,
        incoming,
        c,
        reverse,
        selection_for_node(state, key, property)?,
        ResultOwner::WorkingRoot {
            identity: identity.retained_shallow_bytes,
            payload,
        },
    )?;
    upper.peak.staged_bytes = add(upper.peak.staged_bytes, mul(incoming, 4)?)?;
    upper.peak.resident_bytes = add(upper.peak.resident_bytes, mul(incoming, 4)?)?;
    Ok(Some(upper))
}

pub(in crate::program_adapter::incremental) fn pin_witness_shape(
    state: &Working,
    request: &SemanticActionRequest,
    _wire: u64,
) -> Result<BlueprintDefinitionWitnessShape, ProjectCommandError> {
    use BlueprintDefinitionRecordKey as K;
    use BlueprintDefinitionWitnessShape as S;
    let key = ref_key(&request.target).ok_or_else(|| invalid("Pin witness target missing"))?;
    let (old, new, property) = typed_shapes(state, key, request)?;
    let signature = combined(old, new)?;
    let cache = state
        .witness_shapes
        .as_ref()
        .ok_or_else(|| invalid("missing Pin witness index"))?;
    let mut shape = cache
        .get(&K::Node(key.0, key.1))
        .ok_or_else(|| invalid("missing current node witness"))?
        .scaled(2)?
        .checked_add(S::presentation_upper().scaled(2)?)?;
    let env = state
        .base
        .environment
        .as_ref()
        .ok_or_else(|| invalid("Pin witness environment missing"))?;
    let defs = env.pin_definition_schema();
    let pin_raw = defs
        .raw_shape_upper(signature.pins, signature.id_bytes, signature.label_bytes)
        .map_err(invalid)?;
    let pin_bytes = defs
        .json_upper(signature.pins, signature.id_bytes, signature.label_bytes)
        .map_err(invalid)?;
    shape = shape
        .checked_add(S::from_raw_upper(pin_raw, pin_bytes))?
        .checked_add(S {
            items: signature.pins,
            strings: signature.pins,
            compact_bytes: signature.pins * 64,
            ..S::default()
        })?;
    if !property.is_some_and(crate::author_signature::signature_preserving_property) {
        let c = current_closure(state, key)?;
        shape = shape
            .checked_add(S::wire_upper().scaled(c.edges as u64)?)?
            .checked_add(S::routes_upper(c.routes as u64, c.route_wire)?)?
            .checked_add(S {
                records: 2 * c.groups as u64,
                arrays: 2 * c.groups as u64,
                items: 2 * c.group_entries as u64,
                objects: 2 * c.group_entries as u64,
                fields: 4 * c.group_entries as u64,
                strings: 8 * c.group_entries as u64,
                compact_bytes: 2 * c.group_wire,
            })?;
    }
    Ok(shape)
}
impl BlueprintWorkingDefinition {
    pub fn sequence_pin_kernel_upper(
        &self,
        g: GraphId,
        growth: usize,
        row: BlueprintDefinitionWitnessShape,
        pins: usize,
        family: u64,
        incident: BlueprintDefinitionWitnessShape,
        input: BlueprintDefinitionWitnessShape,
        property: Option<&str>,
        library: &SequenceLibraryGrowth,
        prepare: bool,
    ) -> Result<ProjectDomainTransitionUpperBound, ProjectCommandError> {
        let n = u64::try_from(pins).map_err(|_| invalid("symbolic Pin width"))?;
        // Pin.validate and NodeData.validate bound the spelling widths. Each
        // byte must also occur in the prospective before/after row encoding.
        let ids = mul(256, n)?.min(row.compact_bytes);
        let labels = mul(1024, n)?.min(row.compact_bytes);
        let s = SignatureShape {
            pins: n,
            inputs: 0,
            outputs: n,
            id_bytes: ids,
            label_bytes: labels,
            generated_work: add(mul(n, 256)?, add(ids, labels)?)?,
        };
        self.sequence_pin_kernel_upper_with_signature(
            g, growth, row, s, family, incident, input, property, library, prepare,
        )
    }
    pub fn sequence_pin_kernel_upper_with_signature(
        &self,
        g: GraphId,
        growth: usize,
        row: BlueprintDefinitionWitnessShape,
        s: SignatureShape,
        family: u64,
        incident: BlueprintDefinitionWitnessShape,
        input: BlueprintDefinitionWitnessShape,
        property: Option<&str>,
        library: &SequenceLibraryGrowth,
        prepare: bool,
    ) -> Result<ProjectDomainTransitionUpperBound, ProjectCommandError> {
        let state = &self.state;
        state
            .headers
            .as_ref()
            .and_then(|h| h.graphs.get(&g))
            .ok_or_else(|| invalid("prospective pin scope missing"))?;
        let current = library.source_size(self)?;
        let pins = usize::try_from(s.pins).map_err(|_| invalid("prospective pin count width"))?;
        let edges = usize::try_from(incident.records)
            .map_err(|_| invalid("prospective incidence width"))?;
        let group_entries = usize::try_from(incident.items)
            .map_err(|_| invalid("prospective group member width"))?;
        let adjacency = super::sequence_shape_native(incident)?;
        let c = Closure {
            edges,
            routes: edges,
            groups: edges,
            group_entries,
            route_native: adjacency,
            group_native: adjacency,
            route_wire: incident.compact_bytes,
            group_wire: incident.compact_bytes,
        };
        let (pin_rows, row_work, pin_author, pin_json) = shape_rows(state, s)?;
        let request = super::sequence_shape_native(input)?;
        let raw = super::sequence_shape_native(row)?;
        let node_row = sum(&[family, request, pin_author, 8192])?;
        let (stage, retained) = self.sequence_member_paths_after_growth(
            growth,
            edges,
            pins.checked_add(group_entries)
                .ok_or_else(|| invalid("prospective pin and group widths"))?,
            1,
            edges,
        )?;
        let identity = state.indexes().existing_field_paths_upper(pins)?;
        let references = state
            .current_members
            .references
            .group_pin_lookup_work(group_entries as u64)?;
        let mut selector = selection(state, property);
        let mut source = state
            .signature_metrics
            .as_ref()
            .expect("indexed signatures")
            .library_creation_source_native();
        if library.has_source_edits() {
            source = source.max(super::sequence_shape_native(current.shape)?);
            // Type selectors can acquire options from newly installed imports.
            if property.is_some_and(|p| {
                !crate::author_signature::signature_preserving_property(p)
                    && !matches!(
                        p,
                        "blueprint.collection_count"
                            | "blueprint.arguments"
                            | "blueprint.comparison"
                            | "blueprint.conversion_type"
                    )
            }) {
                let (types, members) = current.counts.type_members()?;
                let choices = add(types, members)?;
                let names = mul(choices, add(current.shape.compact_bytes, 3)?)?;
                selector.0 = add(
                    selector.0,
                    add(
                        mul(
                            choices,
                            super::super::signature_metrics::choice_native_unit(),
                        )?,
                        mul(names, 4)?,
                    )?,
                )?;
                selector.1 = add(selector.1, add(mul(choices, 4096)?, mul(names, 8)?)?)?;
            }
        }
        // A compound can also introduce local-target binding declarations.
        if property.is_some_and(|p| {
            matches!(
                p,
                "blueprint.symbol" | "blueprint.library_context" | "blueprint.receiver_event"
            )
        }) {
            let n = growth as u64;
            selector.0 = add(
                selector.0,
                mul(
                    n,
                    add(super::super::signature_metrics::choice_native_unit(), 4096)?,
                )?,
            )?;
            selector.1 = add(selector.1, mul(n, 12288)?)?;
        }
        let owner = if prepare {
            ResultOwner::PreparedDelta
        } else {
            ResultOwner::WorkingRoot {
                identity,
                payload: sum(&[raw, c.route_native, c.group_native])?,
            }
        };
        let mut upper = finish_upper(
            s,
            input.compact_bytes,
            request,
            raw,
            c,
            selector,
            owner,
            raw,
            node_row,
            pin_rows,
            row_work,
            pin_author,
            pin_json,
            stage,
            retained,
            identity,
            references,
            source,
        )?;
        if prepare {
            upper.peak.resident_bytes = upper.peak.resident_bytes.max(upper.peak.staged_bytes);
        }
        Ok(upper)
    }
}
