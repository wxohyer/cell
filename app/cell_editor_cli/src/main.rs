mod serve;

use std::io::IsTerminal;

use cell_editor::automation::BridgeError;
use cell_editor_cli::{
    args, backend::NativeTransport, local::LocalTransport, output, run_with_transport,
};

fn main() -> std::process::ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    // Keep parse failures machine-readable when JSON output was requested, even
    // if another argument is invalid. This scan does not execute any command.
    let json_requested = arguments.iter().any(|arg| arg == "--json");
    let (outcome, json_output, compact_output) = match args::parse(arguments) {
        Ok(args) => {
            let json_output = args.json;
            let compact_output = args.command == args::Command::Batch;
            let outcome = match args.project.clone() {
                Some(_)
                    if matches!(
                        args.command,
                        args::Command::SessionServe | args::Command::ProjectOpen
                    ) =>
                {
                    serve::run(&args)
                }
                Some(path) => {
                    let mut local = LocalTransport::new(path, args.source);
                    if matches!(
                        args.command,
                        args::Command::Validate
                            | args::Command::Publish
                            | args::Command::ProjectCreate
                    ) && std::io::stdin().is_terminal()
                    {
                        // CurrentSaved has no input body. A terminal is empty
                        // input; a selected pipe is checked and must be empty.
                        run_with_transport(args, &mut std::io::empty(), &mut local)
                    } else {
                        run_with_transport(args, &mut std::io::stdin().lock(), &mut local)
                    }
                }
                None => {
                    run_with_transport(args, &mut std::io::stdin().lock(), &mut NativeTransport)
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
            eprintln!("{code}: {message}");
        }
    }
    if let Err(error) = output::write_formatted(
        &outcome,
        json_output,
        compact_output,
        &mut std::io::stdout().lock(),
    ) {
        eprintln!("output_failed: {error}");
        return std::process::ExitCode::from(output::FAILURE);
    }
    std::process::ExitCode::from(outcome.exit_code)
}
