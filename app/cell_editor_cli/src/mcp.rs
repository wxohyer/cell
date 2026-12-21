//! Unified standard Model Context Protocol (MCP 2025-11-25) stdio server for `cell_editor_cli`.
//!
//! Supports all three CLI targets through one protocol transport (`cell_editor_protocol::mcp`):
//! - `--instance ID` (or default auto-select single running GUI Editor)
//! - `--session ID` (running windowless `session serve` Host)
//! - `--project PATH [--source author|saved] [--write]` (direct local v3 document project, no GUI)
//!
//! Tool lists and resources dynamically reflect the active Host, session, source, and authorization.

use crate::args::{CliArgs, Command, InputSource, ProjectSource};
use crate::backend::{ReadRequest, Transport};
use crate::local::LocalTransport;
use cell_editor_host::automation::{
    self, BridgeError, HostKind, Instance, Request,
    mcp::{tool_request, tools as host_tools, wait_operation},
};
use cell_editor_protocol::mcp::{
    McpBackend, McpResourceSpec, McpServerInfo, McpToolCallError, serve_stdio, tool_spec,
};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::PathBuf;

/// Run the standard MCP stdio loop for the parsed CLI target.
/// stdout is strictly reserved for newline-delimited JSON-RPC 2.0 frames.
pub fn run_stdio(
    args: &CliArgs,
    reader: &mut impl BufRead,
    writer: &mut impl Write,
) -> Result<(), BridgeError> {
    if let Some(path) = args.project.clone() {
        let mut backend = LocalProjectMcpBackend::new(path, args.source, args.write);
        return serve_stdio(&mut backend, reader, writer)
            .map_err(|err| BridgeError::new("transport", err.to_string()));
    }
    let (selected, expected_kind) = match (&args.instance, &args.session) {
        (Some(id), None) => (Some(id.clone()), Some(HostKind::Gui)),
        (None, Some(id)) => (Some(id.clone()), Some(HostKind::HeadlessSession)),
        _ => (None, None),
    };
    let mut backend = ConnectedMcpBackend::new(selected, expected_kind);
    serve_stdio(&mut backend, reader, writer)
        .map_err(|err| BridgeError::new("transport", err.to_string()))
}

fn bridge_to_mcp_error(error: BridgeError) -> McpToolCallError {
    let mut out = McpToolCallError::new(error.code, error.message);
    if let Some(operation) = error.operation {
        out = out.with_operation(operation);
    }
    out
}

fn mcp_server_info(mode: &str) -> McpServerInfo {
    McpServerInfo {
        name: format!("cell-editor-cli-{mode}"),
        version: env!("CARGO_PKG_VERSION").into(),
    }
}

