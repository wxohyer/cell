//! Newline JSON-RPC stdio adapter. stdout is reserved exclusively for protocol messages.
use super::protocol::{MAX_MESSAGE_BYTES, MAX_RESULT_BYTES};
use super::{BridgeError, Instance, Reply, Request, instances, request};
use serde_json::{Value, json};
use std::{
    io::{BufRead, Write},
    time::{Duration, Instant},
};
const MCP_VERSION: &str = "2025-11-25";

pub fn select_instance(id: Option<&str>) -> Result<Instance, BridgeError> {
    let available = instances()?;
    if let Some(id) = id {
        return available
            .into_iter()
            .find(|i| i.instance == id)
            .ok_or_else(|| {
                BridgeError::new("instance_changed", "selected editor startup is unavailable")
            });
    }
    let mut iter = available.into_iter();
    match (iter.next(), iter.next()) {
        (Some(only), None) => Ok(only),
        _ => Err(BridgeError::new(
            "invalid_request",
            "select an instance explicitly when zero or multiple editors are running",
        )),
    }
}
fn tool(
    name: &str,
    description: &str,
    properties: Value,
    required: &[&str],
    read_only: bool,
) -> Value {
    json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false},"annotations":{"readOnlyHint":read_only && name!="editor.view_intent","destructiveHint":matches!(name,"command.apply"|"history.undo"|"history.redo"|"project.save_all"|"document.save"),"idempotentHint":read_only || name=="operation.ack","openWorldHint":false}})
}
/// Shared JSON Schema for `cell_semantics::SemanticQuery`, reused by both connected and local MCP backends.
pub fn semantic_query_schema() -> Value {
    let default_semantic_query = serde_json::to_value(cell_semantics::SemanticQuery::default())
        .unwrap_or_else(|_| json!({}));
    json!({
        "type": "object",
        "properties": {
            "scope": {
                "type": ["object", "null"],
                "description": "Complete SemanticRef from the current snapshot; null selects the document."
            },
            "kinds": {"type": "array", "items": {"type": "string"}, "uniqueItems": true},
            "include_descendants": {"type": "boolean"},
            "cursor": {"type": ["string", "null"]},
            "limit": {"type": ["integer", "null"], "minimum": 1, "maximum": 4096}
        },
        "required": ["scope", "kinds", "include_descendants", "cursor", "limit"],
        "additionalProperties": false,
        "default": default_semantic_query
    })
}

/// Shared JSON Schema for `cell_project::ProjectDomainQuery`, reused by both connected and local MCP backends.
pub fn domain_query_schema() -> Value {
    json!({
        "type": "object",
        "description": "Exact current ProjectDomainQuery. Use its schema_version and the shown SemanticQuery default; no baseline is silently filled in.",
        "properties": {
            "schema_version": {"type": "integer", "const": cell_semantics::SEMANTIC_SCHEMA_VERSION},
            "asset": {"type": "string", "description": "Typed AssetId from project.catalog."},
            "query": semantic_query_schema()
        },
        "required": ["schema_version", "asset", "query"],
        "additionalProperties": false
    })
}

