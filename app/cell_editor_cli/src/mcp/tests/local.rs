use super::{handle_message, tool_error, unique_temp_project};
use crate::args::ProjectSource;
use crate::mcp::*;
use cell_editor_protocol::mcp::{MCP_META_SERVER_INFO, MCP_PROTOCOL_VERSION};
use serde_json::{Value, json};

#[test]
fn local_mcp_readonly_hides_and_blocks_write_tools_while_writable_creates_and_reads_project() {
    let project_path = unique_temp_project("lifecycle");

    // 1. Read-only MCP backend must NOT advertise write tools and must deny write calls.
    let mut ro =
        LocalProjectMcpBackend::new(project_path.clone(), ProjectSource::Author, false);
    let discover = handle_message(
        &mut ro,
        json!({"jsonrpc": "2.0", "id": 1, "method": "server/discover", "params": {}}),
    )
    .unwrap();
    assert_eq!(discover["result"]["resultType"], "complete");
    assert!(
        discover["result"]["supportedVersions"]
            .as_array()
            .unwrap()
            .contains(&json!(MCP_PROTOCOL_VERSION))
    );
    assert_eq!(discover["result"]["cacheScope"], "private");
    assert!(discover["result"]["_meta"][MCP_META_SERVER_INFO]["name"].is_string());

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
    assert!(ro_names.contains(&"editor.capabilities"));
    assert!(ro_names.contains(&"project.info"));
    assert!(ro_names.contains(&"document.query"));
    assert!(!ro_names.contains(&"project.create"));
    assert!(!ro_names.contains(&"command.execute"));
    assert!(!ro_names.contains(&"project.save"));

    let denied = handle_message(
        &mut ro,
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {"name": "project.create", "arguments": {"name": "Denied"}}
        }),
    )
    .unwrap();
    assert_eq!(denied["result"]["isError"], true);
    assert_eq!(
        tool_error(&denied)["code"],
        "permission_denied"
    );

    // 2. Writable MCP backend exposes write tools and creates/reads a real v3 document project without GUI.
    let mut rw = LocalProjectMcpBackend::new(project_path.clone(), ProjectSource::Author, true);
    let rw_tools = handle_message(
        &mut rw,
        json!({"jsonrpc": "2.0", "id": 4, "method": "tools/list"}),
    )
    .unwrap();
    let rw_names: Vec<&str> = rw_tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(rw_names.contains(&"project.create"));
    assert!(rw_names.contains(&"command.execute"));
    assert!(rw_names.contains(&"project.save"));

    let created = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {"name": "project.create", "arguments": {"name": "Headless MCP Demo"}}
        }),
    )
    .unwrap();
    assert_eq!(created["result"]["isError"], false, "{created}");

    let info = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": {"name": "project.info", "arguments": {}}
        }),
    )
    .unwrap();
    assert_eq!(info["result"]["isError"], false, "{info}");

    let caps_res = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "resources/read",
            "params": {"uri": "cell://capabilities"}
        }),
    )
    .unwrap();
    let caps_text = caps_res["result"]["contents"][0]["text"].as_str().unwrap();
    let caps_json: Value = serde_json::from_str(caps_text).unwrap();
    assert_eq!(caps_json["host_kind"], "local_project");
    assert_eq!(caps_json["writable"], true);
    assert_eq!(caps_json["project_exists"], true);

    // 3. Saved source with --write still forbids writes (author-only writes).
    let mut saved_rw =
        LocalProjectMcpBackend::new(project_path.clone(), ProjectSource::Saved, true);
    let saved_tools = handle_message(
        &mut saved_rw,
        json!({"jsonrpc": "2.0", "id": 8, "method": "tools/list"}),
    )
    .unwrap();
    let saved_names: Vec<&str> = saved_tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(!saved_names.contains(&"command.execute"));

    let _ = std::fs::remove_dir_all(&project_path);
}

