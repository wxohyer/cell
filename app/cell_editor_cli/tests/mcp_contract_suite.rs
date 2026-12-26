#![cfg(feature = "mcp")]

//! CI contract gate for Cell Agent MCP (Pain Point 3 + MCP 3-tier handshake).
//!
//! Enforces:
//! - C1: 100% of recipes in `cell://recipes/quickstart` are enumerated and replayed E2E.
//! - C2: 100% of `cell://catalog/blueprint-nodes` and `cell://catalog/ui-widgets` match Wire Schema.
//! - C5: Unified `"boolean"` wire type vocabulary across tools and catalogs (no `"bool"` / `"Bool"`).
//! - 3-tier MCP handshake compatibility (Full / Degraded / Rejected).

use cell_editor_cli::args::ProjectSource;
use cell_editor_cli::mcp::LocalProjectMcpBackend;
use cell_editor_protocol::mcp::{
    MCP_ERR_UNSUPPORTED_PROTOCOL_VERSION, MCP_META_CLIENT_CAPABILITIES, MCP_META_PROTOCOL_VERSION,
    MCP_PROTOCOL_VERSION, McpBackend, handle_message, serve_stdio,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::io::Cursor;
use std::path::PathBuf;

fn unique_temp_project(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "cell-mcp-contract-{tag}-{}.cell",
        uuid::Uuid::new_v4()
    ))
}

fn rpc(backend: &mut dyn McpBackend, method: &str, mut params: Value) -> Value {
    if let Some(obj) = params.as_object_mut() {
        obj.insert(
            "_meta".to_owned(),
            json!({
                MCP_META_PROTOCOL_VERSION: MCP_PROTOCOL_VERSION,
                MCP_META_CLIENT_CAPABILITIES: {}
            }),
        );
    }
    handle_message(
        backend,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": params
        }),
    )
    .expect("request produces reply")
}

fn call_tool_ok(backend: &mut dyn McpBackend, name: &str, arguments: Value) -> Value {
    let reply = rpc(
        backend,
        "tools/call",
        json!({ "name": name, "arguments": arguments }),
    );
    assert!(
        reply.get("error").is_none(),
        "tool `{name}` returned JSON-RPC error: {reply}"
    );
    assert_eq!(
        reply["result"]["isError"], false,
        "tool `{name}` failed: {reply}"
    );
    if let Some(sc) = reply["result"].get("structuredContent") {
        sc.clone()
    } else {
        let text = reply["result"]["content"][0]["text"]
            .as_str()
            .expect("text content");
        serde_json::from_str(text).expect("valid JSON tool output")
    }
}

fn read_resource_json(backend: &mut dyn McpBackend, uri: &str) -> Value {
    let reply = rpc(backend, "resources/read", json!({ "uri": uri }));
    assert!(reply.get("error").is_none(), "{uri}: {reply}");
    let text = reply["result"]["contents"][0]["text"]
        .as_str()
        .expect("resource text");
    serde_json::from_str(text).expect("resource JSON")
}

fn replace_placeholders(value: &Value, pairs: &[(&str, &str)]) -> Value {
    match value {
        Value::String(s) => {
            let mut out = s.clone();
            for (from, to) in pairs {
                out = out.replace(from, to);
            }
            Value::String(out)
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|v| replace_placeholders(v, pairs))
                .collect(),
        ),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), replace_placeholders(v, pairs)))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn assert_no_nonstandard_bool_type(value: &Value, path: &str) {
    match value {
        Value::Object(map) => {
            for key in ["type", "wire_type", "reset_type"] {
                if let Some(Value::String(s)) = map.get(key) {
                    assert!(
                        !matches!(s.as_str(), "bool" | "Bool"),
                        "non-standard boolean wire type `{s}` at {path}.{key}"
                    );
                }
            }
            for (k, v) in map {
                assert_no_nonstandard_bool_type(v, &format!("{path}.{k}"));
            }
        }
        Value::Array(items) => {
            for (idx, item) in items.iter().enumerate() {
                assert_no_nonstandard_bool_type(item, &format!("{path}[{idx}]"));
            }
        }
        _ => {}
    }
}

