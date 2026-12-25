//! Wave 4 Local MCP Acceptance Suite (D3, D4, D5, D7, L1, L2):
//! - D3: Blank detection (`non_bg_pixels`, `blank_suspected`).
//! - D4: Node-level `node_ref` cropping with 1x default scale (`crop_bounds`, `pixel_width/height`).
//! - D5: End-to-end `preview.interact` (`pointer_drag` on Slider + `pointer_wheel` on Plot)
//!   returning `affected` widget states and `pointer_capture_released: true` in ONE MCP call.
//! - D7 & L1/L2: Unified 4+1 diagnostics (`text_overflow`, `label_numeric_without_format`)
//!   respecting L1 (`"1.00"` preformatted suppressed) and L2 (`attribute.format` suppressed).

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
        "cell-mcp-wave4-{label}-{}-{n}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    dir.join("Wave4.cell")
}

fn call_ok(backend: &mut LocalProjectMcpBackend, name: &str, args: Value) -> Value {
    backend
        .call_tool(name, args)
        .unwrap_or_else(|err| panic!("tool `{name}` failed: {} - {}", err.code, err.message))
}

#[test]
fn wave4_d3_d4_d5_d7_l1_l2_crop_blank_interact_and_diagnostics_via_local_mcp() {
    let path = temp_project_path("crop-diag");
    let mut rw = LocalProjectMcpBackend::new(path.clone(), ProjectSource::Author, true);

    let tool_names: Vec<String> = rw
        .list_tools()
        .unwrap()
        .into_iter()
        .filter_map(|t| t["name"].as_str().map(str::to_owned))
        .collect();
    assert!(tool_names.contains(&"preview.interact".to_owned()));

    let created = call_ok(&mut rw, "project.create", json!({"name": "Wave4Diag"}));
    let project_id = created["project"].as_str().unwrap().to_owned();
    let rev = created["project_revision"].as_u64().unwrap();

    let ui_step = call_ok(
        &mut rw,
        "command.batch",
        json!({
            "expected_revision": rev,
            "steps": [{
                "id": "ui",
                "command": {
                    "command": "create_asset",
                    "parent": {"entry": "project", "id": project_id},
                    "kind": {"custom": "ui"},
                    "name": "DiagUI"
                }
            }]
        }),
    );
    let rev = ui_step["project_revision"].as_u64().unwrap();
    let ui_asset = ui_step["steps"][0]["created_asset"]
        .as_str()
        .unwrap()
        .to_owned();

    let long_overflow_text = "Super Long Overflowing Dashboard Title ".repeat(6);
    let _tree = call_ok(
        &mut rw,
        "ui.apply_tree",
        json!({
            "asset": ui_asset,
            "expected_revision": rev,
            "tree": {
                "id": "root_col",
                "widget": "VBox",
                "name": "root_col",
                "properties": {"attribute.spacing": "10px", "attribute.padding": "16px"},
                "children": [
                    {
                        "id": "preformatted_label",
                        "widget": "Label",
                        "name": "preformatted_label",
                        "text": "1.00"
                    },
                    {
                        "id": "formatted_label",
                        "widget": "Label",
                        "name": "formatted_label",
                        "text": "3.1415926",
                        "properties": {"attribute.format": "%.2f"}
                    },
                    {
                        "id": "raw_float_label",
                        "widget": "Label",
                        "name": "raw_float_label",
                        "text": "3.14159265"
                    },
                    {
                        "id": "overflow_label",
                        "widget": "Label",
                        "name": "overflow_label",
                        "text": long_overflow_text
                    },
                    {
                        "id": "main_slider",
                        "widget": "Slider",
                        "name": "main_slider",
                        "properties": {
                            "attribute.min": "0",
                            "attribute.max": "10",
                            "attribute.value": "2"
                        }
                    },
                    {
                        "id": "main_plot",
                        "widget": "Plot",
                        "name": "main_plot"
                    }
                ]
            }
        }),
    );

    // D3 + D7 + L1/L2: Full preview screenshot with diagnostics.
    let full_shot = call_ok(
        &mut rw,
        "preview.screenshot",
        json!({
            "asset": ui_asset,
            "width": 640,
            "height": 480,
            "include_base64": false,
            "include_diagnostics": true
        }),
    );
    assert_eq!(full_shot["blank_suspected"], false);
    assert!(full_shot["non_bg_pixels"].as_u64().unwrap() > 100);
    assert_eq!(full_shot["scale"], 1.0);

    let diags = full_shot["diagnostics"].as_array().unwrap();
    assert!(
        diags
            .iter()
            .any(|d| d["code"] == "label_numeric_without_format"
                && d["author_name"] == "raw_float_label"),
        "expected label_numeric_without_format on raw_float_label: {diags:?}"
    );
    assert!(
        !diags
            .iter()
            .any(|d| d["code"] == "label_numeric_without_format"
                && d["author_name"] == "preformatted_label"),
        "L1 violated: preformatted 1.00 triggered false warning: {diags:?}"
    );
    assert!(
        !diags
            .iter()
            .any(|d| d["code"] == "label_numeric_without_format"
                && d["author_name"] == "formatted_label"),
        "L2 violated: formatted label triggered false warning: {diags:?}"
    );
    assert!(
        diags
            .iter()
            .any(|d| d["code"] == "text_overflow" && d["author_name"] == "overflow_label"),
        "expected text_overflow on overflow_label: {diags:?}"
    );

    // D4: Node-level `node_ref` cropping with 1x scale.
    let crop_shot = call_ok(
        &mut rw,
        "preview.screenshot",
        json!({
            "asset": ui_asset,
            "width": 640,
            "height": 480,
            "node_ref": "main_slider",
            "padding": 4.0,
            "include_base64": false
        }),
    );
    assert_eq!(crop_shot["blank_suspected"], false);
    assert!(crop_shot["crop_bounds"].is_object());
    let crop_w = crop_shot["pixel_width"].as_u64().unwrap();
    let crop_h = crop_shot["pixel_height"].as_u64().unwrap();
    assert!(
        crop_w < 640 && crop_h < 480,
        "crop did not narrow image: {crop_w}x{crop_h}"
    );
    assert!(crop_shot["non_bg_pixels"].as_u64().unwrap() > 10);

    // D5: Local MCP `preview.interact` with `pointer_drag` on Slider + `pointer_wheel` on Plot.
    let drag_res = call_ok(
        &mut rw,
        "preview.interact",
        json!({
            "asset": ui_asset,
            "width": 640,
            "height": 480,
            "actions": [
                {
                    "target": "main_slider",
                    "action": "pointer_drag",
                    "from_norm": [0.2, 0.5],
                    "to_norm": [0.85, 0.5],
                    "steps": 8
                },
                {
                    "target": "main_plot",
                    "action": "pointer_wheel",
                    "position_norm": [0.5, 0.5],
                    "delta": [0.0, 120.0]
                }
            ]
        }),
    );
    assert_eq!(drag_res["accepted"], true);
    assert_eq!(drag_res["pointer_capture_released"], true);
    let affected = drag_res["affected"].as_array().unwrap();
    let slider_aff = affected
        .iter()
        .find(|a| a["author_name"] == "main_slider")
        .expect("dragged slider missing in affected");
    let before_val = slider_aff["before"]["value"].as_f64().unwrap();
    let after_val = slider_aff["after"]["value"].as_f64().unwrap();
    assert!(
        after_val > before_val + 2.0,
        "pointer_drag did not move slider value: before={before_val}, after={after_val}"
    );

    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}
