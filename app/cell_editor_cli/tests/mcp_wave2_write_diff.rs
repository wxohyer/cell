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

    // Cross-session reconnect: drop `rw`, open a brand-new `LocalProjectMcpBackend`,
    // and verify `document.diff(since_revision)` still serves the retained incremental window!
    let doc_rev_before = diff_res["base_revision"].as_u64().unwrap();
    drop(rw);
    let mut reconnected =
        LocalProjectMcpBackend::new(project_path.clone(), ProjectSource::Author, false);
    let cross_diff = call_ok(
        &mut reconnected,
        "document.diff",
        json!({
            "asset": ui_asset,
            "since_revision": doc_rev_before
        }),
    );
    assert_eq!(cross_diff["base_revision"].as_u64(), Some(doc_rev_before));
    assert!(
        cross_diff["total_changes"].as_u64().unwrap_or(0) > 0,
        "expected cross-session document.diff to retain incremental changes after reconnect: {cross_diff}"
    );
    drop(reconnected);

    let _ = std::fs::remove_dir_all(&project_path);
}

#[test]
fn wave_a_property_bindings_embedded_blueprint_diff_and_handler_fault_diagnostics() {
    let project_path = unique_temp_project("wave-a-p0");
    let mut rw = LocalProjectMcpBackend::new(project_path.clone(), ProjectSource::Author, true);

    let created = call_ok(&mut rw, "project.create", json!({ "name": "WaveAP0" }));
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
    let rev = asset_res["project_revision"].as_u64().unwrap();
    let ui_asset = asset_res["outputs"]["ui"]["created_asset"]
        .as_str()
        .unwrap()
        .to_owned();

    // 1. Build initial UI tree with a Slider, a bound value Label, a bound class Badge, and a FaultButton.
    let tree1 = call_ok(
        &mut rw,
        "ui.apply_tree",
        json!({
            "asset": ui_asset,
            "expected_revision": rev,
            "stylesheet": ".badge { color: #94a3b8; } .badge.active { color: #22c55e; }",
            "tree": {
                "id": "root_col",
                "widget": "VBox",
                "children": [
                    {
                        "id": "slider_a",
                        "widget": "Slider",
                        "name": "slider_a",
                        "properties": {"attribute.min": 0, "attribute.max": 10, "attribute.value": 2}
                    },
                    {
                        "id": "lbl_a",
                        "widget": "Label",
                        "name": "lbl_a",
                        "text": "0.00"
                    },
                    {
                        "id": "badge",
                        "widget": "Label",
                        "name": "badge",
                        "text": "Status",
                        "properties": {"attribute.class": "badge"}
                    },
                    {
                        "id": "fault_btn",
                        "widget": "Button",
                        "name": "fault_btn",
                        "text": "Fault"
                    }
                ]
            }
        }),
    );
    let rev = tree1["project_revision"].as_u64().unwrap();
    let doc_rev_before_bp = tree1["document_revision_after"].as_u64().unwrap();
    let slider_ref = tree1["id_map"]["slider_a"]["ref"].clone();
    let lbl_ref = tree1["id_map"]["lbl_a"]["ref"].clone();
    let badge_ref = tree1["id_map"]["badge"]["ref"].clone();
    let fault_btn_ref = tree1["id_map"]["fault_btn"]["ref"].clone();
    let doc_uuid = ui_asset.strip_prefix("asset:").unwrap_or(&ui_asset);
    let owner_ref = json!({
        "kind": "behavior.owner",
        "identity": {
            "identity": "document_path",
            "document": doc_uuid,
            "path": "behavior"
        }
    });

    // 2. Ensure inline behavior, create `var_a` + `var_cls`, wire `slider_a` `ui.value_changed` -> `SetVariable(var_a)`
    //    AND attach a `UiPropertyBinding` via `command.batch` (`ui.property_binding_set` with plain JSON)!
    let bp_setup = call_ok(
        &mut rw,
        "command.batch",
        json!({
            "expected_revision": rev,
            "steps": [
                {
                    "id": "handler_a",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": owner_ref,
                            "operation": "behavior.event_handler_ensure",
                            "arguments": {
                                "behavior.target": {"kind": "reference", "value": slider_ref},
                                "behavior.host_event": {"kind": "text", "value": "ui.value_changed"}
                            }
                        }
                    }
                }
            ]
        }),
    );
    let rev = bp_setup["project_revision"].as_u64().unwrap();
    let handler_created = bp_setup["steps"][0]["created"].as_array().unwrap();
    let bh_query = call_ok(
        &mut rw,
        "agent.query",
        json!({
            "asset": ui_asset,
            "query": {"scope": null, "kinds": [], "include_descendants": true, "cursor": null, "limit": 256},
            "projection": {"properties": null, "max_bytes": 524288}
        }),
    );
    let bh_nodes = bh_query["nodes"].as_array().unwrap();
    let def_ref = bh_nodes
        .iter()
        .find(|n| n["reference"]["kind"] == "blueprint.definition")
        .expect("blueprint.definition")["reference"]
        .clone();
    let graph_ref = handler_created
        .iter()
        .find(|c| c["kind"] == "blueprint.graph")
        .map(|c| c["ref"].clone())
        .unwrap_or_else(|| {
            bh_nodes
                .iter()
                .find(|n| n["reference"]["kind"] == "blueprint.graph")
                .expect("blueprint.graph")["reference"]
                .clone()
        });
    let entry_node_ref = bh_nodes
        .iter()
        .find(|n| n["reference"]["kind"] == "blueprint.node")
        .expect("blueprint.node")["reference"]
        .clone();
    let entry_node_id = entry_node_ref["identity"]["path"].as_str().unwrap().to_owned();
    let entry_pin_nodes: Vec<&Value> = bh_nodes
        .iter()
        .filter(|n| n["reference"]["kind"] == "blueprint.pin")
        .collect();
    let entry_exec_pin = entry_pin_nodes
        .iter()
        .find(|p| p["properties"]["blueprint.port_key"]["value"]["value"] == "then")
        .unwrap_or_else(|| panic!("missing exec pin in: {entry_pin_nodes:?}"))["reference"]
        .clone();
    let entry_val_pin = entry_pin_nodes
        .iter()
        .find(|p| p["label"] == "Value")
        .unwrap_or_else(|| panic!("missing number pin in: {entry_pin_nodes:?}"))["reference"]
        .clone();

    // Create variable `var_a`, local `tmp_loc`, `SetVariable(var_a)`, wire handler, AND bind `badge` via `command.batch` `ui.property_binding_set`!
    let batch2 = call_ok(
        &mut rw,
        "command.batch",
        json!({
            "expected_revision": rev,
            "steps": [
                {
                    "id": "var_a",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": def_ref,
                            "operation": "behavior.variable_create",
                            "arguments": {
                                "behavior.name": {"kind": "text", "value": "var_a"},
                                "behavior.type": {"kind": "text", "value": "number"}
                            }
                        }
                    }
                },
                {
                    "id": "var_cls",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": def_ref,
                            "operation": "behavior.variable_create",
                            "arguments": {
                                "behavior.name": {"kind": "text", "value": "var_cls"},
                                "behavior.type": {"kind": "text", "value": "string"}
                            }
                        }
                    }
                },
                {
                    "id": "local_tmp",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": graph_ref,
                            "operation": "behavior.local_create",
                            "arguments": {
                                "behavior.name": {"kind": "text", "value": "tmp_loc"},
                                "behavior.type": {"kind": "text", "value": "number"},
                                "behavior.value": {
                                    "kind": "object",
                                    "value": {
                                        "behavior.kind": {"kind": "text", "value": "number"},
                                        "behavior.value": {"kind": "number", "value": 0.0}
                                    }
                                }
                            }
                        }
                    }
                },
                {
                    "id": "set_a",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": graph_ref,
                            "operation": "blueprint.node_create",
                            "arguments": {
                                "blueprint.node_kind": {"kind": "text", "value": "blueprint.program.set_variable"}
                            }
                        }
                    }
                },
                {
                    "id": "bind_set_a",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": {"$ref": "set_a", "$path": "/created/0/ref"},
                            "operation": "blueprint.property_set",
                            "arguments": {
                                "blueprint.property_name": {"kind": "text", "value": "blueprint.symbol"},
                                "blueprint.property_value": {"kind": "reference", "value": {"$ref": "var_a", "$path": "/created/0/ref"}}
                            }
                        }
                    }
                },
                {
                    "id": "bind_badge_cls",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": badge_ref,
                            "operation": "ui.property_binding_set",
                            "arguments": {
                                "ui.binding": {
                                    "property": "class",
                                    "source": {
                                        "kind": "variable",
                                        "variable": "${var_cls:/created/0/id}"
                                    }
                                }
                            }
                        }
                    }
                }
            ]
        }),
    );
    let rev = batch2["project_revision"].as_u64().unwrap();
    let var_a_path = batch2["outputs"]["var_a"]["created"][0]["ref"]["identity"]["path"]
        .as_str()
        .unwrap();
    let var_a_member_id = var_a_path.rsplit('/').next().unwrap().to_owned();
    let set_a_pins = batch2["outputs"]["bind_set_a"]["affected"][0]["pins"]
        .as_array()
        .unwrap();
    let set_a_exec_in = set_a_pins
        .iter()
        .find(|p| p["direction"] == "input" && p["type"] == "flow")
        .unwrap_or_else(|| panic!("missing flow in: {set_a_pins:?}"))["ref"]
        .clone();
    let set_a_val_in = set_a_pins
        .iter()
        .find(|p| p["direction"] == "input" && p["type"] != "flow")
        .unwrap_or_else(|| panic!("missing val in: {set_a_pins:?}"))["ref"]
        .clone();

    let wire_res = call_ok(
        &mut rw,
        "command.batch",
        json!({
            "expected_revision": rev,
            "steps": [
                {
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": entry_exec_pin,
                            "operation": "blueprint.pin_connect",
                            "arguments": {"blueprint.target_pin": {"kind": "reference", "value": set_a_exec_in}}
                        }
                    }
                },
                {
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": entry_val_pin,
                            "operation": "blueprint.pin_connect",
                            "arguments": {"blueprint.target_pin": {"kind": "reference", "value": set_a_val_in}}
                        }
                    }
                }
            ]
        }),
    );
    let rev = wire_res["project_revision"].as_u64().unwrap();

    // 3. Test Path 2 (`ui.apply_tree` inline `bindings` with plain JSON on a freshly attached child label)!
    let tree_bind = call_ok(
        &mut rw,
        "ui.apply_tree",
        json!({
            "asset": ui_asset,
            "expected_revision": rev,
            "parent": tree1["id_map"]["root_col"]["ref"],
            "replace_content": false,
            "tree": {
                "id": "bound_echo",
                "widget": "Label",
                "name": "bound_echo",
                "text": "--",
                "bindings": [
                    {
                        "property": "text",
                        "source": {
                            "kind": "variable",
                            "variable": var_a_member_id
                        },
                        "format": "%.2f"
                    }
                ]
            }
        }),
    );
    assert_eq!(tree_bind["applied_property_bindings"], 1);
    let rev = tree_bind["project_revision"].as_u64().unwrap();

    // 4. Test Path 3 (`command.execute` `ui.property_binding_set` + `ui.property_binding_remove` on `lbl_a`)!
    let exec_set = call_ok(
        &mut rw,
        "command.execute",
        json!({
            "expected_revision": rev,
            "command": {
                "command": "apply_semantic_action",
                "asset": ui_asset,
                "request": {
                    "request_id": "semreq:00000000-0000-4000-8000-000000000901",
                    "target": lbl_ref,
                    "operation": "ui.property_binding_set",
                    "arguments": {
                        "ui.binding": {
                            "property": "text",
                            "source": {
                                "kind": "variable",
                                "variable": var_a_member_id
                            },
                            "format": "%.2f"
                        }
                    },
                    "expected_revision": tree_bind["document_revision_after"].as_u64().unwrap(),
                    "dry_run": false
                }
            }
        }),
    );
    let rev = exec_set["project_revision"].as_u64().unwrap();

    // 5. Verify `document.diff` since `doc_rev_before_bp` now surfaces embedded Blueprint nodes, locals, variables, AND UI property bindings!
    let diff = call_ok(
        &mut rw,
        "document.diff",
        json!({
            "asset": ui_asset,
            "since_revision": doc_rev_before_bp
        }),
    );
    let diff_kinds: BTreeSet<String> = diff["changes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["kind"].as_str().map(str::to_owned))
        .collect();
    assert!(
        diff_kinds.contains("blueprint.node"),
        "document.diff missed embedded blueprint.node changes: {diff_kinds:?} ( entry={entry_node_id} )"
    );
    assert!(
        diff_kinds.contains("blueprint.local"),
        "document.diff missed embedded blueprint.local changes: {diff_kinds:?}"
    );
    assert!(
        diff_kinds.contains("blueprint.variable"),
        "document.diff missed embedded blueprint.variable changes: {diff_kinds:?}"
    );
    assert!(
        diff_kinds.contains("ui.property_binding"),
        "document.diff missed ui.property_binding changes: {diff_kinds:?}"
    );

    // 6. Save project, drop & reopen cold, then drag `slider_a` in `preview.interact` -> bound labels update WITHOUT any UiSetText node!
    let _saved = call_ok(
        &mut rw,
        "command.execute",
        json!({
            "expected_revision": rev,
            "command": { "command": "save_all" }
        }),
    );
    drop(rw);
    let mut rw = LocalProjectMcpBackend::new(project_path.clone(), ProjectSource::Author, true);

    let interact_res = call_ok(
        &mut rw,
        "preview.interact",
        json!({
            "asset": ui_asset,
            "width": 640,
            "height": 480,
            "actions": [
                {
                    "target": "slider_a",
                    "action": "pointer_drag",
                    "from_norm": [0.2, 0.5],
                    "to_norm": [0.8, 0.5],
                    "steps": 6
                }
            ]
        }),
    );
    assert_eq!(interact_res["diagnostic_counts"]["error"], 0);
    let affected = interact_res["affected"].as_array().unwrap();
    let echo_aff = affected
        .iter()
        .find(|a| a["author_name"] == "bound_echo")
        .expect("bound_echo label should auto-update via UiPropertyBinding");
    let echo_text = echo_aff["after"]["text"].as_str().unwrap();
    assert!(
        echo_text != "--" && echo_text != "2.00" && echo_text.contains('.'),
        "unexpected bound_echo text after slider drag: {echo_text}"
    );

    // 7. Wire `fault_btn` (`ui.activate`) with an unguarded `1.0 / 0.0` -> `UiSetText` so it faults on click,
    //    and verify `preview.interact` surfaces `blueprint_handler_fault` inside `diagnostics` & `diagnostic_counts.error >= 1`!
    let info = call_ok(&mut rw, "project.basic_info", json!({}));
    let rev = info["project_revision"].as_u64().unwrap();
    let fault_setup = call_ok(
        &mut rw,
        "command.batch",
        json!({
            "expected_revision": rev,
            "steps": [
                {
                    "id": "h_fault",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": owner_ref,
                            "operation": "behavior.event_handler_ensure",
                            "arguments": {
                                "behavior.target": {"kind": "reference", "value": fault_btn_ref},
                                "behavior.host_event": {"kind": "text", "value": "ui.activate"}
                            }
                        }
                    }
                },
                {
                    "id": "c_one",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": graph_ref,
                            "operation": "blueprint.node_create",
                            "arguments": {"blueprint.node_kind": {"kind": "text", "value": "blueprint.data.float"}}
                        }
                    }
                },
                {
                    "id": "c_zero",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": graph_ref,
                            "operation": "blueprint.node_create",
                            "arguments": {"blueprint.node_kind": {"kind": "text", "value": "blueprint.data.float"}}
                        }
                    }
                },
                {
                    "id": "set_c_zero",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": {"$ref": "c_zero", "$path": "/created/0/ref"},
                            "operation": "blueprint.property_set",
                            "arguments": {
                                "blueprint.property_name": {"kind": "text", "value": "blueprint.value"},
                                "blueprint.property_value": {"kind": "number", "value": 0.0}
                            }
                        }
                    }
                },
                {
                    "id": "div0",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": graph_ref,
                            "operation": "blueprint.node_create",
                            "arguments": {"blueprint.node_kind": {"kind": "text", "value": "blueprint.program.divide"}}
                        }
                    }
                },
                {
                    "id": "set_fault_a",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": graph_ref,
                            "operation": "blueprint.node_create",
                            "arguments": {"blueprint.node_kind": {"kind": "text", "value": "blueprint.program.set_variable"}}
                        }
                    }
                },
                {
                    "id": "bind_fault_a",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": {"$ref": "set_fault_a", "$path": "/created/0/ref"},
                            "operation": "blueprint.property_set",
                            "arguments": {
                                "blueprint.property_name": {"kind": "text", "value": "blueprint.symbol"},
                                "blueprint.property_value": {"kind": "reference", "value": batch2["outputs"]["var_a"]["created"][0]["ref"]}
                            }
                        }
                    }
                }
            ]
        }),
    );
    let rev = fault_setup["project_revision"].as_u64().unwrap();
    let fault_entry_pins = fault_setup["outputs"]["h_fault"]["created_by_kind"]["blueprint.node"][0]["pins"]
        .as_array()
        .unwrap_or_else(|| panic!("missing fault EventEntry pins in: {}", fault_setup["outputs"]["h_fault"]));
    let fault_entry_exec = fault_entry_pins
        .iter()
        .find(|p| p["direction"] == "output" && p["type"] == "flow")
        .unwrap_or_else(|| panic!("missing fault entry flow pin: {fault_entry_pins:?}"))["ref"]
        .clone();
    let c_one_out = fault_setup["outputs"]["c_one"]["created"][0]["pins"][0]["ref"].clone();
    let c_zero_out = fault_setup["outputs"]["c_zero"]["created"][0]["pins"][0]["ref"].clone();
    let div_pins = fault_setup["outputs"]["div0"]["created"][0]["pins"]
        .as_array()
        .unwrap();
    let div_inputs: Vec<&Value> = div_pins
        .iter()
        .filter(|p| p["direction"] == "input")
        .collect();
    let div_lhs = div_inputs[0]["ref"].clone();
    let div_rhs = div_inputs[1]["ref"].clone();
    let div_out = div_pins
        .iter()
        .find(|p| p["direction"] == "output")
        .unwrap()["ref"]
        .clone();
    let set_fault_pins = fault_setup["outputs"]["bind_fault_a"]["affected"][0]["pins"]
        .as_array()
        .unwrap();
    let set_fault_exec = set_fault_pins
        .iter()
        .find(|p| p["direction"] == "input" && p["type"] == "flow")
        .unwrap()["ref"]
        .clone();
    let set_fault_val = set_fault_pins
        .iter()
        .find(|p| p["direction"] == "input" && p["type"] != "flow")
        .unwrap()["ref"]
        .clone();

    call_ok(
        &mut rw,
        "command.batch",
        json!({
            "expected_revision": rev,
            "steps": [
                {
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": c_one_out,
                            "operation": "blueprint.pin_connect",
                            "arguments": {"blueprint.target_pin": {"kind": "reference", "value": div_lhs}}
                        }
                    }
                },
                {
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": c_zero_out,
                            "operation": "blueprint.pin_connect",
                            "arguments": {"blueprint.target_pin": {"kind": "reference", "value": div_rhs}}
                        }
                    }
                },
                {
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": fault_entry_exec,
                            "operation": "blueprint.pin_connect",
                            "arguments": {"blueprint.target_pin": {"kind": "reference", "value": set_fault_exec}}
                        }
                    }
                },
                {
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": div_out,
                            "operation": "blueprint.pin_connect",
                            "arguments": {"blueprint.target_pin": {"kind": "reference", "value": set_fault_val}}
                        }
                    }
                }
            ]
        }),
    );

    let fault_interact = call_ok(
        &mut rw,
        "preview.interact",
        json!({
            "asset": ui_asset,
            "actions": [{ "target": "fault_btn", "action": "activate" }]
        }),
    );
    assert!(
        fault_interact["diagnostic_counts"]["error"].as_u64().unwrap() >= 1,
        "expected handler fault to increment diagnostic_counts.error: {fault_interact}"
    );
    assert!(
        fault_interact["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "blueprint_handler_fault"),
        "expected blueprint_handler_fault in diagnostics: {fault_interact}"
    );

    let _ = std::fs::remove_dir_all(&project_path);
}