pub fn tools() -> Value {
    let revision = json!({"type":"integer","minimum":0,"description":"Exact project_revision from the authorized query; never replaced with latest."});
    let asset = json!({"type":"string","description":"Typed AssetId from project.catalog."});
    let domain_query = domain_query_schema();
    let mut agent_query_tool = tool(
        "agent.query",
        "Run a lightweight projected document query without the ~250KB operation schema (preferred for inspecting nodes and revisions).",
        json!({}),
        &[],
        true,
    );
    agent_query_tool["inputSchema"] = super::agent_discovery::read_inputs()["agent.query"].clone();
    let mut tools: Vec<Value> = vec![
        tool(
            "editor.instances",
            "List running same-user editor instances.",
            json!({}),
            &[],
            true
        ),
        tool(
            "editor.attach",
            "Select an exact editor startup. Does not open a project or launch a window.",
            json!({"instance":{"type":"string"}}),
            &["instance"],
            true
        ),
        tool(
            "editor.state",
            "Observe active window/view/document/mode/zoom. This is not author content.",
            json!({}),
            &[],
            true
        ),
        tool(
            "editor.capabilities",
            "Read bridge limits, complete wire schemas and schemas.blueprint_program: formal author templates, typed Host ABI catalog and configuration discovery instructions. Host ABI declarations do not imply implemented runtime support; use capabilities.discover for authorized current target affordances.",
            json!({}),
            &[],
            true
        ),
        tool(
            "agent.capabilities",
            "Read compact agent-oriented capabilities for the connected Host, session, source, and authorization.",
            json!({}),
            &[],
            true
        ),
        agent_query_tool,
        tool(
            "capabilities.discover",
            "Discover the authorized domain schema and snapshot using a bounded ProjectDomainQuery. For UI author properties, inspect each ui.widget node properties[ui.allowed_properties]: formal roles, allowed attribute field names, wire/literal types, units, ranges, null reset and typed layout operations. Never guess CSS/source keys or use reserved style strings.",
            json!({"query":domain_query}),
            &["query"],
            true
        ),
        tool(
            "project.catalog",
            "Enumerate authorized resource metadata with revision-bound pagination.",
            json!({"query":{"type":"object","properties":{"schema_version":{"type":"integer","const":cell_project::ASSET_QUERY_SCHEMA_VERSION},"project":{"type":"string"},"expected_revision":{"type":["integer","null"]},"kinds":{"type":"array","maxItems":64},"limit":{"type":"integer","minimum":1,"maximum":4096},"cursor":{"type":["string","null"]}},"required":["schema_version","project","expected_revision","kinds","limit","cursor"],"additionalProperties":false}}),
            &["query"],
            true
        ),
        tool(
            "document.query",
            "Read author content via the authorized domain query. Password author properties are author data; runtime observations are redacted.",
            json!({"query":domain_query}),
            &["query"],
            true
        ),
        tool(
            "command.prepare",
            "Prepare a declared ProjectCommand at the exact baseline. Returns an operation ID; wait for its full Diff and opaque prepared handle. Does not write. Discover formally typed behavior operations on the owner asset. Arbitrary bind/on/command properties, external fragments, filesystem and lifecycle operations are unavailable.",
            json!({"command":{"type":"object","properties":{"command":{"type":"string"}},"required":["command"]},"label":{"type":"string","maxLength":1024},"expected_revision":revision}),
            &["command", "label", "expected_revision"],
            false
        ),
        tool(
            "command.apply",
            "Consume the original reviewed handle once. Never replay after Unknown. Returns an operation ID, not an assertion that Content was saved.",
            json!({"prepared":{"type":"string"}}),
            &["prepared"],
            false
        ),
        tool(
            "command.cancel",
            "Release an unconsumed prepared handle without applying it. Never cancels an already applied command.",
            json!({"prepared":{"type":"string"}}),
            &["prepared"],
            false
        ),
        tool(
            "operation.get",
            "Read a bounded in-process receipt. Errors retain the requested operation ID, including attach/transport failures; retry this read with that ID, never replay the original write. Unknown is not a guarantee that a write did not happen.",
            json!({"operation":{"type":"string"}}),
            &["operation"],
            true
        ),
        tool(
            "operation.ack",
            "Acknowledge one definite terminal receipt and release its response. Pending/uncertain outcomes cannot be acknowledged. Errors retain the requested operation ID; retry only this idempotent ack. Keeps a bounded fact for this Host startup. Terminal bodies expire after 600 seconds; facts have no TTL and new operations stop at capacity.",
            json!({"operation":{"type":"string","format":"uuid"}}),
            &["operation"],
            false
        ),
        tool(
            "project.settings",
            "Read the original formal SettingsView including manifest_hash at exact project/revision; retains complete source context, no Catalog projection.",
            json!({"query":{"type":"object","properties":{"project":{"type":"string"},"expected_revision":revision},"required":["project","expected_revision"],"additionalProperties":false}}),
            &["query"],
            true
        ),
        tool(
            "project.entrypoint",
            "Read one current authorized entrypoint and its registered type policy at the exact project revision; does not use cached Manifest.",
            json!({"query":{"type":"object","properties":{"project":{"type":"string"},"expected_revision":revision,"role":{"type":"string","pattern":"^[A-Za-z0-9_.-]{1,128}$"}},"required":["project","expected_revision","role"],"additionalProperties":false}}),
            &["query"],
            true
        ),
        tool(
            "operation.wait",
            "Wait at most 30 seconds for an existing operation, without replaying it. Errors retain the requested operation ID, including attach/transport failures; retry only get/wait with that ID, never the original write.",
            json!({"operation":{"type":"string"},"timeout_ms":{"type":"integer","minimum":0,"maximum":30000}}),
            &["operation"],
            true
        ),
        tool(
            "project.save_all",
            "Prepare and atomically publish all dirty author documents through the current session, after Host approves complete requirements. Returns an operation ID.",
            json!({"expected_revision":revision}),
            &["expected_revision"],
            false
        ),
        tool(
            "document.save",
            "Publish one dirty author document through the current session. Returns an operation ID.",
            json!({"asset":asset,"expected_revision":revision}),
            &["asset", "expected_revision"],
            false
        ),
        tool(
            "history.undo",
            "Undo at the exact baseline; requires a complete-project write grant.",
            json!({"expected_revision":revision}),
            &["expected_revision"],
            false
        ),
        tool(
            "history.redo",
            "Redo at the exact baseline; requires a complete-project write grant.",
            json!({"expected_revision":revision}),
            &["expected_revision"],
            false
        ),
        tool(
            "editor.view_intent",
            "Send a typed, document-bound view intent. UI/Scene/Prefab support logic and design surface navigation; preview is UI-only. Fit and zoom use the current layout or Logic canvas. Does not modify author state or business bindings.",
            json!({"intent":super::schema::view_intent()}),
            &["intent"],
            true
        ),
        tool(
            "preview.perform",
            "Perform a basic runtime accessibility action in the observed UI preview. Exact asset/generation/target are required; values are not echoed. Does not modify author content or add business bindings.",
            json!({"asset":asset,"expected_generation":{"type":"string","minLength":1,"maxLength":256},"target":{"type":"string","format":"uuid"},"action":{"oneOf":[{"type":"object","properties":{"action":{"enum":["focus","activate","scroll_into_view"]}},"required":["action"],"additionalProperties":false},{"type":"object","properties":{"action":{"const":"set_value"},"value":{"type":"string","maxLength":16384}},"required":["action","value"],"additionalProperties":false},{"type":"object","properties":{"action":{"const":"set_text_selection"},"anchor":{"type":"integer","minimum":0},"focus":{"type":"integer","minimum":0}},"required":["action","anchor","focus"],"additionalProperties":false}]}}),
            &["asset", "expected_generation", "target", "action"],
            false
        ),
        tool(
            "preview.observe",
            "Observe runtime structure and logical-pixel geometry, with password content redacted; optional generation rejects stale observation.",
            json!({"expected_generation":{"type":["string","null"],"minLength":1,"maxLength":256}}),
            &[],
            true
        )
    ];
    for (name, description, input, readonly) in super::editor_ui_protocol::inputs() {
        let mut entry = tool(name, description, json!({}), &[], readonly);
        entry["inputSchema"] = input;
        tools.push(entry);
    }
    for (name, description, input, readonly) in super::breakpoint_protocol::inputs() {
        let mut entry = tool(name, description, json!({}), &[], readonly);
        entry["inputSchema"] = input;
        tools.push(entry);
    }
    for (name, description, input) in super::import_protocol::inputs() {
        let mut entry = tool(
            name,
            description,
            json!({}),
            &[],
            name == "function_package.catalog",
        );
        entry["inputSchema"] = input;
        tools.push(entry);
    }
    for (name, description, input) in super::lifecycle_protocol::inputs() {
        let mut entry = tool(name, description, json!({}), &[], false);
        entry["inputSchema"] = input;
        tools.push(entry);
    }
    for (name, description, input, readonly) in super::schema::runtime_inputs() {
        let mut entry = tool(name, description, json!({}), &[], readonly);
        entry["inputSchema"] = input;
        tools.push(entry);
    }
    for (name, description, input, readonly) in super::model_preview_protocol::inputs() {
        let mut entry = tool(name, description, json!({}), &[], readonly);
        entry["inputSchema"] = input;
        tools.push(entry);
    }
    for (name, description, input, readonly) in super::screenshot_protocol::inputs() {
        let mut entry = tool(name, description, json!({}), &[], readonly);
        entry["inputSchema"] = input;
        tools.push(entry);
    }
    if let Some(prepare_tool) = tools.iter_mut().find(|tool| tool["name"] == "command.prepare") {
        prepare_tool["inputSchema"] = super::schema::command_input();
    }
    for entry in &mut tools {
        if matches!(
            entry["name"].as_str(),
            Some(
                "command.prepare"
                    | "command.apply"
                    | "project.save_all"
                    | "document.save"
                    | "history.undo"
                    | "history.redo"
            )
        ) {
            let schema = &mut entry["inputSchema"];
            schema["properties"]["expected_context"] = super::schema::author_context_input();
            if let Some(required) = schema["required"].as_array_mut() {
                if !required.iter().any(|field| field == "expected_context") {
                    required.push(json!("expected_context"));
                }
            }
        }
    }
    Value::Array(tools)
}
pub fn wait_operation(instance: &Instance, operation: &str, timeout_ms: u64) -> Reply {
    wait_operation_with_request(operation, timeout_ms, || {
        request(
            instance,
            Request::Operation {
                operation: operation.into(),
            },
        )
    })
}
pub(super) fn wait_operation_with_request(
    operation: &str,
    timeout_ms: u64,
    read: impl FnMut() -> Reply,
) -> Reply {
    let start = Instant::now();
    wait_operation_with_timing(
        operation,
        timeout_ms,
        read,
        || start.elapsed(),
        std::thread::sleep,
    )
}
fn wait_operation_with_timing(
    operation: &str,
    timeout_ms: u64,
    mut read: impl FnMut() -> Reply,
    elapsed: impl Fn() -> Duration,
    mut sleep: impl FnMut(Duration),
) -> Reply {
    if timeout_ms > 30000 {
        return Err(
            BridgeError::new("invalid_request", "wait timeout exceeds 30000 ms")
                .with_operation(operation.into()),
        );
    }
    let timeout = Duration::from_millis(timeout_ms);
    loop {
        let result = read().map_err(|error| error.with_operation(operation.into()));
        // A Busy delivery has not replaced the accepted operation. Re-read only its
        // original receipt, including the transport's complete authorization each time.
        let retry_read = match &result {
            Ok(value) => value["receipt"]["state"] == "pending",
            Err(error) => error.code == "busy",
        };
        if !retry_read || elapsed() >= timeout {
            return result;
        }
        sleep(Duration::from_millis(50).min(timeout.saturating_sub(elapsed())));
        if elapsed() >= timeout {
            return result;
        }
    }
}
fn call(name: &str, args: Value, selected: &mut Option<String>) -> Reply {
    let receipt_operation = matches!(name, "operation.wait" | "operation.get" | "operation.ack")
        .then(|| args["operation"].as_str().map(str::to_owned))
        .flatten();
    call_inner(name, args, selected).map_err(|error| match receipt_operation {
        Some(operation) => error.with_operation(operation),
        None => error,
    })
}
/// Some LLM MCP tool-call bridges wrap JSON object keys containing dots (e.g. `ui.name`)
/// in literal double quotes (`"\"ui.name\""`). Strip matching outer double quotes on object
/// keys recursively when the unquoted key is non-empty and contains a dot.
pub fn normalize_mcp_json_keys(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut normalized = serde_json::Map::with_capacity(map.len());
            for (key, val) in map {
                let clean_key = key
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .filter(|s| !s.is_empty() && s.contains('.'))
                    .map(str::to_owned)
                    .unwrap_or(key);
                normalized.insert(clean_key, normalize_mcp_json_keys(val));
            }
            Value::Object(normalized)
        }
        Value::Array(items) => {
            Value::Array(items.into_iter().map(normalize_mcp_json_keys).collect())
        }
        other => other,
    }
}

