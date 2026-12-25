//! Standard Model Context Protocol (MCP 2026-07-28) stateless JSON-RPC 2.0 stdio server.
//!
//! stdout is reserved exclusively for newline-delimited JSON-RPC protocol frames.
//! Any Host backend (`--instance`, `--session`, or `--project [--write]`) plugs into
//! this transport via [`McpBackend`] so tools and resources dynamically reflect the
//! backend's real capabilities, source, and authorization without creating a parallel
//! execution or authoring authority.

use crate::{MAX_MESSAGE_BYTES, MAX_RESULT_BYTES};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::{BufRead, Write};

pub const MCP_PROTOCOL_VERSION: &str = "2026-07-28";
pub const MCP_SUPPORTED_PROTOCOL_VERSIONS: &[&str] =
    &["2024-11-05", "2025-03-26", "2025-11-25", "2026-07-28"];
pub const MCP_SUPPORTED_MAJOR_PREFIXES: &[&str] = &["2024-", "2025-", "2026-"];
pub const MCP_META_PROTOCOL_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
pub const MCP_META_CLIENT_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
pub const MCP_META_CLIENT_INFO: &str = "io.modelcontextprotocol/clientInfo";
pub const MCP_META_SERVER_INFO: &str = "io.modelcontextprotocol/serverInfo";

/// MCP 2026-07-28 standard error code for unsupported protocol version (SEP-2575).
pub const MCP_ERR_UNSUPPORTED_PROTOCOL_VERSION: i64 = -32022;
pub const MCP_ERR_CODE_UNKNOWN_TOOL: &str = "unknown_tool";

const DISCOVER_TTL_MS: u64 = 60_000;

/// Three-tier MCP handshake compatibility level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpCompatibilityLevel {
    /// Exact `2026-07-28` stateless protocol and recognized capabilities.
    Full,
    /// Same compatible major protocol family (2024–2026) or stateful `initialize`
    /// fallback / missing `_meta` / unknown optional capabilities; stays connected
    /// with structured `warnings`.
    Degraded,
    /// Incompatible major protocol version; rejected with `-32022` and version range.
    Rejected,
}

/// Per-connection negotiation state maintained by `serve_stdio` so stateful
/// `initialize` clients (e.g. `2024-11-05` / `2025-11-25`) can invoke subsequent
/// `tools/list` / `tools/call` without repeating `_meta` on every frame.
#[derive(Clone, Debug, Default)]
pub struct McpSessionState {
    pub negotiated_version: Option<String>,
    pub compatibility: Option<McpCompatibilityLevel>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug)]
struct NegotiatedRequest {
    version: String,
    compatibility: McpCompatibilityLevel,
    warnings: Vec<String>,
    enabled_capabilities: Vec<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerInfo {
    pub name: String,
    pub version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl Default for McpServerInfo {
    fn default() -> Self {
        Self {
            name: "cell-editor-cli".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            description: Some("Cell Editor MCP 2026-07-28 stdio server".into()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct McpResourceSpec {
    pub uri: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(rename = "mimeType", skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct McpToolCallError {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operation: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

impl McpToolCallError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            operation: None,
            details: None,
        }
    }
    pub fn unknown_tool(name: &str) -> Self {
        Self::new(MCP_ERR_CODE_UNKNOWN_TOOL, format!("Unknown tool: {name}"))
    }
    pub fn with_operation(mut self, operation: impl Into<String>) -> Self {
        self.operation = Some(operation.into());
        self
    }
    pub fn with_details(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }
}

/// Pluggable backend for the unified MCP 2026-07-28 stdio server.
/// Implementations wrap a connected GUI instance, a headless session, or a local
/// document project, exposing only the tools and resources actually authorized.
pub trait McpBackend {
    fn server_info(&self) -> McpServerInfo {
        McpServerInfo::default()
    }
    /// Optional concise server usage instructions surfaced during `server/discover`.
    fn instructions(&self) -> Option<&'static str> {
        None
    }
    /// Whether the backend's `tools/list` can change dynamically (e.g. after `editor.attach`).
    fn tools_list_changed(&self) -> bool {
        false
    }
    /// Cache freshness hint in milliseconds for `tools/list` (`uri = None`) or `resources/read`.
    fn cache_ttl_ms(&self, _uri: Option<&str>) -> u64 {
        0
    }
    /// Full MCP tool list (each entry follows MCP Tool schema with `name`,
    /// `description`, `inputSchema`, optional `outputSchema`, and optional `annotations`).
    fn list_tools(&mut self) -> Result<Vec<Value>, McpToolCallError>;
    /// Execute one named tool with JSON object arguments.
    fn call_tool(&mut self, name: &str, arguments: Value) -> Result<Value, McpToolCallError>;
    /// Optional read-only MCP resources (e.g., `cell://capabilities`).
    fn list_resources(&mut self) -> Result<Vec<McpResourceSpec>, McpToolCallError> {
        Ok(Vec::new())
    }
    fn read_resource(&mut self, uri: &str) -> Result<(String, String), McpToolCallError> {
        Err(McpToolCallError::new(
            "not_found",
            format!("unknown MCP resource `{uri}`"),
        ))
    }
}

/// Build one standard MCP Tool descriptor with closed object schema and annotations.
pub fn tool_spec(
    name: &str,
    description: &str,
    properties: Value,
    required: &[&str],
    read_only: bool,
    destructive: bool,
    idempotent: bool,
) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false
        },
        "annotations": {
            "readOnlyHint": read_only,
            "destructiveHint": destructive,
            "idempotentHint": idempotent,
            "openWorldHint": false
        }
    })
}

/// Attach a JSON Schema 2020-12 `outputSchema` to a tool descriptor.
pub fn with_output_schema(mut tool: Value, output_schema: Value) -> Value {
    if let Some(obj) = tool.as_object_mut() {
        obj.insert("outputSchema".into(), output_schema);
    }
    tool
}

/// Validate an MCP tool name against SEP-986 (1–64 ASCII chars from `A-Za-z0-9_.-/`).
pub fn is_valid_tool_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'/'))
}

