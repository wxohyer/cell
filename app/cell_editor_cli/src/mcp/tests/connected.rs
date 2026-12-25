use super::{handle_message, tool_error};
use crate::mcp::*;
use cell_editor_host::automation::HostKind;
use cell_editor_protocol::mcp::MCP_PROTOCOL_VERSION;
use serde_json::json;

#[test]
fn connected_backend_retains_operation_id_on_receipt_errors_and_exposes_instructions() {
    let op_id = uuid::Uuid::new_v4().to_string();
    let missing_instance = uuid::Uuid::new_v4().to_string();
    let mut backend = ConnectedMcpBackend::new(Some(missing_instance), Some(HostKind::Gui));

    let discover = handle_message(
        &mut backend,
        json!({"jsonrpc": "2.0", "id": 1, "method": "server/discover", "params": {}}),
    )
    .unwrap();
    assert_eq!(discover["result"]["resultType"], "complete");
    assert!(
        discover["result"]["supportedVersions"]
            .as_array()
            .unwrap()
            .contains(&json!(MCP_PROTOCOL_VERSION))
    );
    assert_eq!(
        discover["result"]["capabilities"]["tools"]["listChanged"],
        true
    );
    assert!(
        discover["result"]["instructions"]
            .as_str()
            .is_some_and(|s| s.contains("cell://recipes/quickstart"))
    );

    for tool in ["operation.get", "operation.wait", "operation.ack"] {
        let reply = handle_message(
            &mut backend,
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {"name": tool, "arguments": {"operation": op_id}}
            }),
        )
        .unwrap();
        assert_eq!(reply["result"]["isError"], true, "{tool}: {reply}");
        assert_eq!(
            tool_error(&reply)["operation"], op_id,
            "{tool} must preserve original operation ID on selection error"
        );
    }
}

#[test]
fn connected_backend_allows_agent_query_on_gui_and_headless_sessions() {
    let instance = cell_editor_host::automation::Instance {
        schema_id: cell_editor_host::automation::protocol::INSTANCE_SCHEMA_ID.into(),
        protocol: cell_editor_host::automation::protocol::PROTOCOL_VERSION,
        instance: uuid::Uuid::new_v4().to_string(),
        pid: 1,
        started_unix_ms: 0,
        executable: "cell_editor_cli".into(),
        build: "test".into(),
        socket: "/tmp/test.sock".into(),
        host_kind: HostKind::HeadlessSession,
        project: None,
        writable: Some(false),
    };
    let caps = json!({"write_enabled": false});
    assert!(connected::tool_allowed_by_capabilities("agent.query", &instance, &caps));
    assert!(connected::tool_allowed_by_capabilities("agent.capabilities", &instance, &caps));
    assert!(!connected::tool_allowed_by_capabilities("editor.screenshot", &instance, &caps));
}

