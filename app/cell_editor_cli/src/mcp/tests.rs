use super::*;
use crate::args::ProjectSource;
use cell_editor_host::automation::HostKind;
use cell_editor_protocol::mcp::{
    MCP_META_CLIENT_CAPABILITIES, MCP_META_PROTOCOL_VERSION, MCP_META_SERVER_INFO,
    MCP_PROTOCOL_VERSION, McpBackend,
};

fn handle_message(backend: &mut dyn McpBackend, mut message: Value) -> Option<Value> {
    if let Some(obj) = message.as_object_mut() {
        let params = obj.entry("params".to_owned()).or_insert_with(|| json!({}));
        if let Some(pobj) = params.as_object_mut() {
            pobj.entry("_meta".to_owned()).or_insert_with(|| {
                json!({
                    MCP_META_PROTOCOL_VERSION: MCP_PROTOCOL_VERSION,
                    MCP_META_CLIENT_CAPABILITIES: {}
                })
            });
        }
    }
    cell_editor_protocol::mcp::handle_message(backend, message)
}

fn tool_error(reply: &Value) -> Value {
    assert_eq!(reply["result"]["isError"], true, "{reply}");
    assert!(
        reply["result"].get("structuredContent").is_none(),
        "isError: true must not include structuredContent: {reply}"
    );
    let text = reply["result"]["content"][0]["text"].as_str().unwrap();
    serde_json::from_str(text).unwrap()
}
use serde_json::{Value, json};
use std::path::PathBuf;

fn unique_temp_project(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("cell-cli-mcp-{tag}-{}.cell", uuid::Uuid::new_v4()))
}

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
    assert_eq!(
        discover["result"]["supportedVersions"],
        json!([MCP_PROTOCOL_VERSION])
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
    ] {
        assert!(recipes.contains_key(key), "missing recipe {key}");
    }
    // Every apply_semantic_action recipe request MUST deserialize cleanly into SemanticActionRequest.
    for key in [
        "slider_attributes",
        "variable_initial_value",
        "plot_curve_with_parameters",
        "event_handler_and_graph_actions",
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
fn connected_backend_retains_operation_id_on_receipt_errors_and_exposes_instructions() {
    let op_id = uuid::Uuid::new_v4().to_string();
    let missing_instance = uuid::Uuid::new_v4().to_string();
    let mut backend = ConnectedMcpBackend::new(Some(missing_instance), Some(HostKind::Gui));

    let discover = handle_message(
        &mut backend,
        json!({"jsonrpc": "2.0", "id": 1, "method": "server/discover", "params": {}}),
    )
    .unwrap();
    assert_eq!(discover["result"]["resultType"], "complete");
    assert_eq!(
        discover["result"]["supportedVersions"],
        json!([MCP_PROTOCOL_VERSION])
    );
    assert_eq!(
        discover["result"]["capabilities"]["tools"]["listChanged"],
        true
    );
    assert!(
        discover["result"]["instructions"]
            .as_str()
            .is_some_and(|s| s.contains("cell://recipes/quickstart"))
    );

    for tool in ["operation.get", "operation.wait", "operation.ack"] {
        let reply = handle_message(
            &mut backend,
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {"name": tool, "arguments": {"operation": op_id}}
            }),
        )
        .unwrap();
        assert_eq!(reply["result"]["isError"], true, "{tool}: {reply}");
        assert_eq!(
            tool_error(&reply)["operation"], op_id,
            "{tool} must preserve original operation ID on selection error"
        );
    }
}

#[test]
fn connected_backend_allows_agent_query_on_gui_and_headless_sessions() {
    let instance = cell_editor_host::automation::Instance {
        schema_id: cell_editor_host::automation::protocol::INSTANCE_SCHEMA_ID.into(),
        protocol: cell_editor_host::automation::protocol::PROTOCOL_VERSION,
        instance: uuid::Uuid::new_v4().to_string(),
        pid: 1,
        started_unix_ms: 0,
        executable: "cell_editor_cli".into(),
        build: "test".into(),
        socket: "/tmp/test.sock".into(),
        host_kind: HostKind::HeadlessSession,
        project: None,
        writable: Some(false),
    };
    let caps = json!({"write_enabled": false});
    assert!(connected::tool_allowed_by_capabilities("agent.query", &instance, &caps));
    assert!(connected::tool_allowed_by_capabilities("agent.capabilities", &instance, &caps));
    assert!(!connected::tool_allowed_by_capabilities("editor.screenshot", &instance, &caps));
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
