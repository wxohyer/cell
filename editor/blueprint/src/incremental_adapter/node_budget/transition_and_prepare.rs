//! 增量迁移、准备阶段、资源创建与程序动作源的预算上界计算。

use super::*;

pub(in super::super) fn fee_id(value: &str, prefix: &str) -> Option<cell_id::CellId> {
    value.strip_prefix(prefix)?.parse().ok()
}
pub(in super::super) fn cost_graph(path: &str) -> Option<GraphId> {
    let mut parts = path.split('/');
    if parts.next() != Some("behavior") {
        return None;
    }
    parts.next()?;
    if parts.next() != Some("graphs") {
        return None;
    }
    let graph = GraphId::from_raw(fee_id(parts.next()?, "bpgraph:")?);
    if parts.next().is_some() {
        return None;
    }
    Some(graph)
}
pub(in super::super) fn cost_key(path: &str) -> Option<NodeKey> {
    let (prefix, node) = path.rsplit_once("/nodes/")?;
    Some((
        cost_graph(prefix)?,
        NodeId::from_raw(fee_id(node, "bpnode:")?),
    ))
}
pub(super) fn value_key(value: &serde_json::Value) -> Option<NodeKey> {
    cost_key(fee_field(fee_field(value, "identity", 1)?, "path", 2)?.as_str()?)
}
pub(super) fn ref_key(reference: &SemanticRef) -> Option<NodeKey> {
    if let cell_semantics::SemanticIdentity::DocumentPath { path, .. } = &reference.identity {
        cost_key(path.as_str())
    } else {
        None
    }
}
pub(super) fn cost(state: &Working, key: NodeKey) -> Option<(u64, usize, u64)> {
    let image = state.node_tables.get(&key.0)?.get(&key.1)?;
    let profile = state.base.create_profiles.get(
        state
            .base
            .registry
            .definition(image.node.template)
            .kind
            .as_str(),
    )?;
    Some((
        state.indexes().node_payload(key)?,
        image.node.pins.len(),
        profile
            .node_row
            .checked_add(profile.pin_row.checked_mul(image.node.pins.len() as u64)?)?
            .checked_add(state.indexes().node_payload(key)?.checked_mul(2)?)?,
    ))
}
// Explicit new costs; no exemplar or JSON scan before reservation.
#[cfg(test)]
pub(super) fn property_signature_upper(
    state: &Working,
    request: &SemanticActionRequest,
) -> Result<blueprint_definition::SignatureShape, ProjectCommandError> {
    let Some(key) = ref_key(&request.target) else {
        return Ok(Default::default());
    };
    let Some(image) = state.node_tables.get(&key.0).and_then(|m| m.get(&key.1)) else {
        return Ok(Default::default());
    };
    let SemanticValue::Text(property) =
        crate::project_adapter::argument(request, "blueprint.property_name")?
    else {
        return Err(invalid("property name must be text"));
    };
    let value = crate::project_adapter::argument(request, "blueprint.property_value")?;
    let projected =
        crate::author_signature::project_signature_property(&image.node, property, value)?;
    if matches!(
        projected,
        crate::author_signature::ProjectedSignatureProperty::BorrowedUnchanged(_)
    ) {
        return Ok(Default::default());
    }
    let cache = state
        .signature_metrics
        .as_ref()
        .ok_or_else(|| invalid("signature source cache missing"))?;
    if !cache.matches_base(&state.base) {
        return Err(invalid("signature cache source differs"));
    }
    cache
        .shape(
            key.0,
            projected.view(blueprint_definition::SignatureNodeView::from(
                image.node.as_ref(),
            )),
        )
        .map_err(|e| invalid(e.to_string()))
}
#[cfg(test)]
pub(super) fn raw_property_name(request: &serde_json::Value) -> Option<&str> {
    fee_field(
        fee_field(request, "arguments", 3)?.get("blueprint.property_name")?,
        "value",
        1,
    )?
    .as_str()
}
#[cfg(test)]
pub(super) fn property_signature_value(
    state: &Working,
    request: &serde_json::Value,
    image: &serde_json::Value,
) -> Result<blueprint_definition::SignatureShape, ProjectCommandError> {
    let Some(property) = raw_property_name(request) else {
        return Ok(Default::default());
    };
    let value = fee_field(request, "arguments", 3)
        .and_then(|a| a.get("blueprint.property_value"))
        .ok_or_else(|| invalid("property value missing"))?;
    let Some(before) = property_before_node_value(request, image) else {
        return Ok(Default::default());
    };
    let key = fee_field(request, "target", 1)
        .and_then(value_key)
        .ok_or_else(|| invalid("property target missing"))?;
    let cache = state
        .signature_metrics
        .as_ref()
        .ok_or_else(|| invalid("signature source cache missing"))?;
    if !cache.matches_base(&state.base) {
        return Err(invalid("signature cache source differs"));
    }
    crate::author_signature::with_wire_signature_projection(before, property, value, |node| {
        cache.shape(key.0, node).map_err(|e| invalid(e.to_string()))
    })
    .map(|shape| shape.unwrap_or_default())
}
#[cfg(test)]
pub(super) fn property_before_node_value<'a>(
    request: &serde_json::Value,
    image: &'a serde_json::Value,
) -> Option<&'a serde_json::Value> {
    let key = fee_field(request, "target", 1).and_then(value_key)?;
    property_scope_budget::graph_nodes(&image["before"]["data"])
        .iter()
        .find(|node| {
            fee_field(node, "id", 0)
                .and_then(serde_json::Value::as_str)
                .and_then(|id| fee_id(id, "bpnode:"))
                .map(NodeId::from_raw)
                == Some(key.1)
        })
}
#[cfg(test)]
pub(super) fn property_old_pins_value(
    request: &serde_json::Value,
    image: &serde_json::Value,
) -> usize {
    if let Some(node) = property_before_node_value(request, image) {
        return property_scope_budget::node_pins(node).len();
    }
    // Fee-only canonical UUID lookup failures include accepted simple/braced/URN
    // spellings. They reserve the largest possible frozen target, never zero.
    property_scope_budget::graph_nodes(&image["before"]["data"])
        .iter()
        .map(|node| property_scope_budget::node_pins(node).len())
        .max()
        .unwrap_or(0)
}
pub(in super::super) fn transition_upper(
    state: &Working,
    delta: &serde_json::Value,
    wire: u64,
    reverse: bool,
) -> Result<cell_project::ProjectDomainTransitionUpperBound, ProjectCommandError> {
    if let Some(records) = delta.get("definition_declarations") {
        let peak = state.program_input_event_upper(wire, Some(records))?;
        return Ok(cell_project::ProjectDomainTransitionUpperBound {
            peak,
            retained_resident_bytes: Some(peak.resident_bytes),
        });
    }
    if let Some(upper) = node_delete_budget::transition(state, delta, wire, reverse)? {
        return Ok(upper);
    }
    if delta.get("wire_patch").is_some() {
        return state
            .wire_transition_upper_value(delta, reverse, wire)
            .map(|upper| cell_project::ProjectDomainTransitionUpperBound {
                peak: upper.bound,
                retained_resident_bytes: Some(upper.retained_resident_bytes),
            });
    }
    if delta.get("wire_noop").is_some() {
        return Err(invalid("wire no-op proof cannot be replayed"));
    }
    if let Some(upper) = pin_shape_budget::transition(state, delta, wire, reverse)? {
        return Ok(upper);
    }
    if delta.get("property_topology").is_some() {
        return Err(invalid("PropertyTopology is not a current Program delta"));
    }
    let whole = delta.get("topology").is_some();
    // Core has prepaid the wire scan before this O(kDelta), borrowed visitor.
    // JSON Value clone and the parsed owned DTO can coexist; retain both bounds.
    let temporary = native(delta, true)?
        .checked_mul(2)
        .ok_or_else(|| invalid("delta native clone bound overflow"))?;
    let library_insert = delta
        .get("node_insert")
        .and_then(|v| v.get("request"))
        .and_then(|v| v.get("operation"))
        .and_then(serde_json::Value::as_str)
        == Some("blueprint.library_call_create");
    let library_replay = if library_insert {
        library_create_profile(state)?.map(|(_, cost)| cost)
    } else {
        None
    };
    let library_source = if library_insert {
        sum(&[
            state
                .signature_metrics
                .as_ref()
                .ok_or_else(|| invalid("replay creation source missing"))?
                .library_creation_source_native(),
            wire.checked_mul(8)
                .ok_or_else(|| invalid("replay request source overflow"))?,
        ])?
    } else {
        0
    };

    let mut retained = None;
    let allocation = if let Some(insert) = delta.get("node_insert") {
        let pins = insert
            .get("node")
            .and_then(|n| n.get("pins"))
            .and_then(serde_json::Value::as_array)
            .map_or(0, Vec::len);
        let profile = insert
            .get("request")
            .and_then(|v| v.get("arguments"))
            .and_then(|v| v.get("blueprint.node_kind"))
            .and_then(|v| v.get("value"))
            .and_then(serde_json::Value::as_str)
            .and_then(|kind| state.base.create_profiles.get(kind));
        let payload = profile.map_or(temporary, |p| p.node);
        let graph = delta
            .get("graph")
            .and_then(|g| g.get("identity"))
            .and_then(|g| g.get("path"))
            .and_then(serde_json::Value::as_str)
            .and_then(cost_graph)
            .ok_or_else(|| invalid("insert allocation graph Ref missing"))?;
        let node = insert
            .get("node")
            .and_then(|n| n.get("id"))
            .and_then(serde_json::Value::as_str)
            .and_then(|id| fee_id(id, "bpnode:"))
            .map(NodeId::from_raw);
        let paths = state
            .node_insert_paths_upper(
                graph,
                pins,
                insert.get("presentation").is_some_and(|p| !p.is_null()),
                node,
                reverse,
            )?
            .retained_shallow_bytes;
        let image_shell = caller_arc_shallow::<NodeImage>()?;
        let root_shell = caller_arc_shallow::<Working>()?;
        // Retiring the appended slot shares the original node Arc. Forward
        // also covers restoration of a retired slot, which installs a clone.
        let retained_image = if reverse {
            0
        } else {
            sum(&[
                image_shell,
                caller_arc_shallow::<crate::NodeData>()?,
                native(&insert["node"], true)?
                    .checked_mul(2)
                    .ok_or_else(|| invalid("insert retained node overflow"))?,
            ])?
        };
        retained = Some(sum(&[paths, retained_image, root_shell])?);
        sum(&[
            paths,
            image_shell,
            root_shell,
            payload
                .checked_mul(4)
                .ok_or_else(|| invalid("insert native payload bound overflow"))?,
        ])?
    } else if whole {
        sum(&[
            state
                .retained_native
                .checked_mul(4)
                .ok_or_else(|| invalid("topology native bound overflow"))?,
            state.encoded_upper_bound as u64 * 4,
        ])?
    } else if let Some(moves) = delta.get("moves").and_then(serde_json::Value::as_array) {
        let mut total = 0u64;
        for movement in moves {
            let pins = movement
                .get("target")
                .and_then(value_key)
                .and_then(|key| cost(state, key))
                .map_or(0, |(_, pins, _)| pins);
            total = sum(&[
                total,
                state.indexes().existing_field_paths_upper(0)?,
                (pins as u64)
                    .checked_mul(256)
                    .ok_or_else(|| invalid("move validation bound overflow"))?,
            ])?;
        }
        if delta.get("member").is_none() {
            retained = move_budget::transition_retained(state, delta, moves)?;
        }
        total
    } else {
        let key = delta.get("target").and_then(value_key);
        let current = key.and_then(|key| cost(state, key));
        let existing_pins = current.map_or(0, |(_, pins, _)| pins);
        let payload = current.map_or(0, |(payload, _, _)| payload);
        let edit = delta.get("edit");
        let changed_pins = edit
            .filter(|e| {
                e.get("field").and_then(serde_json::Value::as_str) == Some("LibraryErrorMode")
            })
            .map_or(0, |e| {
                ["before", "after"]
                    .into_iter()
                    .map(|side| {
                        e.get(side)
                            .and_then(|n| n.get("pins"))
                            .and_then(serde_json::Value::as_array)
                            .map_or(0, Vec::len)
                    })
                    .sum::<usize>()
            });
        let node_copy = if edit
            .and_then(|e| e.get("field"))
            .and_then(serde_json::Value::as_str)
            == Some("Presentation")
        {
            0
        } else {
            payload
                .checked_mul(2)
                .ok_or_else(|| invalid("field node copy bound overflow"))?
        };
        if let Some(key) = key.filter(|_| current.is_some())
            && delta.get("member").is_none()
            && let Some(edit) = edit
        {
            let field = edit.get("field").and_then(serde_json::Value::as_str);
            if matches!(
                field,
                Some("Title" | "Enabled" | "Property" | "Presentation")
            ) {
                let paths = state.common_field_paths_upper(key)?.retained_shallow_bytes;
                let extra_paths = match field {
                    Some("Property") => {
                        state
                            .indexes()
                            .payload_path_upper(key)?
                            .retained_shallow_bytes
                    }
                    Some("Presentation") => {
                        state
                            .indexes()
                            .presentation_path_upper(key.0)?
                            .retained_shallow_bytes
                    }
                    _ => 0,
                };
                let deep = match field {
                    Some("Title" | "Property") => {
                        native(&edit[if reverse { "before" } else { "after" }], true)?
                            .checked_mul(2)
                            .ok_or_else(|| invalid("field replacement retained bound overflow"))?
                    }
                    _ => 0,
                };
                retained = Some(sum(&[
                    paths,
                    extra_paths,
                    node_copy,
                    deep,
                    caller_arc_shallow::<NodeImage>()?,
                    if node_copy == 0 {
                        0
                    } else {
                        caller_arc_shallow::<crate::NodeData>()?
                    },
                    caller_arc_shallow::<Working>()?,
                ])?);
            }
        }
        sum(&[
            state.indexes().existing_field_paths_upper(changed_pins)?,
            node_copy,
            (existing_pins as u64)
                .checked_mul(256)
                .ok_or_else(|| invalid("field validation bound overflow"))?,
        ])?
    };
    // The parsed after-value can become a separate retained candidate. Its
    // charge cannot be borrowed from temporary stage or from prepare's budget.
    let candidate_payload = if delta.get("node_insert").is_some() {
        0
    } else if whole {
        temporary
            .checked_mul(2)
            .ok_or_else(|| invalid("full candidate retained payload bound overflow"))?
    } else {
        temporary / 2
    };
    let member_payload = if delta.get("member").is_some() {
        state
            .aux_native
            .checked_mul(2)
            .ok_or_else(|| invalid("member retained clone bound overflow"))?
    } else {
        0
    };
    let allocation = sum(&[allocation, candidate_payload, member_payload])?;
    // Remaining full-topology producers rebuild typed wire indexes. Reserve
    // their actual construction separately from the old whole-author DTO cost.
    let rebuilt = if whole {
        let mut edges = 0usize;
        let mut routes = 0usize;
        let mut points = 0usize;
        let mut names = 0usize;
        for side in ["before", "after"] {
            if let Some(data) = delta.get(side).and_then(|v| v.get("data")) {
                edges = edges
                    .checked_add(property_scope_budget::graph_connections(data).len())
                    .ok_or_else(|| invalid("topology edge count overflow"))?;
                if let Some(table) = fee_field(data, "presentation", 2)
                    .and_then(|p| fee_field(p, "routes", 4))
                    .and_then(serde_json::Value::as_object)
                {
                    routes = routes
                        .checked_add(table.len())
                        .ok_or_else(|| invalid("topology route count overflow"))?;
                    for route in table.values() {
                        points = points
                            .checked_add(
                                fee_field(route, "points", 2)
                                    .and_then(serde_json::Value::as_array)
                                    .map_or(0, Vec::len),
                            )
                            .ok_or_else(|| invalid("topology point count overflow"))?;
                        names = names
                            .checked_add(
                                fee_field(route, "name", 3)
                                    .and_then(serde_json::Value::as_str)
                                    .map_or(0, str::len),
                            )
                            .ok_or_else(|| invalid("topology route name overflow"))?;
                    }
                }
            }
        }
        state
            .wires
            .as_ref()
            .map(|w| w.reconstruction_upper(edges, routes, points, names))
            .transpose()?
    } else {
        None
    };
    let title = if whole {
        Some(profile_storage_upper(&state.base.registry)?)
    } else {
        None
    };
    let allocation = sum(&[
        allocation,
        rebuilt.as_ref().map_or(0, |u| u.resident_bytes),
        title.as_ref().map_or(0, |u| u.resident_bytes),
    ])?;
    let total = sum(&[
        library_replay.as_ref().map_or(0, |c| c.staged_bytes),
        library_source,
        title.as_ref().map_or(0, |u| u.staged_bytes),
        allocation,
        temporary,
        4096,
        rebuilt.as_ref().map_or(0, |u| u.staged_bytes),
    ])?;
    let cache_work = if whole {
        sum(&[
            record_metric_work(sum(&[state.retained_native, temporary])?)?,
            (state.encoded_upper_bound as u64)
                .checked_add(wire)
                .and_then(|n| n.checked_mul(14))
                .ok_or_else(|| invalid("topology count work overflow"))?,
            32 * DefinitionLimits::default().nodes as u64,
        ])?
    } else if delta.get("node_insert").is_some() {
        wire.checked_mul(6)
            .ok_or_else(|| invalid("insert count work overflow"))?
    } else if delta
        .get("edit")
        .and_then(|e| e.get("field"))
        .and_then(serde_json::Value::as_str)
        == Some("Presentation")
        || delta.get("moves").is_some()
    {
        0
    } else {
        let old = delta
            .get("target")
            .and_then(value_key)
            .and_then(|key| state.indexes().node_compact_bytes(key))
            .unwrap_or(0) as u64;
        sum(&[
            old,
            wire.checked_mul(6)
                .ok_or_else(|| invalid("field count work overflow"))?,
        ])?
    };
    let peak = cell_project::ProjectDomainTypedActionUpperBound {
        work_units: sum(&[
            library_replay.as_ref().map_or(0, |c| c.work_units),
            library_source
                .checked_mul(8)
                .ok_or_else(|| invalid("replay creation source work overflow"))?,
            title.as_ref().map_or(0, |u| u.work_units),
            cache_work,
            wire.checked_mul(16)
                .ok_or_else(|| invalid("transition work overflow"))?,
            total,
        ])?,
        staged_bytes: total,
        resident_bytes: allocation,
    };
    Ok(cell_project::ProjectDomainTransitionUpperBound {
        peak,
        retained_resident_bytes: retained.map(|bytes| bytes.min(peak.resident_bytes)),
    })
}
/// Compact row-family/record envelope from the exact prepared creation source.
/// Unavailable creations have no prospective record ownership.
pub(in super::super) fn witness_created_node_shape(
    state: &Working,
    request: &SemanticActionRequest,
) -> Result<BlueprintDefinitionWitnessShape, ProjectCommandError> {
    if request.operation.as_str() == "blueprint.library_call_create" {
        return Ok(library_create_profile(state)?.map_or_else(Default::default, |(p, _)| p.witness));
    }
    let template = request
        .arguments
        .iter()
        .find(|(k, _)| k.as_str() == "blueprint.node_kind")
        .and_then(|(_, v)| {
            if let SemanticValue::Text(name) = v {
                Some(name.as_str())
            } else {
                None
            }
        });
    Ok(template
        .and_then(|t| state.base.create_profiles.get(t))
        .map_or_else(Default::default, |p| p.witness))
}
pub(in super::super) fn prepare_upper(
    state: &Working,
    request: &SemanticActionRequest,
    wire: u64,
) -> Result<cell_project::ProjectDomainTypedActionUpperBound, ProjectCommandError> {
    if matches!(
        request.operation.as_str(),
        INPUT_EVENT_CREATE_ACTION
            | "blueprint.key_event_create"
            | "blueprint.key_event_set_input"
            | KEY_EVENT_SET_MODIFIERS_ACTION
    ) {
        return state.program_input_event_upper(wire, None);
    }
    if let Some(upper) = move_budget::prepare(state, request, wire)? {
        return Ok(upper);
    }
    if let Some(upper) = move_budget::prepare_resize(state, request, wire)? {
        return Ok(upper);
    }
    if let Some(upper) = node_delete_budget::prepare(state, request, wire)? {
        return Ok(upper);
    }
    // Wire preflight must precede generic typed serde: SemanticPath's
    // serde(into=String) allocates even in an otherwise count-only visitor.
    if let Some(upper) = state.wire_prepare_upper(request, wire)? {
        return Ok(upper.bound);
    }
    // Core prepays request scan work before this borrowed O(kRequest) traversal.
    if let Some(upper) = common_field_adapter::upper(state, request, wire)? {
        return Ok(upper);
    }
    if let Some(upper) = pin_shape_budget::prepare(state, request, wire)? {
        return Ok(upper);
    }
    let request_native = match common_field_cost::request_native(request)? {
        Some(bound) => bound,
        None => native(request, true)?,
    };
    let argument = |wanted: &str| {
        request
            .arguments
            .iter()
            .find(|(key, _)| key.as_str() == wanted)
            .map(|(_, v)| v)
    };
    let library = request.operation.as_str() == "blueprint.library_call_create";
    let actual_library_profile = if library {
        library_create_profile(state)?
    } else {
        None
    };
    let library_cost = actual_library_profile.as_ref().map(|(_, cost)| *cost);
    let allocation = if request.operation.as_str() == "blueprint.node_create" || library {
        let profile = if library {
            actual_library_profile.as_ref().map(|(profile, _)| profile)
        } else {
            argument("blueprint.node_kind").and_then(|v| {
                if let SemanticValue::Text(k) = v {
                    state.base.create_profiles.get(k)
                } else {
                    None
                }
            })
        };
        if let Some(p) = profile {
            sum(&[
                {
                    let graph =
                        if let cell_semantics::SemanticIdentity::DocumentPath { path, .. } =
                            &request.target.identity
                        {
                            cost_graph(path.as_str())
                        } else {
                            None
                        }
                        .ok_or_else(|| invalid("create allocation graph Ref missing"))?;
                    let layout = argument("blueprint.position_x").is_some()
                        || argument("blueprint.position_y").is_some();
                    state
                        .node_insert_paths_upper(graph, p.pins, layout, None, false)?
                        .staged_shallow_bytes
                },
                caller_arc_shallow::<NodeImage>()?,
                caller_arc_shallow::<Working>()?,
                p.node
                    .checked_mul(4)
                    .ok_or_else(|| invalid("prepare node allocation overflow"))?,
                p.family
                    .checked_mul(3)
                    .ok_or_else(|| invalid("prepare family allocation overflow"))?,
                p.wire
                    .checked_mul(16)
                    .ok_or_else(|| invalid("prepare delta allocation overflow"))?,
                request_native
                    .checked_mul(4)
                    .ok_or_else(|| invalid("prepare request clone bound overflow"))?,
            ])?
        } else {
            request_native
                .checked_mul(4)
                .ok_or_else(|| invalid("prepare request allocation overflow"))?
        }
    } else {
        sum(&[
            state
                .retained_native
                .checked_mul(4)
                .ok_or_else(|| invalid("prepare root bound overflow"))?,
            request_native
                .checked_mul(4)
                .ok_or_else(|| invalid("prepare request bound overflow"))?,
        ])?
    };
    // Core owns the exact single-asset ChangeSet shell layout. SemanticAction
    // bytes cannot bound outer command labels or private Vec/Arc/requirements.
    let can_rebuild = matches!(
        request.operation.as_str(),
        "blueprint.pin_connect"
            | "blueprint.pin_disconnect"
            | "blueprint.node_delete"
            | "blueprint.nodes_delete"
    );
    let rebuilt = if can_rebuild {
        state
            .wires
            .as_ref()
            .map(|w| {
                w.reconstruction_upper(
                    usize::from(request.operation.as_str() == "blueprint.pin_connect"),
                    0,
                    0,
                    0,
                )
            })
            .transpose()?
    } else {
        None
    };
    let cache_work = if can_rebuild {
        sum(&[
            record_metric_work(sum(&[
                state.retained_native,
                request_native
                    .checked_mul(4)
                    .ok_or_else(|| invalid("record candidate metric work overflow"))?,
            ])?)?,
            (state.encoded_upper_bound as u64)
                .checked_add(wire)
                .and_then(|n| n.checked_mul(14))
                .ok_or_else(|| invalid("rebuild cache work overflow"))?,
            32 * DefinitionLimits::default().nodes as u64,
        ])?
    } else {
        let one_pass = cache_refresh_work(state, request, wire)?;
        one_pass
            .checked_mul(2)
            .ok_or_else(|| invalid("field noop count work overflow"))?
    };
    let title = if can_rebuild {
        Some(profile_storage_upper(&state.base.registry)?)
    } else {
        None
    };
    let creation_source = if library {
        sum(&[
            state
                .signature_metrics
                .as_ref()
                .ok_or_else(|| invalid("creation source cache missing"))?
                .library_creation_source_native(),
            request_native
                .checked_mul(8)
                .ok_or_else(|| invalid("creation request native overflow"))?,
            wire.checked_mul(8)
                .ok_or_else(|| invalid("creation request wire overflow"))?,
        ])?
    } else {
        0
    };
    let domain_stage = sum(&[
        library_cost.as_ref().map_or(0, |c| c.staged_bytes),
        creation_source,
        title.as_ref().map_or(0, |u| 2 * u.staged_bytes),
        allocation,
        rebuilt.as_ref().map_or(0, |u| u.staged_bytes),
    ])?;
    let allocation = sum(&[
        allocation,
        rebuilt.as_ref().map_or(0, |u| u.resident_bytes),
        title.as_ref().map_or(0, |u| 2 * u.resident_bytes),
    ])?;
    let shell = cell_project::project_domain_delta_shell_upper_bound(
        "cell.blueprint",
        PROGRAM_SCHEMA,
        4096,
    )?;
    let stage = sum(&[domain_stage, shell])?;
    Ok(cell_project::ProjectDomainTypedActionUpperBound {
        work_units: sum(&[
            title.as_ref().map_or(0, |u| 2 * u.work_units),
            stage,
            library_cost.as_ref().map_or(0, |c| c.work_units),
            creation_source
                .checked_mul(8)
                .ok_or_else(|| invalid("creation request compare overflow"))?,
            cache_work,
            wire.checked_mul(16)
                .ok_or_else(|| invalid("prepare work overflow"))?,
        ])?,
        staged_bytes: stage,
        resident_bytes: sum(&[allocation, shell])?,
    })
}

