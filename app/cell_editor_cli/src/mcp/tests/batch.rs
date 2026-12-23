use super::{handle_message, tool_error, unique_temp_project};
use crate::args::ProjectSource;
use crate::mcp::*;
use serde_json::{Value, json};

#[test]
fn local_mcp_ui_apply_tree_builds_nested_frame_tree_properties_stylesheet_and_renders() {
    let project_path = unique_temp_project("ui-apply-tree");
    let mut rw = LocalProjectMcpBackend::new(project_path.clone(), ProjectSource::Author, true);

    // 1. Verify tools/list exposes ui.apply_tree & command.batch when writable, and hides them when read-only.
    let tools = handle_message(
        &mut rw,
        json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
    )
    .unwrap();
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(names.contains(&"ui.apply_tree"), "{names:?}");
    assert!(names.contains(&"command.batch"), "{names:?}");

    let mut ro = LocalProjectMcpBackend::new(project_path.clone(), ProjectSource::Author, false);
    let ro_tools = handle_message(
        &mut ro,
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
    )
    .unwrap();
    let ro_names: Vec<&str> = ro_tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(!ro_names.contains(&"ui.apply_tree"));
    assert!(!ro_names.contains(&"command.batch"));

    // 2. Create project + UI asset.
    let created = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {"name": "project.create", "arguments": {"name": "Declarative UI Tree"}}
        }),
    )
    .unwrap();
    assert_eq!(created["result"]["isError"], false, "{created}");
    let info: Value = serde_json::from_str(
        created["result"]["content"][0]["text"].as_str().unwrap(),
    )
    .unwrap();
    let project_id = info["project"].as_str().unwrap().to_string();
    let mut project_rev = info["project_revision"].as_u64().unwrap();

    let ui_create = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "command.execute",
                "arguments": {
                    "expected_revision": project_rev,
                    "command_id": format!("projectcmd:{}", uuid::Uuid::new_v4()),
                    "command": {
                        "command": "create_asset",
                        "parent": {"entry": "project", "id": project_id},
                        "name": "CoursewareUI",
                        "kind": {"custom": "ui"}
                    }
                }
            }
        }),
    )
    .unwrap();
    assert_eq!(ui_create["result"]["isError"], false, "{ui_create}");
    let ui_create_body: Value = serde_json::from_str(
        ui_create["result"]["content"][0]["text"].as_str().unwrap(),
    )
    .unwrap();
    project_rev = ui_create_body["project_revision"].as_u64().unwrap();

    let listed = handle_message(
        &mut rw,
        json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "asset.list", "arguments": {}}}),
    )
    .unwrap();
    let list_body: Value = serde_json::from_str(
        listed["result"]["content"][0]["text"].as_str().unwrap(),
    )
    .unwrap();
    let ui_asset = list_body["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["kind"] == json!({"custom": "ui"}))
        .and_then(|a| a["id"].as_str().or_else(|| a["asset"].as_str()))
        .expect("created UI asset")
        .to_string();

    // 3. Build an entire nested UI layout (including Frame -> VBox auto replace_content, plain-value properties, and stylesheet) in ONE call!
    let applied = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": {
                "name": "ui.apply_tree",
                "arguments": {
                    "asset": ui_asset,
                    "expected_revision": project_rev,
                    "stylesheet": "Frame { background-color: #111827; }",
                    "tree": {
                        "id": "main_split",
                        "widget": "HBox",
                        "children": [
                            {
                                "id": "controls_card",
                                "widget": "Frame",
                                "children": [
                                    {
                                        "id": "controls_col",
                                        "widget": "VBox",
                                        "children": [
                                            {
                                                "id": "title",
                                                "widget": "Typography",
                                                "text": "Quadratic Explorer"
                                            },
                                            {
                                                "id": "slider_a",
                                                "widget": "Slider",
                                                "properties": {
                                                    "attribute.min": -3,
                                                    "attribute.max": 3,
                                                    "attribute.step": 0.1,
                                                    "attribute.value": 1
                                                }
                                            },
                                            {
                                                "id": "hidden_note",
                                                "widget": "Label",
                                                "text": "Note",
                                                "visible": false
                                            }
                                        ]
                                    }
                                ]
                            },
                            {
                                "id": "curve_plot",
                                "widget": "Plot"
                            }
                        ]
                    }
                }
            }
        }),
    )
    .unwrap();
    assert_eq!(applied["result"]["isError"], false, "{applied}");
    let body: Value = serde_json::from_str(
        applied["result"]["content"][0]["text"].as_str().unwrap(),
    )
    .unwrap();
    assert_eq!(body["created_widgets"], 7, "{body}");
    assert_eq!(body["applied_property_edits"], 7, "{body}");
    assert_eq!(body["stylesheet_applied"], true, "{body}");
    let aliases = body["aliases"].as_object().unwrap();
    for key in [
        "main_split",
        "controls_card",
        "controls_col",
        "title",
        "slider_a",
        "hidden_note",
        "curve_plot",
    ] {
        assert!(aliases.contains_key(key), "missing alias `{key}` in {aliases:?}");
        assert_eq!(aliases[key]["ref"]["kind"], "ui.widget");
    }

    // 4. Verify preview.screenshot renders all widgets cleanly.
    let shot = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": {
                "name": "preview.screenshot",
                "arguments": {
                    "asset": ui_asset,
                    "width": 800,
                    "height": 480,
                    "theme": "dark",
                    "include_widgets": true
                }
            }
        }),
    )
    .unwrap();
    assert_eq!(shot["result"]["isError"], false, "{shot}");
    let widgets = shot["result"]["structuredContent"]["widgets"]
        .as_array()
        .unwrap();
    for tag in ["HBox", "Frame", "VBox", "Typography", "Slider", "Plot"] {
        assert!(
            widgets.iter().any(|w| w["tag"] == tag),
            "missing rendered tag {tag} in {widgets:?}"
        );
    }

    let _ = std::fs::remove_dir_all(&project_path);
}

