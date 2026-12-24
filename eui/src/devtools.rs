//! 通用、平台无关的 EUI DevTools / Agent JSON-RPC 2.0 协议处理器。
//!
//! 任何基于 `UiRuntime` 的应用（含无头测试、`eui_studio`、桌面与 Web 宿主）均可挂载此模块，
//! 向 AI Agent 或调试工具暴露统一的观察与操作原语：
//! - `ui.ping`：探测协议版本与方法清单
//! - `ui.tree`：导出带 `test_id`、边界、状态与可执行动作的 JSON 语义树
//! - `ui.query`：按 `test_id` / `role` / `label_contains` / `value_equals` / `enabled_only` 检索节点
//! - `ui.act`：通过稳定 `test_id` 或 `WidgetId` 分发正式 `SemanticsAction`
//! - `ui.screenshot`：无头 CPU 光栅化写出 PNG 并返回尺寸与覆盖率统计
//! - `ui.theme`：读取或切换明暗主题（`light` / `dark`）
//! - `ui.schema`：导出声明式 `WidgetFactoryRegistry` 的机器可读 JSON Schema

use math::Vec2;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    SemanticsAction, SemanticsActionRequest, SemanticsQuery, SemanticsRole, Theme, UiRuntime,
    declarative::WidgetFactoryRegistry,
    export::save_rgba_png,
};

pub const DEVTOOLS_PROTOCOL_VERSION: &str = "eui-devtools/v1";

pub const DEVTOOLS_METHODS: &[&str] = &[
    "ui.ping",
    "ui.tree",
    "ui.query",
    "ui.act",
    "ui.screenshot",
    "ui.theme",
    "ui.schema",
];

fn rpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    })
}

fn rpc_err(id: Value, code: i32, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message.into(),
        }
    })
}

fn parse_role(name: &str) -> Option<SemanticsRole> {
    Some(match name.to_ascii_lowercase().as_str() {
        "generic" => SemanticsRole::Generic,
        "group" => SemanticsRole::Group,
        "button" => SemanticsRole::Button,
        "checkbox" => SemanticsRole::CheckBox,
        "radiobutton" | "radio_button" => SemanticsRole::RadioButton,
        "switch" => SemanticsRole::Switch,
        "slider" => SemanticsRole::Slider,
        "spinbutton" | "spin_button" => SemanticsRole::SpinButton,
        "text" => SemanticsRole::Text,
        "textinput" | "text_input" => SemanticsRole::TextInput,
        "combobox" | "combo_box" => SemanticsRole::ComboBox,
        "list" => SemanticsRole::List,
        "listitem" | "list_item" => SemanticsRole::ListItem,
        "tree" => SemanticsRole::Tree,
        "treeitem" | "tree_item" => SemanticsRole::TreeItem,
        "tablist" | "tab_list" => SemanticsRole::TabList,
        "tab" => SemanticsRole::Tab,
        "menu" => SemanticsRole::Menu,
        "menuitem" | "menu_item" => SemanticsRole::MenuItem,
        "dialog" => SemanticsRole::Dialog,
        "alert" => SemanticsRole::Alert,
        "progressindicator" | "progress_indicator" => SemanticsRole::ProgressIndicator,
        "separator" => SemanticsRole::Separator,
        _ => return None,
    })
}

fn parse_action(params: &Value) -> Result<SemanticsAction, String> {
    let name = params
        .get("action")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing string field 'action'".to_owned())?;
    Ok(match name.to_ascii_lowercase().as_str() {
        "focus" => SemanticsAction::Focus,
        "activate" => SemanticsAction::Activate,
        "set_value" | "setvalue" => {
            let value = params
                .get("value")
                .and_then(Value::as_str)
                .ok_or_else(|| "set_value requires string field 'value'".to_owned())?;
            SemanticsAction::SetValue(value.to_owned())
        }
        "set_text_selection" | "settextselection" => {
            let anchor = params
                .get("anchor")
                .and_then(Value::as_u64)
                .ok_or_else(|| "set_text_selection requires integer field 'anchor'".to_owned())?
                as usize;
            let focus = params
                .get("focus")
                .and_then(Value::as_u64)
                .ok_or_else(|| "set_text_selection requires integer field 'focus'".to_owned())?
                as usize;
            SemanticsAction::SetTextSelection { anchor, focus }
        }
        "expand" => SemanticsAction::Expand,
        "collapse" => SemanticsAction::Collapse,
        "dismiss" => SemanticsAction::Dismiss,
        "scroll_into_view" | "scrollintoview" => SemanticsAction::ScrollIntoView,
        "show_context_menu" | "showcontextmenu" => SemanticsAction::ShowContextMenu,
        other => return Err(format!("unsupported semantics action '{other}'")),
    })
}

