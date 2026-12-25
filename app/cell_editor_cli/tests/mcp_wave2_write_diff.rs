#![cfg(feature = "mcp")]

//! Wave 2 acceptance test suite (Pain Point 1 + Longitudinal Diff: A1–A10).

use cell_editor_cli::args::ProjectSource;
use cell_editor_cli::mcp::LocalProjectMcpBackend;
use cell_editor_protocol::mcp::{
    MCP_META_CLIENT_CAPABILITIES, MCP_META_PROTOCOL_VERSION, MCP_PROTOCOL_VERSION, McpBackend,
    handle_message,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::PathBuf;

fn unique_temp_project(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("cell-mcp-w2-{tag}-{}.cell", uuid::Uuid::new_v4()))
}

fn call_raw(backend: &mut dyn McpBackend, name: &str, arguments: Value) -> Value {
    handle_message(
        backend,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": name,
                "arguments": arguments,
                "_meta": {
                    MCP_META_PROTOCOL_VERSION: MCP_PROTOCOL_VERSION,
                    MCP_META_CLIENT_CAPABILITIES: {}
                }
            }
        }),
    )
    .expect("reply")
}

fn call_ok(backend: &mut dyn McpBackend, name: &str, arguments: Value) -> Value {
    let reply = call_raw(backend, name, arguments);
    assert!(reply.get("error").is_none(), "{name}: {reply}");
    assert_eq!(reply["result"]["isError"], false, "{name}: {reply}");
    if let Some(sc) = reply["result"].get("structuredContent") {
        sc.clone()
    } else {
        serde_json::from_str(reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    }
}

fn call_err_code(backend: &mut dyn McpBackend, name: &str, arguments: Value) -> String {
    let reply = call_raw(backend, name, arguments);
    assert_eq!(reply["result"]["isError"], true, "{name}: {reply}");
    let body: Value =
        serde_json::from_str(reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    body["code"].as_str().unwrap().to_owned()
}

#[test]
fn wave2_a1_a2_batch_50_blueprint_nodes_zero_query_wiring_and_pins() {
    let project_path = unique_temp_project("a1-a2");
    let mut rw = LocalProjectMcpBackend::new(project_path.clone(), ProjectSource::Author, true);

    let created = call_ok(&mut rw, "project.create", json!({ "name": "Batch50" }));
    let project_id = created["project"].as_str().unwrap().to_owned();
    let rev = created["project_revision"].as_u64().unwrap();

    let bp_res = call_ok(
        &mut rw,
        "command.batch",
        json!({
            "expected_revision": rev,
            "steps": [{
                "id": "bp",
                "command": {
                    "command": "create_asset",
                    "parent": {"entry": "project", "id": project_id},
                    "name": "Graph50",
                    "kind": "blueprint"
                }
            }]
        }),
    );
    let mut rev = bp_res["project_revision"].as_u64().unwrap();
    let bp_asset = bp_res["outputs"]["bp"]["created_asset"]
        .as_str()
        .unwrap()
        .to_owned();

    // One initial query to obtain the graph ref (before batch creation).
    let q = call_ok(
        &mut rw,
        "agent.query",
        json!({
            "asset": bp_asset,
            "query": {"scope": null, "kinds": [], "include_descendants": true, "cursor": null, "limit": 64}
        }),
    );
    let graph_ref = q["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["reference"]["kind"] == "blueprint.graph")
        .unwrap()["reference"]
        .clone();

    // A1 + A2: Create 50 blueprint Add nodes in ONE command.batch call.
    let mut steps = Vec::new();
    for i in 0..50 {
        steps.push(json!({
            "id": format!("add_{i}"),
            "command": {
                "command": "apply_semantic_action",
                "asset": bp_asset,
                "request": {
                    "target": graph_ref,
                    "operation": "blueprint.node_create",
                    "arguments": {
                        "blueprint.node_kind": {"kind": "text", "value": "blueprint.math.add"},
                        "blueprint.position_x": {"kind": "number", "value": (i as f64) * 20.0},
                        "blueprint.position_y": {"kind": "number", "value": 0.0}
                    }
                }
            }
        }));
    }
    let batch_res = call_ok(
        &mut rw,
        "command.batch",
        json!({
            "expected_revision": rev,
            "steps": steps
        }),
    );
    rev = batch_res["project_revision"].as_u64().unwrap();

    // Verify A2: top-level `created` contains all 50 blueprint.node entries in step_index order
    // with complete pins (a, b inputs + result output, canonical wire type "number").
    let created_nodes: Vec<&Value> = batch_res["created"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["kind"] == "blueprint.node")
        .collect();
    assert_eq!(created_nodes.len(), 50);
    for (idx, node) in created_nodes.iter().enumerate() {
        assert_eq!(node["step_index"].as_u64(), Some(idx as u64));
        let pins = node["pins"].as_array().expect("pins present on created node");
        assert!(pins.len() >= 3, "Add node must have >=3 pins: {pins:?}");
        assert!(pins.iter().any(|p| p["direction"] == "output" && p["type"] == "number"));
        assert!(pins.iter().any(|p| p["direction"] == "input" && p["type"] == "number"));
    }

    // A1: Wire created node[i].output -> created node[i+1].input[0] with ZERO queries!
    let mut wire_steps = Vec::new();
    for i in 0..49 {
        let out_pin = created_nodes[i]["pins"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["direction"] == "output")
            .unwrap()["ref"]
            .clone();
        let in_pin = created_nodes[i + 1]["pins"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["direction"] == "input")
            .unwrap()["ref"]
            .clone();
        wire_steps.push(json!({
            "id": format!("wire_{i}"),
            "command": {
                "command": "apply_semantic_action",
                "asset": bp_asset,
                "request": {
                    "target": out_pin,
                    "operation": "blueprint.pin_connect",
                    "arguments": {
                        "blueprint.target_pin": {"kind": "reference", "value": in_pin}
                    }
                }
            }
        }));
    }
    let wired = call_ok(
        &mut rw,
        "command.batch",
        json!({
            "expected_revision": rev,
            "steps": wire_steps
        }),
    );
    assert_eq!(wired["completed_steps"], 49);

    let _ = std::fs::remove_dir_all(&project_path);
}

#[test]
fn wave2_a3_a4_a5_a6_a7_a8_a9_apply_tree_ignored_idempotency_and_diff() {
    let project_path = unique_temp_project("a3-a9");
    let mut rw = LocalProjectMcpBackend::new(project_path.clone(), ProjectSource::Author, true);

    let created = call_ok(&mut rw, "project.create", json!({ "name": "Wave2UI" }));
    let project_id = created["project"].as_str().unwrap().to_owned();
    let rev = created["project_revision"].as_u64().unwrap();

    let asset_res = call_ok(
        &mut rw,
        "command.batch",
        json!({
            "expected_revision": rev,
            "steps": [{
                "id": "ui",
                "command": {
                    "command": "create_asset",
                    "parent": {"entry": "project", "id": project_id},
                    "name": "MainUI",
                    "kind": {"custom": "ui"}
                }
            }]
        }),
    );
    let mut rev = asset_res["project_revision"].as_u64().unwrap();
    let ui_asset = asset_res["outputs"]["ui"]["created_asset"]
        .as_str()
        .unwrap()
        .to_owned();

    // A3 + A5: Build 22-node UI tree with client temp IDs & idempotency_key.
    let mut children = Vec::new();
    for i in 0..20 {
        children.push(json!({
            "id": format!("lbl_{i}"),
            "widget": "Label",
            "text": format!("Row {i}")
        }));
    }
    children.push(json!({
        "id": "slider_main",
        "widget": "Slider",
        "properties": {
            "attribute.min": 0,
            "attribute.max": 10,
            "attribute.value": 25,
            "style.nonexistent_foo": "bar"
        }
    }));
    let tree_args = json!({
        "asset": ui_asset,
        "expected_revision": rev,
        "idempotency_key": "tree-init-v1",
        "return_projection": "bounds",
        "tree": {
            "id": "root_col",
            "widget": "VBox",
            "children": children
        }
    });
    let tree1 = call_ok(&mut rw, "ui.apply_tree", tree_args.clone());
    assert_eq!(tree1["created_widgets"], 22);
    assert!(tree1["root_ref"].is_object());
    let id_map = tree1["id_map"].as_object().unwrap();
    assert_eq!(id_map.len(), 22);
    for i in 0..20 {
        assert!(id_map.contains_key(&format!("lbl_{i}")));
    }
    assert!(id_map.contains_key("slider_main"));
    assert!(tree1["created"].as_array().unwrap()[0]["bounds"].is_object());

    // A4: Verify both unknown field and clamped value appear in `ignored` without silently dropping!
    let ignored = tree1["ignored"].as_array().unwrap();
    assert!(
        ignored
            .iter()
            .any(|e| e["field"] == "style.nonexistent_foo" && e["reason"] == "unknown_field"),
        "missing unknown_field in ignored: {ignored:?}"
    );
    assert!(
        ignored
            .iter()
            .any(|e| e["field"] == "attribute.value" && e["reason"] == "clamped_to_range"),
        "missing clamped_to_range in ignored: {ignored:?}"
    );

    // A5: Replay same idempotency_key -> identical created refs, zero new widgets!
    let tree2 = call_ok(&mut rw, "ui.apply_tree", tree_args);
    assert_eq!(tree2["idempotent_replay"], true);
    assert_eq!(tree2["id_map"], tree1["id_map"]);
    assert_eq!(tree2["project_revision"], tree1["project_revision"]);

    // Verify idempotency conflict when reusing key with different payload.
    let conflict_code = call_err_code(
        &mut rw,
        "ui.apply_tree",
        json!({
            "asset": ui_asset,
            "expected_revision": rev,
            "idempotency_key": "tree-init-v1",
            "tree": { "id": "other", "widget": "VBox" }
        }),
    );
    assert_eq!(conflict_code, "idempotency_conflict");

    rev = tree1["project_revision"].as_u64().unwrap();
    let doc_rev_before = tree1["document_revision_after"].as_u64().unwrap();
    let lbl0_ref = tree1["id_map"]["lbl_0"]["ref"].clone();
    let lbl1_ref = tree1["id_map"]["lbl_1"]["ref"].clone();

    // A6 + A7 + A9: Edit 1 field on lbl_0 and delete lbl_1 in one batch -> verify A vs B equivalence + tombstone!
    let edit_batch = call_ok(
        &mut rw,
        "command.batch",
        json!({
            "expected_revision": rev,
            "steps": [
                {
                    "id": "edit_lbl0",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": lbl0_ref,
                            "operation": "ui.property_set",
                            "arguments": {
                                "ui.property_name": {"kind": "text", "value": "text"},
                                "ui.property_value": {"kind": "text", "value": "Updated Row 0"}
                            }
                        }
                    }
                },
                {
                    "id": "del_lbl1",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": lbl1_ref,
                            "operation": "ui.widget_delete",
                            "arguments": {}
                        }
                    }
                }
            ]
        }),
    );

    // Scheme B: Pull incremental diff since `doc_rev_before`.
    let diff_res = call_ok(
        &mut rw,
        "document.diff",
        json!({
            "asset": ui_asset,
            "since_revision": doc_rev_before
        }),
    );
    let diff_changes = diff_res["changes"].as_array().unwrap();
    // A9: Deleted node MUST appear explicitly as a tombstone.
    assert!(
        diff_changes
            .iter()
            .any(|c| c["ref"] == lbl1_ref && c["op"] == "deleted"),
        "deleted tombstone missing in diff: {diff_changes:?}"
    );
    assert!(
        diff_changes
            .iter()
            .any(|c| c["ref"] == lbl0_ref && c["op"] == "modified"),
        "modified lbl_0 missing in diff: {diff_changes:?}"
    );

    // A6: Compare Scheme A affected refs vs Scheme B diff refs (exact semantic equivalence).
    let a_refs: BTreeSet<String> = edit_batch["affected"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["id"].as_str().map(str::to_owned))
        .collect();
    let b_refs: BTreeSet<String> = diff_changes
        .iter()
        .filter_map(|c| c["id"].as_str().map(str::to_owned))
        .collect();
    assert_eq!(a_refs, b_refs, "Scheme A and Scheme B ref sets diverged");

    // A7: Diff byte size must be tiny compared to full document query.
    let full_q = call_ok(
        &mut rw,
        "document.query",
        json!({
            "query": {
                "schema_version": 1,
                "asset": ui_asset,
                "query": {
                    "scope": null,
                    "kinds": [],
                    "include_descendants": true,
                    "cursor": null,
                    "limit": 256
                }
            }
        }),
    );
    let full_bytes = serde_json::to_vec(&full_q).unwrap().len();
    let diff_bytes = serde_json::to_vec(&diff_res).unwrap().len();
    assert!(
        diff_bytes * 20 <= full_bytes,
        "diff bytes ({diff_bytes}) should be <= 5% of full query bytes ({full_bytes})"
    );

    // A8: Out-of-window / future since_revision returns explicit `revision_too_old` (never fake diff).
    let too_old = call_err_code(
        &mut rw,
        "document.diff",
        json!({
            "asset": ui_asset,
            "since_revision": 999_999
        }),
    );
    assert_eq!(too_old, "revision_too_old");

    let _ = std::fs::remove_dir_all(&project_path);
}