fn quickstart_recipes_value() -> Value {
    json!({
        "schema_version": 1,
        "summary": "Minimal runnable JSON recipes for common Cell local/session MCP authoring tasks.",
        "recipes": {
            "create_ui_asset": {
                "notes": "Use kind {\"custom\": \"ui\"} (not \"document\"). Prefix command_id with projectcmd:<uuid>. Chain project_revision/document_revision directly from the command.execute reply.",
                "tool": "command.execute",
                "arguments": {
                    "expected_revision": 0,
                    "command_id": "projectcmd:00000000-0000-4000-8000-000000000001",
                    "command": {
                        "command": "create_asset",
                        "parent": {"entry": "project", "id": "project:<uuid>"},
                        "name": "MainUI",
                        "kind": {"custom": "ui"}
                    }
                }
            },
            "lightweight_query": {
                "notes": "Prefer agent.query over document.query/capabilities.discover for node inspection; default projection omits the ~250KB operation schema.",
                "tool": "agent.query",
                "arguments": {
                    "asset": "asset:<uuid>",
                    "query": {
                        "scope": null,
                        "kinds": [],
                        "include_descendants": true,
                        "cursor": null,
                        "limit": 64
                    }
                }
            },
            "slider_attributes": {
                "notes": "All ui.properties_set attribute.<key> entries (including min/max/step/value) MUST use {\"kind\": \"text\", \"value\": \"...\"} or {\"kind\": \"null\"}, never numeric literals.",
                "tool": "command.execute",
                "arguments": {
                    "expected_revision": 1,
                    "command_id": "projectcmd:00000000-0000-4000-8000-000000000002",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": "asset:<uuid>",
                        "request": {
                            "schema_version": cell_semantics::SEMANTIC_SCHEMA_VERSION,
                            "expected_revision": 1,
                            "operation": "ui.properties_set",
                            "arguments": {
                                "ui.node": "node:<uuid>",
                                "ui.updates": {
                                    "attribute.min": {"kind": "text", "value": "-3"},
                                    "attribute.max": {"kind": "text", "value": "3"},
                                    "attribute.step": {"kind": "text", "value": "0.1"},
                                    "attribute.value": {"kind": "text", "value": "1"}
                                }
                            }
                        }
                    }
                }
            },
            "variable_initial_value": {
                "notes": "Behavior initial/default values use namespaced object syntax {\"behavior.kind\": \"number\", \"behavior.value\": 1} (or boolean/string/integer/null).",
                "tool": "command.execute",
                "arguments": {
                    "expected_revision": 2,
                    "command_id": "projectcmd:00000000-0000-4000-8000-000000000003",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": "asset:<uuid>",
                        "request": {
                            "schema_version": cell_semantics::SEMANTIC_SCHEMA_VERSION,
                            "expected_revision": 2,
                            "operation": "behavior.slot_initial_set",
                            "arguments": {
                                "behavior.slot": "var:<uuid>",
                                "behavior.value": {
                                    "behavior.kind": "number",
                                    "behavior.value": 1.0
                                }
                            }
                        }
                    }
                }
            },
            "plot_curve_with_parameters": {
                "notes": "Deterministic plot curves only sample pure scalar function closures (no GetVariable/SetVariable). Declare dynamic coefficients as function input parameters and map them in ui.plot_curve_create via ui.parameters.",
                "tool": "command.execute",
                "arguments": {
                    "expected_revision": 3,
                    "command_id": "projectcmd:00000000-0000-4000-8000-000000000004",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": "asset:<uuid>",
                        "request": {
                            "schema_version": cell_semantics::SEMANTIC_SCHEMA_VERSION,
                            "expected_revision": 3,
                            "operation": "ui.plot_curve_create",
                            "arguments": {
                                "ui.plot": "node:<plot-uuid>",
                                "ui.function": "func:<uuid>",
                                "ui.input": "x",
                                "ui.output": "y",
                                "ui.parameters": {
                                    "a": "var:<a-uuid>",
                                    "b": "var:<b-uuid>",
                                    "c": "var:<c-uuid>"
                                }
                            }
                        }
                    }
                }
            },
            "event_handler_and_graph_actions": {
                "notes": "Runtime UI data binding (ui.binding_set / bind-property) is disabled in RuntimeUiInstance. For reactive updates, ensure an event handler via behavior.event_handler_ensure, then batch node creation and pin wiring in one transactional behavior.graph_actions call targeting the blueprint.graph ref. Bind existing nodes in behavior.aliases, tag newly created nodes with behavior.alias, and connect pins using {\"behavior.node_alias\": ..., \"behavior.pin_key\": ...}.",
                "tool": "command.execute",
                "arguments": {
                    "expected_revision": 4,
                    "command_id": "projectcmd:00000000-0000-4000-8000-000000000005",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": "asset:<uuid>",
                        "request": {
                            "schema_version": cell_semantics::SEMANTIC_SCHEMA_VERSION,
                            "expected_revision": 4,
                            "target": "<blueprint.graph SemanticRef from agent.query>",
                            "operation": "behavior.graph_actions",
                            "arguments": {
                                "behavior.aliases": [
                                    {
                                        "behavior.alias": "handler",
                                        "behavior.reference": "<event handler blueprint.node SemanticRef>"
                                    }
                                ],
                                "behavior.actions": [
                                    {
                                        "behavior.operation": "behavior.local_reference_create",
                                        "behavior.alias": "set_var",
                                        "behavior.arguments": {
                                            "behavior.local_kind": "variable_set",
                                            "behavior.target": "<variable SemanticRef>"
                                        }
                                    },
                                    {
                                        "behavior.operation": "blueprint.pin_connect",
                                        "behavior.arguments": {
                                            "blueprint.from": {
                                                "behavior.node_alias": "handler",
                                                "behavior.pin_key": "exec"
                                            },
                                            "blueprint.to": {
                                                "behavior.node_alias": "set_var",
                                                "behavior.pin_key": "exec"
                                            }
                                        }
                                    }
                                ]
                            }
                        }
                    }
                }
            },
            "headless_ui_preview": {
                "notes": "Render any {\"custom\": \"ui\"} asset completely offscreen via CPU rasterizer (no GUI/GPU required). Returns an MCP image/png content block, optional PNG file at output_path, and per-widget layout bounds.",
                "tool": "preview.screenshot",
                "arguments": {
                    "asset": "asset:<uuid>",
                    "width": 1280,
                    "height": 720,
                    "theme": "dark",
                    "output_path": "/tmp/cell-ui-preview.png",
                    "include_widgets": true
                }
            }
        }
    })
}