#[test]
fn local_writable_mcp_exposes_command_schema_and_writable_discover_capabilities() {
    let project_path = unique_temp_project("writable-discover");
    let mut rw = LocalProjectMcpBackend::new(project_path.clone(), ProjectSource::Author, true);

    let tools = handle_message(
        &mut rw,
        json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
    )
    .unwrap();
    let execute = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "command.execute")
        .expect("command.execute tool");
    let variants = execute["inputSchema"]["$defs"]["LocalDocumentProjectCommand"]["oneOf"]
        .as_array()
        .expect("command.execute LocalDocumentProjectCommand oneOf schema");
    assert_eq!(variants.len(), 8);
    let asset_kinds = execute["inputSchema"]["$defs"]["AssetKind"]["oneOf"][0]["enum"]
        .as_array()
        .expect("AssetKind enum schema");
    assert!(asset_kinds.iter().any(|kind| kind == "effect"));

    let created = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {"name": "project.create", "arguments": {"name": "MCP Scene Check"}}
        }),
    )
    .unwrap();
    assert_eq!(created["result"]["isError"], false, "{created}");
    let info_text = created["result"]["content"][0]["text"].as_str().unwrap();
    let info: Value = serde_json::from_str(info_text).unwrap();
    let project_id = info["project"].as_str().unwrap().to_string();
    let mut revision = info["project_revision"].as_u64().unwrap();

    for (idx, (name, kind)) in [
        ("MainScene", json!("scene")),
        ("MainEffect", json!("effect")),
        ("MainRecipe", json!({"custom": "cell.render_recipe"})),
    ]
    .into_iter()
    .enumerate()
    {
        let res = handle_message(
            &mut rw,
            json!({
                "jsonrpc": "2.0",
                "id": 10 + idx,
                "method": "tools/call",
                "params": {
                    "name": "command.execute",
                    "arguments": {
                        "expected_revision": revision,
                        "command_id": format!("projectcmd:{}", uuid::Uuid::new_v4()),
                        "command": {
                            "command": "create_asset",
                            "parent": {"entry": "project", "id": project_id},
                            "name": name,
                            "kind": kind
                        }
                    }
                }
            }),
        )
        .unwrap();
        assert_eq!(res["result"]["isError"], false, "{name}: {res}");
        let body: Value =
            serde_json::from_str(res["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        revision = body["revision"].as_u64().unwrap_or(revision + 1);
    }

    let listed = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 20,
            "method": "tools/call",
            "params": {"name": "asset.list", "arguments": {}}
        }),
    )
    .unwrap();
    assert_eq!(listed["result"]["isError"], false, "{listed}");
    let list_body: Value =
        serde_json::from_str(listed["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let scene_entry = list_body["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|asset| asset["kind"] == "scene")
        .expect("created scene asset");
    let scene_asset = scene_entry["id"]
        .as_str()
        .or_else(|| scene_entry["asset"].as_str())
        .expect("scene asset id")
        .to_string();

    let discover = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 21,
            "method": "tools/call",
            "params": {
                "name": "capabilities.discover",
                "arguments": {
                    "query": {
                        "schema_version": cell_semantics::SEMANTIC_SCHEMA_VERSION,
                        "asset": scene_asset,
                        "query": {
                            "scope": null,
                            "kinds": [],
                            "include_descendants": true,
                            "cursor": null,
                            "limit": 64
                        }
                    }
                }
            }
        }),
    )
    .unwrap();
    assert_eq!(discover["result"]["isError"], false, "{discover}");
    let discover_body: Value =
        serde_json::from_str(discover["result"]["content"][0]["text"].as_str().unwrap())
            .unwrap();
    assert_eq!(discover_body["access"], "writable");
    assert_eq!(discover_body["author_mode"], "writable");
    assert_eq!(discover_body["read_only"], false);
    assert!(
        !discover_body["schema"]["operations"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    let agent_caps = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 22,
            "method": "tools/call",
            "params": {"name": "agent.capabilities", "arguments": {}}
        }),
    )
    .unwrap();
    assert_eq!(agent_caps["result"]["isError"], false, "{agent_caps}");
    let agent_caps_body: Value =
        serde_json::from_str(agent_caps["result"]["content"][0]["text"].as_str().unwrap())
            .unwrap();
    assert_eq!(agent_caps_body["host_kind"], "local_project");
    assert_eq!(agent_caps_body["access"], "writable");
    assert_eq!(agent_caps_body["author_mode"], "writable");
    assert_eq!(agent_caps_body["writable"], true);
    assert_eq!(agent_caps_body["write_enabled"], true);
    assert_eq!(agent_caps_body["local_mcp_writable"], true);
    let eff_cmds = agent_caps_body["effective_authoring"]["commands"]
        .as_array()
        .expect("effective_authoring commands");
    let create_cmd = eff_cmds
        .iter()
        .find(|cmd| cmd["tag"] == "create_asset")
        .expect("create_asset capability");
    assert_eq!(create_cmd["supported"], true, "{create_cmd}");
    assert!(create_cmd["reason"].is_null(), "{create_cmd}");
    let semantic_cmd = eff_cmds
        .iter()
        .find(|cmd| cmd["tag"] == "apply_semantic_action")
        .expect("apply_semantic_action capability");
    assert_eq!(semantic_cmd["supported"], true, "{semantic_cmd}");
    assert!(semantic_cmd["reason"].is_null(), "{semantic_cmd}");

    let _ = std::fs::remove_dir_all(&project_path);
}

