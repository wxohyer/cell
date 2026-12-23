mod batch;
mod connected;
mod local;

use cell_editor_protocol::mcp::{
    MCP_META_CLIENT_CAPABILITIES, MCP_META_PROTOCOL_VERSION, MCP_PROTOCOL_VERSION, McpBackend,
};
use serde_json::{Value, json};
use std::path::PathBuf;

pub(super) fn handle_message(backend: &mut dyn McpBackend, mut message: Value) -> Option<Value> {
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

pub(super) fn tool_error(reply: &Value) -> Value {
    assert_eq!(reply["result"]["isError"], true, "{reply}");
    assert!(
        reply["result"].get("structuredContent").is_none(),
        "isError: true must not include structuredContent: {reply}"
    );
    let text = reply["result"]["content"][0]["text"].as_str().unwrap();
    serde_json::from_str(text).unwrap()
}

pub(super) fn unique_temp_project(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("cell-cli-mcp-{tag}-{}.cell", uuid::Uuid::new_v4()))
}