/// Convert one declared MCP/CLI tool name and JSON arguments object into a typed `Request`.
/// Shared by both MCP stdio (`call_inner`) and `cell_editor_bridge` CLI so routing never drifts.
pub fn tool_request(name: &str, args: Value) -> Result<Request, BridgeError> {
    let args = normalize_mcp_json_keys(args);
    if !args.is_object() {
        return Err(BridgeError::new(
            "invalid_request",
            "tool arguments must be an object",
        ));
    }
    if name.starts_with("resource.package.")
        || name.starts_with("resource.import3d.")
        || name.starts_with("resource.function_package.")
        || name.starts_with("function_package.")
    {
        return super::import_protocol::tool_request(name, args);
    }
    if name.starts_with("project.debug.breakpoints.") {
        return super::breakpoint_protocol::tool_request(name, args);
    }
    if matches!(
        name,
        "project.create"
            | "project.create_with_profile"
                | "project.open"
    ) {
        return super::lifecycle_protocol::tool_request(name, args);
    }
    if name.starts_with("editor.ui.") {
        return super::editor_ui_protocol::tool_request(name, args);
    }
    if name.starts_with("run.") {
        return super::debug_protocol::tool_request(name, args);
    }
    if name.starts_with("model.preview.") {
        return super::model_preview_protocol::tool_request(name, args);
    }
    if name == "editor.screenshot" {
        return super::screenshot_protocol::tool_request(name, args);
    }
    if name == "agent.query" {
        let input: super::agent_discovery::AgentQueryInput = serde_json::from_value(args)
            .map_err(|err| BridgeError::new("invalid_request", err.to_string()))?;
        input.pagination.validate()?;
        return Ok(Request::AgentQuery {
            query: cell_project::ProjectDomainQuery {
                schema_version: cell_semantics::SEMANTIC_SCHEMA_VERSION,
                asset: input.asset,
                query: input.query,
            },
            projection: input.projection,
        });
    }
    let method = match name {
        "editor.state" => "state",
        "editor.capabilities" => "capabilities",
        "agent.capabilities" => "agent_capabilities",
        "capabilities.discover" => "discover",
        "project.catalog" => "catalog",
        "document.query" => "query",
        "command.prepare" => "prepare",
        "command.apply" => "apply",
        "command.cancel" => "cancel_prepared",
        "operation.get" => "operation",
        "operation.ack" => "operation_ack",
        "project.settings" => "project_settings",
        "project.entrypoint" => "entrypoint",
        "project.save_all" => "save_all",
        "document.save" => "save_document",
        "history.undo" | "history.redo" => "history",
        "editor.view_intent" => "view",
        "preview.observe" => "preview_observe",
        "preview.perform" => "preview_perform",
        _ => return Err(BridgeError::unsupported("unknown MCP tool")),
    };
    let mut object = args
        .as_object()
        .ok_or_else(|| BridgeError::new("invalid_request", "tool arguments must be an object"))
        .cloned()?;
    object.insert("method".into(), json!(method));
    if name.starts_with("history.") {
        object.insert("redo".into(), json!(name == "history.redo"));
    }
    if name == "preview.observe" {
        object.entry("expected_generation").or_insert(Value::Null);
    }
    super::protocol::checked_request_value(Value::Object(object))
}