#[test]
fn local_mcp_supports_lightweight_agent_query_quickstart_recipes_and_command_id_schema() {
    let project_path = unique_temp_project("agent-query-recipes");
    let mut rw = LocalProjectMcpBackend::new(project_path.clone(), ProjectSource::Author, true);

    // 1. Verify tools/list exposes agent.query and complete command.execute schema ($defs/ProjectCommandId & AssetKind description).
    let tools = handle_message(
        &mut rw,
        json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
    )
    .unwrap();
    let tool_list = tools["result"]["tools"].as_array().unwrap();
    assert!(tool_list.iter().any(|t| t["name"] == "agent.query"));
    let execute = tool_list
        .iter()
        .find(|t| t["name"] == "command.execute")
        .expect("command.execute tool");
    let cmd_id_pattern = execute["inputSchema"]["$defs"]["ProjectCommandId"]["pattern"]
        .as_str()
        .expect("ProjectCommandId pattern");
    assert!(
        cmd_id_pattern.starts_with("^projectcmd:"),
        "{cmd_id_pattern}"
    );
    let asset_kind_desc = execute["inputSchema"]["$defs"]["AssetKind"]["description"]
        .as_str()
        .expect("AssetKind description");
    assert!(asset_kind_desc.contains("{\"custom\": \"ui\"}"), "{asset_kind_desc}");

    // 2. Verify cell://recipes/quickstart is listed and readable with all 6 recipes.
    let resources = handle_message(
        &mut rw,
        json!({"jsonrpc": "2.0", "id": 2, "method": "resources/list"}),
    )
    .unwrap();
    let uris: Vec<&str> = resources["result"]["resources"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["uri"].as_str())
        .collect();
    assert!(uris.contains(&"cell://recipes/quickstart"), "{uris:?}");

    let recipe_res = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "resources/read",
            "params": {"uri": "cell://recipes/quickstart"}
        }),
    )
    .unwrap();
    let recipe_text = recipe_res["result"]["contents"][0]["text"].as_str().unwrap();
    let recipe_json: Value = serde_json::from_str(recipe_text).unwrap();
    let recipes = recipe_json["recipes"].as_object().unwrap();
    for key in [
        "create_ui_asset",
        "lightweight_query",
        "slider_attributes",
        "variable_initial_value",
        "plot_curve_with_parameters",
        "event_handler_and_graph_actions",
        "headless_ui_preview",
        "select_zero_guard",
        "ui_style_class_switching",
        "ui_edit_confirmed_coupled_sliders",
        "ui_property_binding",
        "plot_dynamic_annotations",
    ] {
        assert!(recipes.contains_key(key), "missing recipe {key}");
    }
    // Every apply_semantic_action recipe request MUST deserialize cleanly into SemanticActionRequest.
    for key in [
        "slider_attributes",
        "variable_initial_value",
        "plot_curve_with_parameters",
        "event_handler_and_graph_actions",
        "ui_edit_confirmed_coupled_sliders",
    ] {
        let req = &recipes[key]["arguments"]["command"]["request"];
        let parsed: Result<cell_semantics::SemanticActionRequest, _> =
            serde_json::from_value(req.clone());
        assert!(
            parsed.is_ok(),
            "recipe `{key}` request failed SemanticActionRequest deserialization: {:?} — raw: {req}",
            parsed.err()
        );
    }

    // Contract assertions preventing recipe & catalog drift.
    let var_args = &recipes["variable_initial_value"]["arguments"]["command"]["request"]["arguments"];
    assert_eq!(var_args["behavior.type"]["value"], json!("number"));
    assert!(var_args.get("behavior.value").is_some(), "missing behavior.value: {var_args}");
    assert!(var_args.get("behavior.initial_value").is_none(), "stale behavior.initial_value: {var_args}");

    let graph_actions = recipes["event_handler_and_graph_actions"]["arguments"]["command"]["request"]["arguments"]["behavior.actions"]["value"]
        .as_array()
        .unwrap();
    let local_ref_args = graph_actions
        .iter()
        .find(|a| a["value"]["behavior.operation"]["value"] == json!("behavior.local_reference_create"))
        .expect("missing local_reference_create step")["value"]["behavior.arguments"]["value"]
        .clone();
    assert!(local_ref_args.get("behavior.local_kind").is_none(), "stale behavior.local_kind: {local_ref_args}");
    for required in ["behavior.name", "blueprint.position_x", "blueprint.position_y"] {
        assert!(local_ref_args.get(required).is_some(), "missing {required}: {local_ref_args}");
    }

    let nodes_res = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 31,
            "method": "resources/read",
            "params": {"uri": "cell://catalog/blueprint-nodes"}
        }),
    )
    .unwrap();
    let nodes_json: Value =
        serde_json::from_str(nodes_res["result"]["contents"][0]["text"].as_str().unwrap()).unwrap();
    let node_kinds: Vec<&str> = nodes_json["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|n| n["node_kind"].as_str())
        .collect();
    assert!(node_kinds.contains(&"blueprint.math.expression"));
    assert!(node_kinds.contains(&"blueprint.text.append"));

    // 3. Create project + UI asset and compare agent.query payload size vs capabilities.discover.
    let created = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {"name": "project.create", "arguments": {"name": "Lightweight Query Demo"}}
        }),
    )
    .unwrap();
    assert_eq!(created["result"]["isError"], false, "{created}");
    let info: Value = serde_json::from_str(created["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let project_id = info["project"].as_str().unwrap().to_string();
    let revision = info["project_revision"].as_u64().unwrap();

    let ui_create = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "command.execute",
                "arguments": {
                    "expected_revision": revision,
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

    let listed = handle_message(
        &mut rw,
        json!({"jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": {"name": "asset.list", "arguments": {}}}),
    )
    .unwrap();
    let list_body: Value = serde_json::from_str(listed["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let ui_asset = list_body["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["kind"] == json!({"custom": "ui"}))
        .and_then(|a| a["id"].as_str().or_else(|| a["asset"].as_str()))
        .expect("created UI asset")
        .to_string();

    let projected = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 7,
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
                        "limit": 64
                    }
                }
            }
        }),
    )
    .unwrap();
    assert_eq!(projected["result"]["isError"], false, "{projected}");
    let projected_text = projected["result"]["content"][0]["text"].as_str().unwrap();
    let projected_body: Value = serde_json::from_str(projected_text).unwrap();
    assert!(projected_body.get("schema").is_none() || projected_body["schema"].is_null());
    assert!(projected_body.get("document_revision").is_some());
    assert!(projected_body.get("project_revision").is_some());
    assert!(projected_body["nodes"].is_array());

    let full = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 8,
            "method": "tools/call",
            "params": {
                "name": "capabilities.discover",
                "arguments": {
                    "query": {
                        "schema_version": cell_semantics::SEMANTIC_SCHEMA_VERSION,
                        "asset": ui_asset,
                        "query": {
                            "scope": null,
                            "kinds": [],
                            "include_descendants": true,
                            "cursor": null,
                            "limit": 64
                        }
                    }
                }
            }
        }),
    )
    .unwrap();
    assert_eq!(full["result"]["isError"], false, "{full}");
    let full_text = full["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        projected_text.len() * 5 < full_text.len(),
        "expected agent.query ({} bytes) to be much smaller than capabilities.discover ({} bytes)",
        projected_text.len(),
        full_text.len()
    );

    let _ = std::fs::remove_dir_all(&project_path);
}

