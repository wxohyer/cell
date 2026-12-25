//! Wave 3 Acceptance Suite (B1-B7):
//! - B1: Default `document.query` strips verbose per-node `affordances` and ~250KB `schema`,
//!   reducing payload size by >= 50% while retaining compact `affordance_kinds`.
//! - B2: `document.query` with `include_affordances: true` restores full per-node `affordances`.
//! - B3: Unified common node dictionary (`id`, `node_id`, `author_name`, `kind`, `widget_kind`,
//!   `parent_id`, `children_count`, `affordance_kinds`, `state`, `schema_version`, `revision`, `meta`)
//!   across `document.query`, `agent.query`, `document.tree_summary`, and `LayoutPreview` observation.
//! - B4: L0 `project.basic_info` <= 2 KB.
//! - B5: L1 `document.tree_summary` <= 15% of full `document.query`, 64-char text truncation with
//!   `truncated_text: true`, and `revision` watermark usable directly in `document.diff`.
//! - B6: Intent projection (`wiring` | `layout` | `rendering`) & `since_revision` on `document.query`
//!   and `agent.query`.
//! - B7: `agent.query` backward compatibility and session preservation across reads.

use cell_editor_cli::args::ProjectSource;
use cell_editor_cli::mcp::LocalProjectMcpBackend;
use cell_editor_protocol::mcp::McpBackend;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

fn temp_project_path(label: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "cell-mcp-wave3-{label}-{}-{n}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    dir.join("Wave3.cell")
}

fn call_ok(backend: &mut LocalProjectMcpBackend, name: &str, args: Value) -> Value {
    backend
        .call_tool(name, args)
        .unwrap_or_else(|err| panic!("tool `{name}` failed: {} - {}", err.code, err.message))
}