#[test]
fn local_mcp_command_batch_chains_revisions_symbolic_refs_and_rejects_forward_refs() {
    let project_path = unique_temp_project("command-batch");
    let mut rw = LocalProjectMcpBackend::new(project_path.clone(), ProjectSource::Author, true);

    let created = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {"name": "project.create", "arguments": {"name": "Command Batch Test"}}
        }),
    )
    .unwrap();
    assert_eq!(created["result"]["isError"], false, "{created}");
    let info: Value = serde_json::from_str(
        created["result"]["content"][0]["text"].as_str().unwrap(),
    )
    .unwrap();
    let project_id = info["project"].as_str().unwrap().to_string();
    let project_rev = info["project_revision"].as_u64().unwrap();

    // 1. Forward reference must be rejected BEFORE any write executes.
    let bad_batch = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "command.batch",
                "arguments": {
                    "expected_revision": project_rev,
                    "steps": [
                        {
                            "id": "first",
                            "command": {
                                "command": "rename_entry",
                                "target": {"entry": "asset", "id": "${second:/created_asset}"},
                                "name": "Bad"
                            }
                        },
                        {
                            "id": "second",
                            "command": {
                                "command": "create_asset",
                                "parent": {"entry": "project", "id": project_id},
                                "name": "NeverCreated",
                                "kind": {"custom": "ui"}
                            }
                        }
                    ]
                }
            }
        }),
    )
    .unwrap();
    assert_eq!(bad_batch["result"]["isError"], true, "{bad_batch}");
    assert_eq!(
        tool_error(&bad_batch)["code"],
        "invalid_request"
    );

    // 2. Execute a multi-step batch: create UI asset -> rename it via ${ui:/created_asset} -> set entrypoint via $ref -> save_all!
    let batch = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "command.batch",
                "arguments": {
                    "expected_revision": project_rev,
                    "steps": [
                        {
                            "id": "ui",
                            "command": {
                                "command": "create_asset",
                                "parent": {"entry": "project", "id": project_id},
                                "name": "DraftUI",
                                "kind": {"custom": "ui"}
                            }
                        },
                        {
                            "id": "rename",
                            "command": {
                                "command": "rename_entry",
                                "target": {"entry": "asset", "id": "${ui:/created_asset}"},
                                "name": "CoursewareUI"
                            }
                        },
                        {
                            "id": "entry",
                            "command": {
                                "command": "set_entrypoint",
                                "role": "main",
                                "asset": {"$ref": "ui", "$path": "/created_asset"}
                            }
                        },
                        {
                            "id": "save",
                            "command": {
                                "command": "save_all"
                            }
                        }
                    ]
                }
            }
        }),
    )
    .unwrap();
    assert_eq!(batch["result"]["isError"], false, "{batch}");
    let body: Value = serde_json::from_str(
        batch["result"]["content"][0]["text"].as_str().unwrap(),
    )
    .unwrap();
    assert_eq!(body["completed_steps"], 4, "{body}");
    assert_eq!(body["dirty"], false, "{body}");
    let ui_asset = body["outputs"]["ui"]["created_asset"]
        .as_str()
        .expect("created_asset in outputs.ui")
        .to_string();
    let next_rev = body["project_revision"].as_u64().unwrap();
    assert!(next_rev > project_rev);

    // 3. Chain semantic actions inside command.batch with auto request_id & document_revision + $ref!
    let queried = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "agent.query",
                "arguments": {
                    "asset": ui_asset,
                    "query": {
                        "scope": null,
                        "kinds": [],
                        "include_descendants": true,
                        "cursor": null,
                        "limit": 16
                    }
                }
            }
        }),
    )
    .unwrap();
    let q_body: Value = serde_json::from_str(
        queried["result"]["content"][0]["text"].as_str().unwrap(),
    )
    .unwrap();
    let root_ref = q_body["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["reference"]["kind"] == "ui.widget")
        .unwrap()["reference"]
        .clone();

    let sem_batch = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "command.batch",
                "arguments": {
                    "expected_revision": next_rev,
                    "steps": [
                        {
                            "id": "vbox",
                            "command": {
                                "command": "apply_semantic_action",
                                "asset": ui_asset,
                                "request": {
                                    "target": root_ref,
                                    "operation": "ui.widget_create",
                                    "arguments": {
                                        "ui.widget_kind": {"kind": "text", "value": "VBox"},
                                        "ui.name": {"kind": "text", "value": "BatchBox"}
                                    }
                                }
                            }
                        },
                        {
                            "id": "child_label",
                            "command": {
                                "command": "apply_semantic_action",
                                "asset": ui_asset,
                                "request": {
                                    "target": {"$ref": "vbox", "$path": "/created_by_kind/ui.widget/0/ref"},
                                    "operation": "ui.widget_create",
                                    "arguments": {
                                        "ui.widget_kind": {"kind": "text", "value": "Label"},
                                        "ui.name": {"kind": "text", "value": "BatchLabel"}
                                    }
                                }
                            }
                        },
                        {
                            "id": "set_text",
                            "command": {
                                "command": "apply_semantic_action",
                                "asset": ui_asset,
                                "request": {
                                    "target": {"$ref": "child_label", "$path": "/created_by_kind/ui.widget/0/ref"},
                                    "operation": "ui.property_set",
                                    "arguments": {
                                        "ui.property_name": {"kind": "text", "value": "text"},
                                        "ui.property_value": {"kind": "text", "value": "Created via command.batch"}
                                    }
                                }
                            }
                        }
                    ]
                }
            }
        }),
    )
    .unwrap();
    assert_eq!(sem_batch["result"]["isError"], false, "{sem_batch}");
    let sem_body: Value = serde_json::from_str(
        sem_batch["result"]["content"][0]["text"].as_str().unwrap(),
    )
    .unwrap();
    assert_eq!(sem_body["completed_steps"], 3, "{sem_body}");
    assert!(sem_body["outputs"]["child_label"]["created_by_kind"]["ui.widget"][0]["id"].is_string());

    let _ = std::fs::remove_dir_all(&project_path);
}

