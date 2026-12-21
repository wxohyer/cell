mod serve;

use std::io::{IsTerminal, Write};

use cell_editor_cli::{
    args, backend::NativeTransport, local::LocalTransport, output, run_with_transport,
};
use cell_editor_host::automation::BridgeError;

fn main() -> std::process::ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    // Keep parse failures machine-readable when JSON output was requested, even
    // if another argument is invalid. This scan does not execute any command.
    let json_requested = arguments.iter().any(|arg| arg == "--json");
    let agent_requested = args::requests_agent_output(&arguments);
    let mut agent_output = agent_requested;
    let mut agent_intent = cell_editor_host::automation::agent_protocol::AgentIntent::Unknown;
    // This owner must outlive stdout/stderr, including output failure paths.
    // LocalTransport cannot own it: that match arm ends before output below.
    let mut recipe_execution: Option<cell_editor_cli::recipe::RecipeExecution> = None;
    let mut document_execution = None;
    let (outcome, json_output, compact_output) = match args::parse(arguments) {
        Ok(args) => {
            agent_output = args.agent || args.command.is_agent();
            agent_intent = output::agent_intent(&args.command);
            let json_output = args.json
                || matches!(
                    args.command,
                    args::Command::AgentWorkflowRun | args::Command::AgentWorkflowRecover
                );
            let compact_output = matches!(
                args.command,
                args::Command::Batch
                    | args::Command::AgentWorkflowRun
                    | args::Command::AgentWorkflowRecover
            );
            if args.command == args::Command::Mcp {
                #[cfg(feature = "mcp")]
                {
                    let mut stdin = std::io::stdin().lock();
                    let mut stdout = std::io::stdout().lock();
                    return match cell_editor_cli::mcp::run_stdio(&args, &mut stdin, &mut stdout) {
                        Ok(()) => std::process::ExitCode::SUCCESS,
                        Err(error) => {
                            let _ = writeln!(
                                std::io::stderr().lock(),
                                "{}: {}",
                                error.code,
                                error.message
                            );
                            std::process::ExitCode::from(output::error_exit_code(&error))
                        }
                    };
                }
                #[cfg(not(feature = "mcp"))]
                {
                    let error = BridgeError::unsupported("mcp requires the CLI mcp feature");
                    let _ = writeln!(
                        std::io::stderr().lock(),
                        "{}: {}",
                        error.code,
                        error.message
                    );
                    return std::process::ExitCode::from(output::error_exit_code(&error));
                }
            }
            let outcome = if args.local_document_project() {
                let execution = if stdin_has_no_pending_input()
                    && matches!(
                        args.command,
                        args::Command::ProjectCreate
                            | args::Command::AssetList
                            | args::Command::ProjectCompact
                            | args::Command::ProjectRecoveryInfo
                    ) {
                    cell_editor_cli::run_local_document(&args, &mut std::io::empty())
                } else {
                    cell_editor_cli::run_local_document(&args, &mut std::io::stdin().lock())
                };
                let outcome = execution.outcome.clone();
                document_execution = Some(execution);
                outcome
            } else if matches!(
                args.command,
                args::Command::RecipeInspect | args::Command::RecipeRender
            ) {
                let execution = if stdin_has_no_pending_input() {
                    cell_editor_cli::recipe::execute(&args, &mut std::io::empty())
                } else {
                    cell_editor_cli::recipe::execute(&args, &mut std::io::stdin().lock())
                };
                let outcome = execution.outcome.clone();
                recipe_execution = Some(execution);
                outcome
            } else {
                match args.project.clone() {
                    Some(_) if matches!(args.command, args::Command::SessionServe) => {
                        serve::run(&args)
                    }
                    Some(path) => {
                        let mut local = LocalTransport::new(path, args.source);
                        if matches!(
                            args.command,
                            args::Command::Validate
                                | args::Command::Publish
                                | args::Command::ProjectCreate
                        ) && stdin_has_no_pending_input()
                        {
                            // CurrentSaved has no input body. A terminal or an
                            // idle open pipe has no body; a pipe with data is
                            // still checked and rejected if non-empty.
                            run_with_transport(args, &mut std::io::empty(), &mut local)
                        } else {
                            run_with_transport(args, &mut std::io::stdin().lock(), &mut local)
                        }
                    }
                    None => run_with_transport(
                        args,
                        &mut std::io::stdin().lock(),
                        &mut NativeTransport::default(),
                    ),
                }
            };
            (outcome, json_output, compact_output)
        }
        Err(error) => {
            let exit_code = error.kind.exit_code() as u8;
            let mut outcome = output::CliOutcome::error(BridgeError::new(
                if exit_code == output::UNSUPPORTED {
                    "unsupported"
                } else {
                    "invalid_request"
                },
                error.to_string(),
            ));
            outcome.exit_code = exit_code;
            (outcome, json_requested, false)
        }
    };
    if let Some(error) = outcome.value.get("error") {
        if let (Some(code), Some(message)) = (error["code"].as_str(), error["message"].as_str()) {
            let _ = writeln!(std::io::stderr().lock(), "{code}: {message}");
        }
    }
    let mut exit_code = outcome.exit_code;
    let written = if agent_output {
        output::write_agent(&outcome, agent_intent, &mut std::io::stdout().lock())
    } else {
        output::write_formatted(
            &outcome,
            json_output,
            compact_output,
            &mut std::io::stdout().lock(),
        )
    };
    if let Err(error) = written {
        let _ = writeln!(std::io::stderr().lock(), "output_failed: {error}");
        exit_code = output::FAILURE;
    } else if let Some(execution) = document_execution
        && let Err(error) = execution.acknowledge_output()
    {
        let _ = writeln!(
            std::io::stderr().lock(),
            "result_acknowledgement_failed: {error}"
        );
        exit_code = output::error_exit_code(&error);
    }
    if recipe_execution
        .as_ref()
        .is_some_and(|execution| execution.has_unsettled_work())
    {
        // As in the original binary, process termination keeps the original
        // failure/job/domain alive; dropping it here is not a drain proof.
        let _ = std::io::stdout().lock().flush();
        let _ = std::io::stderr().lock().flush();
        std::process::exit(i32::from(exit_code));
    }
    drop(recipe_execution);
    #[cfg(not(target_arch = "wasm32"))]
    cell_project::finish_idle_project_object_collection();
    std::process::ExitCode::from(exit_code)
}

/// Returns `true` when stdin is a terminal or (on Unix) an open pipe/socket
/// with no bytes or EOF currently ready. This prevents no-body CLI commands
/// (such as `project create`, `asset list`, `validate`, `publish`) from hanging
/// indefinitely when invoked by an agent or subprocess harness that leaves
/// stdin open without closing it, while still reading any piped body immediately
/// available.
fn stdin_has_no_pending_input() -> bool {
    if std::io::stdin().is_terminal() {
        return true;
    }
    #[cfg(unix)]
    {
        let mut pfd = libc::pollfd {
            fd: libc::STDIN_FILENO,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: `pfd` is a valid stack-allocated `pollfd` for `STDIN_FILENO`
        // with timeout 0 (non-blocking poll).
        let rc = unsafe { libc::poll(&mut pfd, 1, 0) };
        if rc == 0 {
            return true;
        }
    }
    false
}