pub(in super::super) fn variable_native(
    v: &VariableDeclaration,
) -> Result<u64, ProjectCommandError> {
    let spare = match &v.default {
        AuthorValue::String(s) | AuthorValue::Text(s) | AuthorValue::Name(s) => s.capacity() as u64,
        _ => 0,
    };
    sum(&[
        native(v, true)?,
        native(&v.name, false)?,
        v.name.capacity() as u64,
        spare,
    ])
}
pub(in super::super) fn interface_native(
    v: &InterfaceDeclaration,
) -> Result<u64, ProjectCommandError> {
    sum(&[
        native(v, true)?,
        native(&v.name, false)?,
        v.name.capacity() as u64,
    ])
}

/// Full metadata changes use the existing owner-resource transaction. The
/// original root counts, actual prepared row profiles and request wire bound
/// cover the whole candidate; no candidate or JSON is built during admission.
pub(crate) fn resource_create_upper(
    source: &dyn ProjectDomainWorkingState,
    request: &SemanticActionRequest,
    wire: u64,
) -> Result<Option<cell_project::ProjectDomainFullActionUpperBound>, ProjectCommandError> {
    if request.operation.as_str() != "blueprint.library_call_create" {
        return Ok(None);
    }
    let request = common_field_cost::request_native(request)?
        .ok_or_else(|| invalid("resource creation requires flat bounded request"))?;
    complete_upper(source, request, wire, false).map(Some)
}