/// Submit an async `editor.screenshot` request, wait for completion, and ACK the receipt.
/// Shared across connected MCP backends so polling/ACK semantics stay identical.
pub fn await_screenshot_operation(instance: &Instance, typed: Request, timeout_ms: u64) -> Reply {
    let pending = request(instance, typed)?;
    let Some(operation) = pending["operation"].as_str() else {
        return Ok(pending);
    };
    let waited = wait_operation(instance, operation, timeout_ms)?;
    let state = &waited["receipt"]["state"];
    if state == "completed" {
        let result = waited["receipt"]["result"].clone();
        let _ = request(
            instance,
            Request::OperationAck {
                operation: operation.to_owned(),
            },
        );
        return Ok(result);
    }
    if state == "failed" {
        let _ = request(
            instance,
            Request::OperationAck {
                operation: operation.to_owned(),
            },
        );
        let error: BridgeError = serde_json::from_value(waited["receipt"]["error"].clone())
            .unwrap_or_else(|_| BridgeError::new("internal", "screenshot failed"));
        return Err(error);
    }
    Err(BridgeError::new(
        "timeout",
        format!("screenshot did not complete within {}ms (state={state})", timeout_ms),
    ))
}

fn call_inner(name: &str, args: Value, selected: &mut Option<String>) -> Reply {
    if !args.is_object() {
        return Err(BridgeError::new(
            "invalid_request",
            "tool arguments must be an object",
        ));
    }
    if name == "editor.instances" {
        return instances().map(|v| json!({"instances":v}));
    }
    if name == "editor.attach" {
        let id = args["instance"]
            .as_str()
            .ok_or_else(|| BridgeError::new("invalid_request", "instance required"))?;
        let instance = select_instance(Some(id))?;
        let result = request(&instance, Request::Attach)?;
        *selected = Some(id.into());
        return Ok(result);
    }
    let instance = select_instance(selected.as_deref())?;
    if name == "operation.wait" {
        let operation = args["operation"]
            .as_str()
            .ok_or_else(|| BridgeError::new("invalid_request", "operation required"))?;
        return wait_operation(
            &instance,
            operation,
            args["timeout_ms"].as_u64().unwrap_or(30000),
        );
    }
    let typed = tool_request(name, args)?;
    if name == "editor.screenshot" {
        return await_screenshot_operation(&instance, typed, 15_000);
    }
    request(&instance, typed)
}
fn bounded_line(reader: &mut impl BufRead) -> Result<Option<Vec<u8>>, BridgeError> {
    let mut output = Vec::new();
    loop {
        let bytes = reader.fill_buf()?;
        if bytes.is_empty() {
            return if output.is_empty() {
                Ok(None)
            } else {
                Err(BridgeError::new(
                    "invalid_request",
                    "unterminated JSON-RPC line",
                ))
            };
        }
        let end = bytes.iter().position(|&v| v == b'\n');
        let count = end.map_or(bytes.len(), |v| v + 1);
        if output.len() + count > MAX_MESSAGE_BYTES {
            return Err(BridgeError::new(
                "budget_exceeded",
                "JSON-RPC message too large",
            ));
        }
        output.extend_from_slice(&bytes[..count]);
        reader.consume(count);
        if end.is_some() {
            return Ok(Some(output));
        }
    }
}
/// `selected` is only an instance selector; credentials are negotiated with the Host per call.
pub fn run(
    reader: &mut impl BufRead,
    writer: &mut impl Write,
    mut selected: Option<String>,
) -> Result<(), BridgeError> {
    let mut initialized = false;
    let mut ready = false;
    while let Some(line) = bounded_line(reader)? {
        let parsed = super::editor_ui_protocol::transport_json_value(&line);
        let message = match parsed {
            Ok(v) => v,
            Err(_) => {
                write_rpc(
                    writer,
                    json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}),
                )?;
                continue;
            }
        };
        let id = message.get("id").cloned();
        let method = message["method"].as_str().unwrap_or("");
        if message["jsonrpc"] != "2.0" || method.is_empty() {
            write_rpc(
                writer,
                json!({"jsonrpc":"2.0","id":id.unwrap_or(Value::Null),"error":{"code":-32600,"message":"Invalid Request"}}),
            )?;
            continue;
        }
        let Some(id) = id else {
            if method == "notifications/initialized" && initialized {
                ready = true;
            }
            continue;
        };
        let response = match method {
            "initialize" if !initialized => {
                let version = message["params"]["protocolVersion"].as_str();
                if let Some(version) = version {
                    initialized = true;
                    let negotiated = if matches!(version, "2025-06-18" | "2025-11-25") {
                        version
                    } else {
                        MCP_VERSION
                    };
                    Ok(
                        json!({"protocolVersion":negotiated,"capabilities":{"tools":{"listChanged":false}},"serverInfo":{"name":"cell-editor-bridge","version":env!("CARGO_PKG_VERSION")},"instructions":"Connect to the running editor; wait each operation and review Diff before apply. Unknown never means retry-safe. Typed author operations are discovered on the owner asset. Arbitrary behavior attributes remain unavailable."}),
                    )
                } else {
                    Err((-32602, "protocolVersion required"))
                }
            }
            "ping" => Ok(json!({})),
            "tools/list" if ready => Ok(json!({"tools":tools()})),
            "tools/call" if ready => {
                let name = message["params"]["name"].as_str();
                match name {
                    None => Err((-32602, "tool name required")),
                    Some(name) => {
                        let result = call(
                            name,
                            message["params"]
                                .get("arguments")
                                .cloned()
                                .unwrap_or_else(|| json!({})),
                            &mut selected,
                        );
                        Ok(match result {
                            Ok(mut value) if name == "editor.screenshot" => {
                                let base64 = value
                                    .as_object_mut()
                                    .and_then(|obj| obj.remove("data_base64"))
                                    .and_then(|v| v.as_str().map(str::to_owned));
                                let mut content = Vec::new();
                                if let Some(data) = base64 {
                                    content.push(json!({
                                        "type": "image",
                                        "data": data,
                                        "mimeType": "image/png"
                                    }));
                                }
                                content.push(json!({"type":"text","text":value.to_string()}));
                                json!({"content":content,"structuredContent":value,"isError":false})
                            }
                            Ok(value) => {
                                json!({"content":[{"type":"text","text":value.to_string()}],"structuredContent":value,"isError":false})
                            }
                            Err(error) => {
                                let text = serde_json::to_string(&error).unwrap_or_else(|_| {
                                    "{\"code\":\"internal\",\"message\":\"failed to serialize error\"}".into()
                                });
                                json!({"content":[{"type":"text","text":text}],"structuredContent":{"error":error},"isError":true})
                            }
                        })
                    }
                }
            }
            "tools/list" | "tools/call" => Err((
                -32000,
                "initialize and notifications/initialized are required",
            )),
            _ => Err((-32601, "Method not found")),
        };
        write_rpc(
            writer,
            match response {
                Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
                Err((code, message)) => {
                    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
                }
            },
        )?;
    }
    Ok(())
}
fn write_rpc(writer: &mut impl Write, value: Value) -> Result<(), BridgeError> {
    let bytes =
        serde_json::to_vec(&value).map_err(|e| BridgeError::new("internal", e.to_string()))?;
    if bytes.len() + 1 > MAX_RESULT_BYTES {
        return Err(BridgeError::new(
            "budget_exceeded",
            "complete JSON-RPC response exceeds budget",
        ));
    }
    writer.write_all(&bytes)?;
    writer.write_all(b"\n")?;
    writer.flush()?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn wait_operation_with_virtual_time(
        operation: &str,
        timeout_ms: u64,
        read: impl FnMut() -> Reply,
    ) -> Reply {
        let elapsed = Cell::new(Duration::ZERO);
        wait_operation_with_timing(
            operation,
            timeout_ms,
            read,
            || elapsed.get(),
            |delay| elapsed.set(elapsed.get() + delay),
        )
    }

    #[test]
    fn mcp_keeps_its_standard_protocol_and_removes_domain_upgrade_tools() {
        assert_eq!(MCP_VERSION, "2025-11-25");
        assert!(tools().as_array().unwrap().iter().all(|tool| {
            !tool["name"]
                .as_str()
                .unwrap()
                .starts_with("domain.migration.")
        }));
    }
    #[test]
    fn receipt_wait_busy_recovers_original_result_through_pending() {
        let operation = uuid::Uuid::new_v4().to_string();
        let reader = uuid::Uuid::new_v4().to_string();
        let mut reads = 0;
        let result = wait_operation_with_virtual_time(&operation, 1000, || {
            reads += 1;
            match reads {
                1 | 3 => Err(BridgeError::new("busy", "private authorization is busy")
                    .with_operation(reader.clone())),
                2 => Ok(json!({"operation":operation,"receipt":{"state":"pending"}})),
                4 => Ok(json!({"operation":operation,"receipt":{"state":"completed","result":{"known":"accepted"}}})),
                _ => panic!("terminal result must stop receipt reads"),
            }
        })
        .unwrap();
        assert_eq!(reads, 4);
        assert_eq!(result["operation"], operation);
        assert_eq!(result["receipt"]["result"]["known"], "accepted");
    }
    #[test]
    fn receipt_wait_busy_stops_at_original_timeout_and_zero_reads_once() {
        let operation = uuid::Uuid::new_v4().to_string();
        let reader = uuid::Uuid::new_v4().to_string();
        for timeout_ms in [0, 120] {
            let mut reads = 0;
            let elapsed = Cell::new(Duration::ZERO);
            let mut sleeps = Vec::new();
            let error = wait_operation_with_timing(
                &operation,
                timeout_ms,
                || {
                    reads += 1;
                    assert!(reads <= 3, "Busy must not reset the original deadline");
                    Err(BridgeError::new("busy", "still busy").with_operation(reader.clone()))
                },
                || elapsed.get(),
                |delay| {
                    sleeps.push(delay);
                    elapsed.set(elapsed.get() + delay);
                },
            )
            .unwrap_err();
            assert_eq!(error.code, "busy");
            assert_eq!(error.operation.as_deref(), Some(operation.as_str()));
            assert_eq!(elapsed.get(), Duration::from_millis(timeout_ms));
            if timeout_ms == 0 {
                assert_eq!(reads, 1);
                assert!(sleeps.is_empty());
            } else {
                assert_eq!(reads, 3);
                assert_eq!(sleeps, [50, 50, 20].map(Duration::from_millis));
            }
        }
    }
    #[test]
    fn receipt_wait_busy_does_not_retry_when_sleep_overruns_deadline() {
        let operation = uuid::Uuid::new_v4().to_string();
        let reader = uuid::Uuid::new_v4().to_string();
        let elapsed = Cell::new(Duration::ZERO);
        let mut reads = 0;
        let mut sleeps = 0;
        let error = wait_operation_with_timing(
            &operation,
            120,
            || {
                reads += 1;
                assert_eq!(
                    reads, 1,
                    "a delayed wake must not cause another receipt read"
                );
                Err(BridgeError::new("busy", "still busy").with_operation(reader.clone()))
            },
            || elapsed.get(),
            |delay| {
                sleeps += 1;
                assert_eq!(delay, Duration::from_millis(50));
                elapsed.set(Duration::from_millis(150));
            },
        )
        .unwrap_err();
        assert_eq!(reads, 1);
        assert_eq!(sleeps, 1);
        assert_eq!(error.code, "busy");
        assert_eq!(error.operation.as_deref(), Some(operation.as_str()));
    }
    #[test]
    fn receipt_wait_counts_read_time_toward_original_deadline() {
        let operation = uuid::Uuid::new_v4().to_string();
        let elapsed = Cell::new(Duration::ZERO);
        let mut reads = 0;
        let result = wait_operation_with_timing(
            &operation,
            120,
            || {
                reads += 1;
                assert_eq!(reads, 1);
                elapsed.set(Duration::from_millis(120));
                Ok(json!({"operation":operation,"receipt":{"state":"pending"}}))
            },
            || elapsed.get(),
            |_| panic!("a receipt read that reaches the deadline must not back off again"),
        )
        .unwrap();
        assert_eq!(reads, 1);
        assert_eq!(result["operation"], operation);
        assert_eq!(result["receipt"]["state"], "pending");
    }
    #[test]
    fn receipt_wait_busy_never_retries_retired_or_denied_delivery() {
        let operation = uuid::Uuid::new_v4().to_string();
        for code in [
            "permission_denied",
            "stale_run",
            "instance_changed",
            "transport",
        ] {
            let mut reads = 0;
            let error = wait_operation_with_virtual_time(&operation, 1000, || {
                reads += 1;
                match reads {
                    1 => Err(BridgeError::new("busy", "temporary contention")),
                    2 => Err(BridgeError::new(code, "delivery unavailable")),
                    _ => panic!("non-Busy delivery error must stop receipt reads"),
                }
            })
            .unwrap_err();
            assert_eq!(reads, 2);
            assert_eq!(error.code, code);
            assert_eq!(error.operation.as_deref(), Some(operation.as_str()));
        }
        let mut reads = 0;
        let error = wait_operation_with_request(&operation, 30001, || {
            reads += 1;
            panic!("oversized timeout must not read a receipt")
        })
        .unwrap_err();
        assert_eq!(reads, 0);
        assert_eq!(error.code, "invalid_request");
        assert_eq!(error.operation.as_deref(), Some(operation.as_str()));
    }
    #[test]
    fn receipt_wait_stops_on_terminal_state_and_zero_pending_reads_once() {
        let operation = uuid::Uuid::new_v4().to_string();
        for (state, timeout_ms) in [
            ("pending", 0),
            ("completed", 1000),
            ("failed", 1000),
            ("unknown", 1000),
            ("acknowledged", 1000),
        ] {
            let mut reads = 0;
            let result = wait_operation_with_request(&operation, timeout_ms, || {
                reads += 1;
                Ok(json!({"operation":operation,"receipt":{"state":state}}))
            })
            .unwrap();
            assert_eq!(reads, 1);
            assert_eq!(result["receipt"]["state"], state);
            assert_eq!(result["operation"], operation);
        }
    }
    #[test]
    fn receipt_tools_keep_original_operation_when_instance_selection_fails() {
        let operation = uuid::Uuid::new_v4().to_string();
        let unavailable = uuid::Uuid::new_v4().to_string();
        assert_ne!(operation, unavailable);
        for tool in ["operation.wait", "operation.get", "operation.ack"] {
            let error = call(
                tool,
                json!({"operation": operation}),
                &mut Some(unavailable.clone()),
            )
            .unwrap_err();
            assert_eq!(error.operation.as_deref(), Some(operation.as_str()));
        }
    }
    #[test]
    fn receipt_wait_read_fault_keeps_original_id_and_unknown_is_not_replayed() {
        let operation = uuid::Uuid::new_v4().to_string();
        let reader = uuid::Uuid::new_v4().to_string();
        assert_ne!(operation, reader);
        let mut reads = 0;
        let error = wait_operation_with_virtual_time(&operation, 1000, || {
            reads += 1;
            if reads == 1 {
                Ok(json!({"receipt":{"state":"pending"}}))
            } else {
                Err(BridgeError::new("transport", "injected EAGAIN").with_operation(reader.clone()))
            }
        })
        .unwrap_err();
        assert_eq!(reads, 2);
        assert_eq!(error.operation.as_deref(), Some(operation.as_str()));
        let mut recovery_reads = 0;
        let recovered = wait_operation_with_request(&operation, 1000, || {
            recovery_reads += 1;
            Ok(json!({"receipt":{"state":"unknown"},"retry_safe":false}))
        })
        .unwrap();
        assert_eq!(recovery_reads, 1);
        assert_eq!(recovered["receipt"]["state"], "unknown");
        assert_eq!(recovered["retry_safe"], false);
    }
    #[test]
    fn initialization_tools_and_errors_are_protocol_only() {
        let input = concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-11-25\"}}\n",
            "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/list\"}\n",
            "garbage\n"
        );
        let mut out = Vec::new();
        run(&mut input.as_bytes(), &mut out, None).unwrap();
        let messages: Vec<Value> = std::str::from_utf8(&out)
            .unwrap()
            .lines()
            .map(|v| serde_json::from_str(v).unwrap())
            .collect();
        assert_eq!(messages.len(), 4);
        assert_eq!(messages[0]["error"]["code"], -32000);
        assert_eq!(messages[1]["result"]["protocolVersion"], MCP_VERSION);
        // Compare the actual JSON wire representation (finite f32 bounds may round in JSON parsing).
        let expected: Value =
            serde_json::from_slice(&serde_json::to_vec(&tools()).unwrap()).unwrap();
        assert_eq!(messages[2]["result"]["tools"], expected);
        assert_eq!(messages[3]["error"]["code"], -32700);
    }
    #[test]
    fn schemas_have_types_and_no_business_binding() {
        for tool in tools().as_array().unwrap() {
            assert_eq!(tool["inputSchema"]["type"], "object");
            assert_eq!(tool["inputSchema"]["additionalProperties"], false);
        }
        assert!(!tools().to_string().contains("ui.binding_set"));
        let catalog = tools()
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "editor.capabilities")
            .unwrap()
            .clone();
        assert_eq!(catalog["annotations"]["readOnlyHint"], true);
        assert_eq!(catalog["inputSchema"]["required"], json!([]));
        assert!(
            catalog["description"]
                .as_str()
                .unwrap()
                .contains("schemas.blueprint_program")
        );
        let request: Request = serde_json::from_value(json!({"method":"capabilities"})).unwrap();
        assert!(matches!(request, Request::Capabilities));
    }
    #[test]
    fn over_budget_stdio_rejected() {
        assert!(bounded_line(&mut &vec![b'a'; MAX_MESSAGE_BYTES + 1][..]).is_err());
    }

    #[test]
    fn normalize_mcp_json_keys_strips_outer_quotes_on_dotted_keys() {
        let input = json!({
            "arguments": {
                "\"ui.name\"": {"kind": "text", "value": "login_card"},
                "\"ui.widget_kind\"": {"kind": "text", "value": "BorderBeam"},
                "plain": [{"\"ui.slot\"": {"kind": "object", "value": {"\"ui.kind\"": {"kind": "text", "value": "overlay"}}}}]
            }
        });
        let normalized = normalize_mcp_json_keys(input);
        assert_eq!(normalized["arguments"]["ui.name"]["value"], "login_card");
        assert_eq!(normalized["arguments"]["ui.widget_kind"]["value"], "BorderBeam");
        assert_eq!(
            normalized["arguments"]["plain"][0]["ui.slot"]["value"]["ui.kind"]["value"],
            "overlay"
        );
    }
}

