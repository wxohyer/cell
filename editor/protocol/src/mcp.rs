//! Standard Model Context Protocol (MCP 2025-11-25) JSON-RPC 2.0 stdio server.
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

pub const MCP_PROTOCOL_VERSION: &str = "2025-11-25";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerInfo {
    pub name: String,
    pub version: String,
}

impl Default for McpServerInfo {
    fn default() -> Self {
        Self {
            name: "cell-editor-cli".into(),
            version: env!("CARGO_PKG_VERSION").into(),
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
    pub fn with_operation(mut self, operation: impl Into<String>) -> Self {
        self.operation = Some(operation.into());
        self
    }
    pub fn with_details(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }
}

/// Pluggable backend for the unified MCP stdio server.
/// Implementations wrap a connected GUI instance, a headless session, or a local
/// document project, exposing only the tools and resources actually authorized.
pub trait McpBackend {
    fn server_info(&self) -> McpServerInfo {
        McpServerInfo::default()
    }
    /// Optional concise server usage instructions surfaced during `initialize`.
    fn instructions(&self) -> Option<&'static str> {
        None
    }
    /// Full MCP tool list (each entry follows MCP Tool schema with `name`,
    /// `description`, `inputSchema`, and optional `annotations`).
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

fn read_bounded_line(
    input: &mut impl BufRead,
    max_bytes: usize,
) -> Result<Option<String>, std::io::Error> {
    let mut raw = Vec::new();
    loop {
        let chunk = input.fill_buf()?;
        if chunk.is_empty() {
            if raw.is_empty() {
                return Ok(None);
            }
            break;
        }
        if let Some(pos) = chunk.iter().position(|&b| b == b'\n') {
            if raw.len() + pos > max_bytes {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "MCP request exceeds maximum message byte budget",
                ));
            }
            raw.extend_from_slice(&chunk[..pos]);
            input.consume(pos + 1);
            break;
        }
        if raw.len() + chunk.len() > max_bytes {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "MCP request exceeds maximum message byte budget",
            ));
        }
        let len = chunk.len();
        raw.extend_from_slice(chunk);
        input.consume(len);
    }
    if raw.last() == Some(&b'\r') {
        raw.pop();
    }
    String::from_utf8(raw).map(Some).map_err(|_| {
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

fn jsonrpc_ok(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn jsonrpc_err(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message.into() }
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
                "structuredContent": { "error": err_json },
                "isError": true
            })
        }
    }
}

/// Handle one decoded JSON-RPC message; returns `None` for notifications.
pub fn handle_message(backend: &mut dyn McpBackend, message: Value) -> Option<Value> {
    let Some(obj) = message.as_object() else {
        return Some(jsonrpc_err(Value::Null, -32600, "Invalid Request"));
    };
    let id = obj.get("id").cloned();
    let is_notification = id.is_none();
    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Some(jsonrpc_err(
            id.unwrap_or(Value::Null),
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
            Some(jsonrpc_err(
                id.unwrap_or(Value::Null),
                -32600,
                "Missing method",
            ))
        };
    };

    if is_notification {
        // Standard MCP notifications (`notifications/initialized`, `notifications/cancelled`, etc.)
        return None;
    }
    let id = id.unwrap_or(Value::Null);
    let params = obj.get("params").cloned().unwrap_or_else(|| json!({}));

    let response = match method {
        "initialize" => {
            let info = backend.server_info();
            let negotiated = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .filter(|v| matches!(*v, "2025-06-18" | "2025-11-25"))
                .unwrap_or(MCP_PROTOCOL_VERSION);
            let has_resources = backend
                .list_resources()
                .map(|r| !r.is_empty())
                .unwrap_or(false);
            let mut capabilities = json!({
                "tools": { "listChanged": false }
            });
            if has_resources {
                capabilities["resources"] = json!({ "subscribe": false, "listChanged": false });
            }
            let mut result = json!({
                "protocolVersion": negotiated,
                "capabilities": capabilities,
                "serverInfo": info
            });
            if let Some(instructions) = backend.instructions() {
                result["instructions"] = json!(instructions);
            }
            jsonrpc_ok(id, result)
        }
        "ping" => jsonrpc_ok(id, json!({})),
        "tools/list" => match backend.list_tools() {
            Ok(tools) => jsonrpc_ok(id, json!({ "tools": tools })),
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
            let result = backend.call_tool(name, args);
            jsonrpc_ok(id, tool_result_value(result))
        }
        "resources/list" => match backend.list_resources() {
            Ok(resources) => jsonrpc_ok(id, json!({ "resources": resources })),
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
                        }]
                    }),
                ),
                Err(err) => jsonrpc_err(id, -32602, err.message),
            }
        }
        _ => jsonrpc_err(id, -32601, format!("Method not found: {method}")),
    };
    Some(response)
}