#[test]
fn wave3_b1_b2_b3_b4_b5_b6_b7_unified_read_envelope_progressive_and_projection() {
    let path = temp_project_path("read-proj");
    let mut rw = LocalProjectMcpBackend::new(path.clone(), ProjectSource::Author, true);

    // Confirm L0 & L1 tools are advertised in list_tools.
    let tool_names: Vec<String> = rw
        .list_tools()
        .unwrap()
        .into_iter()
        .filter_map(|t| t["name"].as_str().map(str::to_owned))
        .collect();
    assert!(tool_names.contains(&"project.basic_info".to_owned()));
    assert!(tool_names.contains(&"document.tree_summary".to_owned()));

    let created = call_ok(&mut rw, "project.create", json!({"name": "Wave3Project"}));
    let project_id = created["project"].as_str().unwrap().to_owned();
    let rev = created["project_revision"].as_u64().unwrap();

    // Create a UI asset + a Blueprint asset so L0 counts multiple kinds.
    let assets_batch = call_ok(
        &mut rw,
        "command.batch",
        json!({
            "expected_revision": rev,
            "steps": [
                {
                    "id": "ui",
                    "command": {
                        "command": "create_asset",
                        "parent": {"entry": "project", "id": project_id},
                        "kind": {"custom": "ui"},
                        "name": "DashboardUI"
                    }
                },
                {
                    "id": "bp",
                    "command": {
                        "command": "create_asset",
                        "parent": {"entry": "project", "id": project_id},
                        "kind": "blueprint",
                        "name": "LogicBP"
                    }
                }
            ]
        }),
    );
    let rev = assets_batch["project_revision"].as_u64().unwrap();
    let ui_asset = assets_batch["steps"][0]["created_asset"]
        .as_str()
        .unwrap()
        .to_owned();

    // Build a realistic 40-widget UI tree with long text (for truncation test) and a named Slider.
    let long_text = "A".repeat(120);
    let mut children = Vec::new();
    for i in 0..36 {
        children.push(json!({
            "id": format!("lbl_{i}"),
            "widget": "Label",
            "name": format!("lbl_{i}"),
            "text": if i == 0 { long_text.clone() } else { format!("Metric {i}: 42.0") }
        }));
    }
    children.push(json!({
        "id": "gain_slider",
        "widget": "Slider",
        "name": "gain_slider",
        "properties": {
            "attribute.min": "0",
            "attribute.max": "10",
            "attribute.value": "3.5"
        }
    }));
    children.push(json!({
        "id": "run_btn",
        "widget": "Button",
        "name": "run_btn",
        "text": "Apply"
    }));

    let tree_res = call_ok(
        &mut rw,
        "ui.apply_tree",
        json!({
            "asset": ui_asset,
            "expected_revision": rev,
            "tree": {
                "id": "root_col",
                "widget": "VBox",
                "name": "root_col",
                "properties": {"attribute.spacing": "8px"},
                "children": children
            }
        }),
    );
    let rev = tree_res["project_revision"].as_u64().unwrap();
    let lbl0_ref = tree_res["id_map"]["lbl_0"]["ref"].clone();

    // B4: L0 project.basic_info <= 2 KB.
    let basic = call_ok(&mut rw, "project.basic_info", json!({}));
    let basic_bytes = serde_json::to_vec(&basic).unwrap().len();
    assert!(
        basic_bytes <= 2048,
        "L0 project.basic_info exceeded 2 KB: {basic_bytes} bytes"
    );
    assert_eq!(basic["projection_level"], "L0");
    assert_eq!(basic["total_assets"], 2);
    assert_eq!(basic["asset_counts_by_kind"]["ui"], 1);
    assert_eq!(basic["asset_counts_by_kind"]["blueprint"], 1);

    // B1 & B2: Default document.query vs include_affordances=true (and include_schema=true).
    let query_payload = json!({
        "schema_version": 1,
        "asset": ui_asset,
        "query": {
            "scope": null,
            "kinds": [],
            "include_descendants": true,
            "cursor": null,
            "limit": 256
        }
    });
    let default_q = call_ok(&mut rw, "document.query", json!({"query": query_payload}));
    let aff_only_q = call_ok(
        &mut rw,
        "document.query",
        json!({"query": query_payload, "include_affordances": true, "include_schema": false}),
    );
    let full_legacy_q = call_ok(
        &mut rw,
        "document.query",
        json!({"query": query_payload, "include_affordances": true, "include_schema": true}),
    );

    let default_bytes = serde_json::to_vec(&default_q).unwrap().len();
    let aff_only_bytes = serde_json::to_vec(&aff_only_q).unwrap().len();
    let full_legacy_bytes = serde_json::to_vec(&full_legacy_q).unwrap().len();

    assert!(
        default_q.get("schema").is_none() && default_q["schema_omitted"] == true,
        "default document.query should omit ~250KB schema"
    );
    assert!(
        full_legacy_q.get("schema").is_some(),
        "include_schema=true should restore schema"
    );
    assert!(
        default_bytes * 100 <= aff_only_bytes * 60,
        "B1 failed vs affordances-included: default={default_bytes}B, with_affordances={aff_only_bytes}B"
    );
    assert!(
        default_bytes * 100 <= full_legacy_bytes * 50,
        "B1 failed vs legacy full query: default={default_bytes}B, full_legacy={full_legacy_bytes}B"
    );

    // Verify default strips `affordances` while keeping `affordance_kinds`, and include_affordances=true restores it.
    let def_nodes = default_q["snapshot"]["nodes"].as_array().unwrap();
    let aff_nodes = aff_only_q["snapshot"]["nodes"].as_array().unwrap();
    let slider_def = def_nodes
        .iter()
        .find(|n| n["author_name"] == "gain_slider")
        .expect("gain_slider missing in default document.query");
    assert!(
        slider_def.get("affordances").is_none(),
        "default document.query must strip verbose affordances"
    );
    assert!(
        !slider_def["affordance_kinds"].as_array().unwrap().is_empty(),
        "default document.query must preserve compact affordance_kinds"
    );
    let slider_aff = aff_nodes
        .iter()
        .find(|n| n["author_name"] == "gain_slider")
        .expect("gain_slider missing in include_affordances=true query");
    assert!(
        slider_aff["affordances"]
            .as_array()
            .is_some_and(|a| !a.is_empty()),
        "B2 failed: include_affordances=true must restore full affordances"
    );

    // B5: L1 document.tree_summary <= 15% of full query + 64-char truncation + diff watermark.
    let summary = call_ok(
        &mut rw,
        "document.tree_summary",
        json!({"asset": ui_asset}),
    );
    let summary_bytes = serde_json::to_vec(&summary).unwrap().len();
    assert!(
        summary_bytes * 100 <= full_legacy_bytes * 15,
        "B5 failed: tree_summary={summary_bytes}B > 15% of full={full_legacy_bytes}B"
    );
    assert_eq!(summary["projection_level"], "L1");
    let summary_items = summary["items"].as_array().unwrap();
    let lbl0_summary = summary_items
        .iter()
        .find(|i| i["author_name"] == "lbl_0")
        .expect("lbl_0 missing in tree_summary");
    assert_eq!(lbl0_summary["text"].as_str().unwrap().chars().count(), 64);
    assert_eq!(lbl0_summary["truncated_text"], true);
    let root_summary = summary_items
        .iter()
        .find(|i| i["author_name"] == "root_col")
        .expect("root_col missing in tree_summary");
    assert_eq!(root_summary["children_count"], 38);
    let l1_revision = summary["revision"].as_u64().unwrap();

    // B3 + B6 + B7: agent.query common node dictionary + intent filtering + backward compat.
    let agent_layout = call_ok(
        &mut rw,
        "agent.query",
        json!({
            "asset": ui_asset,
            "intent": "layout",
            "projection": {
                "properties": null,
                "include_relations": true,
                "max_bytes": 131072
            }
        }),
    );
    assert_eq!(agent_layout["revision"], l1_revision);
    assert!(agent_layout["schema_cache_key"].is_string());
    let agent_nodes = agent_layout["nodes"].as_array().unwrap();
    let slider_agent = agent_nodes
        .iter()
        .find(|n| n["author_name"] == "gain_slider")
        .expect("gain_slider missing in agent.query");
    for key in [
        "id",
        "node_id",
        "author_name",
        "kind",
        "widget_kind",
        "parent_id",
        "children_count",
        "affordance_kinds",
        "state",
    ] {
        assert!(
            slider_def.get(key).is_some(),
            "document.query missing common field `{key}`"
        );
        assert!(
            slider_agent.get(key).is_some(),
            "agent.query missing common field `{key}`"
        );
    }
    assert_eq!(slider_def["id"], slider_agent["id"]);
    assert_eq!(slider_def["author_name"], "gain_slider");
    assert_eq!(slider_agent["author_name"], "gain_slider");
    assert_eq!(slider_def["widget_kind"], "Slider");
    assert_eq!(slider_agent["widget_kind"], "Slider");
    // Layout intent should strip non-layout `ui.text` property on labels.
    let lbl0_layout = agent_nodes
        .iter()
        .find(|n| n["author_name"] == "lbl_0")
        .unwrap();
    assert!(
        lbl0_layout["properties"].get("ui.text").is_none(),
        "layout intent should omit ui.text"
    );

    // B5 + B6: Mutate lbl_0 after L1 summary, then use L1 `revision` watermark in `document.query(since_revision)` AND `agent.query(since_revision)`.
    let _edit = call_ok(
        &mut rw,
        "command.batch",
        json!({
            "expected_revision": rev,
            "steps": [{
                "id": "edit_lbl0",
                "command": {
                    "command": "apply_semantic_action",
                    "asset": ui_asset,
                    "request": {
                        "target": lbl0_ref,
                        "operation": "ui.property_set",
                        "arguments": {
                            "ui.property_name": {"kind": "text", "value": "text"},
                            "ui.property_value": {"kind": "text", "value": "Short Updated"}
                        }
                    }
                }
            }]
        }),
    );

    let diff_via_doc_query = call_ok(
        &mut rw,
        "document.query",
        json!({
            "query": query_payload,
            "since_revision": l1_revision
        }),
    );
    let diff_via_agent_query = call_ok(
        &mut rw,
        "agent.query",
        json!({
            "asset": ui_asset,
            "since_revision": l1_revision
        }),
    );
    assert_eq!(diff_via_doc_query["changes"], diff_via_agent_query["changes"]);
    let changes = diff_via_doc_query["changes"].as_array().unwrap();
    assert!(
        changes
            .iter()
            .any(|c| c["ref"] == lbl0_ref && c["op"] == "modified"),
        "L1 watermark diff missing lbl_0 edit: {changes:?}"
    );

    eprintln!(
        "wave3_summary: L0={basic_bytes}B, L1={summary_bytes}B, default_doc_query={default_bytes}B, with_aff={aff_only_bytes}B, full_legacy={full_legacy_bytes}B"
    );

    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}
