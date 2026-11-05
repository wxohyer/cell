//! Seeded G4 local-cost observations. Construction/history/Provider receipts are
//! deliberately separate: these tests measure only the current reducer window.
#![cfg(not(target_arch = "wasm32"))]
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainAdapter;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use wire_patch::tests::noalloc_wire_hooks::{measured, measured_peak_retained_bytes};

#[path = "../../tests/support/pin_shape_sdk.rs"]
mod sdk_source;

// Original Reference hot-domain caps, also used by the G2 seeded-cost tests.
// No case-specific performance or quota threshold is introduced here.
const WORK_CAP: u64 = 256 << 20;
const STAGE_CAP: u64 = 64 << 20;
const RESIDENT_CAP: u64 = 64 << 20;
// The codec observer is process-wide. Serialize these three entries as well as
// running their exact QA filters with --test-threads=1 and no other observers.
static SCALE_CAPTURE: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Clone, Copy)]
enum Kind {
    Builtin,
    RegisteredSdk,
}
impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::Builtin => "builtin",
            Self::RegisteredSdk => "registered_sdk",
        }
    }
}
#[derive(Clone, Copy)]
enum Closure {
    Ordinary,
    Auxiliary,
    Larger,
}
impl Closure {
    fn label(self) -> &'static str {
        match self {
            Self::Ordinary => "ordinary",
            Self::Auxiliary => "auxiliary",
            Self::Larger => "larger_closure",
        }
    }
    fn degree(self) -> usize {
        match self {
            Self::Ordinary => 0,
            Self::Auxiliary => 2,
            Self::Larger => 16,
        }
    }
}
fn number_output(node: &NodeData) -> BlueprintPinId {
    (0..node.pin_count())
        .find_map(|index| {
            let pin = node.pin(index)?;
            (pin.direction == PinDirection::Output && pin.data_type == PinType::Number)
                .then_some(node.pins[index])
        })
        .expect("the actual builtin/SDK signature must expose a Number output")
}
fn fixture(
    count: usize,
    kind: Kind,
    closure: Closure,
) -> (AssetId, Vec<u8>, GraphTarget, NodeId, serde_json::Value) {
    // The local closure is seeded before filler nodes; only untouched graph
    // size changes between 100, 600 and 700 within one kind/closure group.
    let seed = match kind {
        Kind::Builtin => 0x4754_1100,
        Kind::RegisteredSdk => 0x4754_2200,
    };
    let mut ids = SequenceIdGenerator::new(seed);
    let asset = ids.generate();
    let mut doc = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
    let graph = doc.main_graph;
    let definition = doc.attachment.inline_definition_mut().unwrap();
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph,
    };
    let deleted = match kind {
        Kind::Builtin => {
            let node = NodeData::new(ids.generate(), NodeTemplate::Float);
            let id = node.id;
            definition
                .graphs
                .iter_mut()
                .find(|g| g.id == graph)
                .unwrap()
                .data
                .push_node(node, [120., -0.]);
            id
        }
        Kind::RegisteredSdk => {
            let library = sdk_source::registered();
            let entry = crate::LibraryCatalogEntry {
                library: Arc::new(library.spec().clone()),
                reference: library.exact_ref("bounded").unwrap(),
                package_source: None,
            };
            crate::function_library::create_call(definition, graph, entry, [120., -0.]).unwrap()
        }
    };
    let data = &mut definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
    let source = number_output(data.nodes.iter().find(|n| n.id == deleted).unwrap());
    let mut peers = Vec::new();
    for index in 0..18 {
        let node = NodeData::new(ids.generate(), NodeTemplate::Add);
        peers.push(node.id);
        data.push_node(node, [360. + index as f32 * 80., 40.]);
    }
    for (index, id) in peers.iter().take(closure.degree()).enumerate() {
        let peer = data.nodes.iter().find(|n| n.id == *id).unwrap();
        let edge = ConnectionData {
            from_node: deleted,
            from_pin: source,
            to_node: *id,
            to_pin: peer.pins[0],
        };
        data.connections.push(edge.clone());
        let route = ids.generate();
        data.presentation.routes.insert(
            route,
            WireRoute {
                id: route,
                connection: edge,
                points: if matches!(closure, Closure::Larger) {
                    (0..32).map(|p| [p as f32, -0.]).collect()
                } else {
                    vec![[1., -0.], [20., 30.]]
                },
                name: Some(if matches!(closure, Closure::Larger) {
                    format!("large-route-{index}-{}", "字".repeat(32))
                } else {
                    "aux-route".into()
                }),
            },
        );
    }
    if !matches!(closure, Closure::Ordinary) {
        let comment = ids.generate();
        data.presentation.comments.insert(
            comment,
            CommentBox {
                id: comment,
                title: "local comment".into(),
                position: [-0., 20.],
                size: [400., 240.],
                color: [0., 0.2, 0.3, 1.],
                members: vec![deleted, peers[0]],
            },
        );
        let parent = ids.generate();
        let doomed = ids.generate();
        let child = ids.generate();
        let independent = ids.generate();
        for (id, members, parent) in [
            (parent, vec![deleted, peers[0], peers[1]], None),
            (doomed, vec![deleted], Some(parent)),
            (child, vec![peers[1]], Some(parent)),
            (independent, vec![peers[17]], None),
        ] {
            data.presentation.groups.insert(
                id,
                CollapsedGroup {
                    id,
                    title: "local group".into(),
                    members,
                    parent,
                    position: [0., 0.],
                    size: [240., 160.],
                },
            );
        }
        data.presentation.group_pins.insert(
            doomed,
            vec![blueprint_definition::GroupPin {
                node: deleted,
                pin: source,
            }],
        );
        // Legal unrelated empty row must be included by the actual delete closure.
        data.presentation.group_pins.insert(independent, Vec::new());
    }
    while data.nodes.len() < count {
        data.push_node(NodeData::new(ids.generate(), NodeTemplate::Float), [0., 0.]);
    }
    assert_eq!(data.nodes.len(), count);
    let pins = data.nodes.iter().map(|n| n.pins.len()).sum::<usize>();
    let details = serde_json::json!({"seed":seed,"node_count":data.nodes.len(),"pin_count":pins,
        "edge_count":data.connections.len(),"route_count":data.presentation.routes.len(),
        "group_count":data.presentation.groups.len(),"comment_count":data.presentation.comments.len(),
        "group_pin_rows":data.presentation.group_pins.len(),"selected_nodes":1,
        "formal_command_construction":null,"history_construction":null,
        "source_kind":kind.label(),"package_import":null});
    (
        asset,
        encode_program(&doc).unwrap(),
        target,
        deleted,
        details,
    )
}
fn request(asset: AssetId, target: GraphTarget, node: NodeId) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: node_semantic_ref(asset.into_raw(), target, node),
        operation: name("blueprint.node_delete"),
        arguments: BTreeMap::new(),
        expected_revision: Some(0),
        dry_run: false,
    }
}
fn upper_json(upper: cell_project::ProjectDomainTypedActionUpperBound) -> serde_json::Value {
    serde_json::json!({"work_units":upper.work_units,"staged_bytes":upper.staged_bytes,"resident_bytes":upper.resident_bytes})
}
fn check_components(
    components: &serde_json::Value,
    upper: cell_project::ProjectDomainTypedActionUpperBound,
    label: &str,
    failures: &mut Vec<String>,
) {
    let mut sum = 0u64;
    for key in [
        "layout_dto_stage",
        "codec_stage",
        "ordered_cow",
        "wire_cow",
        "auxiliary_cow",
        "identity_cow",
        "reference_count_cow",
        "outer_cow",
        "validation_stage",
        "consumer_stage",
        "scratch_stage",
    ] {
        sum = sum
            .checked_add(components[key].as_u64().expect("numeric component"))
            .expect("stage component sum");
    }
    if sum != upper.staged_bytes || components["total_stage"] != upper.staged_bytes {
        failures.push(format!(
            "{label}: stage components differ from formal upper"
        ));
    }
}
fn admitted(upper: cell_project::ProjectDomainTypedActionUpperBound) -> bool {
    upper.work_units <= WORK_CAP
        && upper.staged_bytes <= STAGE_CAP
        && upper.resident_bytes <= RESIDENT_CAP
}
fn measure_phase<T>(f: impl FnOnce() -> T) -> (T, serde_json::Value) {
    let capture = crate::BlueprintCodecWorkCapture::start();
    let definitions = crate::DefinitionWorkCapture::start();
    let started = Instant::now();
    // Preexisting roots stay borrowed and alive; only allocations born inside
    // this closure may be freed before the measurement closes.
    let (result, peak, total, retained) = measured_peak_retained_bytes(f);
    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.;
    capture.stop();
    definitions.stop();
    let codec = capture.snapshot();
    let definitions = definitions.snapshot();
    (
        result,
        serde_json::json!({"elapsed_ms":elapsed_ms,"allocated_total_bytes":total,
        "allocated_peak_bytes":peak,"allocated_retained_bytes":retained,
        "document_decodes":codec.document_decodes,"document_encodes":codec.document_encodes,
        "typed_decode_attempts":codec.typed_decode_attempts,"typed_encode_attempts":codec.typed_encode_attempts,
        "full_definition_clones":definitions.full_clone_calls,"full_definition_validations":definitions.full_validate_calls,
        "graph_projection_clones":codec.graph_projection_clones,"runtime_visits":null}),
    )
}
fn check_phase(
    phase: &serde_json::Value,
    upper: cell_project::ProjectDomainTypedActionUpperBound,
    label: &str,
    failures: &mut Vec<String>,
) {
    let number = |key: &str| phase[key].as_u64().expect("measured counter");
    if number("allocated_peak_bytes") > upper.staged_bytes {
        failures.push(format!("{label}: actual peak exceeds reserved stage"));
    }
    if number("allocated_retained_bytes") > upper.resident_bytes {
        failures.push(format!(
            "{label}: actual retained exceeds reserved resident"
        ));
    }
    for key in [
        "document_decodes",
        "document_encodes",
        "typed_decode_attempts",
        "typed_encode_attempts",
        "graph_projection_clones",
        "full_definition_clones",
        "full_definition_validations",
    ] {
        if number(key) != 0 {
            failures.push(format!("{label}: hot phase performed {key}"));
        }
    }
}
fn persist(path: &std::path::Path, count: usize, rows: &[serde_json::Value], failures: &[String]) {
    let matrix = serde_json::json!({"schema":"g4-seeded-local-delete-observation","seeded_node_count":count,
        "scope":"current-root reducer; seeded construction is outside the measured windows; no formal 700-node construction/Provider/new-PID claim",
        "profile":"test profile; exact build flags belong to QA command receipt",
        "original_caps":{"work_units":WORK_CAP,"staged_bytes":STAGE_CAP,"resident_bytes":RESIDENT_CAP},
        "runtime_visits":null,"persistent_added_bytes":null,"new_process_recovery":null,
        "gui":null,"web_backend":null,"rows":rows,"failures":failures});
    std::fs::write(path, serde_json::to_vec_pretty(&matrix).unwrap()).unwrap();
}
fn run_scale(count: usize) {
    let _capture_window = SCALE_CAPTURE
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let base = std::path::Path::new(
        "/Volumes/App/codex/cell-blueprint-storage-700-20261030/s1-g4-20261102/r5",
    );
    std::fs::create_dir_all(base).unwrap();
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let path = base.join(format!(
        "seeded-scale-{count}-{}-{stamp}.json",
        std::process::id()
    ));
    let mut rows = Vec::new();
    let mut failures = Vec::new();
    for kind in [Kind::Builtin, Kind::RegisteredSdk] {
        for closure in [Closure::Ordinary, Closure::Auxiliary, Closure::Larger] {
            let (asset, before, target, node, fixture) = fixture(count, kind, closure);
            let body = open_program(asset, &before).unwrap().unwrap();
            let adapter = BlueprintProjectAdapter::new();
            let req = request(asset, target, node);
            let request_wire = json_len(&req) as u64;
            let label = format!("{}-{}-{count}", kind.label(), closure.label());
            let mut row = serde_json::json!({"case":label,"fixture":fixture,"canonical_bytes":before.len(),
                "canonical_digest":db::BlobId::for_bytes(&before),"status":"started",
                "prepare":null,"forward":null,"reverse":null,"runtime_visits":null,
                "delta_bytes":null,"paired_diff_bytes":null,"actual_closure_shape":null});
            let (prepare_upper, allocations) = measured(|| {
                adapter.typed_action_upper_bound(asset, body.as_ref(), 0, &req, request_wire)
            });
            row["prepare_upper_allocations"] = serde_json::json!(allocations);
            if allocations != 0 {
                failures.push(format!("{label}: prepare upper allocated before admission"));
            }
            let upper = match prepare_upper {
                Ok(Some(upper)) => upper,
                error => {
                    row["status"] = serde_json::json!("prepare_upper_failed");
                    row["error"] = serde_json::json!(format!("{error:?}"));
                    failures.push(format!("{label}: no successful prepare upper"));
                    rows.push(row);
                    persist(&path, count, &rows, &failures);
                    continue;
                }
            };
            row["prepare_reserved"] = upper_json(upper);
            row["prepare_components"] = node_budget::delete_components_for_test();
            check_components(
                &row["prepare_components"],
                upper,
                &format!("{label}/prepare"),
                &mut failures,
            );
            if !admitted(upper) {
                row["status"] = serde_json::json!("rejected_by_original_prepare_caps");
                failures.push(format!("{label}: prepare exceeds original hot caps"));
                assert_eq!(
                    body.encode(),
                    before,
                    "rejected upper cannot mutate the source"
                );
                rows.push(row);
                persist(&path, count, &rows, &failures);
                continue;
            }
            let (prepared, phase) = measure_phase(|| body.prepare_action(asset, 0, &req));
            check_phase(&phase, upper, &format!("{label}/prepare"), &mut failures);
            row["prepare"] = phase;
            let prepared = match prepared {
                Ok(Some(value)) => value,
                error => {
                    row["status"] = serde_json::json!("direct_prepare_failed");
                    row["error"] = serde_json::json!(match error {
                        Err(error) => format!("{error:?}"),
                        Ok(None) => "Ok(None)".to_owned(),
                        Ok(Some(_)) => unreachable!("successful prepare handled above"),
                    });
                    failures.push(format!("{label}: direct prepare failed"));
                    rows.push(row);
                    persist(&path, count, &rows, &failures);
                    continue;
                }
            };
            let p = prepared
                .delta
                .get("node_delete")
                .expect("actual LocalNodeDelete1");
            row["delta_bytes"] = serde_json::json!(json_len(&prepared.delta));
            row["paired_diff_bytes"] =
                serde_json::json!(json_len(&prepared.diff) + json_len(&prepared.reverse_diff));
            let list =
                |object: &serde_json::Value, key: &str| object[key].as_array().unwrap().len();
            row["actual_closure_shape"] = serde_json::json!({"node_runs":list(p,"node_runs"),
                "nodes":p["node_runs"].as_array().unwrap().iter().map(|r|list(r,"nodes")).sum::<usize>(),
                "wire_runs":list(&p["wires"],"runs"),"edges":p["wires"]["runs"].as_array().unwrap().iter().map(|r|list(r,"edges")).sum::<usize>(),
                "routes":list(&p["wires"],"routes"),"comments":list(p,"comments"),"groups":list(p,"groups"),
                "group_pin_rows":list(p,"group_pins"),"events":list(p,"events"),"handler_runs":list(p,"handler_runs")});
            let wire = json_len(&prepared.delta) as u64;
            let (forward_upper, allocations) =
                measured(|| body.transition_budget_upper_bound(&prepared.delta, false, wire));
            row["forward_upper_allocations"] = serde_json::json!(allocations);
            if allocations != 0 {
                failures.push(format!("{label}: forward upper allocated before admission"));
            }
            let forward_budget = match forward_upper {
                Ok(Some(value)) => value,
                error => {
                    row["status"] = serde_json::json!("forward_upper_failed");
                    row["error"] = serde_json::json!(format!("{error:?}"));
                    failures.push(format!("{label}: forward upper failed"));
                    rows.push(row);
                    persist(&path, count, &rows, &failures);
                    continue;
                }
            };
            let forward_upper = forward_budget.peak;
            let forward_retained = forward_budget.retained_resident_bytes.unwrap();
            row["forward_reserved"] = upper_json(forward_upper);
            row["forward_retained_upper"] = serde_json::json!(forward_retained);
            row["forward_components"] = node_budget::delete_components_for_test();
            check_components(
                &row["forward_components"],
                forward_upper,
                &format!("{label}/forward"),
                &mut failures,
            );
            for key in ["nodes", "pins", "edges", "routes", "auxiliary_rows"] {
                if row["prepare_components"][key] != row["forward_components"][key] {
                    failures.push(format!(
                        "{label}: source/raw mutation count differs for {key}"
                    ));
                }
            }
            if !admitted(forward_upper) {
                row["status"] = serde_json::json!("rejected_by_original_forward_caps");
                failures.push(format!("{label}: forward exceeds original hot caps"));
                assert_eq!(body.encode(), before);
                rows.push(row);
                persist(&path, count, &rows, &failures);
                continue;
            }
            let (after, phase) = measure_phase(|| body.transition(&prepared.delta, false));
            check_phase(
                &phase,
                forward_upper,
                &format!("{label}/forward"),
                &mut failures,
            );
            if phase["allocated_retained_bytes"].as_u64().unwrap() > forward_retained
                || forward_retained > forward_upper.resident_bytes
            {
                failures.push(format!("{label}: forward retained bound differs"));
            }
            if phase["allocated_total_bytes"].as_u64().unwrap() > forward_upper.staged_bytes {
                failures.push(format!(
                    "{label}: forward cumulative allocation exceeds reserved stage"
                ));
            }
            row["forward"] = phase;
            let after = match after {
                Ok(value) => value,
                Err(error) => {
                    row["status"] = serde_json::json!("forward_failed");
                    row["error"] = serde_json::json!(format!("{error:?}"));
                    failures.push(format!("{label}: forward failed"));
                    rows.push(row);
                    persist(&path, count, &rows, &failures);
                    continue;
                }
            };
            row["after_logical_retained_root_upper"] =
                serde_json::json!(after.retained_root_upper_bound());
            let (reverse_upper, allocations) =
                measured(|| after.transition_budget_upper_bound(&prepared.delta, true, wire));
            row["reverse_upper_allocations"] = serde_json::json!(allocations);
            if allocations != 0 {
                failures.push(format!("{label}: reverse upper allocated before admission"));
            }
            let reverse_budget = match reverse_upper {
                Ok(Some(value)) => value,
                error => {
                    row["status"] = serde_json::json!("reverse_upper_failed");
                    row["error"] = serde_json::json!(format!("{error:?}"));
                    failures.push(format!("{label}: reverse upper failed"));
                    rows.push(row);
                    persist(&path, count, &rows, &failures);
                    continue;
                }
            };
            let reverse_upper = reverse_budget.peak;
            let reverse_retained = reverse_budget.retained_resident_bytes.unwrap();
            row["reverse_reserved"] = upper_json(reverse_upper);
            row["reverse_retained_upper"] = serde_json::json!(reverse_retained);
            row["reverse_components"] = node_budget::delete_components_for_test();
            check_components(
                &row["reverse_components"],
                reverse_upper,
                &format!("{label}/reverse"),
                &mut failures,
            );
            for key in ["nodes", "pins", "edges", "routes", "auxiliary_rows"] {
                if row["forward_components"][key] != row["reverse_components"][key] {
                    failures.push(format!(
                        "{label}: forward/inverse mutation count differs for {key}"
                    ));
                }
            }
            if !admitted(reverse_upper) {
                row["status"] = serde_json::json!("rejected_by_original_reverse_caps");
                failures.push(format!("{label}: reverse exceeds original hot caps"));
                rows.push(row);
                persist(&path, count, &rows, &failures);
                continue;
            }
            let (restored, phase) = measure_phase(|| after.transition(&prepared.delta, true));
            if phase["allocated_retained_bytes"].as_u64().unwrap() > reverse_retained
                || reverse_retained > reverse_upper.resident_bytes
            {
                failures.push(format!("{label}: reverse retained bound differs"));
            }
            if phase["allocated_total_bytes"].as_u64().unwrap() > reverse_upper.staged_bytes {
                failures.push(format!(
                    "{label}: reverse cumulative allocation exceeds reserved stage"
                ));
            }
            check_phase(
                &phase,
                reverse_upper,
                &format!("{label}/reverse"),
                &mut failures,
            );
            row["reverse"] = phase;
            let restored = match restored {
                Ok(value) => value,
                Err(error) => {
                    row["status"] = serde_json::json!("reverse_failed");
                    row["error"] = serde_json::json!(format!("{error:?}"));
                    failures.push(format!("{label}: reverse failed"));
                    rows.push(row);
                    persist(&path, count, &rows, &failures);
                    continue;
                }
            };
            // Independent full-domain work stays outside measured local windows.
            let oracle =
                crate::program_adapter::apply(asset, &before, 0, &req, &Default::default())
                    .unwrap();
            assert_eq!(
                after.encode(),
                oracle.bytes,
                "seeded deletion must equal the original pure rule"
            );
            assert_eq!(
                restored.encode(),
                before,
                "inverse must restore actual IDs/order/aux/imports"
            );
            assert_eq!(
                body.encode(),
                before,
                "the leased source root remains unchanged"
            );
            row["status"] = serde_json::json!("completed");
            rows.push(row);
            persist(&path, count, &rows, &failures);
        }
    }
    println!(
        "G4_SEEDED_SCALE_MATRIX nodes={count} path={} rows={} failures={}",
        path.display(),
        rows.len(),
        failures.len()
    );
    assert!(
        failures.is_empty(),
        "G4 seeded observations retain failures: {failures:?}; matrix={}",
        path.display()
    );
}

#[test]
fn local_node_delete_seeded_scale_100() {
    run_scale(100);
}
#[test]
fn local_node_delete_seeded_scale_700() {
    run_scale(700);
}
#[test]
fn local_node_delete_seeded_scale_600() {
    run_scale(600);
}