/// Run the newline-delimited JSON-RPC 2.0 MCP loop until EOF on `input`.
pub fn serve_stdio(
    backend: &mut dyn McpBackend,
    input: &mut impl BufRead,
    output: &mut impl Write,
) -> Result<(), std::io::Error> {
    while let Some(line) = read_bounded_line(input, MAX_MESSAGE_BYTES)? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(trimmed) {
            Ok(message) => handle_message(backend, message),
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
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    struct EchoBackend;
    impl McpBackend for EchoBackend {
        fn list_tools(&mut self) -> Result<Vec<Value>, McpToolCallError> {
            Ok(vec![tool_spec(
                "capabilities.get",
                "Read backend capabilities",
                json!({}),
                &[],
                true,
                false,
                true,
            )])
        }
        fn call_tool(&mut self, name: &str, arguments: Value) -> Result<Value, McpToolCallError> {
            match name {
                "capabilities.get" => Ok(json!({ "mode": "local", "args": arguments })),
                _ => Err(McpToolCallError::new("unsupported", "unknown tool")),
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
    fn mcp_stdio_handles_initialize_tools_resources_and_errors() {
        let requests = concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n",
            "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"capabilities.get\",\"arguments\":{}}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"resources/list\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"resources/read\",\"params\":{\"uri\":\"cell://capabilities\"}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":6,\"method\":\"tools/call\",\"params\":{\"name\":\"missing\",\"arguments\":{}}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"ping\"}\n"
        );
        let mut backend = EchoBackend;
        let mut out = Vec::new();
        serve_stdio(
            &mut backend,
            &mut Cursor::new(requests.as_bytes()),
            &mut out,
        )
        .unwrap();
        let lines: Vec<Value> = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 7);
        assert_eq!(lines[0]["result"]["protocolVersion"], MCP_PROTOCOL_VERSION);
        assert!(lines[0]["result"]["capabilities"]["resources"].is_object());
        assert_eq!(lines[1]["result"]["tools"][0]["name"], "capabilities.get");
        assert_eq!(lines[2]["result"]["isError"], false);
        assert_eq!(lines[2]["result"]["structuredContent"]["mode"], "local");
        assert_eq!(
            lines[3]["result"]["resources"][0]["uri"],
            "cell://capabilities"
        );
        assert_eq!(
            lines[4]["result"]["contents"][0]["text"],
            r#"{"mode":"local"}"#
        );
        assert_eq!(lines[5]["result"]["isError"], true);
        assert_eq!(
            lines[5]["result"]["structuredContent"]["error"]["code"],
            "unsupported"
        );
        assert_eq!(lines[6]["result"], json!({}));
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

    #[test]
    fn handle_message_enforces_jsonrpc_2_0_negotiates_version_and_surfaces_instructions() {
        struct GuidedBackend;
        impl McpBackend for GuidedBackend {
            fn instructions(&self) -> Option<&'static str> {
                Some("Read cell://recipes/quickstart first.")
            }
            fn list_tools(&mut self) -> Result<Vec<Value>, McpToolCallError> {
                Ok(vec![])
            }
            fn call_tool(&mut self, _: &str, _: Value) -> Result<Value, McpToolCallError> {
                Err(McpToolCallError::new("unsupported", "none"))
            }
        }

        let mut backend = GuidedBackend;
        let bad = handle_message(&mut backend, json!({"id": 1, "method": "ping"})).unwrap();
        assert_eq!(bad["error"]["code"], -32600);

        let init = handle_message(
            &mut backend,
            json!({"jsonrpc": "2.0", "id": 2, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}),
        )
        .unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(
            init["result"]["instructions"],
            "Read cell://recipes/quickstart first."
        );
    }
}