/// Group presentation and extraction may change topology, declarations and multiple
/// graphs. Only quote the complete image after the incremental producer declined.
pub(crate) fn complete_graph_upper(
    source: &dyn ProjectDomainWorkingState,
    request: &SemanticActionRequest,
    wire: u64,
) -> Result<cell_project::ProjectDomainFullActionUpperBound, ProjectCommandError> {
    complete_upper(
        source,
        native(request, true)?,
        wire,
        request.operation.as_str() == "behavior.function_extract",
    )
}

fn complete_upper(
    source: &dyn ProjectDomainWorkingState,
    request: u64,
    wire: u64,
    extract: bool,
) -> Result<cell_project::ProjectDomainFullActionUpperBound, ProjectCommandError> {
    let state = source
        .as_any()
        .and_then(|v| v.downcast_ref::<Working>())
        .ok_or_else(|| invalid("complete Program owning root missing"))?;
    let mul = |a: u64, b: u64| {
        a.checked_mul(b)
            .ok_or_else(|| invalid("complete Program bound overflow"))
    };
    let output = sum(&[state.encoded_upper_bound as u64, mul(wire, 24)?, 4096])?;
    let (node_row, pin_row) = state
        .base
        .create_profiles
        .values()
        .fold((0u64, 0u64), |(n, p), row| {
            (n.max(row.node_row), p.max(row.pin_row))
        });
    let current_rows = sum(&[
        mul(node_row, state.indexes().live_count() as u64 + 1)?,
        mul(pin_row, state.indexes().live_pin_count() as u64)?,
        mul(state.encoded_upper_bound as u64, 16)?,
    ])?;
    // Each distinct boundary data source needs at least one crossing edge.
    // Reserve call/entry/return and their flow pins, then at most one parameter
    // node and two endpoints per crossing, including task extraction.
    let generated = if extract {
        let edges = state
            .wires
            .as_ref()
            .ok_or_else(|| invalid("extraction requires indexed connections"))?
            .edge_count() as u64;
        let nodes = sum(&[edges, 3])?;
        sum(&[mul(node_row, nodes)?, mul(pin_row, mul(nodes, 2)?)?])?
    } else {
        0
    };
    let output = sum(&[output, generated])?;
    // A new callable's text, Pin lists and metadata all occur in the full
    // request; its owning JSON layout is charged separately from wire text.
    let candidate_rows = sum(&[current_rows, generated, mul(request, 8)?, mul(wire, 32)?])?;
    let paired = sum(&[mul(candidate_rows, 2)?, mul(output, 8)?])?;
    // Full authoring decodes/clones the domain DTO, not the entire Working
    // owner with shared catalog, schema, signature/index and path caches.
    // Keep the cold DTO plus current node/aux/wire/presentation payload bounds;
    // unchanged old payload may be counted twice, never omitted. Core reserves
    // the new indexed owning root separately in its original open escrow.
    let author_dto = sum(&[
        state.base.author_document_native,
        state.indexes().payload_native(),
        state.aux_native,
        state.wires.as_ref().map_or(0, |w| w.retained_native()),
        map::<NodeId, NodePresentation>(state.indexes().live_count())?,
    ])?;
    let stage = sum(&[
        mul(author_dto, 4)?,
        mul(request, 16)?,
        mul(candidate_rows, 8)?,
        mul(output, 12)?,
    ])?;
    Ok(cell_project::ProjectDomainFullActionUpperBound {
        admission_work_units: sum(&[wire, request])?,
        admission_staged_bytes: sum(&[request, 4096])?,
        admission_resident_bytes: 4096,
        output_bytes: output,
        paired_diff_bytes: paired,
        work_units: sum(&[mul(stage, 4)?, mul(wire, 64)?])?,
        staged_bytes: stage,
        resident_bytes: stage,
    })
}

