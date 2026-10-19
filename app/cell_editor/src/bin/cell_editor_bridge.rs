//! Thin CLI/MCP bridge. It never creates or opens a ProjectSession.
use cell_editor::automation::{self, BridgeError, Request};
use serde_json::{Value, json};
use std::io::Read;
static JSON_PRINTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn print_json(value: &Value) {
    JSON_PRINTED.store(true, std::sync::atomic::Ordering::Relaxed);
    println!(
        "{}",
        json!({"schema_id":"cell.automation_cli_reply","schema_version":1,"value":value})
    );
}
fn main() {
    let mcp = std::env::args().any(|arg| arg == "mcp");
    if let Err(error) = run() {
        if !mcp && !JSON_PRINTED.load(std::sync::atomic::Ordering::Relaxed) {
            print_json(&json!({"error":error}));
        }
        eprintln!("{}", error);
        std::process::exit(1);
    }
}
fn run() -> Result<(), BridgeError> {
    let mut args = std::env::args().skip(1);
    let mut selected = None;
    let mut command = args.next().unwrap_or_else(|| "help".into());
    if command == "--instance" {
        selected = Some(args.next().ok_or_else(|| {
            BridgeError::new("invalid_request", "--instance requires startup ID")
        })?);
        command = args.next().unwrap_or_else(|| "help".into());
    }
    if command == "help" || command == "--help" {
        println!(
            "cell_editor_bridge [--instance ID] instances|attach|state|editor-ui-observe|editor-ui-perform|editor-ui-select-node|discover|catalog|query|prepare|apply|operation|ack|entrypoint|wait|saveall|save|undo|redo|view|observe|perform|import3d-prepare|import3d-cancel|function-package-prepare|function-package-cancel|function-package-catalog|function-package-grant|function-package-revoke|project-create|project-open|run-start|run-test-ui|run-cancel-start|run-pause|run-resume|run-stop|run-diagnostics-revoke|run-ui-value-revoke|run-scene-animator-revoke|run-public-number-revoke|run-observe|run-ui-observe|run-ui-perform|run-interfaces|request|mcp\nCommands with parameters read one JSON object from stdin; request reads the full typed protocol Request.\nAuthor writes require expected_context from the same query (or a full checked Request); legacy bare writes are rejected. Writes return an operation ID. Query operation/wait before continuing; never replay Unknown.\nMCP mode uses protocol-only stdout. This bridge always connects to the running editor."
        );
        return Ok(());
    }
    if command == "mcp" {
        return automation::mcp::run(
            &mut std::io::stdin().lock(),
            &mut std::io::stdout().lock(),
            selected,
        );
    }
    if command == "instances" {
        print_json(&json!({"instances":automation::instances()?}));
        return Ok(());
    }
    let instance = automation::mcp::select_instance(selected.as_deref())?;
    let request = match command.as_str() {
        "attach" => Request::Attach,
        "state" => Request::State,
        "capabilities" => Request::Capabilities,
        _ => {
            let mut bytes = Vec::new();
            std::io::stdin()
                .lock()
                .take((automation::protocol::MAX_MESSAGE_BYTES + 1) as u64)
                .read_to_end(&mut bytes)?;
            if bytes.len() > automation::protocol::MAX_MESSAGE_BYTES {
                return Err(BridgeError::new("budget_exceeded", "CLI input too large"));
            }
            let mut value: Value = if command.starts_with("editor-ui-") {
                automation::editor_ui_protocol::strict_json_value(&bytes)?
            } else {
                automation::editor_ui_protocol::transport_json_value(&bytes)?
            };
            if command == "wait" {
                let operation = value["operation"]
                    .as_str()
                    .ok_or_else(|| BridgeError::new("invalid_request", "operation required"))?;
                let result = automation::mcp::wait_operation(
                    &instance,
                    operation,
                    value["timeout_ms"].as_u64().unwrap_or(30000),
                )?;
                print_json(&result);
                return exit_if_failed(&result);
            }
            if command != "request" {
                if command.starts_with("editor-ui-") {
                    let name = match command.as_str() {
                        "editor-ui-observe" => "editor.ui.observe",
                        "editor-ui-perform" => "editor.ui.perform",
                        "editor-ui-select-node" => "editor.ui.select_node",
                        _ => return Err(BridgeError::unsupported("unknown editor UI command")),
                    };
                    value = serde_json::to_value(automation::editor_ui_protocol::tool_request(
                        name, value,
                    )?)
                    .map_err(|_| {
                        BridgeError::new("invalid_request", "invalid editor UI request")
                    })?;
                } else if command.starts_with("function-package-") {
                    let name = match command.as_str() {
                        "function-package-prepare" => "resource.function_package.prepare",
                        "function-package-cancel" => "resource.function_package.cancel",
                        "function-package-catalog" => "function_package.catalog",
                        "function-package-grant" => "function_package.execution.grant",
                        "function-package-revoke" => "function_package.execution.revoke",
                        _ => {
                            return Err(BridgeError::new(
                                "invalid_request",
                                "unknown function-package command",
                            ));
                        }
                    };
                    value = serde_json::to_value(automation::import_protocol::tool_request(
                        name, value,
                    )?)
                    .map_err(|_| {
                        BridgeError::new("invalid_request", "function package serialization failed")
                    })?;
                } else if matches!(command.as_str(), "import3d-prepare" | "import3d-cancel") {
                    value = serde_json::to_value(automation::import_protocol::tool_request(
                        &format!("resource.{}", command.replace('-', ".")),
                        value,
                    )?)
                    .map_err(|_| {
                        BridgeError::new("invalid_request", "import serialization failed")
                    })?;
                } else if matches!(command.as_str(), "project-create" | "project-open") {
                    value = serde_json::to_value(automation::lifecycle_protocol::tool_request(
                        &command.replace('-', "."),
                        value,
                    )?)
                    .map_err(|_| {
                        BridgeError::new("invalid_request", "lifecycle serialization failed")
                    })?;
                } else if command.starts_with("run-") {
                    let name = automation::runtime_schema::inputs()
                        .into_iter()
                        .find(|(name, ..)| name.replace(['.', '_'], "-") == command)
                        .map(|(name, ..)| name)
                        .ok_or_else(|| BridgeError::unsupported("unknown runtime command"))?;
                    value = serde_json::to_value(automation::runtime_protocol::tool_request(
                        name, value,
                    )?)
                    .map_err(|e| BridgeError::new("invalid_request", e.to_string()))?;
                } else {
                    let method = match command.as_str() {
                        "discover" => "discover",
                        "catalog" => "catalog",
                        "query" => "query",
                        "prepare" => "prepare",
                        "apply" => "apply",
                        "operation" => "operation",
                        "ack" => "operation_ack",
                        "entrypoint" => "entrypoint",
                        "saveall" => "save_all",
                        "save" => "save_document",
                        "undo" | "redo" => "history",
                        "view" => "view",
                        "observe" => "preview_observe",
                        "perform" => "preview_perform",
                        _ => {
                            return Err(BridgeError::new(
                                "invalid_request",
                                "unknown command; run --help",
                            ));
                        }
                    };
                    let object = value.as_object_mut().ok_or_else(|| {
                        BridgeError::new("invalid_request", "JSON object required")
                    })?;
                    object.insert("method".into(), json!(method));
                    if command == "undo" || command == "redo" {
                        object.insert("redo".into(), json!(command == "redo"));
                    }
                    if command == "observe" {
                        object.entry("expected_generation").or_insert(Value::Null);
                    }
                }
            }
            automation::protocol::checked_request_value(value).map_err(|_| {
                BridgeError::new(
                    "invalid_request",
                    "request does not match the declared protocol schema",
                )
            })?
        }
    };
    match automation::request(&instance, request) {
        Ok(result) => {
            print_json(&result);
            exit_if_failed(&result)
        }
        Err(error) => {
            print_json(&json!({"error":error}));
            Err(error)
        }
    }
}
fn exit_if_failed(value: &Value) -> Result<(), BridgeError> {
    if matches!(
        value["receipt"]["state"].as_str(),
        Some("failed" | "unknown")
    ) {
        return Err(BridgeError::new(
            "operation_failed",
            "see JSON receipt; Unknown must not be replayed",
        ));
    }
    if matches!(
        value["receipt"]["result"]["status"].as_str(),
        Some("rejected" | "conflict" | "unsupported")
    ) {
        return Err(BridgeError::new(
            "operation_failed",
            "project command did not apply; see JSON result",
        ));
    }
    Ok(())
}
