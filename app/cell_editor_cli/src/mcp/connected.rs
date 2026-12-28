//! Connected MCP backend targeting a running GUI Editor (`--instance`) or
//! windowless session Host (`--session`).

use super::recipes::{
    STATIC_RESOURCE_TTL_MS, is_static_resource, read_static_resource, static_resource_specs,
};
use super::{bridge_to_mcp_error, mcp_server_info};
use cell_editor_host::automation::{
    self, BridgeError, HostKind, Instance, Request,
    mcp::{
        await_screenshot_operation, tool_request, tools as host_tools,
        wait_operation,
    },
};
use cell_editor_protocol::mcp::{McpBackend, McpResourceSpec, McpServerInfo, McpToolCallError};
use serde_json::{Value, json};

const CONNECTED_INSTRUCTIONS: &str = "Read cell://recipes/quickstart and cell://catalog/ui-widgets for verified JSON shapes. Prefer agent.query over document.query/capabilities.discover for node inspection. Wait operations and review Diff before command.apply; never replay writes after Unknown.";

pub struct ConnectedMcpBackend {
    selected: Option<String>,
    expected_kind: Option<HostKind>,
}

impl ConnectedMcpBackend {
    pub fn new(selected: Option<String>, expected_kind: Option<HostKind>) -> Self {
        Self {
            selected,
            expected_kind,
        }
    }

    fn resolve_instance(&self) -> Result<Instance, BridgeError> {
        let available = automation::instances()?;
        let filtered: Vec<Instance> = match self.expected_kind {
            Some(kind) => available
                .into_iter()
                .filter(|item| item.host_kind == kind)
                .collect(),
            None => available,
        };
        if let Some(id) = self.selected.as_deref() {
            return filtered
                .into_iter()
                .find(|item| item.instance == id)
                .ok_or_else(|| {
                    BridgeError::new("instance_changed", "selected host startup is unavailable")
                });
        }
        let mut iter = filtered.into_iter();
        match (iter.next(), iter.next()) {
            (Some(only), None) => Ok(only),
            _ => Err(BridgeError::new(
                "invalid_request",
                "select --instance or --session explicitly when zero or multiple hosts are running",
            )),
        }
    }

    fn fetch_capabilities(&self) -> Result<(Instance, Value), BridgeError> {
        let instance = self.resolve_instance()?;
        let value = automation::request(&instance, Request::Capabilities)?;
        Ok((instance, value))
    }

    fn call_tool_inner(&mut self, name: &str, arguments: Value) -> Result<Value, BridgeError> {
        match name {
            "editor.instances" => {
                if !arguments
                    .as_object()
                    .is_some_and(serde_json::Map::is_empty)
                {
                    Err(BridgeError::new(
                        "invalid_request",
                        "editor.instances takes no arguments",
                    ))
                } else {
                    automation::instances().map(|list| json!({"instances": list}))
                }
            }
            "editor.attach" => {
                let id = arguments
                    .get("instance")
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        BridgeError::new("invalid_request", "instance string is required")
                    })?
                    .to_owned();
                let probe = Self::new(Some(id.clone()), self.expected_kind);
                let instance = probe.resolve_instance()?;
                let reply = automation::request(&instance, Request::Attach)?;
                self.selected = Some(id);
                Ok(reply)
            }
            "agent.capabilities" => {
                let instance = self.resolve_instance()?;
                automation::request(&instance, Request::AgentCapabilities)
            }
            "operation.wait" => {
                let operation = arguments
                    .get("operation")
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        BridgeError::new("invalid_request", "operation ID is required")
                    })?;
                let timeout_ms = arguments
                    .get("timeout_ms")
                    .and_then(Value::as_u64)
                    .unwrap_or(5_000)
                    .min(30_000);
                let instance = self.resolve_instance()?;
                wait_operation(&instance, operation, timeout_ms)
            }
            "editor.screenshot" => {
                let request = tool_request(name, arguments)?;
                let instance = self.resolve_instance()?;
                await_screenshot_operation(&instance, request, 15_000)
            }
            "document.query" => {
                let include_affordances = arguments
                    .get("include_affordances")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let include_schema = arguments
                    .get("include_schema")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let intent = arguments
                    .get("intent")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                let fields: Option<Vec<String>> = arguments
                    .get("fields")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    });
                let opts =
                    cell_editor_host::automation::read_contract::DocumentQueryProjectionOptions {
                        include_affordances,
                        include_schema,
                        intent,
                        fields,
                        projection_level: "L2".into(),
                    };
                opts.validate()?;
                let request = tool_request(name, arguments)?;
                let instance = self.resolve_instance()?;
                let mut value = automation::request(&instance, request)?;
                cell_editor_host::automation::read_contract::normalize_document_query_value(
                    &mut value, &opts,
                )?;
                Ok(value)
            }
            _ => {
                let request = tool_request(name, arguments)?;
                let instance = self.resolve_instance()?;
                automation::request(&instance, request)
            }
        }
    }
}