pub(crate) fn prepare_for_source(
    asset: AssetId,
    source: &dyn ProjectDomainWorkingState,
    request: &SemanticActionRequest,
    wire: u64,
) -> Result<Option<cell_project::ProjectDomainTypedActionUpperBound>, ProjectCommandError> {
    let Some(state) = source.as_any().and_then(|a| a.downcast_ref::<Working>()) else {
        return Ok(None);
    };
    if !matches!(state.base.document, Document::Program(_)) {
        return Ok(None);
    }
    if asset != state.base.asset {
        return Err(invalid("typed preparation owner differs"));
    }
    prepare_upper(state, request, wire).map(Some)
}


#[cfg(test)]
pub(in super::super) fn registry_native(
    registry: &BlueprintNodeRegistry,
) -> Result<u64, ProjectCommandError> {
    fn text(s: &str) -> Result<u64, ProjectCommandError> {
        (s.len() as u64)
            .checked_mul(2)
            .and_then(|n| n.checked_add(32))
            .ok_or_else(|| invalid("registry text bound overflow"))
    }
    fn vector<T>(len: usize) -> Result<u64, ProjectCommandError> {
        (len as u64)
            .checked_mul(std::mem::size_of::<T>() as u64)
            .and_then(|n| n.checked_mul(4))
            .and_then(|n| n.checked_add(512))
            .ok_or_else(|| invalid("registry vector bound overflow"))
    }
    let mut bytes = sum(&[
        std::mem::size_of::<BlueprintNodeRegistry>() as u64,
        vector::<BlueprintNodeDefinition>(registry.definitions().len())?,
    ])?;
    for definition in registry.definitions() {
        bytes = sum(&[
            bytes,
            text(definition.kind.as_str())?,
            text(&definition.label)?,
            text(&definition.description)?,
            vector::<String>(definition.aliases.len())?,
            vector::<BlueprintPortDefinition>(definition.ports.len())?,
        ])?;
        for alias in &definition.aliases {
            bytes = sum(&[bytes, text(alias)?])?;
        }
        for port in &definition.ports {
            bytes = sum(&[bytes, text(&port.key)?, text(&port.label)?])?;
        }
    }
    Ok(bytes)
}
pub(in super::super) fn profiles_native(
    profiles: &CreateProfiles,
) -> Result<u64, ProjectCommandError> {
    Ok(if profiles.0.is_some() {
        program_profiles_shallow()?
    } else {
        0
    })
}