enum BoundedLine {
    Eof,
    Line(String),
    TooLarge,
}

fn read_bounded_line(
    input: &mut impl BufRead,
    max_bytes: usize,
) -> Result<BoundedLine, std::io::Error> {
    let mut raw = Vec::new();
    let mut exceeded = false;
    loop {
        let chunk = input.fill_buf()?;
        if chunk.is_empty() {
            if raw.is_empty() && !exceeded {
                return Ok(BoundedLine::Eof);
            }
            break;
        }
        if let Some(pos) = chunk.iter().position(|&b| b == b'\n') {
            if !exceeded {
                if raw.len() + pos > max_bytes {
                    exceeded = true;
                } else {
                    raw.extend_from_slice(&chunk[..pos]);
                }
            }
            input.consume(pos + 1);
            break;
        }
        let len = chunk.len();
        if !exceeded {
            if raw.len() + len > max_bytes {
                exceeded = true;
                raw.clear();
            } else {
                raw.extend_from_slice(chunk);
            }
        }
        input.consume(len);
    }
    if exceeded {
        return Ok(BoundedLine::TooLarge);
    }
    if raw.last() == Some(&b'\r') {
        raw.pop();
    }
    String::from_utf8(raw).map(BoundedLine::Line).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "MCP request is not valid UTF-8",
        )
    })
}

fn write_json_line(output: &mut impl Write, payload: &Value) -> Result<(), std::io::Error> {
    let mut bytes = serde_json::to_vec(payload)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
    if bytes.len() > MAX_RESULT_BYTES {
        let fallback = json!({
            "jsonrpc": "2.0",
            "id": payload.get("id").cloned().unwrap_or(Value::Null),
            "error": {
                "code": -32603,
                "message": "MCP response exceeds 16 MiB budget"
            }
        });
        bytes = serde_json::to_vec(&fallback)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
    }
    bytes.push(b'\n');
    output.write_all(&bytes)?;
    output.flush()
}

fn is_valid_request_id(id: &Value) -> bool {
    id.is_string() || id.is_i64() || id.is_u64()
}

fn result_meta(info: &McpServerInfo) -> Value {
    json!({ MCP_META_SERVER_INFO: info })
}

fn jsonrpc_ok(id: Value, mut result: Value, info: &McpServerInfo) -> Value {
    if let Some(obj) = result.as_object_mut() {
        obj.entry("resultType".to_owned())
            .or_insert_with(|| json!("complete"));
        obj.entry("_meta".to_owned())
            .or_insert_with(|| result_meta(info));
    }
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn jsonrpc_err(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message.into() }
    })
}

fn jsonrpc_err_with_data(id: Value, code: i64, message: impl Into<String>, data: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message.into(), "data": data }
    })
}

fn is_compatible_protocol_version(version: &str) -> bool {
    MCP_SUPPORTED_PROTOCOL_VERSIONS.contains(&version)
        || (version.len() == 10
            && version.as_bytes()[4] == b'-'
            && version.as_bytes()[7] == b'-'
            && version[5..7].bytes().all(|b| b.is_ascii_digit())
            && version[8..10].bytes().all(|b| b.is_ascii_digit())
            && MCP_SUPPORTED_MAJOR_PREFIXES
                .iter()
                .any(|prefix| version.starts_with(prefix)))
}

