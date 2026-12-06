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

/// Map CLI kebab-case subcommands to their canonical MCP tool name.
fn cli_tool_name(command: &str) -> Result<String, BridgeError> {
    if let Some(name) = match command {
        "editor-ui-observe" => Some("editor.ui.observe"),
        "editor-ui-perform" => Some("editor.ui.perform"),
        "editor-ui-select-node" => Some("editor.ui.select_node"),
        "function-package-prepare" => Some("resource.function_package.prepare"),
        "function-package-cancel" => Some("resource.function_package.cancel"),
        "function-package-catalog" => Some("function_package.catalog"),
        "function-package-grant" => Some("function_package.execution.grant"),
        "function-package-revoke" => Some("function_package.execution.revoke"),
        "import3d-prepare" => Some("resource.import3d.prepare"),
        "import3d-cancel" => Some("resource.import3d.cancel"),
        "resource-package-prepare" => Some("resource.package.prepare"),
        "resource-package-cancel" => Some("resource.package.cancel"),
        "resource-package-export" => Some("resource.package.export"),
        "project-create" => Some("project.create"),
        "project-create-with-profile" => Some("project.create_with_profile"),
        "project-recover-creation" => Some("project.recover_creation"),
        "project-open" => Some("project.open"),
        "project-settings" => Some("project.settings"),
        "discover" => Some("capabilities.discover"),
        "catalog" => Some("project.catalog"),
        "query" => Some("document.query"),
        "prepare" => Some("command.prepare"),
        "apply" => Some("command.apply"),
        "cancel-prepared" => Some("command.cancel"),
        "operation" => Some("operation.get"),
        "ack" => Some("operation.ack"),
        "entrypoint" => Some("project.entrypoint"),
        "saveall" => Some("project.save_all"),
        "save" => Some("document.save"),
        "undo" => Some("history.undo"),
        "redo" => Some("history.redo"),
        "view" => Some("editor.view_intent"),
        "observe" => Some("preview.observe"),
        "perform" => Some("preview.perform"),
        "model-preview-observe" => Some("model.preview.observe"),
        "model-preview-control" => Some("model.preview.control"),
        _ => None,
    } {
        return Ok(name.to_owned());
    }
    if command.starts_with("run-") {
        if let Some((name, ..)) = automation::schema::runtime_inputs()
            .into_iter()
            .find(|(name, ..)| name.replace(['.', '_'], "-") == command)
        {
            return Ok(name.to_owned());
        }
        return Err(BridgeError::unsupported("unknown runtime command"));
    }
    if command.starts_with("editor-ui-") {
        return Err(BridgeError::unsupported("unknown editor UI command"));
    }
    if command.starts_with("function-package-") {
        return Err(BridgeError::new(
            "invalid_request",
            "unknown function-package command",
        ));
    }
    Err(BridgeError::new(
        "invalid_request",
        "unknown command; run --help",
    ))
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
            "cell_editor_bridge [--instance ID] instances|attach|state|capabilities|editor-ui-observe|editor-ui-perform|editor-ui-select-node|discover|catalog|query|prepare|apply|cancel-prepared|operation|ack|project-settings|entrypoint|wait|saveall|save|undo|redo|view|observe|perform|model-preview-observe|model-preview-control|import3d-prepare|import3d-cancel|resource-package-prepare|resource-package-cancel|resource-package-export|function-package-prepare|function-package-cancel|function-package-catalog|function-package-grant|function-package-revoke|project-create|project-create-with-profile|project-recover-creation|project-open|run-start|run-test-ui|run-cancel-start|run-pause|run-resume|run-stop|run-diagnostics-revoke|run-ui-value-revoke|run-scene-animator-revoke|run-public-number-revoke|run-observe|run-ui-observe|run-ui-perform|run-interfaces|request|mcp\nCommands with parameters read one JSON object from stdin; request reads the full typed protocol Request.\nAuthor writes require expected_context from the same query (or a full checked Request); legacy bare writes are rejected. Writes return an operation ID. Query operation/wait before continuing; never replay Unknown.\nMCP mode uses protocol-only stdout. This bridge always connects to the running editor."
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
            let value: Value = if command.starts_with("editor-ui-") {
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
            if command == "request" {
                automation::protocol::checked_request_value(value).map_err(|_| {
                    BridgeError::new(
                        "invalid_request",
                        "request does not match the declared protocol schema",
                    )
                })?
            } else {
                let tool_name = cli_tool_name(&command)?;
                automation::mcp::tool_request(&tool_name, value)?
            }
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