/// Current Program-only producer boundary. This successful check borrows only
/// immutable root metadata and original request fields; no candidate, JSON,
/// snapshot, source lookup or external runtime state is produced or consulted.
pub(crate) fn validate_program_action_source(
    asset: AssetId,
    source: &dyn ProjectDomainWorkingState,
    revision: u64,
    request: &SemanticActionRequest,
) -> Result<(), ProjectCommandError> {
    let state = source
        .as_any()
        .and_then(|a| a.downcast_ref::<Working>())
        .ok_or_else(|| invalid("persistent Blueprint action requires its owning Program root"))?;
    if !matches!(state.base.document, Document::Program(_))
        || state.schema != PROGRAM_SCHEMA
        || source.schema() != PROGRAM_SCHEMA
    {
        return Err(invalid("persistent Blueprint Program schema differs"));
    }
    if asset != state.base.asset {
        return Err(invalid("persistent Blueprint action owner differs"));
    }
    if request.expected_revision != Some(revision) {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::RevisionConflict,
            "persistent Blueprint author revision differs",
        ));
    }
    if request.dry_run {
        return Err(invalid(
            "dry-run cannot enter the persistent Blueprint reducer",
        ));
    }
    if !matches!(
        request.operation.as_str(),
        "blueprint.organize"
            | "behavior.function_extract"
            | "blueprint.node_create"
            | INPUT_EVENT_CREATE_ACTION
            | "blueprint.key_event_create"
            | "blueprint.key_event_set_input"
            | KEY_EVENT_SET_MODIFIERS_ACTION
            | "blueprint.library_call_create"
            | "blueprint.node_move"
            | "blueprint.nodes_move"
            | "blueprint.node_delete"
            | "blueprint.nodes_delete"
            | "blueprint.pin_connect"
            | "blueprint.pin_disconnect"
            | "blueprint.property_set"
            | "blueprint.library_error_mode"
    ) {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "unsupported persistent Blueprint action",
        ));
    }
    Ok(())
}