#[cfg(test)]
mod formal_schema_tests {
    use super::*;
    #[test]
    fn declared_versions_and_query_defaults_match_current_formal_contracts() {
        let tools = tools();
        let find = |name: &str| {
            tools
                .as_array()
                .unwrap()
                .iter()
                .find(|tool| tool["name"] == name)
                .unwrap()
        };
        for name in ["document.query", "capabilities.discover"] {
            let schema = &find(name)["inputSchema"]["properties"]["query"];
            assert_eq!(
                schema["properties"]["schema_version"]["const"],
                cell_semantics::SEMANTIC_SCHEMA_VERSION
            );
            let inner = &schema["properties"]["query"];
            assert_eq!(
                inner["required"],
                json!(["scope", "kinds", "include_descendants", "cursor", "limit"])
            );
            let default: cell_semantics::SemanticQuery =
                serde_json::from_value(inner["default"].clone()).unwrap();
            assert_eq!(default, cell_semantics::SemanticQuery::default());
        }
        assert_eq!(
            find("project.catalog")["inputSchema"]["properties"]["query"]["properties"]["schema_version"]
                ["const"],
            cell_project::ASSET_QUERY_SCHEMA_VERSION
        );
        assert_eq!(
            find("preview.perform")["inputSchema"]["properties"]["expected_generation"]["type"],
            "string"
        );
    }
}
