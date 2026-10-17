//! Same-byte public Number platform fault vectors. Reference Host is not Runtime.
#[path = "../tests/support/number_faults.rs"]
mod faults;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::path::PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("new output directory required")?,
    );
    std::fs::create_dir(&root)?;
    let mut cases = Vec::new();
    for mode in [
        "read",
        "write",
        "read_wrong_op",
        "write_wrong_op",
        "write_nan",
        "write_negative_zero",
        "read_reserved",
        "write_sequence",
        "write_repeat",
        "write_trap_after_ack",
    ] {
        let module = faults::module(mode);
        let spec = &module.section().library.functions[0];
        let inputs = if spec.inputs.is_empty() {
            Default::default()
        } else {
            std::collections::BTreeMap::from([(
                "value".into(),
                cell_blueprint_function::ScalarValue::Number(0.75),
            )])
        };
        let request = cell_blueprint_function::public_number_host::encode_request(
            spec,
            &cell_blueprint_function::CallArguments {
                inputs,
                parameters: Default::default(),
            },
            Default::default(),
        )?;
        let file = format!("{mode}.wasm");
        std::fs::write(root.join(&file), module.bytes())?;
        cases.push(serde_json::json!({"name":mode,"module":file,"module_digest":module.digest(),"function_id":spec.id,"request_hex":request.iter().map(|b|format!("{b:02x}")).collect::<String>(),"expected_success":matches!(mode,"read"|"write"),"expected_requests":if matches!(mode,"read"|"write"|"write_repeat"|"write_trap_after_ack"){1}else{0},"expected_writes":if matches!(mode,"write"|"write_repeat"|"write_trap_after_ack"){1}else{0}}));
    }
    std::fs::write(
        root.join("number-fault-vectors.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"profile":"cell.host.public_number.task.v1","host":"bounded-reference-number-not-runtime","cases":cases}),
        )?,
    )?;
    Ok(())
}