fn is_gui_only_tool(name: &str) -> bool {
    matches!(
        name,
        "editor.view_intent" | "editor.screenshot" | "preview.observe" | "preview.perform"
    ) || name.starts_with("editor.ui.")
        || name.starts_with("model.preview.")
}

fn is_always_read_tool(name: &str) -> bool {
    matches!(
        name,
        "editor.instances"
            | "editor.attach"
            | "editor.state"
            | "editor.capabilities"
            | "agent.capabilities"
            | "agent.query"
            | "capabilities.discover"
            | "project.catalog"
            | "document.query"
            | "project.settings"
            | "project.entrypoint"
            | "operation.get"
            | "operation.wait"
            | "operation.ack"
            | "function_package.catalog"
    )
}

pub(super) fn tool_allowed_by_capabilities(name: &str, instance: &Instance, caps: &Value) -> bool {
    if is_always_read_tool(name) {
        return true;
    }
    if is_gui_only_tool(name) && instance.host_kind != HostKind::Gui {
        return false;
    }
    if let Some(grants) = caps.get("operation_grants").and_then(Value::as_object) {
        if let Some(granted) = grants.get(name).and_then(Value::as_bool) {
            return granted;
        }
    }
    let write_enabled = caps
        .get("write_enabled")
        .and_then(Value::as_bool)
        .or_else(|| {
            caps.pointer("/effective_authoring/write_enabled")
                .and_then(Value::as_bool)
        })
        .unwrap_or(false);
    let no_project_write_granted = caps
        .pointer("/effective_authoring/availability")
        .and_then(Value::as_str)
        == Some("no_project")
        && (caps
            .get("write_granted")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || caps
                .pointer("/operation_grants/project.create")
                .and_then(Value::as_bool)
                .unwrap_or(false));
    if matches!(
        name,
        "command.prepare"
            | "command.apply"
            | "command.cancel"
            | "project.save_all"
            | "document.save"
            | "history.undo"
            | "history.redo"
    ) {
        return write_enabled || no_project_write_granted;
    }
    if name.starts_with("run.") {
        return caps
            .pointer("/headless_runtime/enabled")
            .and_then(Value::as_bool)
            .unwrap_or(instance.host_kind == HostKind::Gui);
    }
    true
}

impl McpBackend for ConnectedMcpBackend {
    fn server_info(&self) -> McpServerInfo {
        let mode = match self.expected_kind {
            Some(HostKind::HeadlessSession) => "session",
            Some(HostKind::Gui) => "instance",
            None => "connected",
        };
        mcp_server_info(mode)
    }