#[test]
fn command_batch_coalesces_40_embedded_pin_connect_steps_into_single_transaction() {
    let project_path = unique_temp_project("pin-connect-coalesce-40");
    let mut rw = LocalProjectMcpBackend::new(project_path.clone(), ProjectSource::Author, true);

    let created = call_ok(&mut rw, "project.create", json!({ "name": "Coalesce40" }));
    let project_id = created["project"].as_str().unwrap().to_owned();
    let rev = created["project_revision"].as_u64().unwrap();
    let create_ui = call_ok(
        &mut rw,
        "command.batch",
        json!({
            "expected_revision": rev,
            "steps": [{
                "id": "ui",
                "command": {
                    "command": "create_asset",
                    "kind": { "custom": "ui" },
                    "name": "CoalesceUI",
                    "parent": { "entry": "project", "id": project_id }
                }
            }]
        }),
    );
    let rev = create_ui["project_revision"].as_u64().unwrap();
    let ui_asset = create_ui["outputs"]["ui"]["created_asset"]
        .as_str()
        .unwrap()
        .to_owned();

    // Ensure an embedded UI blueprint graph by creating a button and an activate handler.
    let tree_res = call_ok(
        &mut rw,
        "ui.apply_tree",
        json!({
            "expected_revision": rev,
            "asset": ui_asset,
            "tree": {
                "id": "root_col",
                "widget": "VBox",
                "children": [{ "id": "btn", "widget": "Button", "text": "Go" }]
            }
        }),
    );
    let rev = tree_res["project_revision"].as_u64().unwrap();
    let btn_ref = tree_res["id_map"]["btn"]["ref"].clone();
    let doc_id = ui_asset.strip_prefix("asset:").unwrap_or(&ui_asset).to_owned();
    let owner_ref = json!({
        "kind": "behavior.owner",
        "identity": { "identity": "document_path", "document": doc_id, "path": "behavior" }
    });
    let h_res = call_ok(
        &mut rw,
        "command.batch",
        json!({
            "expected_revision": rev,
            "steps": [{
                "id": "h",
                "command": {
                    "command": "apply_semantic_action",
                    "asset": ui_asset,
                    "request": {
                        "target": owner_ref,
                        "operation": "behavior.event_handler_ensure",
                        "arguments": {
                            "behavior.target": { "kind": "reference", "value": btn_ref },
                            "behavior.host_event": { "kind": "text", "value": "ui.activate" }
                        }
                    }
                }
            }]
        }),
    );
    let rev = h_res["project_revision"].as_u64().unwrap();
    let bh_q = call_ok(
        &mut rw,
        "agent.query",
        json!({
            "asset": ui_asset,
            "query": {"scope": null, "kinds": [], "include_descendants": true, "cursor": null, "limit": 64},
            "projection": {"properties": [], "max_bytes": 131072}
        }),
    );
    let graph_ref = bh_q["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["reference"]["kind"] == "blueprint.graph")
        .expect("blueprint.graph")["reference"]
        .clone();

    // Create 41 math add nodes in one batch with return_projection: "minimal" (verifies compact pins too!).
    let node_steps: Vec<Value> = (0..41)
        .map(|i| {
            json!({
                "id": format!("n{i}"),
                "command": {
                    "command": "apply_semantic_action",
                    "asset": ui_asset,
                    "request": {
                        "target": graph_ref,
                        "operation": "blueprint.node_create",
                        "arguments": {
                            "blueprint.node_kind": { "kind": "text", "value": "blueprint.math.add" },
                            "blueprint.position_x": { "kind": "number", "value": (i as f64) * 40.0 },
                            "blueprint.position_y": { "kind": "number", "value": 0.0 }
                        }
                    }
                }
            })
        })
        .collect();
    let nodes_res = call_ok(
        &mut rw,
        "command.batch",
        json!({
            "expected_revision": rev,
            "return_projection": "minimal",
            "steps": node_steps
        }),
    );
    let rev = nodes_res["project_revision"].as_u64().unwrap();
    let mut out_pins = Vec::with_capacity(41);
    let mut in_pins = Vec::with_capacity(41);
    for i in 0..41 {
        let created = &nodes_res["outputs"][format!("n{i}")]["created"][0];
        let pins = created["pins"]
            .as_array()
            .expect("minimal projection must still preserve compact pins");
        let out_id = pins
            .iter()
            .find(|p| p["direction"] == "output")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let in_id = pins
            .iter()
            .find(|p| p["direction"] == "input")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let make_pin_ref = |full_id: &str| {
            let (doc, path) = full_id.split_once('/').unwrap();
            json!({
                "kind": "blueprint.pin",
                "identity": { "identity": "document_path", "document": doc, "path": path }
            })
        };
        out_pins.push(make_pin_ref(&out_id));
        in_pins.push(make_pin_ref(&in_id));
    }

    // Wire 40 consecutive pin_connect steps in ONE batch -> must coalesce into 1 document revision!
    let wire_steps: Vec<Value> = (0..40)
        .map(|i| {
            json!({
                "id": format!("w{i}"),
                "command": {
                    "command": "apply_semantic_action",
                    "asset": ui_asset,
                    "request": {
                        "target": out_pins[i],
                        "operation": "blueprint.pin_connect",
                        "arguments": {
                            "blueprint.target_pin": { "kind": "reference", "value": in_pins[i + 1] }
                        }
                    }
                }
            })
        })
        .collect();
    let t0 = std::time::Instant::now();
    let wire_res = call_ok(
        &mut rw,
        "command.batch",
        json!({
            "expected_revision": rev,
            "return_projection": "minimal",
            "steps": wire_steps
        }),
    );
    let elapsed_ms = t0.elapsed().as_millis();
    eprintln!("[BENCH] 40 coalesced pin_connect steps took {elapsed_ms} ms");

    assert_eq!(wire_res["steps"].as_array().unwrap().len(), 40);
    let doc_before = wire_res["document_revision_before"].as_u64().unwrap();
    let doc_after = wire_res["document_revision_after"].as_u64().unwrap();
    assert_eq!(
        doc_after,
        doc_before + 1,
        "40 consecutive pin_connect steps must coalesce into 1 document revision (before={doc_before}, after={doc_after})"
    );

    let _ = std::fs::remove_dir_all(&project_path);
}