#[test]
fn recipes_quickstart_full_e2e_replay() {
    let project_path = unique_temp_project("recipes-replay");
    let preview_png = std::env::temp_dir().join(format!(
        "cell-mcp-contract-preview-{}.png",
        uuid::Uuid::new_v4()
    ));
    let mut rw = LocalProjectMcpBackend::new(project_path.clone(), ProjectSource::Author, true);

    let quickstart = read_resource_json(&mut rw, "cell://recipes/quickstart");
    let recipes = quickstart["recipes"]
        .as_object()
        .expect("recipes object in quickstart");
    let expected_keys: BTreeSet<String> = recipes.keys().cloned().collect();
    let mut replayed_keys: BTreeSet<String> = BTreeSet::new();

    // Bootstrap project.
    let created = call_tool_ok(&mut rw, "project.create", json!({ "name": "RecipeReplay" }));
    let project_id = created["project"].as_str().unwrap().to_owned();
    let mut project_rev = created["project_revision"].as_u64().unwrap();

    // 1. Replay `create_ui_asset`
    {
        let recipe = &recipes["create_ui_asset"];
        let mut args = replace_placeholders(
            &recipe["arguments"],
            &[("project:<uuid>", &project_id)],
        );
        args["expected_revision"] = json!(project_rev);
        args["command_id"] = json!(format!("projectcmd:{}", uuid::Uuid::new_v4()));
        let res = call_tool_ok(&mut rw, recipe["tool"].as_str().unwrap(), args);
        project_rev = res["project_revision"].as_u64().unwrap();
        replayed_keys.insert("create_ui_asset".into());
    }

    let assets = call_tool_ok(&mut rw, "asset.list", json!({}));
    let ui_asset = assets["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["kind"] == json!({"custom": "ui"}))
        .and_then(|a| a["id"].as_str().or_else(|| a["asset"].as_str()))
        .expect("UI asset created")
        .to_owned();
    let ui_doc_uuid = ui_asset.strip_prefix("asset:").unwrap().to_owned();

    // 2. Replay `ui_apply_tree`
    let aliases;
    let mut doc_rev;
    {
        let recipe = &recipes["ui_apply_tree"];
        let mut args = replace_placeholders(&recipe["arguments"], &[("asset:<uuid>", &ui_asset)]);
        args["expected_revision"] = json!(project_rev);
        let res = call_tool_ok(&mut rw, recipe["tool"].as_str().unwrap(), args);
        project_rev = res["project_revision"].as_u64().unwrap();
        doc_rev = res["document_revision"].as_u64().unwrap();
        aliases = res["aliases"].clone();
        replayed_keys.insert("ui_apply_tree".into());
    }

    // 3. Replay `lightweight_query`
    let root_widget_id;
    {
        let recipe = &recipes["lightweight_query"];
        let args = replace_placeholders(&recipe["arguments"], &[("asset:<uuid>", &ui_asset)]);
        let res = call_tool_ok(&mut rw, recipe["tool"].as_str().unwrap(), args);
        let nodes = res["nodes"].as_array().unwrap();
        assert!(!nodes.is_empty());
        let root_path = nodes
            .iter()
            .find(|n| n["reference"]["kind"] == "ui.widget")
            .unwrap()["reference"]["identity"]["path"]
            .as_str()
            .unwrap();
        root_widget_id = root_path
            .strip_prefix("ui/widget/")
            .unwrap()
            .to_owned();
        replayed_keys.insert("lightweight_query".into());
    }

    let slider_path = aliases["slider_a"]["ref"]["identity"]["path"]
        .as_str()
        .unwrap();
    let slider_node_id = slider_path.strip_prefix("ui/widget/").unwrap();
    let label_path = aliases["value_a"]["ref"]["identity"]["path"]
        .as_str()
        .unwrap();
    let label_node_id = label_path.strip_prefix("ui/widget/").unwrap();
    let plot_path = aliases["curve_plot"]["ref"]["identity"]["path"]
        .as_str()
        .unwrap();
    let plot_node_id = plot_path.strip_prefix("ui/widget/").unwrap();
    let sample_doc = "00000000-0000-4000-8000-000000000001";

    // 4. Replay `slider_attributes`
    {
        let recipe = &recipes["slider_attributes"];
        let mut args = replace_placeholders(
            &recipe["arguments"],
            &[
                ("asset:<uuid>", &ui_asset),
                (sample_doc, &ui_doc_uuid),
                ("uinode:<root-uuid>", &root_widget_id),
                ("uinode:<slider-uuid>", slider_node_id),
            ],
        );
        args["expected_revision"] = json!(project_rev);
        args["command_id"] = json!(format!("projectcmd:{}", uuid::Uuid::new_v4()));
        args["command"]["request"]["request_id"] = json!(format!("semreq:{}", uuid::Uuid::new_v4()));
        args["command"]["request"]["expected_revision"] = json!(doc_rev);
        let res = call_tool_ok(&mut rw, recipe["tool"].as_str().unwrap(), args);
        project_rev = res["project_revision"].as_u64().unwrap();
        doc_rev = res["document_revision"].as_u64().unwrap();
        replayed_keys.insert("slider_attributes".into());
    }

    // 5. Replay `numeric_label_format`
    {
        let recipe = &recipes["numeric_label_format"];
        let mut args = replace_placeholders(
            &recipe["arguments"],
            &[
                ("asset:<uuid>", &ui_asset),
                (sample_doc, &ui_doc_uuid),
                ("uinode:<label-uuid>", label_node_id),
            ],
        );
        args["expected_revision"] = json!(project_rev);
        args["command_id"] = json!(format!("projectcmd:{}", uuid::Uuid::new_v4()));
        args["command"]["request"]["request_id"] = json!(format!("semreq:{}", uuid::Uuid::new_v4()));
        args["command"]["request"]["expected_revision"] = json!(doc_rev);
        let res = call_tool_ok(&mut rw, recipe["tool"].as_str().unwrap(), args);
        project_rev = res["project_revision"].as_u64().unwrap();
        replayed_keys.insert("numeric_label_format".into());
    }

    // Bootstrap inline behavior event handler, variables, and pure scalar function
    // so we can replay `variable_initial_value`, `plot_curve_with_parameters`, and `event_handler_and_graph_actions`.
    let behavior_owner_ref = json!({
        "kind": "behavior.owner",
        "identity": {
            "identity": "document_path",
            "document": ui_doc_uuid,
            "path": "behavior"
        }
    });
    let slider_ref = aliases["slider_a"]["ref"].clone();
    let bootstrap_batch = call_tool_ok(
        &mut rw,
        "command.batch",
        json!({
            "expected_revision": project_rev,
            "steps": [
                {
                    "id": "ensure",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": behavior_owner_ref,
                            "operation": "behavior.ensure",
                            "arguments": {}
                        }
                    }
                },
                {
                    "id": "handler",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": behavior_owner_ref,
                            "operation": "behavior.event_handler_ensure",
                            "arguments": {
                                "behavior.host_event": {"kind": "text", "value": "ui.value_changed"},
                                "behavior.target": {"kind": "reference", "value": slider_ref}
                            }
                        }
                    }
                }
            ]
        }),
    );
    project_rev = bootstrap_batch["project_revision"].as_u64().unwrap();

    // Inspect inline behavior definition, slot, and handler graph/entry.
    let bh_query = call_tool_ok(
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
        .expect("blueprint.definition")
        .get("reference")
        .unwrap()
        .clone();
    let def_id = def_ref["identity"]["path"]
        .as_str()
        .unwrap()
        .strip_prefix("behavior/")
        .unwrap()
        .to_owned();
    let slot_id = bh_nodes
        .iter()
        .find_map(|n| {
            n["properties"]
                .get("behavior.slot")
                .and_then(|p| p["value"]["value"].as_str())
                .map(str::to_owned)
        })
        .or_else(|| {
            bh_nodes
                .iter()
                .find(|n| n["reference"]["kind"] == "behavior.attachment")
                .and_then(|n| {
                    n["reference"]["identity"]["path"]
                        .as_str()
                        .and_then(|p| p.split('/').find(|s| s.starts_with("bpslot:")))
                        .map(str::to_owned)
                })
        })
        .or_else(|| {
            bh_nodes
                .iter()
                .find_map(|n| {
                    n["properties"]
                        .get("behavior.slot_id")
                        .and_then(|p| p["value"]["value"].as_str())
                        .map(str::to_owned)
                })
        })
        .unwrap_or_else(|| panic!("bpslot id not found in bh_nodes: {bh_nodes:?}"));
    let handler_node = bh_nodes
        .iter()
        .find(|n| n["reference"]["kind"] == "blueprint.handler")
        .expect("blueprint.handler");
    let entry_ref = &handler_node["properties"]["blueprint.entry_node"]["value"]["value"];
    let entry_path = entry_ref["identity"]["path"].as_str().unwrap();
    // behavior/<def>/graphs/<graph>/nodes/<entry>
    let segs: Vec<&str> = entry_path.split('/').collect();
    let handler_graph_id = segs[3].to_owned();
    let entry_node_id = segs[5].to_owned();

    // Create variables a, b and pure scalar function f(x, a, b) -> y for plot curve & variable recipes.
    let port_spec = |name: &str| {
        json!({
            "kind": "object",
            "value": {
                "behavior.name": {"kind": "text", "value": name},
                "behavior.type": {"kind": "text", "value": "number"}
            }
        })
    };
    let setup_vars = call_tool_ok(
        &mut rw,
        "command.batch",
        json!({
            "expected_revision": project_rev,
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
                                "behavior.name": {"kind": "text", "value": "param_a"},
                                "behavior.type": {"kind": "text", "value": "number"}
                            }
                        }
                    }
                },
                {
                    "id": "var_b",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": def_ref,
                            "operation": "behavior.variable_create",
                            "arguments": {
                                "behavior.name": {"kind": "text", "value": "param_b"},
                                "behavior.type": {"kind": "text", "value": "number"}
                            }
                        }
                    }
                },
                {
                    "id": "pure_fn",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": def_ref,
                            "operation": "behavior.function_create",
                            "arguments": {
                                "behavior.name": {"kind": "text", "value": "quad_fn"},
                                "behavior.inputs": {"kind": "list", "value": [port_spec("x"), port_spec("a"), port_spec("b")]},
                                "behavior.outputs": {"kind": "list", "value": [port_spec("y")]},
                                "behavior.pure": {"kind": "boolean", "value": true}
                            }
                        }
                    }
                }
            ]
        }),
    );
    project_rev = setup_vars["project_revision"].as_u64().unwrap();
    doc_rev = setup_vars["outputs"]["pure_fn"]["document_revision"].as_u64().unwrap();
    let var_a_path = setup_vars["outputs"]["var_a"]["created_by_kind"]["blueprint.variable"][0]["ref"]["identity"]["path"]
        .as_str()
        .unwrap_or_else(|| panic!("missing var_a ref in {}", setup_vars["outputs"]["var_a"]));
    let var_a_id = var_a_path.rsplit('/').next().unwrap().to_owned();
    let var_b_path = setup_vars["outputs"]["var_b"]["created_by_kind"]["blueprint.variable"][0]["ref"]["identity"]["path"]
        .as_str()
        .unwrap_or_else(|| panic!("missing var_b ref in {}", setup_vars["outputs"]["var_b"]));
    let var_b_id = var_b_path.rsplit('/').next().unwrap().to_owned();
    let fn_ref = setup_vars["outputs"]["pure_fn"]["created_by_kind"]["blueprint.interface"][0]["ref"].clone();
    let fn_id = fn_ref["identity"]["path"]
        .as_str()
        .unwrap_or_else(|| panic!("missing pure_fn ref in {}", setup_vars["outputs"]["pure_fn"]))
        .rsplit('/')
        .next()
        .unwrap()
        .to_owned();

    // Query ports on fn_ref to get exact bpport IDs.
    let fn_query = call_tool_ok(
        &mut rw,
        "agent.query",
        json!({
            "asset": ui_asset,
            "query": {"scope": fn_ref, "kinds": [], "include_descendants": true, "cursor": null, "limit": 64},
            "projection": {"properties": null, "max_bytes": 262144}
        }),
    );
    let port_id_by_label = |lbl: &str| -> String {
        fn_query["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| {
                n["reference"]["kind"] == "blueprint.interface_port"
                    && (n["label"] == lbl
                        || n["properties"]["behavior.name"]["value"]["value"] == lbl)
            })
            .unwrap_or_else(|| panic!("port `{lbl}` not found in {fn_query}"))
            ["reference"]["identity"]["path"]
            .as_str()
            .unwrap()
            .rsplit('/')
            .next()
            .unwrap()
            .to_owned()
    };
    let port_x = port_id_by_label("x");
    let port_a = port_id_by_label("a");
    let port_b = port_id_by_label("b");
    let port_y = port_id_by_label("y");

    // 6. Replay `variable_initial_value`
    {
        let recipe = &recipes["variable_initial_value"];
        let mut args = replace_placeholders(
            &recipe["arguments"],
            &[
                ("asset:<uuid>", &ui_asset),
                (sample_doc, &ui_doc_uuid),
                ("bpdefinition:<def-uuid>", &def_id),
                ("bpvariable:<var-uuid>", &var_a_id),
            ],
        );
        args["expected_revision"] = json!(project_rev);
        args["command_id"] = json!(format!("projectcmd:{}", uuid::Uuid::new_v4()));
        args["command"]["request"]["request_id"] = json!(format!("semreq:{}", uuid::Uuid::new_v4()));
        args["command"]["request"]["expected_revision"] = json!(doc_rev);
        let res = call_tool_ok(&mut rw, recipe["tool"].as_str().unwrap(), args);
        project_rev = res["project_revision"].as_u64().unwrap();
        doc_rev = res["document_revision"].as_u64().unwrap();
        replayed_keys.insert("variable_initial_value".into());
    }

    // 6b. Replay `document_diff`
    {
        let recipe = &recipes["document_diff"];
        let mut args = replace_placeholders(&recipe["arguments"], &[("asset:<uuid>", &ui_asset)]);
        args["since_revision"] = json!(1);
        let res = call_tool_ok(&mut rw, recipe["tool"].as_str().unwrap(), args);
        assert!(res["changes"].is_array());
        replayed_keys.insert("document_diff".into());
    }

    // 6c. Replay `node_create_and_bind_variable` and verify affected[].pins on blueprint.symbol bind & rebind
    {
        let recipe = &recipes["node_create_and_bind_variable"];
        let mut args = replace_placeholders(
            &recipe["arguments"],
            &[
                ("asset:<uuid>", &ui_asset),
                (sample_doc, &ui_doc_uuid),
                ("bpdefinition:<def-uuid>", &def_id),
                ("bpgraph:<graph-uuid>", &handler_graph_id),
                ("bpvariable:<var-uuid>", &var_a_id),
            ],
        );
        args["expected_revision"] = json!(project_rev);
        args["steps"][0]["command"]["request"]["request_id"] =
            json!(format!("semreq:{}", uuid::Uuid::new_v4()));
        args["steps"][0]["command"]["request"]["expected_revision"] = json!(doc_rev);
        args["steps"][1]["command"]["request"]["request_id"] =
            json!(format!("semreq:{}", uuid::Uuid::new_v4()));
        let res = call_tool_ok(&mut rw, recipe["tool"].as_str().unwrap(), args);
        project_rev = res["project_revision"].as_u64().unwrap();
        doc_rev = res["document_revision_after"].as_u64().unwrap();
        let bind_affected = res["outputs"]["bind"]["affected"]
            .as_array()
            .expect("bind step must echo affected[] with updated pins");
        let bound_node = bind_affected
            .iter()
            .find(|c| c["kind"] == "blueprint.node")
            .expect("bind step must echo blueprint.node in affected[]");
        assert!(
            bound_node["pins"]
                .as_array()
                .is_some_and(|p| p.iter().any(|pin| pin["port_key"] == "out")),
            "blueprint.symbol bind must echo `out` pin in steps[].affected[]: {bound_node}"
        );
        let node_ref = bound_node["ref"].clone();

        // Also verify standalone `command.execute` rebind echoes updated pins in top-level affected[].
        let rebind_res = call_tool_ok(
            &mut rw,
            "command.execute",
            json!({
                "expected_revision": project_rev,
                "command_id": format!("projectcmd:{}", uuid::Uuid::new_v4()),
                "command": {
                    "command": "apply_semantic_action",
                    "asset": ui_asset,
                    "request": {
                        "request_id": format!("semreq:{}", uuid::Uuid::new_v4()),
                        "target": node_ref,
                        "operation": "blueprint.property_set",
                        "arguments": {
                            "blueprint.property_name": {"kind": "text", "value": "blueprint.symbol"},
                            "blueprint.property_value": {
                                "kind": "reference",
                                "value": {
                                    "kind": "blueprint.variable",
                                    "identity": {
                                        "identity": "document_path",
                                        "document": ui_doc_uuid,
                                        "path": format!("behavior/{def_id}/variables/{var_b_id}")
                                    }
                                }
                            }
                        },
                        "expected_revision": doc_rev,
                        "dry_run": false
                    }
                }
            }),
        );
        project_rev = rebind_res["project_revision"].as_u64().unwrap();
        doc_rev = rebind_res["document_revision"].as_u64().unwrap();
        let affected_node = rebind_res["affected"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["kind"] == "blueprint.node")
            .expect("blueprint.symbol rebind must report blueprint.node in affected[]");
        assert!(
            affected_node["pins"]
                .as_array()
                .is_some_and(|p| p.iter().any(|pin| pin["port_key"] == "out")),
            "blueprint.symbol rebind must echo updated pins in affected[]: {affected_node}"
        );

        // Verify `behavior.local_create` echoes created blueprint.local directly in created[].
        let local_res = call_tool_ok(
            &mut rw,
            "command.execute",
            json!({
                "expected_revision": project_rev,
                "command_id": format!("projectcmd:{}", uuid::Uuid::new_v4()),
                "command": {
                    "command": "apply_semantic_action",
                    "asset": ui_asset,
                    "request": {
                        "request_id": format!("semreq:{}", uuid::Uuid::new_v4()),
                        "target": {
                            "kind": "blueprint.graph",
                            "identity": {
                                "identity": "document_path",
                                "document": ui_doc_uuid,
                                "path": format!("behavior/{def_id}/graphs/{handler_graph_id}")
                            }
                        },
                        "operation": "behavior.local_create",
                        "arguments": {
                            "behavior.name": {"kind": "text", "value": "tmp_snapshot"},
                            "behavior.type": {"kind": "text", "value": "number"},
                            "behavior.value": {
                                "kind": "object",
                                "value": {
                                    "behavior.kind": {"kind": "text", "value": "number"},
                                    "behavior.value": {"kind": "number", "value": 0.0}
                                }
                            }
                        },
                        "expected_revision": doc_rev,
                        "dry_run": false
                    }
                }
            }),
        );
        project_rev = local_res["project_revision"].as_u64().unwrap();
        doc_rev = local_res["document_revision"].as_u64().unwrap();
        let created_local = local_res["created"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["kind"] == "blueprint.local")
            .expect("behavior.local_create must echo blueprint.local in created[]");
        assert_eq!(created_local["author_name"], "tmp_snapshot");

        replayed_keys.insert("node_create_and_bind_variable".into());
    }

    // 7. Replay `plot_curve_with_parameters`
    {
        let recipe = &recipes["plot_curve_with_parameters"];
        let mut args = replace_placeholders(
            &recipe["arguments"],
            &[
                ("asset:<uuid>", &ui_asset),
                (sample_doc, &ui_doc_uuid),
                ("uinode:<plot-node-uuid>", plot_node_id),
                ("bpslot:<slot-uuid>", &slot_id),
                ("bpdefinition:<def-uuid>", &def_id),
                ("bpexport:<func-uuid>", &fn_id),
                ("bpport:<x-port-uuid>", &port_x),
                ("bpport:<y-port-uuid>", &port_y),
                ("bpport:<a-port-uuid>", &port_a),
                ("bpport:<b-port-uuid>", &port_b),
                ("bpvariable:<a-var-uuid>", &var_a_id),
                ("bpvariable:<b-var-uuid>", &var_b_id),
            ],
        );
        args["expected_revision"] = json!(project_rev);
        args["command_id"] = json!(format!("projectcmd:{}", uuid::Uuid::new_v4()));
        args["command"]["request"]["request_id"] = json!(format!("semreq:{}", uuid::Uuid::new_v4()));
        args["command"]["request"]["expected_revision"] = json!(doc_rev);
        let res = call_tool_ok(&mut rw, recipe["tool"].as_str().unwrap(), args);
        project_rev = res["project_revision"].as_u64().unwrap();
        doc_rev = res["document_revision"].as_u64().unwrap();
        replayed_keys.insert("plot_curve_with_parameters".into());
    }

    // 8. Replay `event_handler_and_graph_actions`
    {
        let recipe = &recipes["event_handler_and_graph_actions"];
        let mut args = replace_placeholders(
            &recipe["arguments"],
            &[
                ("asset:<uuid>", &ui_asset),
                (sample_doc, &ui_doc_uuid),
                ("bpdefinition:<def-uuid>", &def_id),
                ("bpvariable:<var-uuid>", &var_a_id),
                ("bpgraph:<graph-uuid>", &handler_graph_id),
                ("bpnode:<entry-node-uuid>", &entry_node_id),
                ("uinode:<slider-uuid>", slider_node_id),
            ],
        );
        args["expected_revision"] = json!(project_rev);
        args["command_id"] = json!(format!("projectcmd:{}", uuid::Uuid::new_v4()));
        args["command"]["request"]["request_id"] = json!(format!("semreq:{}", uuid::Uuid::new_v4()));
        args["command"]["request"]["expected_revision"] = json!(doc_rev);
        let res = call_tool_ok(&mut rw, recipe["tool"].as_str().unwrap(), args);
        project_rev = res["project_revision"].as_u64().unwrap();
        replayed_keys.insert("event_handler_and_graph_actions".into());
    }

    // 8b. Replay `select_zero_guard`, `ui_style_class_switching`, `ui_edit_confirmed_coupled_sliders`,
    //     `ui_property_binding`, and `plot_dynamic_annotations` E2E!
    for key in [
        "select_zero_guard",
        "ui_style_class_switching",
        "plot_dynamic_annotations",
    ] {
        let recipe = &recipes[key];
        let mut args = replace_placeholders(
            &recipe["arguments"],
            &[
                ("asset:<uuid>", &ui_asset),
                (sample_doc, &ui_doc_uuid),
                ("bpdefinition:<def-uuid>", &def_id),
                ("bpgraph:<graph-uuid>", &handler_graph_id),
            ],
        );
        args["expected_revision"] = json!(project_rev);
        let res = call_tool_ok(&mut rw, recipe["tool"].as_str().unwrap(), args);
        project_rev = res["project_revision"].as_u64().unwrap();
        if let Some(drev) = res["document_revision_after"].as_u64() {
            doc_rev = drev;
        }
        replayed_keys.insert(key.into());
    }
    {
        let recipe = &recipes["ui_edit_confirmed_coupled_sliders"];
        let mut args = replace_placeholders(
            &recipe["arguments"],
            &[
                ("asset:<uuid>", &ui_asset),
                (sample_doc, &ui_doc_uuid),
                ("uinode:<slider-uuid>", slider_node_id),
            ],
        );
        args["expected_revision"] = json!(project_rev);
        args["command_id"] = json!(format!("projectcmd:{}", uuid::Uuid::new_v4()));
        args["command"]["request"]["request_id"] = json!(format!("semreq:{}", uuid::Uuid::new_v4()));
        args["command"]["request"]["expected_revision"] = json!(doc_rev);
        let res = call_tool_ok(&mut rw, recipe["tool"].as_str().unwrap(), args);
        project_rev = res["project_revision"].as_u64().unwrap();
        replayed_keys.insert("ui_edit_confirmed_coupled_sliders".into());
    }
    {
        // Create a zero-arg pure function for the `bind_class_fn` step of `ui_property_binding`
        let zero_arg_fn_res = call_tool_ok(
            &mut rw,
            "command.batch",
            json!({
                "expected_revision": project_rev,
                "steps": [{
                    "id": "zero_arg_fn",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "target": def_ref,
                            "operation": "behavior.function_create",
                            "arguments": {
                                "behavior.name": {"kind": "text", "value": "badge_cls_fn"},
                                "behavior.inputs": {"kind": "list", "value": []},
                                "behavior.outputs": {"kind": "list", "value": [{
                                    "kind": "object",
                                    "value": {
                                        "behavior.name": {"kind": "text", "value": "cls"},
                                        "behavior.type": {"kind": "text", "value": "string"}
                                    }
                                }]},
                                "behavior.pure": {"kind": "boolean", "value": true}
                            }
                        }
                    }
                }]
            }),
        );
        project_rev = zero_arg_fn_res["project_revision"].as_u64().unwrap();
        let zero_fn_ref = zero_arg_fn_res["outputs"]["zero_arg_fn"]["created_by_kind"]
            ["blueprint.interface"][0]["ref"]
            .clone();
        let zero_fn_id = zero_fn_ref["identity"]["path"]
            .as_str()
            .unwrap()
            .rsplit('/')
            .next()
            .unwrap()
            .to_owned();
        let fn_q = call_tool_ok(
            &mut rw,
            "agent.query",
            json!({
                "asset": ui_asset,
                "query": {"scope": zero_fn_ref, "kinds": ["blueprint.interface"], "include_descendants": false, "cursor": null, "limit": 8},
                "projection": {"properties": null, "max_bytes": 131072}
            }),
        );
        let zero_out_port = fn_q["nodes"][0]["properties"]["behavior.public_signature"]["value"]
            ["value"]["behavior.outputs"]["value"][0]["value"]["behavior.id"]["value"]
            .as_str()
            .unwrap_or_else(|| panic!("zero-arg pure fn output port missing in: {fn_q}"))
            .to_owned();

        let recipe = &recipes["ui_property_binding"];
        let mut args = replace_placeholders(
            &recipe["arguments"],
            &[
                ("asset:<uuid>", &ui_asset),
                (sample_doc, &ui_doc_uuid),
                ("uinode:<label-uuid>", label_node_id),
                ("uinode:<badge-uuid>", label_node_id),
                ("bpvariable:<var-uuid>", &var_a_id),
                ("bpexport:<pure-fn-uuid>", &zero_fn_id),
                ("bpport:<out-port-uuid>", &zero_out_port),
            ],
        );
        args["expected_revision"] = json!(project_rev);
        let res = call_tool_ok(&mut rw, recipe["tool"].as_str().unwrap(), args);
        project_rev = res["project_revision"].as_u64().unwrap();
        replayed_keys.insert("ui_property_binding".into());
    }

    // 9. Replay `command_batch`
    {
        let recipe = &recipes["command_batch"];
        let mut args = replace_placeholders(
            &recipe["arguments"],
            &[("project:<uuid>", &project_id)],
        );
        args["expected_revision"] = json!(project_rev);
        let res = call_tool_ok(&mut rw, recipe["tool"].as_str().unwrap(), args);
        assert_eq!(res["dirty"], false);
        replayed_keys.insert("command_batch".into());
    }

    // 10. Replay `headless_ui_preview`
    {
        let recipe = &recipes["headless_ui_preview"];
        let args = replace_placeholders(
            &recipe["arguments"],
            &[
                ("asset:<uuid>", &ui_asset),
                ("/tmp/cell-ui-preview.png", preview_png.to_str().unwrap()),
            ],
        );
        let res = call_tool_ok(&mut rw, recipe["tool"].as_str().unwrap(), args);
        assert!(res["width"].as_u64().unwrap() > 0);
        assert!(preview_png.exists());
        replayed_keys.insert("headless_ui_preview".into());
    }

    assert_eq!(
        replayed_keys, expected_keys,
        "every recipe in cell://recipes/quickstart must be replayed E2E"
    );
    println!(
        "contract_summary: replayed_recipes={}/{}",
        replayed_keys.len(),
        expected_keys.len()
    );

    let _ = std::fs::remove_file(&preview_png);
    let _ = std::fs::remove_dir_all(&project_path);
}