fn inspect_client_capabilities(caps: &Value, warnings: &mut Vec<String>) {
    const KNOWN_CLIENT_CAPABILITIES: &[&str] = &[
        "roots",
        "sampling",
        "elicitation",
        "experimental",
        "tasks",
        "extensions",
    ];
    if let Some(map) = caps.as_object() {
        for key in map.keys() {
            if !KNOWN_CLIENT_CAPABILITIES.contains(&key.as_str()) {
                warnings.push(format!(
                    "Unknown optional client capability `{key}` ignored in degraded compatibility mode"
                ));
            }
        }
    }
}

fn negotiate_request_meta(
    id: &Value,
    method: &str,
    params: &Value,
    session: &mut McpSessionState,
) -> Result<NegotiatedRequest, Value> {
    let mut warnings = Vec::new();

    // Legacy stateful MCP `initialize` handshake (2024-11-05 ..= 2026-07-28).
    if method == "initialize" {
        let requested = params
            .get("protocolVersion")
            .and_then(Value::as_str)
            .or_else(|| {
                params
                    .get("_meta")
                    .and_then(|m| m.get(MCP_META_PROTOCOL_VERSION))
                    .and_then(Value::as_str)
            })
            .unwrap_or("2025-11-25");
        if !is_compatible_protocol_version(requested) {
            return Err(jsonrpc_err_with_data(
                id.clone(),
                MCP_ERR_UNSUPPORTED_PROTOCOL_VERSION,
                "Unsupported protocol version",
                json!({
                    "compatibility": McpCompatibilityLevel::Rejected,
                    "supported": MCP_SUPPORTED_PROTOCOL_VERSIONS,
                    "supported_range": {
                        "min": MCP_SUPPORTED_PROTOCOL_VERSIONS[0],
                        "max": MCP_PROTOCOL_VERSION
                    },
                    "requested": requested
                }),
            ));
        }
        let negotiated = if MCP_SUPPORTED_PROTOCOL_VERSIONS.contains(&requested) {
            requested.to_owned()
        } else {
            warnings.push(format!(
                "Requested minor protocol version `{requested}` downgraded to `{MCP_PROTOCOL_VERSION}`"
            ));
            MCP_PROTOCOL_VERSION.to_owned()
        };
        if requested != MCP_PROTOCOL_VERSION {
            warnings.push(format!(
                "Stateful `initialize` handshake negotiated `{negotiated}` (server prefers stateless `{MCP_PROTOCOL_VERSION}`)"
            ));
        }
        if let Some(caps) = params.get("capabilities") {
            inspect_client_capabilities(caps, &mut warnings);
        }
        let compatibility = McpCompatibilityLevel::Degraded;
        session.negotiated_version = Some(negotiated.clone());
        session.compatibility = Some(compatibility);
        session.warnings = warnings.clone();
        return Ok(NegotiatedRequest {
            version: negotiated,
            compatibility,
            warnings,
            enabled_capabilities: vec!["tools", "resources"],
        });
    }

    // Stateless 2026-07-28 path or degraded session-inherited fallback when `_meta` is omitted.
    let Some(meta) = params.get("_meta").and_then(Value::as_object) else {
        let inherited = session
            .negotiated_version
            .clone()
            .unwrap_or_else(|| "2025-11-25".to_owned());
        warnings.push(format!(
            "Request omitted `params._meta`; operating in degraded compatibility mode ({inherited})"
        ));
        if session.negotiated_version.is_none() {
            session.negotiated_version = Some(inherited.clone());
            session.compatibility = Some(McpCompatibilityLevel::Degraded);
        }
        return Ok(NegotiatedRequest {
            version: inherited,
            compatibility: McpCompatibilityLevel::Degraded,
            warnings,
            enabled_capabilities: vec!["tools", "resources"],
        });
    };

    let version = match meta.get(MCP_META_PROTOCOL_VERSION) {
        Some(Value::String(v)) => v.as_str(),
        Some(_) => {
            return Err(jsonrpc_err(
                id.clone(),
                -32602,
                format!("params._meta[`{MCP_META_PROTOCOL_VERSION}`] must be a string"),
            ));
        }
        None => {
            let inherited = session
                .negotiated_version
                .clone()
                .unwrap_or_else(|| MCP_PROTOCOL_VERSION.to_owned());
            warnings.push(format!(
                "params._meta omitted `{MCP_META_PROTOCOL_VERSION}`; defaulting to `{inherited}` in degraded mode"
            ));
            return Ok(NegotiatedRequest {
                version: inherited,
                compatibility: McpCompatibilityLevel::Degraded,
                warnings,
                enabled_capabilities: vec!["tools", "resources"],
            });
        }
    };

    if !is_compatible_protocol_version(version) {
        return Err(jsonrpc_err_with_data(
            id.clone(),
            MCP_ERR_UNSUPPORTED_PROTOCOL_VERSION,
            "Unsupported protocol version",
            json!({
                "compatibility": McpCompatibilityLevel::Rejected,
                "supported": MCP_SUPPORTED_PROTOCOL_VERSIONS,
                "supported_range": {
                    "min": MCP_SUPPORTED_PROTOCOL_VERSIONS[0],
                    "max": MCP_PROTOCOL_VERSION
                },
                "requested": version
            }),
        ));
    }

    let mut degraded = version != MCP_PROTOCOL_VERSION;
    if degraded {
        warnings.push(format!(
            "Client protocol version `{version}` negotiated in degraded compatibility mode against server `{MCP_PROTOCOL_VERSION}`"
        ));
    }

    match meta.get(MCP_META_CLIENT_CAPABILITIES) {
        Some(caps) if caps.is_object() => {
            let before = warnings.len();
            inspect_client_capabilities(caps, &mut warnings);
            if warnings.len() > before {
                degraded = true;
            }
        }
        Some(_) => {
            return Err(jsonrpc_err(
                id.clone(),
                -32602,
                format!("params._meta[`{MCP_META_CLIENT_CAPABILITIES}`] must be a JSON object"),
            ));
        }
        None => {
            degraded = true;
            warnings.push(format!(
                "params._meta omitted `{MCP_META_CLIENT_CAPABILITIES}`; assuming empty client capabilities"
            ));
        }
    }

    let compatibility = if degraded {
        McpCompatibilityLevel::Degraded
    } else {
        McpCompatibilityLevel::Full
    };
    let negotiated = if MCP_SUPPORTED_PROTOCOL_VERSIONS.contains(&version) {
        version.to_owned()
    } else {
        MCP_PROTOCOL_VERSION.to_owned()
    };
    let enabled_capabilities = if compatibility == McpCompatibilityLevel::Full {
        vec!["tools", "resources", "structured_content", "cache_hints"]
    } else {
        vec!["tools", "resources"]
    };
    session.negotiated_version = Some(negotiated.clone());
    session.compatibility = Some(compatibility);
    Ok(NegotiatedRequest {
        version: negotiated,
        compatibility,
        warnings,
        enabled_capabilities,
    })
}