#[test]
fn local_mcp_preview_screenshot_renders_ui_asset_as_mcp_image_and_widget_bounds() {
    let project_path = unique_temp_project("headless-preview");
    let png_path = std::env::temp_dir().join(format!("cell-preview-{}.png", uuid::Uuid::new_v4()));
    let mut rw = LocalProjectMcpBackend::new(project_path.clone(), ProjectSource::Author, true);

    // Verify tools/list exposes preview.screenshot.
    let tools = handle_message(
        &mut rw,
        json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
    )
    .unwrap();
    assert!(
        tools["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "preview.screenshot")
    );

    // Create project + UI asset.
    let created = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {"name": "project.create", "arguments": {"name": "Preview Demo"}}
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
            "id": 3,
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
        json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "asset.list", "arguments": {}}}),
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

    // Query root widget reference and document revision via agent.query.
    let queried = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 5,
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
    assert_eq!(queried["result"]["isError"], false, "{queried}");
    let queried_body: Value = serde_json::from_str(
        queried["result"]["content"][0]["text"].as_str().unwrap(),
    )
    .unwrap();
    let mut doc_rev = queried_body["document_revision"].as_u64().unwrap();
    let root_ref = queried_body["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["reference"]["kind"] == "ui.widget")
        .unwrap_or_else(|| panic!("expected ui.widget node in {queried_body}"))
        ["reference"]
        .clone();

    // Add Label, Slider, and Plot widgets into the UI document.
    for (idx, (kind, name)) in [
        ("Label", "title"),
        ("Slider", "param_a"),
        ("Plot", "curve_plot"),
    ]
    .into_iter()
    .enumerate()
    {
        let add = handle_message(
            &mut rw,
            json!({
                "jsonrpc": "2.0",
                "id": 10 + idx,
                "method": "tools/call",
                "params": {
                    "name": "command.execute",
                    "arguments": {
                        "expected_revision": project_rev,
                        "command_id": format!("projectcmd:{}", uuid::Uuid::new_v4()),
                        "command": {
                            "command": "apply_semantic_action",
                            "asset": ui_asset,
                            "request": {
                                "request_id": format!("semreq:{}", uuid::Uuid::new_v4()),
                                "target": root_ref,
                                "operation": "ui.widget_create",
                                "arguments": {
                                    "ui.widget_kind": {"kind": "text", "value": kind},
                                    "ui.name": {"kind": "text", "value": name}
                                },
                                "expected_revision": doc_rev,
                                "dry_run": false
                            }
                        }
                    }
                }
            }),
        )
        .unwrap();
        assert_eq!(add["result"]["isError"], false, "{kind}: {add}");
        let body: Value = serde_json::from_str(
            add["result"]["content"][0]["text"].as_str().unwrap(),
        )
        .unwrap();
        project_rev = body["project_revision"].as_u64().unwrap();
        doc_rev = body["document_revision"].as_u64().unwrap();
    }

    // Capture headless offscreen preview via preview.screenshot.
    let shot = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 20,
            "method": "tools/call",
            "params": {
                "name": "preview.screenshot",
                "arguments": {
                    "asset": ui_asset,
                    "width": 640,
                    "height": 360,
                    "theme": "dark",
                    "output_path": png_path.to_string_lossy(),
                    "include_widgets": true
                }
            }
        }),
    )
    .unwrap();
    assert_eq!(shot["result"]["isError"], false, "{shot}");
    let content = shot["result"]["content"].as_array().unwrap();
    let image_block = content
        .iter()
        .find(|item| item["type"] == "image")
        .expect("MCP image content block");
    assert_eq!(image_block["mimeType"], "image/png");
    assert!(image_block["data"].as_str().unwrap().starts_with("iVBOR"));

    let structured = &shot["result"]["structuredContent"];
    assert!(structured.get("data_base64").is_none());
    assert_eq!(structured["width"], 640);
    assert_eq!(structured["height"], 360);
    assert_eq!(structured["widget_count"], 4);
    let widgets = structured["widgets"].as_array().unwrap();
    assert_eq!(widgets.len(), 4);
    for expected_tag in ["OverlayPanel", "Label", "Slider", "Plot"] {
        assert!(
            widgets.iter().any(|w| w["tag"] == expected_tag),
            "missing widget tag {expected_tag} in {widgets:?}"
        );
    }

    let png_bytes = std::fs::read(&png_path).expect("saved PNG file");
    assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));

    let _ = std::fs::remove_file(&png_path);
    let _ = std::fs::remove_dir_all(&project_path);
}