    fn instructions(&self) -> Option<&'static str> {
        Some(CONNECTED_INSTRUCTIONS)
    }

    fn tools_list_changed(&self) -> bool {
        true
    }

    fn cache_ttl_ms(&self, uri: Option<&str>) -> u64 {
        if uri.is_some_and(is_static_resource) {
            STATIC_RESOURCE_TTL_MS
        } else {
            0
        }
    }

    fn list_tools(&mut self) -> Result<Vec<Value>, McpToolCallError> {
        let all = host_tools().as_array().cloned().unwrap_or_default();
        let Ok((instance, caps)) = self.fetch_capabilities() else {
            // No reachable Host yet: expose discovery & explicit attach only.
            let discovery = all
                .into_iter()
                .filter(|tool| {
                    matches!(
                        tool.get("name").and_then(Value::as_str),
                        Some("editor.instances" | "editor.attach")
                    )
                })
                .collect();
            return Ok(discovery);
        };
        Ok(all
            .into_iter()
            .filter(|tool| {
                tool.get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|name| tool_allowed_by_capabilities(name, &instance, &caps))
            })
            .collect())
    }

    fn call_tool(&mut self, name: &str, arguments: Value) -> Result<Value, McpToolCallError> {
        // Receipt tools MUST retain the requested operation ID on any transport/selection error.
        let receipt_operation = matches!(name, "operation.wait" | "operation.get" | "operation.ack")
            .then(|| {
                arguments
                    .get("operation")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .flatten();
        self.call_tool_inner(name, arguments)
            .map_err(|mut err| {
                if let Some(operation) = receipt_operation {
                    if err.operation.is_none() {
                        err = err.with_operation(operation);
                    }
                }
                bridge_to_mcp_error(err)
            })
    }

    fn list_resources(&mut self) -> Result<Vec<McpResourceSpec>, McpToolCallError> {
        let mut resources = vec![
            McpResourceSpec {
                uri: "cell://capabilities".into(),
                name: "Host Capabilities".into(),
                description: Some(
                    "Full capabilities, limits, and active grants for the connected Host.".into(),
                ),
                mime_type: Some("application/json".into()),
            },
            McpResourceSpec {
                uri: "cell://agent/capabilities".into(),
                name: "Compact Agent Capabilities".into(),
                description: Some("Compact agent discovery profile for the connected Host.".into()),
                mime_type: Some("application/json".into()),
            },
            McpResourceSpec {
                uri: "cell://state".into(),
                name: "Host State".into(),
                description: Some("Current view/session observation of the connected Host.".into()),
                mime_type: Some("application/json".into()),
            },
        ];
        resources.extend(static_resource_specs());
        Ok(resources)
    }

    fn read_resource(&mut self, uri: &str) -> Result<(String, String), McpToolCallError> {
        if let Some(value) = read_static_resource(uri) {
            let text = serde_json::to_string_pretty(&value)
                .map_err(|err| McpToolCallError::new("internal", err.to_string()))?;
            return Ok(("application/json".into(), text));
        }
        if is_static_resource(uri) {
            let detail = if let Some(tag) = uri.strip_prefix("cell://catalog/ui-widgets/") {
                if tag.eq_ignore_ascii_case("surface") {
                    format!(
                        "UI widget `{tag}` is not a standalone registered widget tag. `surface` is a declarative attribute on containers/leaves (e.g. `Frame`, `Row`, `HBox`, `VBox`). Fetch `cell://catalog/ui-widgets` for valid tags and `capabilities.surface` examples."
                    )
                } else {
                    format!(
                        "unknown UI widget `{tag}` in catalog; fetch `cell://catalog/ui-widgets` to list valid widget tags and alternatives."
                    )
                }
            } else {
                format!("unknown static MCP resource `{uri}`")
            };
            return Err(McpToolCallError::new("not_found", detail));
        }
        let instance = self.resolve_instance().map_err(bridge_to_mcp_error)?;
        let request = match uri {
            "cell://capabilities" => Request::Capabilities,
            "cell://agent/capabilities" => Request::AgentCapabilities,
            "cell://state" => Request::State,
            _ => {
                return Err(McpToolCallError::new(
                    "not_found",
                    format!("unknown MCP resource `{uri}`"),
                ));
            }
        };
        let value = automation::request(&instance, request).map_err(bridge_to_mcp_error)?;
        let text = serde_json::to_string_pretty(&value)
            .map_err(|err| McpToolCallError::new("internal", err.to_string()))?;
        Ok(("application/json".into(), text))
    }
}