fn tool_result_value(result: Result<Value, McpToolCallError>) -> Value {
    match result {
        Ok(mut value) => {
            if let Some(obj) = value.as_object_mut() {
                let is_image = obj
                    .get("mime_type")
                    .and_then(Value::as_str)
                    .is_some_and(|mime| mime.starts_with("image/"));
                if is_image && obj.get("data_base64").and_then(Value::as_str).is_some() {
                    let mime_type = obj
                        .get("mime_type")
                        .and_then(Value::as_str)
                        .unwrap_or("image/png")
                        .to_owned();
                    let data = obj
                        .remove("data_base64")
                        .and_then(|v| v.as_str().map(str::to_owned))
                        .unwrap_or_default();
                    let text = serde_json::to_string(&value).unwrap_or_else(|_| "{}".into());
                    return json!({
                        "content": [
                            { "type": "image", "data": data, "mimeType": mime_type },
                            { "type": "text", "text": text }
                        ],
                        "structuredContent": value,
                        "isError": false
                    });
                }
            }
            let text = serde_json::to_string(&value).unwrap_or_else(|_| "{}".into());
            json!({
                "content": [{ "type": "text", "text": text }],
                "structuredContent": value,
                "isError": false
            })
        }
        Err(err) => {
            let err_json = serde_json::to_value(&err).unwrap_or_else(|_| json!({}));
            let text = serde_json::to_string(&err_json).unwrap_or_else(|_| err.message.clone());
            json!({
                "content": [{ "type": "text", "text": text }],
                "isError": true
            })
        }
    }
}

/// Handle one decoded JSON-RPC 2.0 message under MCP 2026-07-28 (with three-tier
/// compatibility negotiation); returns `None` for notifications.
pub fn handle_message(backend: &mut dyn McpBackend, message: Value) -> Option<Value> {
    let mut session = McpSessionState::default();
    handle_message_with_session(backend, &mut session, message)
}

