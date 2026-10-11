//! Run the static M0 contract gate without loading or executing guest code.
use blueprint_definition::function_library::{
    CallablePortRole, LibrarySpec, LibraryValidationLimits, derive_port_id,
};
use std::io::Read;

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or(
        "usage: cargo run --locked -p blueprint_definition --example function_library_contract -- <library.json>",
    )?;
    // This example is a bounded fixture reader, not the production package importer.
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(1024 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 1024 * 1024 {
        return Err("encoded contract exceeds 1 MiB".into());
    }
    let spec: LibrarySpec = serde_json::from_slice(&bytes)?;
    spec.validate(LibraryValidationLimits::default())?;
    println!("Accepted library {}@{}", spec.id, spec.version);
    for function in &spec.functions {
        println!(
            "  {}: {:?} {:?}, {} inputs, {} parameters, {} outputs",
            function.id,
            function.effect,
            function.call_kind,
            function.inputs.len(),
            function.parameters.len(),
            function.outputs.len()
        );
        for port in &function.inputs {
            println!(
                "    input {} -> {}",
                port.key,
                derive_port_id(
                    spec.namespace,
                    &function.id,
                    CallablePortRole::Input,
                    &port.key
                )?
            );
        }
    }
    println!("Static contract validated; no function or WASM code executed.");
    Ok(())
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Rejected contract: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
