//! Direct local project MCP backend (`--project PATH [--source author|saved] [--write]`).
//! Operates directly on local v3 document projects through the formal `ProjectDocumentSession`
//! and `LocalTransport` without launching any GUI.

use super::recipes::{
    CATALOG_BLUEPRINT_NODES_URI, CATALOG_MATH_FUNCTIONS_URI, RECIPES_RESOURCE_URI,
    blueprint_nodes_catalog_resource_spec, blueprint_nodes_catalog_value,
    math_functions_catalog_resource_spec, math_functions_catalog_value,
    quickstart_recipes_value, recipes_resource_spec,
};
use super::{bridge_to_mcp_error, mcp_server_info};
use crate::args::{CliArgs, Command, InputSource, ProjectSource};
use crate::backend::{ReadRequest, Transport};
use crate::local::LocalTransport;
use cell_editor_host::automation::{
    Request,
    mcp::{
        domain_query_schema, normalize_mcp_json_keys, project_catalog_query_schema,
        project_entrypoint_query_schema, project_settings_query_schema,
    },
};
use cell_editor_protocol::mcp::{
    McpBackend, McpResourceSpec, McpServerInfo, McpToolCallError, tool_spec, with_output_schema,
};
use serde_json::{Value, json};
use std::path::PathBuf;

const LOCAL_INSTRUCTIONS: &str = "Read cell://recipes/quickstart for verified JSON shapes. Prefer agent.query for node inspection, ui.apply_tree for building nested UI layouts in one call, command.batch for chaining blueprint/project edits with symbolic $ref/${...} outputs, and preview.screenshot to visually inspect UI layouts offscreen.";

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

pub struct LocalProjectMcpBackend {
    path: PathBuf,
    source: ProjectSource,
    writable: bool,
    write_session: crate::local_batch::LocalWriteSessionCache,
}

impl LocalProjectMcpBackend {
    pub fn new(path: PathBuf, source: ProjectSource, writable: bool) -> Self {
        Self {
            path,
            source,
            writable,
            write_session: crate::local_batch::LocalWriteSessionCache::new(),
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
        self.write_session.invalidate();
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
        self.write_session.invalidate();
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
                "command.batch",
                "ui.apply_tree",
                "history.undo",
                "history.redo",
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
        if self.path.exists() {
            if let Ok(mut merged) = self.run_local_read(Request::AgentCapabilities) {
                patch_local_agent_capabilities(&mut merged, self.can_write(), self.source_label());
                return merged;
            }
        }
        self.capabilities_value()
    }

    fn call_write_tool(
        &self,
        name: &str,
        arguments: &Value,
        obj: &serde_json::Map<String, Value>,
    ) -> Result<Value, McpToolCallError> {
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
                self.run_document_command(Command::DocumentExecute, None, Some(arguments))
            }
            "command.batch" => {
                let request = crate::local_batch::CommandBatchRequest::from_value(arguments.clone())
                    .map_err(bridge_to_mcp_error)?;
                self.write_session.run_command_batch(&self.path, request)
                    .map_err(bridge_to_mcp_error)
            }
            "ui.apply_tree" => {
                let request = crate::local_batch::UiApplyTreeRequest::from_value(arguments.clone())
                    .map_err(bridge_to_mcp_error)?;
                self.write_session.run_ui_apply_tree(&self.path, request)
                    .map_err(bridge_to_mcp_error)
            }
            "history.undo" | "history.redo" => {
                let asset_val = obj.get("asset").cloned().ok_or_else(|| {
                    McpToolCallError::new("invalid_request", "`asset` (`asset:<uuid>`) is required")
                })?;
                let asset: db::AssetId =
                    serde_json::from_value(asset_val).map_err(|err| {
                        McpToolCallError::new("invalid_request", format!("invalid `asset`: {err}"))
                    })?;
                let expected_revision = obj.get("expected_revision").and_then(Value::as_u64);
                let redo = name == "history.redo";
                self.write_session.run_local_history_step(
                    &self.path,
                    asset,
                    expected_revision,
                    redo,
                )
                .map_err(bridge_to_mcp_error)
            }
            "project.save" => {
                let mut save_args = arguments.clone();
                if let Some(map) = save_args.as_object_mut() {
                    if !map.contains_key("command_id") || map["command_id"].is_null() {
                        map.insert(
                            "command_id".to_owned(),
                            json!(crate::local_batch::next_command_id()),
                        );
                    }
                }
                self.run_document_command(Command::ProjectSave, None, Some(&save_args))
            }
            "command.result.get" => {
                let req = obj.get("request").ok_or_else(|| {
                    McpToolCallError::new("invalid_request", "`request` object is required")
                })?;
                self.run_document_command(Command::DocumentResultGet, None, Some(req))
            }
            "command.result.ack" => {
                let conf = obj.get("confirmation").ok_or_else(|| {
                    McpToolCallError::new("invalid_request", "`confirmation` object is required")
                })?;
                self.run_document_command(Command::DocumentResultAck, None, Some(conf))
            }
            "project.compact" => self.run_document_command(Command::ProjectCompact, None, None),
            _ => Err(McpToolCallError::unknown_tool(name)),
        }
    }
}