/// Handle one decoded JSON-RPC 2.0 message with per-connection negotiation state.
pub fn handle_message_with_session(
    backend: &mut dyn McpBackend,
    session: &mut McpSessionState,
    message: Value,
) -> Option<Value> {
    let Some(obj) = message.as_object() else {
        return Some(jsonrpc_err(
            Value::Null,
            -32600,
            "Invalid Request: expected JSON-RPC object (batching is not supported)",
        ));
    };
    let id = obj.get("id").cloned();
    let is_notification = id.is_none();
    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        let err_id = id.filter(is_valid_request_id).unwrap_or(Value::Null);
        return Some(jsonrpc_err(
            err_id,
            -32600,
            "Invalid Request: jsonrpc must be \"2.0\"",
        ));
    }
    let Some(method) = obj
        .get("method")
        .and_then(Value::as_str)
        .filter(|m| !m.is_empty())
    else {
        return if is_notification {
            None
        } else {
            let err_id = id.filter(is_valid_request_id).unwrap_or(Value::Null);
            Some(jsonrpc_err(err_id, -32600, "Missing method"))
        };
    };

    if is_notification {
        // MCP notifications (`notifications/initialized`, `notifications/cancelled`, etc.) produce no response.
        return None;
    }

    let id = match id {
        Some(v) if is_valid_request_id(&v) => v,
        _ => {
            return Some(jsonrpc_err(
                Value::Null,
                -32600,
                "Invalid Request: id must be a string or integer and must not be null",
            ));
        }
    };

    let params = match obj.get("params") {
        None => json!({}),
        Some(v) if v.is_object() => v.clone(),
        Some(_) => {
            return Some(jsonrpc_err(
                id,
                -32602,
                "Invalid Params: params must be a JSON object",
            ));
        }
    };

    let negotiated = match negotiate_request_meta(&id, method, &params, session) {
        Ok(n) => n,
        Err(err_reply) => return Some(err_reply),
    };

    let info = backend.server_info();
    let response = match method {
        "initialize" => {
            let has_resources = backend
                .list_resources()
                .map(|r| !r.is_empty())
                .unwrap_or(false);
            let mut capabilities = json!({
                "tools": { "listChanged": backend.tools_list_changed() }
            });
            if has_resources {
                capabilities["resources"] = json!({ "subscribe": false, "listChanged": false });
            }
            let mut result = json!({
                "protocolVersion": negotiated.version,
                "negotiated_version": negotiated.version,
                "compatibility": negotiated.compatibility,
                "enabled_capabilities": negotiated.enabled_capabilities,
                "warnings": negotiated.warnings,
                "capabilities": capabilities,
                "serverInfo": info,
            });
            if let Some(instructions) = backend.instructions() {
                result["instructions"] = json!(instructions);
            }
            jsonrpc_ok(id, result, &info)
        }
        "ping" => jsonrpc_ok(
            id,
            json!({
                "negotiated_version": negotiated.version,
                "compatibility": negotiated.compatibility,
                "warnings": negotiated.warnings,
            }),
            &info,
        ),
        "server/discover" => {
            let has_resources = backend
                .list_resources()
                .map(|r| !r.is_empty())
                .unwrap_or(false);
            let mut capabilities = json!({
                "tools": { "listChanged": backend.tools_list_changed() }
            });
            if has_resources {
                capabilities["resources"] = json!({ "subscribe": false, "listChanged": false });
            }
            let mut result = json!({
                "supportedVersions": MCP_SUPPORTED_PROTOCOL_VERSIONS,
                "negotiated_version": negotiated.version,
                "compatibility": negotiated.compatibility,
                "enabled_capabilities": negotiated.enabled_capabilities,
                "warnings": negotiated.warnings,
                "capabilities": capabilities,
                "ttlMs": DISCOVER_TTL_MS,
                "cacheScope": "private"
            });
            if let Some(instructions) = backend.instructions() {
                result["instructions"] = json!(instructions);
            }
            jsonrpc_ok(id, result, &info)
        }
        "tools/list" => match backend.list_tools() {
            Ok(mut tools) => {
                // MCP 2026-07-28: deterministic ordering improves client & prompt caching.
                tools.sort_by(|a, b| {
                    let na = a.get("name").and_then(Value::as_str).unwrap_or("");
                    let nb = b.get("name").and_then(Value::as_str).unwrap_or("");
                    na.cmp(nb)
                });
                jsonrpc_ok(
                    id,
                    json!({
                        "tools": tools,
                        "ttlMs": backend.cache_ttl_ms(None),
                        "cacheScope": "private"
                    }),
                    &info,
                )
            }
            Err(err) => jsonrpc_err(id, -32603, err.message),
        },
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return Some(jsonrpc_err(id, -32602, "tools/call requires string `name`"));
            };
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            if !args.is_object() {
                return Some(jsonrpc_err(
                    id,
                    -32602,
                    "tools/call `arguments` must be a JSON object",
                ));
            }
            match backend.call_tool(name, args) {
                Err(err) if err.code == MCP_ERR_CODE_UNKNOWN_TOOL => {
                    jsonrpc_err(id, -32602, format!("Unknown tool: {name}"))
                }
                result => jsonrpc_ok(id, tool_result_value(result), &info),
            }
        }
        "resources/list" => match backend.list_resources() {
            Ok(mut resources) => {
                resources.sort_by(|a, b| a.uri.cmp(&b.uri));
                jsonrpc_ok(
                    id,
                    json!({
                        "resources": resources,
                        "ttlMs": backend.cache_ttl_ms(None),
                        "cacheScope": "private"
                    }),
                    &info,
                )
            }
            Err(err) => jsonrpc_err(id, -32603, err.message),
        },
        "resources/read" => {
            let Some(uri) = params.get("uri").and_then(Value::as_str) else {
                return Some(jsonrpc_err(
                    id,
                    -32602,
                    "resources/read requires string `uri`",
                ));
            };
            match backend.read_resource(uri) {
                Ok((mime_type, text)) => jsonrpc_ok(
                    id,
                    json!({
                        "contents": [{
                            "uri": uri,
                            "mimeType": mime_type,
                            "text": text
                        }],
                        "ttlMs": backend.cache_ttl_ms(Some(uri)),
                        "cacheScope": "private"
                    }),
                    &info,
                ),
                Err(err) => jsonrpc_err(id, -32602, err.message),
            }
        }
        _ => jsonrpc_err(id, -32601, format!("Method not found: {method}")),
    };
    Some(response)
}