/// Connected MCP backend targeting a running GUI Editor (`--instance`) or
/// windowless session Host (`--session`).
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
        if filtered.len() == 1 {
            Ok(filtered.into_iter().next().unwrap())
        } else {
            Err(BridgeError::new(
                "invalid_request",
                "select --instance or --session explicitly when zero or multiple hosts are running",
            ))
        }
    }

    fn fetch_capabilities(&self) -> Result<(Instance, Value), BridgeError> {
        let instance = self.resolve_instance()?;
        let value = automation::request(&instance, Request::Capabilities)?;
        Ok((instance, value))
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

fn tool_allowed_by_capabilities(name: &str, instance: &Instance, caps: &Value) -> bool {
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

    fn list_tools(&mut self) -> Result<Vec<Value>, McpToolCallError> {
        let mut all = host_tools().as_array().cloned().unwrap_or_default();
        all.push(tool_spec(
            "agent.capabilities",
            "Read compact agent-oriented capabilities for the connected Host, session, source, and authorization.",
            json!({}),
            &[],
            true,
            false,
            true,
        ));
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
        let result = match name {
            "editor.instances" => {
                if !arguments.as_object().is_some_and(serde_json::Map::is_empty) {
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
                        McpToolCallError::new("invalid_request", "instance string is required")
                    })?
                    .to_owned();
                let probe = Self::new(Some(id.clone()), self.expected_kind);
                let instance = probe.resolve_instance().map_err(bridge_to_mcp_error)?;
                let reply =
                    automation::request(&instance, Request::Attach).map_err(bridge_to_mcp_error)?;
                self.selected = Some(id);
                Ok(reply)
            }
            "agent.capabilities" => {
                let instance = self.resolve_instance().map_err(bridge_to_mcp_error)?;
                automation::request(&instance, Request::AgentCapabilities)
            }
            "operation.wait" => {
                let operation = arguments
                    .get("operation")
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        McpToolCallError::new("invalid_request", "operation ID is required")
                    })?;
                let timeout_ms = arguments
                    .get("timeout_ms")
                    .and_then(Value::as_u64)
                    .unwrap_or(5_000)
                    .min(30_000);
                let instance = match self.resolve_instance() {
                    Ok(instance) => instance,
                    Err(mut error) => {
                        error.operation = Some(operation.to_owned());
                        return Err(bridge_to_mcp_error(error));
                    }
                };
                wait_operation(&instance, operation, timeout_ms)
            }
            "editor.screenshot" => {
                let request = tool_request(name, arguments).map_err(bridge_to_mcp_error)?;
                let instance = self.resolve_instance().map_err(bridge_to_mcp_error)?;
                let pending = automation::request(&instance, request).map_err(bridge_to_mcp_error)?;
                let Some(operation) = pending["operation"].as_str() else {
                    return Ok(pending);
                };
                let waited = wait_operation(&instance, operation, 15_000).map_err(bridge_to_mcp_error)?;
                let state = &waited["receipt"]["state"];
                if state == "completed" {
                    let payload = waited["receipt"]["result"].clone();
                    let _ = automation::request(
                        &instance,
                        Request::OperationAck {
                            operation: operation.to_owned(),
                        },
                    );
                    return Ok(payload);
                }
                if state == "failed" {
                    let _ = automation::request(
                        &instance,
                        Request::OperationAck {
                            operation: operation.to_owned(),
                        },
                    );
                    let err: BridgeError =
                        serde_json::from_value(waited["receipt"]["error"].clone())
                            .unwrap_or_else(|_| BridgeError::new("internal", "screenshot failed"));
                    return Err(bridge_to_mcp_error(err));
                }
                Err(BridgeError::new(
                    "timeout",
                    format!("screenshot did not complete within 15s (state={state})"),
                ))
            }
            _ => {
                let request = tool_request(name, arguments).map_err(bridge_to_mcp_error)?;
                let instance = self.resolve_instance().map_err(bridge_to_mcp_error)?;
                automation::request(&instance, request)
            }
        };
        result.map_err(bridge_to_mcp_error)
    }

    fn list_resources(&mut self) -> Result<Vec<McpResourceSpec>, McpToolCallError> {
        Ok(vec![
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
            McpResourceSpec {
                uri: "cell://recipes/quickstart".into(),
                name: "Authoring Quickstart Recipes".into(),
                description: Some(
                    "Minimal runnable JSON recipes for UI assets, lightweight queries, slider attributes, behavior values, and plot curves."
                        .into(),
                ),
                mime_type: Some("application/json".into()),
            },
        ])
    }

    fn read_resource(&mut self, uri: &str) -> Result<(String, String), McpToolCallError> {
        if uri == "cell://recipes/quickstart" {
            let text = serde_json::to_string_pretty(&quickstart_recipes_value())
                .map_err(|err| McpToolCallError::new("internal", err.to_string()))?;
            return Ok(("application/json".into(), text));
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

/// Direct local project MCP backend (`--project PATH [--source author|saved] [--write]`).
/// Operates directly on local v3 document projects through the formal `ProjectDocumentSession`
/// and `LocalTransport` without launching any GUI.
pub struct LocalProjectMcpBackend {
    path: PathBuf,
    source: ProjectSource,
    writable: bool,
}

impl LocalProjectMcpBackend {
    pub fn new(path: PathBuf, source: ProjectSource, writable: bool) -> Self {
        Self {
            path,
            source,
            writable,
        }
    }

    fn can_write(&self) -> bool {
        self.writable && self.source == ProjectSource::Author
    }

    fn source_label(&self) -> &'static str {
        match self.source {
            ProjectSource::Author => "author",
            ProjectSource::Saved => "saved",
        }
    }

    fn local_cli_args(&self, command: Command, name: Option<String>) -> CliArgs {
        CliArgs {
            json: true,
            agent: false,
            instance: None,
            session: None,
            project: Some(self.path.clone()),
            document_project: true,
            write: self.writable,
            source: self.source,
            command,
            input: InputSource::Stdin,
            timeout_ms: crate::args::DEFAULT_TIMEOUT_MS,
            no_wait: false,
            profile: Default::default(),
            output: None,
            overwrite: false,
            name,
            creation_profile: None,
            recipe: None,
        }
    }

    fn run_document_command(
        &self,
        command: Command,
        name: Option<String>,
        input: Option<&Value>,
    ) -> Result<Value, McpToolCallError> {
        let cli_args = self.local_cli_args(command, name);
        let bytes = match input {
            Some(value) => serde_json::to_vec(value)
                .map_err(|err| McpToolCallError::new("invalid_request", err.to_string()))?,
            None => Vec::new(),
        };
        let mut cursor = std::io::Cursor::new(bytes);
        let execution = crate::run_local_document(&cli_args, &mut cursor);
        if let Some(error) = execution.outcome.value.get("error") {
            let code = error
                .get("code")
                .and_then(Value::as_str)
                .unwrap_or("internal");
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("local document command failed");
            return Err(McpToolCallError::new(code, message));
        }
        let value = execution.outcome.value.clone();
        execution
            .acknowledge_output()
            .map_err(bridge_to_mcp_error)?;
        Ok(value)
    }

    fn run_local_read(&self, request: Request) -> Result<Value, McpToolCallError> {
        let checked = ReadRequest::try_from(request).map_err(bridge_to_mcp_error)?;
        let mut transport = LocalTransport::new(self.path.clone(), self.source);
        let instance = transport
            .select_instance(None)
            .map_err(bridge_to_mcp_error)?;
        transport
            .request(&instance, checked)
            .map_err(bridge_to_mcp_error)
    }

    fn capabilities_value(&self) -> Value {
        let exists = self.path.exists();
        let can_write = self.can_write();
        let mut supported_tools = vec![
            "editor.capabilities",
            "agent.capabilities",
            "agent.query",
            "preview.screenshot",
            "project.info",
            "asset.list",
            "project.catalog",
            "document.query",
            "capabilities.discover",
            "project.settings",
            "project.entrypoint",
        ];
        if can_write {
            supported_tools.extend([
                "project.create",
                "command.execute",
                "project.save",
                "command.result.get",
                "command.result.ack",
                "project.compact",
            ]);
        }
        json!({
            "host_kind": "local_project",
            "project_path": self.path.to_string_lossy(),
            "project_exists": exists,
            "source": self.source_label(),
            "writable": can_write,
            "gui_required": false,
            "supported_tools": supported_tools,
            "authoring_authority": "ProjectDocumentSession",
        })
    }

    fn agent_capabilities_value(&self) -> Value {
        const LOCAL_WRITABLE_COMMANDS: &[&str] = &[
            "create_asset",
            "create_folder",
            "rename_entry",
            "delete_entries",
            "set_entrypoint",
            "update_project_settings",
            "save_all",
            "apply_semantic_action",
        ];
        if self.path.exists() {
            if let Ok(mut merged) = self.run_local_read(Request::AgentCapabilities) {
                let can_write = self.can_write();
                if let Some(obj) = merged.as_object_mut() {
                    obj.insert("host_kind".into(), json!("local_project"));
                    obj.insert("writable".into(), json!(can_write));
                    obj.insert("local_mcp_writable".into(), json!(can_write));
                    obj.insert("local_source".into(), json!(self.source_label()));
                    obj.insert("authoring_authority".into(), json!("ProjectDocumentSession"));
                    if can_write {
                        obj.insert("access".into(), json!("writable"));
                        obj.insert("author_mode".into(), json!("writable"));
                        obj.insert("write_enabled".into(), json!(true));
                        obj.insert("transport".into(), json!("local_project_writable"));
                        obj.insert(
                            "supported_local_commands".into(),
                            json!(LOCAL_WRITABLE_COMMANDS),
                        );
                        if let Some(effective) = obj
                            .get_mut("effective_authoring")
                            .and_then(Value::as_object_mut)
                        {
                            effective.insert("access".into(), json!("writable"));
                            effective.insert("write_enabled".into(), json!(true));
                            let mut supported_tags = Vec::new();
                            if let Some(commands) = effective
                                .get_mut("commands")
                                .and_then(Value::as_array_mut)
                            {
                                for entry in commands {
                                    let Some(item) = entry.as_object_mut() else {
                                        continue;
                                    };
                                    let tag = item
                                        .get("tag")
                                        .and_then(Value::as_str)
                                        .unwrap_or_default()
                                        .to_owned();
                                    let blocked_only_by_ro = matches!(
                                        item.get("reason").and_then(Value::as_str),
                                        None | Some("read_only" | "host_grant_denied")
                                    );
                                    if LOCAL_WRITABLE_COMMANDS.contains(&tag.as_str())
                                        && blocked_only_by_ro
                                    {
                                        item.insert("supported".into(), json!(true));
                                        if item.contains_key("authorized") {
                                            item.insert("authorized".into(), json!(true));
                                        }
                                        item.insert("reason".into(), Value::Null);
                                        supported_tags.push(tag);
                                    }
                                }
                            }
                            if let Some(operations) = effective
                                .get_mut("domain_operations")
                                .and_then(Value::as_array_mut)
                            {
                                for entry in operations {
                                    let Some(item) = entry.as_object_mut() else {
                                        continue;
                                    };
                                    let blocked_only_by_ro = matches!(
                                        item.get("reason").and_then(Value::as_str),
                                        None | Some("read_only" | "host_grant_denied")
                                    );
                                    if blocked_only_by_ro {
                                        item.insert("supported".into(), json!(true));
                                        if item.contains_key("authorized") {
                                            item.insert("authorized".into(), json!(true));
                                        }
                                        item.insert("reason".into(), Value::Null);
                                    }
                                }
                            }
                            effective.insert(
                                "supported_prepare_commands".into(),
                                json!(supported_tags.clone()),
                            );
                            obj.insert(
                                "supported_prepare_commands".into(),
                                json!(supported_tags),
                            );
                        }
                    }
                }
                return merged;
            }
        }
        self.capabilities_value()
    }
}

impl McpBackend for LocalProjectMcpBackend {
    fn server_info(&self) -> McpServerInfo {
        mcp_server_info("local-project")
    }

    fn list_tools(&mut self) -> Result<Vec<Value>, McpToolCallError> {
        let semantic_query = json!({
            "type": "object",
            "properties": {
                "scope": {"type": ["object", "null"]},
                "kinds": {"type": "array", "items": {"type": "string"}},
                "include_descendants": {"type": "boolean"},
                "cursor": {"type": ["string", "null"]},
                "limit": {"type": ["integer", "null"], "minimum": 1, "maximum": 4096}
            },
            "required": ["scope", "kinds", "include_descendants", "cursor", "limit"],
            "additionalProperties": false
        });
        let domain_query = json!({
            "type": "object",
            "properties": {
                "schema_version": {"type": "integer", "const": cell_semantics::SEMANTIC_SCHEMA_VERSION},
                "asset": {"type": "string"},
                "query": semantic_query
            },
            "required": ["schema_version", "asset", "query"],
            "additionalProperties": false
        });

        let mut tools = vec![
            tool_spec(
                "editor.capabilities",
                "Inspect local project Host capabilities, source (author/saved), and write authorization.",
                json!({}),
                &[],
                true,
                false,
                true,
            ),
            tool_spec(
                "agent.capabilities",
                "Read compact agent-oriented capabilities for the local project binding.",
                json!({}),
                &[],
                true,
                false,
                true,
            ),
            {
                let mut query_tool = tool_spec(
                    "agent.query",
                    "Run a lightweight projected document query without the ~250KB operation schema (preferred for inspecting nodes and revisions).",
                    json!({}),
                    &[],
                    true,
                    false,
                    true,
                );
                query_tool["inputSchema"] =
                    cell_editor_host::automation::agent_discovery::read_inputs()["agent.query"]
                        .clone();
                query_tool
            },
            {
                let mut preview_tool = tool_spec(
                    "preview.screenshot",
                    "Render a local {\"custom\": \"ui\"} asset offscreen via CPU software rasterizer without launching a GUI. Returns an MCP image/png block, optional output_path PNG file, and per-widget layout bounds.",
                    json!({}),
                    &[],
                    true,
                    false,
                    true,
                );
                preview_tool["inputSchema"] =
                    cell_editor_host::automation::headless_preview::tool_input_schema();
                preview_tool
            },
            tool_spec(
                "project.info",
                "Read local project manifest, revision, source, and dirty status without launching GUI.",
                json!({}),
                &[],
                true,
                false,
                true,
            ),
            tool_spec(
                "asset.list",
                "List project assets with cursor pagination from the selected source (author or saved).",
                json!({
                    "after": {"type": ["string", "null"]},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 4096}
                }),
                &[],
                true,
                false,
                true,
            ),
            tool_spec(
                "project.catalog",
                "Enumerate authorized resource metadata with revision-bound pagination (compatible with GUI MCP).",
                json!({
                    "query": {
                        "type": "object",
                        "properties": {
                            "schema_version": {"type": "integer", "const": cell_project::ASSET_QUERY_SCHEMA_VERSION},
                            "project": {"type": "string"},
                            "expected_revision": {"type": ["integer", "null"]},
                            "kinds": {"type": "array", "maxItems": 64},
                            "limit": {"type": "integer", "minimum": 1, "maximum": 4096},
                            "cursor": {"type": ["string", "null"]}
                        },
                        "required": ["schema_version", "project", "expected_revision", "kinds", "limit", "cursor"],
                        "additionalProperties": false
                    }
                }),
                &["query"],
                true,
                false,
                true,
            ),
            tool_spec(
                "document.query",
                "Run a bounded ProjectDomainQuery against the selected source (author or saved).",
                json!({"query": domain_query}),
                &["query"],
                true,
                false,
                true,
            ),
            tool_spec(
                "capabilities.discover",
                "Discover authorized domain schema and affordances for a target asset.",
                json!({"query": domain_query}),
                &["query"],
                true,
                false,
                true,
            ),
            tool_spec(
                "project.settings",
                "Read project settings at an exact revision.",
                json!({
                    "query": {
                        "type": "object",
                        "properties": {
                            "project": {"type": "string"},
                            "expected_revision": {"type": "integer", "minimum": 0}
                        },
                        "required": ["project", "expected_revision"],
                        "additionalProperties": false
                    }
                }),
                &["query"],
                true,
                false,
                true,
            ),
            tool_spec(
                "project.entrypoint",
                "Read one authorized project entrypoint at an exact revision.",
                json!({
                    "query": {
                        "type": "object",
                        "properties": {
                            "project": {"type": "string"},
                            "expected_revision": {"type": "integer", "minimum": 0},
                            "role": {"type": "string"}
                        },
                        "required": ["project", "expected_revision", "role"],
                        "additionalProperties": false
                    }
                }),
                &["query"],
                true,
                false,
                true,
            ),
        ];

        if self.can_write() {
            tools.extend([
                tool_spec(
                    "project.create",
                    "Create a new local v3 document project at --project PATH without launching GUI.",
                    json!({
                        "name": {"type": "string", "minLength": 1, "maxLength": 256}
                    }),
                    &["name"],
                    false,
                    false,
                    false,
                ),
                {
                    let mut execute = tool_spec(
                        "command.execute",
                        "Execute one revision-bound ProjectCommand with an explicit command_id through ProjectDocumentSession.",
                        json!({}),
                        &[],
                        false,
                        true,
                        false,
                    );
                    execute["inputSchema"] =
                        cell_editor_host::automation::schema::local_command_execute_input();
                    execute
                },
                tool_spec(
                    "project.save",
                    "Explicitly save author changes through ProjectDocumentSession.",
                    json!({
                        "expected_revision": {"type": "integer", "minimum": 0},
                        "command_id": {"type": "string"}
                    }),
                    &["expected_revision", "command_id"],
                    false,
                    true,
                    false,
                ),
                tool_spec(
                    "command.result.get",
                    "Look up an existing command result by ticket or original command without replaying writes.",
                    json!({
                        "request": {"type": "object"}
                    }),
                    &["request"],
                    true,
                    false,
                    true,
                ),
                tool_spec(
                    "command.result.ack",
                    "Acknowledge a terminal observed command result.",
                    json!({
                        "confirmation": {"type": "object"}
                    }),
                    &["confirmation"],
                    false,
                    false,
                    true,
                ),
                tool_spec(
                    "project.compact",
                    "Compact unreferenced segments in the local v3 document project.",
                    json!({}),
                    &[],
                    false,
                    true,
                    false,
                ),
            ]);
        }
        Ok(tools)
    }

    fn call_tool(&mut self, name: &str, arguments: Value) -> Result<Value, McpToolCallError> {
        let arguments = cell_editor_host::automation::mcp::normalize_mcp_json_keys(arguments);
        let obj = arguments.as_object().ok_or_else(|| {
            McpToolCallError::new("invalid_request", "tool arguments must be a JSON object")
        })?;
        match name {
            "editor.capabilities" => Ok(self.capabilities_value()),
            "agent.capabilities" => Ok(self.agent_capabilities_value()),
            "agent.query" => {
                let input: cell_editor_host::automation::agent_discovery::AgentQueryInput =
                    serde_json::from_value(arguments)
                        .map_err(|err| McpToolCallError::new("invalid_request", err.to_string()))?;
                crate::local_document::run_projected_query(
                    &self.path,
                    self.source,
                    self.writable,
                    input,
                )
                .map_err(bridge_to_mcp_error)
            }
            "preview.screenshot" => {
                let request:
                    cell_editor_host::automation::headless_preview::HeadlessUiPreviewRequest =
                    serde_json::from_value(arguments)
                        .map_err(|err| McpToolCallError::new("invalid_request", err.to_string()))?;
                crate::local_document::run_headless_ui_preview(&self.path, self.source, request)
                    .map_err(bridge_to_mcp_error)
            }
            "project.info" => self.run_document_command(Command::ProjectInfo, None, None),
            "asset.list" => self.run_document_command(Command::AssetList, None, Some(&arguments)),
            "project.catalog" => {
                let query = obj.get("query").ok_or_else(|| {
                    McpToolCallError::new("invalid_request", "`query` object is required")
                })?;
                let parsed: cell_project::ProjectAssetQuery =
                    serde_json::from_value(query.clone())
                        .map_err(|err| McpToolCallError::new("invalid_request", err.to_string()))?;
                self.run_local_read(Request::Catalog { query: parsed })
            }
            "document.query" => {
                let query = obj.get("query").ok_or_else(|| {
                    McpToolCallError::new("invalid_request", "`query` object is required")
                })?;
                self.run_document_command(Command::DocumentQuery, None, Some(query))
            }
            "capabilities.discover" => {
                let query = obj.get("query").ok_or_else(|| {
                    McpToolCallError::new("invalid_request", "`query` object is required")
                })?;
                let parsed: cell_project::ProjectDomainQuery =
                    serde_json::from_value(query.clone())
                        .map_err(|err| McpToolCallError::new("invalid_request", err.to_string()))?;
                if self.can_write() {
                    let mut value =
                        self.run_document_command(Command::DocumentQuery, None, Some(query))?;
                    if let Some(object) = value.as_object_mut() {
                        object.insert("host_kind".into(), json!("local_project"));
                        object.insert("access".into(), json!("writable"));
                        object.insert("author_mode".into(), json!("writable"));
                        object.insert("source".into(), json!(self.source_label()));
                    }
                    Ok(value)
                } else {
                    self.run_local_read(Request::Discover { query: parsed })
                }
            }
            "project.settings" => {
                let query = obj.get("query").ok_or_else(|| {
                    McpToolCallError::new("invalid_request", "`query` object is required")
                })?;
                let parsed = serde_json::from_value(query.clone())
                    .map_err(|err| McpToolCallError::new("invalid_request", err.to_string()))?;
                self.run_local_read(Request::ProjectSettings { query: parsed })
            }
            "project.entrypoint" => {
                let query = obj.get("query").ok_or_else(|| {
                    McpToolCallError::new("invalid_request", "`query` object is required")
                })?;
                let parsed = serde_json::from_value(query.clone())
                    .map_err(|err| McpToolCallError::new("invalid_request", err.to_string()))?;
                self.run_local_read(Request::Entrypoint { query: parsed })
            }
            "project.create" | "command.execute" | "project.save" | "command.result.get"
            | "command.result.ack" | "project.compact" => {
                if !self.can_write() {
                    return Err(McpToolCallError::new(
                        "permission_denied",
                        "local MCP write tools require --write with --source author",
                    ));
                }
                match name {
                    "project.create" => {
                        let project_name = obj
                            .get("name")
                            .and_then(Value::as_str)
                            .filter(|s| !s.trim().is_empty())
                            .ok_or_else(|| {
                                McpToolCallError::new(
                                    "invalid_request",
                                    "`name` non-empty string is required",
                                )
                            })?
                            .to_owned();
                        self.run_document_command(Command::ProjectCreate, Some(project_name), None)
                    }
                    "command.execute" => {
                        self.run_document_command(Command::DocumentExecute, None, Some(&arguments))
                    }
                    "project.save" => {
                        self.run_document_command(Command::ProjectSave, None, Some(&arguments))
                    }
                    "command.result.get" => {
                        let req = obj.get("request").ok_or_else(|| {
                            McpToolCallError::new("invalid_request", "`request` object is required")
                        })?;
                        self.run_document_command(Command::DocumentResultGet, None, Some(req))
                    }
                    "command.result.ack" => {
                        let conf = obj.get("confirmation").ok_or_else(|| {
                            McpToolCallError::new(
                                "invalid_request",
                                "`confirmation` object is required",
                            )
                        })?;
                        self.run_document_command(Command::DocumentResultAck, None, Some(conf))
                    }
                    "project.compact" => {
                        self.run_document_command(Command::ProjectCompact, None, None)
                    }
                    _ => unreachable!(),
                }
            }
            _ => Err(McpToolCallError::new(
                "unsupported",
                format!("unknown or unavailable MCP tool `{name}`"),
            )),
        }
    }

    fn list_resources(&mut self) -> Result<Vec<McpResourceSpec>, McpToolCallError> {
        Ok(vec![
            McpResourceSpec {
                uri: "cell://capabilities".into(),
                name: "Local Project Capabilities".into(),
                description: Some(
                    "Capabilities, source (author/saved), and write authorization for this local project."
                        .into(),
                ),
                mime_type: Some("application/json".into()),
            },
            McpResourceSpec {
                uri: "cell://agent/capabilities".into(),
                name: "Local Agent Capabilities".into(),
                description: Some("Compact agent discovery profile for this local project.".into()),
                mime_type: Some("application/json".into()),
            },
            McpResourceSpec {
                uri: "cell://project/info".into(),
                name: "Local Project Info".into(),
                description: Some("Manifest, revision, and status of this local project.".into()),
                mime_type: Some("application/json".into()),
            },
            McpResourceSpec {
                uri: "cell://recipes/quickstart".into(),
                name: "Authoring Quickstart Recipes".into(),
                description: Some(
                    "Minimal runnable JSON recipes for UI assets, lightweight queries, slider attributes, behavior values, and plot curves."
                        .into(),
                ),
                mime_type: Some("application/json".into()),
            },
        ])
    }

    fn read_resource(&mut self, uri: &str) -> Result<(String, String), McpToolCallError> {
        let value = match uri {
            "cell://capabilities" => self.capabilities_value(),
            "cell://agent/capabilities" => self.agent_capabilities_value(),
            "cell://project/info" => self.run_document_command(Command::ProjectInfo, None, None)?,
            "cell://recipes/quickstart" => quickstart_recipes_value(),
            _ => {
                return Err(McpToolCallError::new(
                    "not_found",
                    format!("unknown MCP resource `{uri}`"),
                ));
            }
        };
        let text = serde_json::to_string_pretty(&value)
            .map_err(|err| McpToolCallError::new("internal", err.to_string()))?;
        Ok(("application/json".into(), text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_editor_protocol::mcp::{MCP_PROTOCOL_VERSION, handle_message};

    fn unique_temp_project(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("cell-cli-mcp-{tag}-{}.cell", uuid::Uuid::new_v4()))
    }

    #[test]
    fn local_mcp_readonly_hides_and_blocks_write_tools_while_writable_creates_and_reads_project() {
        let project_path = unique_temp_project("lifecycle");

        // 1. Read-only MCP backend must NOT advertise write tools and must deny write calls.
        let mut ro =
            LocalProjectMcpBackend::new(project_path.clone(), ProjectSource::Author, false);
        let init = handle_message(
            &mut ro,
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
        )
        .unwrap();
        assert_eq!(init["result"]["protocolVersion"], MCP_PROTOCOL_VERSION);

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
            denied["result"]["structuredContent"]["error"]["code"],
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
}
