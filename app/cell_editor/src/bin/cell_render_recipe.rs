#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use cell_editor::recipe_render_cli::{Mode, Options};
    let mut args = std::env::args_os().skip(1).peekable();
    if args
        .peek()
        .is_some_and(|arg| arg == "--help" || arg == "-h")
    {
        println!(
            "cell_render_recipe --project PROJECT.cell --recipe-asset ASSET_ID --out NEW_DIRECTORY [--timeout 900] [--abi compact4|extended8] [--mode inspect|render] [--format png|exr] [--oidn-library ABSOLUTE_PATH]\ninspect: saved Recipe read-only CPU preparation report; no OIDN/EXR selector. render: shared RenderJob PNG or scene-linear RGBA32F EXR. EXR supports Beauty without shadow catcher, retains associated transparency and ignores display exposure/curve. Saved OIDN modes require the optional feature and explicit library, Off rejects the selector. No sampling/author parameter overrides."
        );
        return;
    }
    let options = match Options::parse_from(args) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1)
        }
    };
    let cancel = cell_storage::CancellationToken::default();
    match options.mode {
        Mode::Inspect => match pollster::block_on(cell_editor::recipe_render_cli::inspect_recipe(
            options, cancel,
        )) {
            Ok(result) => {
                println!(
                    "Inspection report: {} (CPU only; no GPU/image)",
                    result.report_path().display()
                );
                for warning in result.warnings() {
                    eprintln!("warning: {warning}");
                }
            }
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(1);
            }
        },
        Mode::Render => match pollster::block_on(cell_editor::recipe_render_job_cli::render_recipe(
            options, cancel,
        )) {
            Ok(result) => {
                println!("Render report: {}", result.report_path.display());
                for warning in result.warnings {
                    eprintln!("warning: {warning}");
                }
            }
            // Keep typed failure/original unsettled job alive until process termination.
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(1);
            }
        },
    }
}
#[cfg(target_arch = "wasm32")]
fn main() {
    eprintln!("cell_render_recipe is Native-only");
}