#[test]
fn local_mcp_compact_and_frame_invalid_request_error_code() {
    let project_path = unique_temp_project("compact-and-frame-err");
    let mut rw = LocalProjectMcpBackend::new(project_path.clone(), ProjectSource::Author, true);

    // 1. Create project + UI asset.
    let created = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {"name": "project.create", "arguments": {"name": "Compact & Frame Test"}}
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
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "command.execute",
                "arguments": {
                    "expected_revision": project_rev,
                    "command_id": format!("projectcmd:{}", uuid::Uuid::new_v4()),
                    "command": {
                        "command": "create_asset",
                        "parent": {"entry": "project", "id": project_id},
                        "name": "MainUI",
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
        json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "asset.list", "arguments": {}}}),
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

    // 2. Query root widget, create a Frame and a Label.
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
                        "limit": 32
                    }
                }
            }
        }),
    )
    .unwrap();
    let queried_body: Value = serde_json::from_str(
        queried["result"]["content"][0]["text"].as_str().unwrap(),
    )
    .unwrap();
    let mut doc_rev = queried_body["document_revision"].as_u64().unwrap();
    let root_ref = queried_body["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["reference"]["kind"] == "ui.widget")
        .unwrap()["reference"]
        .clone();

    for (idx, (kind, name)) in [("Frame", "card_frame"), ("Label", "leaf_label")]
        .into_iter()
        .enumerate()
    {
        let add = handle_message(
            &mut rw,
            json!({
                "jsonrpc": "2.0",
                "id": 10 + idx,
                "method": "tools/call",
                "params": {
                    "name": "command.execute",
                    "arguments": {
                        "expected_revision": project_rev,
                        "command_id": format!("projectcmd:{}", uuid::Uuid::new_v4()),
                        "command": {
                            "command": "apply_semantic_action",
                            "asset": ui_asset,
                            "request": {
                                "request_id": format!("semreq:{}", uuid::Uuid::new_v4()),
                                "target": root_ref,
                                "operation": "ui.widget_create",
                                "arguments": {
                                    "ui.widget_kind": {"kind": "text", "value": kind},
                                    "ui.name": {"kind": "text", "value": name}
                                },
                                "expected_revision": doc_rev,
                                "dry_run": false
                            }
                        }
                    }
                }
            }),
        )
        .unwrap();
        assert_eq!(add["result"]["isError"], false, "{kind}: {add}");
        let body: Value = serde_json::from_str(
            add["result"]["content"][0]["text"].as_str().unwrap(),
        )
        .unwrap();
        project_rev = body["project_revision"].as_u64().unwrap();
        doc_rev = body["document_revision"].as_u64().unwrap();
    }

    // Re-query to find Frame and Label references.
    let queried2 = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 15,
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
                        "limit": 32
                    }
                }
            }
        }),
    )
    .unwrap();
    let q2_body: Value = serde_json::from_str(
        queried2["result"]["content"][0]["text"].as_str().unwrap(),
    )
    .unwrap();
    let nodes = q2_body["nodes"].as_array().unwrap();
    let frame_ref = nodes
        .iter()
        .find(|n| n.to_string().contains("card_frame"))
        .unwrap_or_else(|| panic!("card_frame widget not found in {q2_body}"))["reference"]
        .clone();
    let label_ref = nodes
        .iter()
        .find(|n| n.to_string().contains("leaf_label"))
        .unwrap_or_else(|| panic!("leaf_label widget not found in {q2_body}"))["reference"]
        .clone();

    // 3. ui.widget_create on Frame (already has default AnchorPanel child) must return invalid_request + hint.
    let frame_err = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 20,
            "method": "tools/call",
            "params": {
                "name": "command.execute",
                "arguments": {
                    "expected_revision": project_rev,
                    "command_id": format!("projectcmd:{}", uuid::Uuid::new_v4()),
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "request_id": format!("semreq:{}", uuid::Uuid::new_v4()),
                            "target": frame_ref,
                            "operation": "ui.widget_create",
                            "arguments": {
                                "ui.widget_kind": {"kind": "text", "value": "Label"},
                                "ui.name": {"kind": "text", "value": "should_fail"}
                            },
                            "expected_revision": doc_rev,
                            "dry_run": false
                        }
                    }
                }
            }
        }),
    )
    .unwrap();
    assert_eq!(frame_err["result"]["isError"], true, "{frame_err}");
    assert_eq!(
        tool_error(&frame_err)["code"],
        "invalid_request",
        "Frame child limit error must be invalid_request, not internal: {frame_err}"
    );
    let frame_err_json = tool_error(&frame_err);
    let frame_msg = frame_err_json["message"]
        .as_str()
        .unwrap_or("");
    assert!(
        frame_msg.contains("ui.widget_replace_content"),
        "Frame error should suggest ui.widget_replace_content: {frame_msg}"
    );

    // 4. ui.widget_create on Label (leaf widget) must return invalid_request.
    let leaf_err = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 21,
            "method": "tools/call",
            "params": {
                "name": "command.execute",
                "arguments": {
                    "expected_revision": project_rev,
                    "command_id": format!("projectcmd:{}", uuid::Uuid::new_v4()),
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": ui_asset,
                        "request": {
                            "request_id": format!("semreq:{}", uuid::Uuid::new_v4()),
                            "target": label_ref,
                            "operation": "ui.widget_create",
                            "arguments": {
                                "ui.widget_kind": {"kind": "text", "value": "Label"},
                                "ui.name": {"kind": "text", "value": "leaf_child"}
                            },
                            "expected_revision": doc_rev,
                            "dry_run": false
                        }
                    }
                }
            }
        }),
    )
    .unwrap();
    assert_eq!(leaf_err["result"]["isError"], true, "{leaf_err}");
    assert_eq!(
        tool_error(&leaf_err)["code"],
        "invalid_request",
        "Leaf widget child error must be invalid_request: {leaf_err}"
    );

    // 5. Save and run project.compact via MCP.
    let saved = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 30,
            "method": "tools/call",
            "params": {
                "name": "project.save",
                "arguments": {
                    "expected_revision": project_rev,
                    "command_id": format!("projectcmd:{}", uuid::Uuid::new_v4())
                }
            }
        }),
    )
    .unwrap();
    assert_eq!(saved["result"]["isError"], false, "{saved}");

    let compacted = handle_message(
        &mut rw,
        json!({
            "jsonrpc": "2.0",
            "id": 31,
            "method": "tools/call",
            "params": {"name": "project.compact", "arguments": {}}
        }),
    )
    .unwrap();
    assert_eq!(compacted["result"]["isError"], false, "{compacted}");

    let _ = std::fs::remove_dir_all(&project_path);
}