/// Run the newline-delimited JSON-RPC 2.0 MCP stdio loop until EOF on `input`.
pub fn serve_stdio(
    backend: &mut dyn McpBackend,
    input: &mut impl BufRead,
    output: &mut impl Write,
) -> Result<(), std::io::Error> {
    let mut session = McpSessionState::default();
    loop {
        match read_bounded_line(input, MAX_MESSAGE_BYTES)? {
            BoundedLine::Eof => break,
            BoundedLine::TooLarge => {
                write_json_line(
                    output,
                    &jsonrpc_err(
                        Value::Null,
                        -32600,
                        "MCP request exceeds maximum message byte budget",
                    ),
                )?;
            }
            BoundedLine::Line(line) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let reply = match serde_json::from_str::<Value>(trimmed) {
                    Ok(message) => handle_message_with_session(backend, &mut session, message),
                    Err(err) => Some(jsonrpc_err(
                        Value::Null,
                        -32700,
                        format!("Parse error: {err}"),
                    )),
                };
                if let Some(payload) = reply {
                    write_json_line(output, &payload)?;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn meta() -> Value {
        json!({
            MCP_META_PROTOCOL_VERSION: MCP_PROTOCOL_VERSION,
            MCP_META_CLIENT_CAPABILITIES: {}
        })
    }

    fn req(id: Value, method: &str, mut params: Value) -> Value {
        if let Some(obj) = params.as_object_mut() {
            obj.insert("_meta".into(), meta());
        }
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params
        })
    }

    struct EchoBackend;
    impl McpBackend for EchoBackend {
        fn instructions(&self) -> Option<&'static str> {
            Some("Read cell://capabilities first.")
        }
        fn cache_ttl_ms(&self, uri: Option<&str>) -> u64 {
            if uri == Some("cell://capabilities") {
                5_000
            } else {
                30_000
            }
        }
        fn list_tools(&mut self) -> Result<Vec<Value>, McpToolCallError> {
            Ok(vec![with_output_schema(
                tool_spec(
                    "capabilities.get",
                    "Read backend capabilities",
                    json!({}),
                    &[],
                    true,
                    false,
                    true,
                ),
                json!({
                    "type": "object",
                    "properties": { "mode": { "type": "string" } },
                    "required": ["mode"]
                }),
            )])
        }
        fn call_tool(&mut self, name: &str, arguments: Value) -> Result<Value, McpToolCallError> {
            match name {
                "capabilities.get" => Ok(json!({ "mode": "local", "args": arguments })),
                "fail.exec" => Err(McpToolCallError::new("invalid_request", "bad input")),
                _ => Err(McpToolCallError::unknown_tool(name)),
            }
        }
        fn list_resources(&mut self) -> Result<Vec<McpResourceSpec>, McpToolCallError> {
            Ok(vec![McpResourceSpec {
                uri: "cell://capabilities".into(),
                name: "Capabilities".into(),
                description: Some("Current backend capabilities".into()),
                mime_type: Some("application/json".into()),
            }])
        }
        fn read_resource(&mut self, uri: &str) -> Result<(String, String), McpToolCallError> {
            if uri == "cell://capabilities" {
                Ok(("application/json".into(), r#"{"mode":"local"}"#.into()))
            } else {
                Err(McpToolCallError::new("not_found", "unknown resource"))
            }
        }
    }

    #[test]
    fn mcp_2026_07_28_discover_tools_resources_and_errors() {
        let requests = [
            req(json!("d-1"), "server/discover", json!({})),
            req(json!(2), "tools/list", json!({})),
            req(
                json!(3),
                "tools/call",
                json!({"name": "capabilities.get", "arguments": {}}),
            ),
            req(json!(4), "resources/list", json!({})),
            req(
                json!(5),
                "resources/read",
                json!({"uri": "cell://capabilities"}),
            ),
            req(
                json!(6),
                "tools/call",
                json!({"name": "missing", "arguments": {}}),
            ),
            req(
                json!(7),
                "tools/call",
                json!({"name": "fail.exec", "arguments": {}}),
            ),
            req(json!(8), "initialize", json!({})),
            req(json!(9), "ping", json!({})),
        ];
        let payload: String = requests
            .iter()
            .map(|r| format!("{}\n", serde_json::to_string(r).unwrap()))
            .collect();
        let mut backend = EchoBackend;
        let mut out = Vec::new();
        serve_stdio(
            &mut backend,
            &mut Cursor::new(payload.as_bytes()),
            &mut out,
        )
        .unwrap();
        let lines: Vec<Value> = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 9);

        // server/discover
        assert_eq!(lines[0]["id"], "d-1");
        assert_eq!(lines[0]["result"]["resultType"], "complete");
        assert_eq!(
            lines[0]["result"]["supportedVersions"],
            json!(MCP_SUPPORTED_PROTOCOL_VERSIONS)
        );
        assert_eq!(lines[0]["result"]["compatibility"], "full");
        assert_eq!(lines[0]["result"]["warnings"], json!([]));
        assert!(lines[0]["result"]["capabilities"]["resources"].is_object());
        assert_eq!(lines[0]["result"]["cacheScope"], "private");
        assert_eq!(lines[0]["result"]["ttlMs"], DISCOVER_TTL_MS);
        assert_eq!(
            lines[0]["result"]["instructions"],
            "Read cell://capabilities first."
        );
        assert_eq!(
            lines[0]["result"]["_meta"][MCP_META_SERVER_INFO]["name"],
            "cell-editor-cli"
        );

        // tools/list
        assert_eq!(lines[1]["result"]["resultType"], "complete");
        assert_eq!(lines[1]["result"]["ttlMs"], 30_000);
        assert_eq!(lines[1]["result"]["cacheScope"], "private");
        assert_eq!(lines[1]["result"]["tools"][0]["name"], "capabilities.get");
        assert!(lines[1]["result"]["tools"][0]["outputSchema"].is_object());

        // tools/call ok
        assert_eq!(lines[2]["result"]["resultType"], "complete");
        assert_eq!(lines[2]["result"]["isError"], false);
        assert_eq!(lines[2]["result"]["structuredContent"]["mode"], "local");

        // resources/list & resources/read
        assert_eq!(lines[3]["result"]["resultType"], "complete");
        assert_eq!(
            lines[3]["result"]["resources"][0]["uri"],
            "cell://capabilities"
        );
        assert_eq!(lines[4]["result"]["ttlMs"], 5_000);
        assert_eq!(
            lines[4]["result"]["contents"][0]["text"],
            r#"{"mode":"local"}"#
        );

        // unknown tool -> JSON-RPC -32602 protocol error (not isError: true)
        assert_eq!(lines[5]["error"]["code"], -32602);
        assert!(
            lines[5]["error"]["message"]
                .as_str()
                .unwrap()
                .contains("Unknown tool")
        );

        // execution error -> isError: true without structuredContent
        assert_eq!(lines[6]["result"]["resultType"], "complete");
        assert_eq!(lines[6]["result"]["isError"], true);
        assert!(lines[6]["result"].get("structuredContent").is_none());

        // stateful initialize & ping succeed in degraded compatibility mode
        assert_eq!(lines[7]["result"]["compatibility"], "degraded");
        assert_eq!(lines[7]["result"]["protocolVersion"], MCP_PROTOCOL_VERSION);
        assert_eq!(lines[8]["result"]["compatibility"], "full");
    }

    #[test]
    fn enforces_id_meta_version_and_survives_oversized_lines() {
        let mut backend = EchoBackend;

        // null / float / array id rejected with -32600
        for bad_id in [Value::Null, json!(1.5), json!([1]), json!(true)] {
            let reply = handle_message(&mut backend, req(bad_id, "tools/list", json!({}))).unwrap();
            assert_eq!(reply["error"]["code"], -32600);
        }

        // batch array rejected with -32600
        let batch = handle_message(&mut backend, json!([])).unwrap();
        assert_eq!(batch["error"]["code"], -32600);

        // missing _meta degrades gracefully instead of disconnecting
        let no_meta = handle_message(
            &mut backend,
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}}),
        )
        .unwrap();
        assert!(no_meta.get("error").is_none(), "{no_meta}");
        assert_eq!(no_meta["result"]["tools"][0]["name"], "capabilities.get");

        // older compatible minor version (2025-11-25) degrades with warnings instead of disconnecting
        let old_ver = handle_message(
            &mut backend,
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "server/discover",
                "params": {
                    "_meta": {
                        MCP_META_PROTOCOL_VERSION: "2025-11-25",
                        MCP_META_CLIENT_CAPABILITIES: {"experimentalFutureFlag": {}}
                    }
                }
            }),
        )
        .unwrap();
        assert!(old_ver.get("error").is_none(), "{old_ver}");
        assert_eq!(old_ver["result"]["compatibility"], "degraded");
        assert_eq!(old_ver["result"]["negotiated_version"], "2025-11-25");
        assert!(
            old_ver["result"]["warnings"]
                .as_array()
                .unwrap()
                .len()
                >= 2
        );

        // incompatible major protocol version rejected with -32022 + supported_range
        let bad_major = handle_message(
            &mut backend,
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "server/discover",
                "params": {
                    "_meta": {
                        MCP_META_PROTOCOL_VERSION: "2019-01-01",
                        MCP_META_CLIENT_CAPABILITIES: {}
                    }
                }
            }),
        )
        .unwrap();
        assert_eq!(bad_major["error"]["code"], MCP_ERR_UNSUPPORTED_PROTOCOL_VERSION);
        assert_eq!(bad_major["error"]["data"]["compatibility"], "rejected");
        assert_eq!(bad_major["error"]["data"]["requested"], "2019-01-01");
        assert_eq!(
            bad_major["error"]["data"]["supported_range"]["max"],
            MCP_PROTOCOL_VERSION
        );

        // stateful initialize + subsequent bare tools/list over serve_stdio works seamlessly
        let stateful_stream = format!(
            "{}\n{}\n{}\n",
            json!({"jsonrpc": "2.0", "id": "init-1", "method": "initialize", "params": {"protocolVersion": "2025-11-25", "capabilities": {"customCap": true}}}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": "list-1", "method": "tools/list", "params": {}})
        );
        let mut stateful_out = Vec::new();
        serve_stdio(
            &mut backend,
            &mut Cursor::new(stateful_stream.as_bytes()),
            &mut stateful_out,
        )
        .unwrap();
        let stateful_replies: Vec<Value> = String::from_utf8(stateful_out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(stateful_replies.len(), 2);
        assert_eq!(stateful_replies[0]["result"]["compatibility"], "degraded");
        assert_eq!(stateful_replies[0]["result"]["protocolVersion"], "2025-11-25");
        assert!(!stateful_replies[0]["result"]["warnings"].as_array().unwrap().is_empty());
        assert_eq!(stateful_replies[1]["result"]["tools"][0]["name"], "capabilities.get");

        // oversized line returns -32600 and server keeps handling next valid request
        let mut stream = vec![b'x'; MAX_MESSAGE_BYTES + 16];
        stream.push(b'\n');
        let next = serde_json::to_string(&req(json!(10), "server/discover", json!({}))).unwrap();
        stream.extend_from_slice(next.as_bytes());
        stream.push(b'\n');
        let mut out = Vec::new();
        serve_stdio(&mut backend, &mut Cursor::new(stream), &mut out).unwrap();
        let replies: Vec<Value> = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(replies.len(), 2);
        assert_eq!(replies[0]["error"]["code"], -32600);
        assert_eq!(replies[1]["id"], 10);
        assert_eq!(replies[1]["result"]["resultType"], "complete");
    }

    #[test]
    fn tool_result_value_emits_mcp_image_content_block() {
        let payload = json!({
            "width": 100,
            "height": 50,
            "mime_type": "image/png",
            "data_base64": "iVBORw0KGgo="
        });
        let result = tool_result_value(Ok(payload));
        assert_eq!(result["isError"], false);
        let content = result["content"].as_array().unwrap();
        assert_eq!(content.len(), 2);
        assert_eq!(content[0]["type"], "image");
        assert_eq!(content[0]["mimeType"], "image/png");
        assert_eq!(content[0]["data"], "iVBORw0KGgo=");
        assert_eq!(content[1]["type"], "text");
        assert!(result["structuredContent"].get("data_base64").is_none());
        assert_eq!(result["structuredContent"]["width"], 100);
    }
}