#[test]
fn local_mcp_catalogs_recipes_atomic_batch_rollback_and_history_undo_redo() {
    let project_path = unique_temp_project("p0-catalog-atomic-undo");
    let mut rw = LocalProjectMcpBackend::new(
        project_path.clone(),
        ProjectSource::Author,
        true,
    );

    // 1. Verify catalog resources & fixed quickstart recipes.
    let res_list = handle_message(&mut rw, json!({"jsonrpc": "2.0", "id": 1, "method": "resources/list"}))
        .unwrap();
    let uris: Vec<&str> = res_list["result"]["resources"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["uri"].as_str())
        .collect();
    assert!(uris.contains(&"cell://catalog/math-functions"), "{uris:?}");
    assert!(uris.contains(&"cell://catalog/blueprint-nodes"), "{uris:?}");

    let math_res = handle_message(&mut rw, json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "resources/read",
            "params": {"uri": "cell://catalog/math-functions"}
        }))
        .unwrap();
    let math_json: Value =
        serde_json::from_str(math_res["result"]["contents"][0]["text"].as_str().unwrap()).unwrap();
    let fn_names: Vec<&str> = math_json["functions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["name"].as_str())
        .collect();
    for expected in ["abs", "min", "max", "clamp", "sqrt", "pow"] {
        assert!(fn_names.contains(&expected), "missing {expected} in {fn_names:?}");
    }

    let nodes_res = handle_message(&mut rw, json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "resources/read",
            "params": {"uri": "cell://catalog/blueprint-nodes"}
        }))
        .unwrap();
    let nodes_json: Value =
        serde_json::from_str(nodes_res["result"]["contents"][0]["text"].as_str().unwrap()).unwrap();
    let nodes = nodes_json["nodes"].as_array().unwrap();
    assert!(nodes.iter().any(|n| n["template"] == "MathExpression"));
    assert!(nodes.iter().any(|n| {
        n["pins"]
            .as_array()
            .is_some_and(|pins| pins.iter().any(|p| p["direction"] == "input" || p["direction"] == "output"))
    }));

    let recipe_res = handle_message(&mut rw, json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "resources/read",
            "params": {"uri": "cell://recipes/quickstart"}
        }))
        .unwrap();
    let recipe_text = recipe_res["result"]["contents"][0]["text"].as_str().unwrap();
    assert!(!recipe_text.contains("\"behavior.variable\""), "stale kind still in recipes");
    assert!(recipe_text.contains("blueprint.variable"));

    // 2. Verify history.undo and history.redo are exposed in tools/list.
    let tools = handle_message(&mut rw, json!({"jsonrpc": "2.0", "id": 5, "method": "tools/list"}))
        .unwrap();
    let tool_names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(tool_names.contains(&"history.undo"), "{tool_names:?}");
    assert!(tool_names.contains(&"history.redo"), "{tool_names:?}");

    // 3. Create project + UI asset + initial label via ui.apply_tree.
    let created = handle_message(&mut rw, json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": {"name": "project.create", "arguments": {"name": "P0AtomicProject"}}
        }))
        .unwrap();
    assert_eq!(created["result"]["isError"], false, "{created}");
    let created_body: Value =
        serde_json::from_str(created["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let project_id = created_body["project"].as_str().unwrap().to_owned();

    let asset_res = handle_message(&mut rw, json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": {
                "name": "command.batch",
                "arguments": {
                    "expected_revision": 0,
                    "steps": [{
                        "id": "ui",
                        "command": {
                            "command": "create_asset",
                            "parent": {"entry": "project", "id": project_id},
                            "name": "AtomicUI",
                            "kind": {"custom": "ui"}
                        }
                    }]
                }
            }
        }))
        .unwrap();
    assert_eq!(asset_res["result"]["isError"], false, "{asset_res}");
    let asset_body: Value =
        serde_json::from_str(asset_res["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let ui_asset = asset_body["outputs"]["ui"]["created_asset"].as_str().unwrap().to_owned();
    let rev = asset_body["project_revision"].as_u64().unwrap();

    let tree_res = handle_message(&mut rw, json!({
            "jsonrpc": "2.0",
            "id": 8,
            "method": "tools/call",
            "params": {
                "name": "ui.apply_tree",
                "arguments": {
                    "asset": ui_asset,
                    "expected_revision": rev,
                    "tree": {
                        "id": "box",
                        "widget": "VBox",
                        "children": [{
                            "id": "lbl",
                            "widget": "Label",
                            "text": "Initial"
                        }]
                    }
                }
            }
        }))
        .unwrap();
    assert_eq!(tree_res["result"]["isError"], false, "{tree_res}");
    let tree_body: Value =
        serde_json::from_str(tree_res["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let rev = tree_body["project_revision"].as_u64().unwrap();
    let lbl_ref = tree_body["aliases"]["lbl"]["ref"].clone();

    // 4. Atomic command.batch rollback: step 0 edits label text, step 1 fails -> step 0 must revert.
    let fail_batch = handle_message(&mut rw, json!({
            "jsonrpc": "2.0",
            "id": 9,
            "method": "tools/call",
            "params": {
                "name": "command.batch",
                "arguments": {
                    "expected_revision": rev,
                    "atomic": true,
                    "steps": [
                        {
                            "id": "rename_lbl",
                            "command": {
                                "command": "apply_semantic_action",
                                "asset": ui_asset,
                                "request": {
                                    "target": lbl_ref,
                                    "operation": "ui.property_set",
                                    "arguments": {
                                        "ui.property_name": {"kind": "text", "value": "text"},
                                        "ui.property_value": {"kind": "text", "value": "ShouldRollBack"}
                                    }
                                }
                            }
                        },
                        {
                            "id": "bad_op",
                            "command": {
                                "command": "apply_semantic_action",
                                "asset": ui_asset,
                                "request": {
                                    "target": lbl_ref,
                                    "operation": "ui.nonexistent_operation",
                                    "arguments": {}
                                }
                            }
                        }
                    ]
                }
            }
        }))
        .unwrap();
    assert_eq!(fail_batch["result"]["isError"], true, "{fail_batch}");
    let err_text = fail_batch["result"]["content"][0]["text"].as_str().unwrap();
    assert!(err_text.contains("atomic rollback reverted 1 document step(s)"), "{err_text}");

    // Confirm label text is still "Initial" after atomic rollback.
    let q_after_rb = handle_message(&mut rw, json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": {
                "name": "agent.query",
                "arguments": {
                    "asset": ui_asset,
                    "query": {"scope": lbl_ref, "kinds": [], "include_descendants": true, "cursor": null, "limit": 32},
                    "projection": {"properties": ["ui.text", "ui.properties"]}
                }
            }
        }))
        .unwrap();
    assert_eq!(q_after_rb["result"]["isError"], false, "{q_after_rb}");
    let q_text = q_after_rb["result"]["content"][0]["text"].as_str().unwrap();
    assert!(q_text.contains("Initial"), "{q_text}");
    assert!(!q_text.contains("ShouldRollBack"), "{q_text}");

    // 5. Edit label text, then test local history.undo and history.redo.
    let info = handle_message(&mut rw, json!({
            "jsonrpc": "2.0",
            "id": 11,
            "method": "resources/read",
            "params": {"uri": "cell://project/info"}
        }))
        .unwrap();
    let info_json: Value =
        serde_json::from_str(info["result"]["contents"][0]["text"].as_str().unwrap()).unwrap();
    let rev = info_json["project_revision"].as_u64().unwrap();

    let edit_ok = handle_message(&mut rw, json!({
            "jsonrpc": "2.0",
            "id": 12,
            "method": "tools/call",
            "params": {
                "name": "command.batch",
                "arguments": {
                    "expected_revision": rev,
                    "steps": [{
                        "id": "set_v2",
                        "command": {
                            "command": "apply_semantic_action",
                            "asset": ui_asset,
                            "request": {
                                "target": lbl_ref,
                                "operation": "ui.property_set",
                                "arguments": {
                                    "ui.property_name": {"kind": "text", "value": "text"},
                                    "ui.property_value": {"kind": "text", "value": "Version2"}
                                }
                            }
                        }
                    }]
                }
            }
        }))
        .unwrap();
    assert_eq!(edit_ok["result"]["isError"], false, "{edit_ok}");

    let undo_res = handle_message(&mut rw, json!({
            "jsonrpc": "2.0",
            "id": 13,
            "method": "tools/call",
            "params": {
                "name": "history.undo",
                "arguments": {"asset": ui_asset}
            }
        }))
        .unwrap();
    assert_eq!(undo_res["result"]["isError"], false, "{undo_res}");

    let redo_res = handle_message(&mut rw, json!({
            "jsonrpc": "2.0",
            "id": 14,
            "method": "tools/call",
            "params": {
                "name": "history.redo",
                "arguments": {"asset": ui_asset}
            }
        }))
        .unwrap();
    assert_eq!(redo_res["result"]["isError"], false, "{redo_res}");

    let _ = std::fs::remove_dir_all(&project_path);
}
