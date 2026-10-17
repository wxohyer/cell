//! Export exact sealed fault bytes for real Native/Chrome Host Task verification.
#[path = "../tests/support/host_faults.rs"]
mod faults;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::path::PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("output directory required")?,
    );
    std::fs::create_dir(&root)?;
    let mut cases = Vec::new();
    for mode in [
        "ok",
        "sequence",
        "operation",
        "counter",
        "repeat",
        "trap_after_ack",
    ] {
        let module = faults::module(mode);
        let spec = &module.section().library.functions[0];
        let request = cell_blueprint_function::host_task::encode_request(
            spec,
            &Default::default(),
            Default::default(),
        )?;
        let file = format!("{mode}.wasm");
        std::fs::write(root.join(&file), module.bytes())?;
        cases.push(serde_json::json!({"name":mode,"module":file,"module_digest":module.digest(),"function_id":spec.id,"request_hex":request.iter().map(|b|format!("{b:02x}")).collect::<String>(),"expected_success":mode=="ok"}));
    }
    std::fs::write(
        root.join("host-fault-vectors.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"profile":"cell.host.task.v1","cases":cases}),
        )?,
    )?;
    Ok(())
}