/// 解析单条 JSON-RPC 2.0 文本请求并返回序列化响应字符串。
pub fn handle_devtools_request(
    runtime: &mut UiRuntime,
    viewport: Vec2,
    request_json: &str,
) -> String {
    let response = match serde_json::from_str::<Value>(request_json) {
        Ok(request) => handle_devtools_json(runtime, viewport, &request),
        Err(err) => rpc_err(Value::Null, -32700, format!("parse error: {err}")),
    };
    serde_json::to_string(&response).expect("devtools response must serialize")
}

/// 处理已解析的 JSON-RPC 2.0 请求并返回结构化响应。
pub fn handle_devtools_json(
    runtime: &mut UiRuntime,
    viewport: Vec2,
    request: &Value,
) -> Value {
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let Some(method) = request.get("method").and_then(Value::as_str) else {
        return rpc_err(id, -32600, "invalid request: missing string 'method'");
    };
    let params = request.get("params").unwrap_or(&Value::Null);

    match method {
        "ui.ping" => rpc_ok(
            id,
            json!({
                "ok": true,
                "protocol": DEVTOOLS_PROTOCOL_VERSION,
                "methods": DEVTOOLS_METHODS,
                "viewport": { "width": viewport.x, "height": viewport.y },
            }),
        ),
        "ui.tree" => {
            runtime.update(viewport);
            rpc_ok(
                id,
                runtime.dump_semantics_json().unwrap_or(Value::Null),
            )
        }
        "ui.query" => {
            runtime.update(viewport);
            let role = match params.get("role").and_then(Value::as_str) {
                Some(raw) => match parse_role(raw) {
                    Some(role) => Some(role),
                    None => {
                        return rpc_err(id, -32602, format!("unknown semantics role '{raw}'"));
                    }
                },
                None => None,
            };
            let query = SemanticsQuery {
                test_id: params.get("test_id").and_then(Value::as_str),
                role,
                label_contains: params.get("label_contains").and_then(Value::as_str),
                value_equals: params.get("value_equals").and_then(Value::as_str),
                enabled_only: params
                    .get("enabled_only")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            };
            let matches = runtime
                .query_semantics(&query)
                .into_iter()
                .map(|node| {
                    json!({
                        "id": node.id.to_string(),
                        "test_id": runtime.scene().test_id_for(node.id),
                        "role": format!("{:?}", node.semantics.role),
                        "label": node.semantics.label,
                        "value": node.semantics.value,
                        "enabled": node.enabled,
                        "focused": node.focused,
                        "bounds": {
                            "x": node.bounds.min.x,
                            "y": node.bounds.min.y,
                            "width": node.bounds.width(),
                            "height": node.bounds.height(),
                        },
                        "actions": node.semantics.actions.iter().map(|a| format!("{a:?}")).collect::<Vec<_>>(),
                    })
                })
                .collect::<Vec<_>>();
            rpc_ok(id, json!({ "count": matches.len(), "nodes": matches }))
        }
        "ui.act" => {
            runtime.update(viewport);
            let target = if let Some(test_id) = params.get("test_id").and_then(Value::as_str) {
                match runtime.widget_by_test_id(test_id) {
                    Some(widget_id) => widget_id,
                    None => {
                        return rpc_err(
                            id,
                            -32000,
                            format!("widget with test_id '{test_id}' not found"),
                        );
                    }
                }
            } else if let Some(raw_uuid) = params.get("target").and_then(Value::as_str) {
                match Uuid::parse_str(raw_uuid) {
                    Ok(uuid) => uuid,
                    Err(err) => {
                        return rpc_err(id, -32602, format!("invalid target UUID: {err}"));
                    }
                }
            } else {
                return rpc_err(id, -32602, "ui.act requires 'test_id' or 'target'");
            };
            let action = match parse_action(params) {
                Ok(action) => action,
                Err(err) => return rpc_err(id, -32602, err),
            };
            runtime.perform_semantics_action(SemanticsActionRequest { target, action });
            let frame = runtime.update(viewport);
            let actions = frame
                .actions
                .iter()
                .map(|a| {
                    json!({
                        "source": a.source.to_string(),
                        "test_id": runtime.scene().test_id_for(a.source),
                        "kind": format!("{:?}", a.kind),
                    })
                })
                .collect::<Vec<_>>();
            rpc_ok(
                id,
                json!({
                    "ok": true,
                    "target": target.to_string(),
                    "actions": actions,
                }),
            )
        }
        "ui.screenshot" => {
            let width = params
                .get("width")
                .and_then(Value::as_f64)
                .map_or(viewport.x, |v| v as f32)
                .max(1.0);
            let height = params
                .get("height")
                .and_then(Value::as_f64)
                .map_or(viewport.y, |v| v as f32)
                .max(1.0);
            let bg = match params.get("background").and_then(Value::as_array) {
                Some(arr) if arr.len() == 4 => [
                    arr[0].as_u64().unwrap_or(0) as u8,
                    arr[1].as_u64().unwrap_or(0) as u8,
                    arr[2].as_u64().unwrap_or(0) as u8,
                    arr[3].as_u64().unwrap_or(255) as u8,
                ],
                _ => runtime.theme().palette.canvas.into(),
            };
            let size = Vec2::new(width, height);
            runtime.update(size);
            let snapshot = runtime.scene_mut().mesh_snapshot(size);
            let (pw, ph, rgba) = snapshot.rasterize_rgba(bg);
            let non_bg_pixels = rgba.chunks_exact(4).filter(|px| *px != bg).count();
            let saved_path = if let Some(path) = params.get("path").and_then(Value::as_str) {
                if let Err(err) = save_rgba_png(path, pw, ph, &rgba) {
                    return rpc_err(id, -32000, format!("failed to write PNG '{path}': {err}"));
                }
                Some(path.to_owned())
            } else {
                None
            };
            rpc_ok(
                id,
                json!({
                    "width": pw,
                    "height": ph,
                    "pixel_bytes": rgba.len(),
                    "non_bg_pixels": non_bg_pixels,
                    "path": saved_path,
                }),
            )
        }
        "ui.theme" => {
            if let Some(mode) = params.get("mode").and_then(Value::as_str) {
                let next = match mode.to_ascii_lowercase().as_str() {
                    "light" => Theme::light(),
                    "dark" => Theme::dark(),
                    other => {
                        return rpc_err(
                            id,
                            -32602,
                            format!("theme mode must be 'light' or 'dark', got '{other}'"),
                        );
                    }
                };
                if let Err(err) = runtime.set_theme(next) {
                    return rpc_err(id, -32000, format!("failed to apply theme: {err}"));
                }
                runtime.update(viewport);
            }
            rpc_ok(
                id,
                json!({
                    "mode": format!("{:?}", runtime.theme().mode),
                }),
            )
        }
        "ui.schema" => rpc_ok(id, WidgetFactoryRegistry::new().export_agent_schema_json()),
        other => rpc_err(id, -32601, format!("method not found: '{other}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{declarative::DeclarativeUi, font::FontAtlas};
    use math::Color32;

    #[test]
    fn devtools_json_rpc_supports_ping_tree_query_act_theme_schema_and_screenshot() {
        let xml = r#"<VBox id="root"><Button id="submit" text="提交"/><Alert id="banner" kind="info" title="准备就绪"/></VBox>"#;
        let registry = WidgetFactoryRegistry::new();
        let mut ui = DeclarativeUi::new(
            xml,
            "",
            &registry,
            std::collections::BTreeMap::new(),
            Color32::from_rgb(16, 18, 24),
            FontAtlas::default(),
        )
        .unwrap();
        let vp = Vec2::new(320.0, 200.0);

        let ping = handle_devtools_json(ui.runtime_mut(), vp, &json!({ "id": 1, "method": "ui.ping" }));
        assert_eq!(ping["result"]["ok"], true);
        assert_eq!(ping["result"]["protocol"], DEVTOOLS_PROTOCOL_VERSION);

        let tree = handle_devtools_json(ui.runtime_mut(), vp, &json!({ "id": 2, "method": "ui.tree" }));
        assert!(tree.to_string().contains("\"test_id\":\"submit\""));

        let query = handle_devtools_json(
            ui.runtime_mut(),
            vp,
            &json!({ "id": 3, "method": "ui.query", "params": { "role": "button", "label_contains": "提" } }),
        );
        assert_eq!(query["result"]["count"], 1);
        assert_eq!(query["result"]["nodes"][0]["test_id"], "submit");

        let act = handle_devtools_json(
            ui.runtime_mut(),
            vp,
            &json!({ "id": 4, "method": "ui.act", "params": { "test_id": "submit", "action": "activate" } }),
        );
        assert_eq!(act["result"]["ok"], true);
        assert_eq!(act["result"]["actions"][0]["kind"], "Activated");

        let theme = handle_devtools_json(
            ui.runtime_mut(),
            vp,
            &json!({ "id": 5, "method": "ui.theme", "params": { "mode": "light" } }),
        );
        assert_eq!(theme["result"]["mode"], "Light");

        let schema = handle_devtools_json(ui.runtime_mut(), vp, &json!({ "id": 6, "method": "ui.schema" }));
        assert!(schema["result"]["widget_count"].as_u64().unwrap_or(0) >= 50);

        let out_png = std::env::temp_dir().join(format!("eui_devtools_{}.png", Uuid::new_v4()));
        let shot = handle_devtools_json(
            ui.runtime_mut(),
            vp,
            &json!({ "id": 7, "method": "ui.screenshot", "params": { "path": out_png.to_string_lossy() } }),
        );
        assert_eq!(shot["result"]["width"], 320);
        assert!(out_png.exists());
        let _ = std::fs::remove_file(&out_png);

        let bad_raw = handle_devtools_request(ui.runtime_mut(), vp, "{not json");
        assert!(bad_raw.contains("-32700"));
    }

    #[test]
    fn devtools_and_form_widgets_support_semantics_actions() {
        let xml = r#"<VBox id="root">
          <TextInput id="ti" text="hello world"/>
          <RadioGroup id="rg" value="a"><Item key="a" text="A"/><Item key="b" text="B"/></RadioGroup>
          <RadioButton id="rb" text="Single"/>
          <Dropdown id="dd" label="More"><MenuItem key="m1" label="One"/></Dropdown>
        </VBox>"#;
        let registry = WidgetFactoryRegistry::new();
        let mut ui = DeclarativeUi::new(
            xml,
            "",
            &registry,
            std::collections::BTreeMap::new(),
            Color32::from_rgb(16, 18, 24),
            FontAtlas::default(),
        )
        .unwrap();
        let vp = Vec2::new(640.0, 480.0);

        let sel = handle_devtools_json(
            ui.runtime_mut(),
            vp,
            &json!({ "id": 1, "method": "ui.act", "params": { "test_id": "ti", "action": "set_text_selection", "anchor": 0, "focus": 5 } }),
        );
        assert_eq!(sel["result"]["ok"], true);

        let rg = handle_devtools_json(
            ui.runtime_mut(),
            vp,
            &json!({ "id": 2, "method": "ui.act", "params": { "test_id": "rg", "action": "set_value", "value": "b" } }),
        );
        assert_eq!(rg["result"]["ok"], true);

        let rb = handle_devtools_json(
            ui.runtime_mut(),
            vp,
            &json!({ "id": 3, "method": "ui.act", "params": { "test_id": "rb", "action": "set_value", "value": "true" } }),
        );
        assert_eq!(rb["result"]["ok"], true);
        assert_eq!(rb["result"]["actions"][0]["kind"], "SelectionChanged");

        let dd_open = handle_devtools_json(
            ui.runtime_mut(),
            vp,
            &json!({ "id": 4, "method": "ui.act", "params": { "test_id": "dd", "action": "expand" } }),
        );
        assert_eq!(dd_open["result"]["ok"], true);
        assert_eq!(dd_open["result"]["actions"][0]["kind"], "Opened");

        let dd_close = handle_devtools_json(
            ui.runtime_mut(),
            vp,
            &json!({ "id": 5, "method": "ui.act", "params": { "test_id": "dd", "action": "dismiss" } }),
        );
        assert_eq!(dd_close["result"]["ok"], true);
        assert_eq!(dd_close["result"]["actions"][0]["kind"], "Closed");
    }

    #[cfg(all(feature = "color-picker", feature = "time-picker"))]
    #[test]
    fn devtools_color_and_time_picker_semantics_actions() {
        let xml = r#"<VBox id="root">
          <ColorPicker id="cp"/>
          <TimePicker id="tp" value="09:30:00"/>
        </VBox>"#;
        let registry = WidgetFactoryRegistry::new();
        let mut ui = DeclarativeUi::new(
            xml,
            "",
            &registry,
            std::collections::BTreeMap::new(),
            Color32::from_rgb(16, 18, 24),
            FontAtlas::default(),
        )
        .unwrap();
        let vp = Vec2::new(640.0, 480.0);

        let cp_open = handle_devtools_json(
            ui.runtime_mut(),
            vp,
            &json!({ "id": 6, "method": "ui.act", "params": { "test_id": "cp", "action": "activate" } }),
        );
        assert_eq!(cp_open["result"]["ok"], true);
        assert_eq!(cp_open["result"]["actions"][0]["kind"], "Opened");

        let cp_close = handle_devtools_json(
            ui.runtime_mut(),
            vp,
            &json!({ "id": 7, "method": "ui.act", "params": { "test_id": "cp", "action": "activate" } }),
        );
        assert_eq!(cp_close["result"]["ok"], true);
        assert_eq!(cp_close["result"]["actions"][0]["kind"], "Closed");

        let tp_set = handle_devtools_json(
            ui.runtime_mut(),
            vp,
            &json!({ "id": 8, "method": "ui.act", "params": { "test_id": "tp", "action": "set_value", "value": "14:45:00" } }),
        );
        assert_eq!(tp_set["result"]["ok"], true);
        assert_eq!(tp_set["result"]["actions"][0]["kind"], "ValueChanged");
    }
}