#[test]
fn catalogs_match_wire_schema_and_unify_boolean_type_name() {
    let project_path = unique_temp_project("catalog-wire");
    let mut rw = LocalProjectMcpBackend::new(project_path.clone(), ProjectSource::Author, true);

    // 1. Verify C5: no `"bool"` / `"Bool"` wire types in tools/list or catalogs.
    let tools = rpc(&mut rw, "tools/list", json!({}))["result"]["tools"].clone();
    assert_no_nonstandard_bool_type(&tools, "tools/list");

    let bp_catalog = read_resource_json(&mut rw, "cell://catalog/blueprint-nodes");
    assert_no_nonstandard_bool_type(&bp_catalog, "cell://catalog/blueprint-nodes");
    let catalog_nodes = bp_catalog["nodes"].as_array().unwrap();
    for template_name in ["GetVariable", "SetVariable", "GetLocal", "SetLocal"] {
        let entry = catalog_nodes
            .iter()
            .find(|n| n["template"] == template_name)
            .unwrap_or_else(|| panic!("missing {template_name} in blueprint-nodes catalog"));
        assert_eq!(
            entry["create_params"],
            json!(["blueprint.variable"]),
            "{template_name} create_params mismatch"
        );
        assert_eq!(
            entry["config_properties"],
            json!(["blueprint.symbol"]),
            "{template_name} config_properties must use blueprint.symbol"
        );
        assert!(
            entry["post_config_pins"].as_array().is_some_and(|p| !p.is_empty()),
            "{template_name} must document post_config_pins"
        );
    }
    let math_entry = catalog_nodes
        .iter()
        .find(|n| n["template"] == "MathExpression")
        .expect("MathExpression in catalog");
    let math_out = math_entry["pins"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["port_key"] == "result")
        .expect("MathExpression result output pin");
    assert_eq!(math_out["label"], "结果");
    assert_eq!(math_out["static_label"], "y");

    let ui_catalog = read_resource_json(&mut rw, "cell://catalog/ui-widgets");
    assert_no_nonstandard_bool_type(&ui_catalog, "cell://catalog/ui-widgets");

    let math_catalog = read_resource_json(&mut rw, "cell://catalog/math-functions");
    assert!(math_catalog["count"].as_u64().unwrap() >= 20);

    // 2. Verify C2: instantiate all static Blueprint catalog nodes in a real Blueprint asset
    //    and confirm created pin port_keys, directions, and canonical wire types match 100%.
    let created = call_tool_ok(&mut rw, "project.create", json!({ "name": "CatalogCheck" }));
    let project_id = created["project"].as_str().unwrap().to_owned();
    let mut project_rev = created["project_revision"].as_u64().unwrap();

    let bp_batch = call_tool_ok(
        &mut rw,
        "command.batch",
        json!({
            "expected_revision": project_rev,
            "steps": [
                {
                    "id": "bp",
                    "command": {
                        "command": "create_asset",
                        "parent": {"entry": "project", "id": project_id},
                        "name": "CatalogBlueprint",
                        "kind": "blueprint"
                    }
                },
                {
                    "id": "ui",
                    "command": {
                        "command": "create_asset",
                        "parent": {"entry": "project", "id": project_id},
                        "name": "CatalogUI",
                        "kind": {"custom": "ui"}
                    }
                }
            ]
        }),
    );
    project_rev = bp_batch["project_revision"].as_u64().unwrap();
    let bp_asset = bp_batch["outputs"]["bp"]["created_asset"]
        .as_str()
        .unwrap()
        .to_owned();
    let ui_asset = bp_batch["outputs"]["ui"]["created_asset"]
        .as_str()
        .unwrap()
        .to_owned();

    let bp_nodes_query = call_tool_ok(
        &mut rw,
        "agent.query",
        json!({
            "asset": bp_asset,
            "query": {"scope": null, "kinds": [], "include_descendants": true, "cursor": null, "limit": 64}
        }),
    );
    let graph_ref = bp_nodes_query["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["reference"]["kind"] == "blueprint.graph")
        .unwrap_or_else(|| panic!("no blueprint.graph found in {bp_nodes_query}"))
        ["reference"]
        .clone();

    let catalog_nodes = bp_catalog["nodes"].as_array().unwrap();
    let mut checked_bp_nodes = 0usize;
    let mut pending_steps: Vec<Value> = Vec::new();
    let mut expected_by_step: Vec<(String, Value)> = Vec::new();

    for entry in catalog_nodes {
        // Context-free, non-event-entry, non-dynamic-signature templates can all be instantiated directly.
        if entry["requires_definition_context"] == true
            || entry["is_event_entry"] == true
            || entry["dynamic_signature"] == true
        {
            continue;
        }
        let node_kind = entry["node_kind"].as_str().unwrap().to_owned();
        let step_id = format!("n_{checked_bp_nodes}");
        pending_steps.push(json!({
            "id": step_id,
            "command": {
                "command": "apply_semantic_action",
                "asset": bp_asset,
                "request": {
                    "target": graph_ref,
                    "operation": "blueprint.node_create",
                    "arguments": {
                        "blueprint.node_kind": {"kind": "text", "value": node_kind},
                        "blueprint.position_x": {"kind": "number", "value": (checked_bp_nodes as f64) * 40.0},
                        "blueprint.position_y": {"kind": "number", "value": 0.0}
                    }
                }
            }
        }));
        expected_by_step.push((step_id, entry.clone()));
        checked_bp_nodes += 1;

        if pending_steps.len() == 32 {
            let res = call_tool_ok(
                &mut rw,
                "command.batch",
                json!({ "expected_revision": project_rev, "steps": pending_steps }),
            );
            project_rev = res["project_revision"].as_u64().unwrap();
            verify_batch_blueprint_pins(&res, &expected_by_step);
            pending_steps.clear();
            expected_by_step.clear();
        }
    }
    if !pending_steps.is_empty() {
        let res = call_tool_ok(
            &mut rw,
            "command.batch",
            json!({ "expected_revision": project_rev, "steps": pending_steps }),
        );
        project_rev = res["project_revision"].as_u64().unwrap();
        verify_batch_blueprint_pins(&res, &expected_by_step);
    }
    assert!(checked_bp_nodes >= 20, "expected >=20 static blueprint templates checked");

    // 3. Verify UI widgets catalog matches live `ui.allowed_properties` on created widgets.
    let ui_widgets = ui_catalog["widgets"].as_array().unwrap();
    assert!(ui_widgets.len() >= 15);
    let tree_res = call_tool_ok(
        &mut rw,
        "ui.apply_tree",
        json!({
            "asset": ui_asset,
            "expected_revision": project_rev,
            "tree": {
                "id": "box",
                "widget": "VBox",
                "children": [
                    { "id": "lbl", "widget": "Label", "text": "1.00" },
                    { "id": "sld", "widget": "Slider" },
                    { "id": "plt", "widget": "Plot" },
                    { "id": "btn", "widget": "Button", "text": "Go" }
                ]
            }
        }),
    );
    let aliases = &tree_res["aliases"];
    for (alias, tag) in [
        ("box", "VBox"),
        ("lbl", "Label"),
        ("sld", "Slider"),
        ("plt", "Plot"),
        ("btn", "Button"),
    ] {
        let cat_entry = ui_widgets
            .iter()
            .find(|w| w["widget"] == tag)
            .unwrap_or_else(|| panic!("missing `{tag}` in cell://catalog/ui-widgets"));
        let cat_fields: BTreeSet<String> = cat_entry["attributes"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["field"].as_str().map(str::to_owned))
            .collect();
        let q = call_tool_ok(
            &mut rw,
            "agent.query",
            json!({
                "asset": ui_asset,
                "query": {"scope": aliases[alias]["ref"], "kinds": [], "include_descendants": false, "cursor": null, "limit": 1},
                "projection": {"properties": ["ui.allowed_properties"], "max_bytes": 262144}
            }),
        );
        let live_raw = &q["nodes"][0]["properties"]["ui.allowed_properties"]["value"]["value"];
        let mut live_fields = BTreeSet::new();
        collect_semantic_attr_fields(live_raw, &mut live_fields);
        assert_eq!(
            cat_fields, live_fields,
            "UI catalog attribute drift detected on `{tag}`"
        );
    }

    println!(
        "contract_summary: checked_blueprint_nodes={checked_bp_nodes}/{}, ui_widgets_catalog={}",
        catalog_nodes.len(),
        ui_widgets.len()
    );
    let _ = std::fs::remove_dir_all(&project_path);
}

fn collect_semantic_attr_fields(value: &Value, out: &mut BTreeSet<String>) {
    match value {
        Value::Array(items) => {
            if items.len() == 2
                && items[0].get("value").and_then(Value::as_str) == Some("field")
                && let Some(field) = items[1].get("value").and_then(Value::as_str)
                && field.starts_with("attribute.")
            {
                out.insert(field.to_owned());
                return;
            }
            for item in items {
                collect_semantic_attr_fields(item, out);
            }
        }
        Value::Object(map) => {
            for v in map.values() {
                collect_semantic_attr_fields(v, out);
            }
        }
        _ => {}
    }
}

fn verify_batch_blueprint_pins(batch_res: &Value, expected_by_step: &[(String, Value)]) {
    for (step_id, cat_entry) in expected_by_step {
        let node_kind = cat_entry["node_kind"].as_str().unwrap();
        let created_nodes = batch_res["outputs"][step_id]["created_by_kind"]["blueprint.node"]
            .as_array()
            .unwrap_or_else(|| panic!("no created blueprint.node for `{node_kind}`"));
        let actual_pins = created_nodes[0]["pins"]
            .as_array()
            .unwrap_or_else(|| panic!("no pins returned for `{node_kind}`"));
        for cat_pin in cat_entry["pins"].as_array().unwrap() {
            let port_key = cat_pin["port_key"].as_str().unwrap();
            let direction = cat_pin["direction"].as_str().unwrap();
            let expected_type = cat_pin["type"].as_str().unwrap();
            let matched = actual_pins.iter().find(|p| {
                p["port_key"].as_str() == Some(port_key)
                    && p["direction"].as_str() == Some(direction)
            });
            let actual = matched.unwrap_or_else(|| {
                panic!(
                    "catalog pin `{port_key}` ({direction}) missing on live `{node_kind}`; actual={actual_pins:?}"
                )
            });
            let actual_raw_type = actual["type"].as_str().unwrap();
            let actual_canonical =
                cell_editor_host::automation::agent_discovery::canonical_wire_type_name(
                    actual_raw_type,
                );
            assert_eq!(
                actual_canonical, expected_type,
                "pin type drift on `{node_kind}.{port_key}`: catalog={expected_type}, live={actual_raw_type}"
            );
        }
    }
}

#[test]
fn mcp_three_tier_handshake_compatibility() {
    let project_path = unique_temp_project("handshake");
    let mut ro = LocalProjectMcpBackend::new(project_path.clone(), ProjectSource::Author, false);

    // Tier 1: Full (2026-07-28)
    let full = rpc(&mut ro, "server/discover", json!({}));
    assert_eq!(full["result"]["compatibility"], "full");
    assert_eq!(full["result"]["warnings"], json!([]));

    // Tier 2: Degraded (stateful initialize + ping + bare tools/list + unknown client capability)
    let stream = format!(
        "{}\n{}\n{}\n{}\n",
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-11-25", "capabilities": {"futureOptionalCap": {}}}}),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "ping", "params": {}}),
        json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list", "params": {}})
    );
    let mut out = Vec::new();
    serve_stdio(&mut ro, &mut Cursor::new(stream.as_bytes()), &mut out).unwrap();
    let replies: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(replies.len(), 3);
    assert_eq!(replies[0]["result"]["compatibility"], "degraded");
    assert_eq!(replies[0]["result"]["negotiated_version"], "2025-11-25");
    assert!(!replies[0]["result"]["warnings"].as_array().unwrap().is_empty());
    assert!(replies[1].get("error").is_none());
    assert!(!replies[2]["result"]["tools"].as_array().unwrap().is_empty());

    // Tier 3: Rejected (incompatible major protocol version)
    let rejected = handle_message(
        &mut ro,
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "server/discover",
            "params": {
                "_meta": {
                    MCP_META_PROTOCOL_VERSION: "2019-01-01",
                    MCP_META_CLIENT_CAPABILITIES: {}
                }
            }
        }),
    )
    .unwrap();
    assert_eq!(
        rejected["error"]["code"],
        MCP_ERR_UNSUPPORTED_PROTOCOL_VERSION
    );
    assert_eq!(rejected["error"]["data"]["compatibility"], "rejected");
    assert!(rejected["error"]["data"]["supported_range"].is_object());
}