fn is_blocked_only_by_read_only(item: &serde_json::Map<String, Value>) -> bool {
    matches!(
        item.get("reason").and_then(Value::as_str),
        None | Some("read_only" | "host_grant_denied")
    )
}

fn patch_local_agent_capabilities(merged: &mut Value, can_write: bool, source_label: &str) {
    let Some(obj) = merged.as_object_mut() else {
        return;
    };
    obj.insert("host_kind".into(), json!("local_project"));
    obj.insert("writable".into(), json!(can_write));
    obj.insert("local_mcp_writable".into(), json!(can_write));
    obj.insert("local_source".into(), json!(source_label));
    obj.insert("authoring_authority".into(), json!("ProjectDocumentSession"));
    if !can_write {
        return;
    }

    obj.insert("access".into(), json!("writable"));
    obj.insert("author_mode".into(), json!("writable"));
    obj.insert("write_enabled".into(), json!(true));
    obj.insert("transport".into(), json!("local_project_writable"));
    obj.insert(
        "supported_local_commands".into(),
        json!(LOCAL_WRITABLE_COMMANDS),
    );

    let Some(effective) = obj
        .get_mut("effective_authoring")
        .and_then(Value::as_object_mut)
    else {
        return;
    };
    effective.insert("access".into(), json!("writable"));
    effective.insert("write_enabled".into(), json!(true));

    let mut supported_tags = Vec::new();
    if let Some(commands) = effective.get_mut("commands").and_then(Value::as_array_mut) {
        for entry in commands {
            let Some(item) = entry.as_object_mut() else {
                continue;
            };
            let tag = item
                .get("tag")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            if LOCAL_WRITABLE_COMMANDS.contains(&tag.as_str()) && is_blocked_only_by_read_only(item)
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
            if is_blocked_only_by_read_only(item) {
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
    obj.insert("supported_prepare_commands".into(), json!(supported_tags));
}

impl McpBackend for LocalProjectMcpBackend {
    fn server_info(&self) -> McpServerInfo {
        mcp_server_info("local-project")
    }

    fn instructions(&self) -> Option<&'static str> {
        Some(LOCAL_INSTRUCTIONS)
    }

    fn cache_ttl_ms(&self, uri: Option<&str>) -> u64 {
        match uri {
            None
            | Some(
                RECIPES_RESOURCE_URI | CATALOG_MATH_FUNCTIONS_URI | CATALOG_BLUEPRINT_NODES_URI,
            ) => 60_000,
            Some(_) => 0,
        }
    }

    fn list_tools(&mut self) -> Result<Vec<Value>, McpToolCallError> {
        let domain_query = domain_query_schema();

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
                with_output_schema(
                    query_tool,
                    json!({
                        "type": "object",
                        "properties": {
                            "asset": {"type": "string"},
                            "project_revision": {"type": "integer"},
                            "document_revision": {"type": "integer"},
                            "nodes": {"type": "array"},
                            "next_cursor": {"type": ["string", "null"]}
                        },
                        "required": ["nodes"]
                    }),
                )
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
                with_output_schema(
                    preview_tool,
                    json!({
                        "type": "object",
                        "properties": {
                            "width": {"type": "integer"},
                            "height": {"type": "integer"},
                            "mime_type": {"type": "string"},
                            "widgets": {"type": "array"}
                        },
                        "required": ["width", "height", "mime_type"]
                    }),
                )
            },
            with_output_schema(
                tool_spec(
                    "project.info",
                    "Read local project manifest, revision, source, and dirty status without launching GUI.",
                    json!({}),
                    &[],
                    true,
                    false,
                    true,
                ),
                json!({
                    "type": "object",
                    "properties": {
                        "project_id": {"type": "string"},
                        "name": {"type": "string"},
                        "project_revision": {"type": "integer"}
                    }
                }),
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
                json!({"query": project_catalog_query_schema()}),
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
                json!({"query": project_settings_query_schema()}),
                &["query"],
                true,
                false,
                true,
            ),
            tool_spec(
                "project.entrypoint",
                "Read one authorized project entrypoint at an exact revision.",
                json!({"query": project_entrypoint_query_schema()}),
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
                {
                    let mut batch = tool_spec(
                        "command.batch",
                        "Execute 1..=64 local project commands in one session with automatic project/document revision chaining and symbolic $ref / ${step_id:/path} output references.",
                        json!({}),
                        &[],
                        false,
                        true,
                        false,
                    );
                    batch["inputSchema"] = crate::local_batch::command_batch_input_schema();
                    with_output_schema(
                        batch,
                        json!({
                            "type": "object",
                            "properties": {
                                "project_revision": {"type": "integer"},
                                "steps": {"type": "array"}
                            },
                            "required": ["project_revision", "steps"]
                        }),
                    )
                },
                {
                    let mut ui_tree = tool_spec(
                        "ui.apply_tree",
                        "Declaratively create a nested UI widget tree (containers, leaves, plain-value properties, auto Frame replace_content, optional CSS stylesheet) in a single MCP call and return local alias-to-ref mappings.",
                        json!({}),
                        &[],
                        false,
                        true,
                        false,
                    );
                    ui_tree["inputSchema"] = crate::local_batch::ui_apply_tree_input_schema();
                    with_output_schema(
                        ui_tree,
                        json!({
                            "type": "object",
                            "properties": {
                                "project_revision": {"type": "integer"},
                                "aliases": {"type": "object"}
                            },
                            "required": ["project_revision", "aliases"]
                        }),
                    )
                },
                tool_spec(
                    "history.undo",
                    "Undo the last document command on a local asset through ProjectDocumentSession.",
                    json!({
                        "asset": {"type": "string", "description": "Target asset id (`asset:<uuid>`)."},
                        "expected_revision": {"type": "integer", "minimum": 0, "description": "Optional current project_revision guard."}
                    }),
                    &["asset"],
                    false,
                    false,
                    false,
                ),
                tool_spec(
                    "history.redo",
                    "Redo the last undone document command on a local asset through ProjectDocumentSession.",
                    json!({
                        "asset": {"type": "string", "description": "Target asset id (`asset:<uuid>`)."},
                        "expected_revision": {"type": "integer", "minimum": 0, "description": "Optional current project_revision guard."}
                    }),
                    &["asset"],
                    false,
                    false,
                    false,
                ),
                tool_spec(
                    "project.save",
                    "Explicitly save author changes through ProjectDocumentSession.",
                    json!({
                        "expected_revision": {"type": "integer", "minimum": 0},
                        "command_id": {"type": "string", "description": "Optional idempotency command_id (auto-generated if omitted)."}
                    }),
                    &["expected_revision"],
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
        let arguments = normalize_mcp_json_keys(arguments);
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
                if let Some(session) = self.write_session.cached_session() {
                    crate::local_document::run_projected_query_with_session(
                        &session,
                        self.source,
                        self.writable,
                        input,
                    )
                    .map_err(bridge_to_mcp_error)
                } else {
                    crate::local_document::run_projected_query(
                        &self.path,
                        self.source,
                        self.writable,
                        input,
                    )
                    .map_err(bridge_to_mcp_error)
                }
            }
            "preview.screenshot" => {
                let request:
                    cell_editor_host::automation::headless_preview::HeadlessUiPreviewRequest =
                    serde_json::from_value(arguments)
                        .map_err(|err| McpToolCallError::new("invalid_request", err.to_string()))?;
                if let Some(session) = self.write_session.cached_session() {
                    crate::local_document::run_headless_ui_preview_with_session(
                        &session,
                        self.source,
                        request,
                    )
                    .map_err(bridge_to_mcp_error)
                } else {
                    crate::local_document::run_headless_ui_preview(&self.path, self.source, request)
                        .map_err(bridge_to_mcp_error)
                }
            }
            "project.info" => {
                if let Some(session) = self.write_session.cached_session() {
                    crate::local_document::project_info_with_session(
                        &session,
                        &self.path,
                        self.source,
                    )
                    .map_err(bridge_to_mcp_error)
                } else {
                    self.run_document_command(Command::ProjectInfo, None, None)
                }
            }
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
            "project.create" | "command.execute" | "command.batch" | "ui.apply_tree"
            | "history.undo" | "history.redo"
            | "project.save" | "command.result.get" | "command.result.ack"
            | "project.compact" => self.call_write_tool(name, &arguments, obj),
            _ => Err(McpToolCallError::unknown_tool(name)),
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
            recipes_resource_spec(),
            math_functions_catalog_resource_spec(),
            blueprint_nodes_catalog_resource_spec(),
        ])
    }

    fn read_resource(&mut self, uri: &str) -> Result<(String, String), McpToolCallError> {
        let value = match uri {
            "cell://capabilities" => self.capabilities_value(),
            "cell://agent/capabilities" => self.agent_capabilities_value(),
            "cell://project/info" => {
                if let Some(session) = self.write_session.cached_session() {
                    crate::local_document::project_info_with_session(
                        &session,
                        &self.path,
                        self.source,
                    )
                    .map_err(bridge_to_mcp_error)?
                } else {
                    self.run_document_command(Command::ProjectInfo, None, None)?
                }
            }
            RECIPES_RESOURCE_URI => quickstart_recipes_value(),
            CATALOG_MATH_FUNCTIONS_URI => math_functions_catalog_value(),
            CATALOG_BLUEPRINT_NODES_URI => blueprint_nodes_catalog_value(),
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
