//! Same-byte public Animator platform fault vectors. Reference Host is not Runtime.
#[path = "../tests/support/animator_faults.rs"]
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
        "seek",
        "read_wrong_op",
        "seek_wrong_op",
        "seek_nan",
        "seek_negative_zero",
        "read_reserved",
        "seek_sequence",
        "seek_repeat",
        "seek_trap_after_ack",
        "seek_range",
    ] {
        let module = faults::module(mode);
        let spec = &module.section().library.functions[0];
        let inputs = if spec.inputs.is_empty() {
            Default::default()
        } else {
            std::collections::BTreeMap::from([(
                "seconds".into(),
                cell_blueprint_function::ScalarValue::Number(0.75),
            )])
        };
        let request = cell_blueprint_function::animator_host::encode_request(
            spec,
            &cell_blueprint_function::CallArguments {
                inputs,
                parameters: Default::default(),
            },
            Default::default(),
        )?;
        let file = format!("{mode}.wasm");
        std::fs::write(root.join(&file), module.bytes())?;
        cases.push(serde_json::json!({"name":mode,"module":file,"module_digest":module.digest(),"function_id":spec.id,"request_hex":request.iter().map(|b|format!("{b:02x}")).collect::<String>(),"expected_success":matches!(mode,"read"|"seek"),"expected_requests":if matches!(mode,"read"|"seek"|"seek_repeat"|"seek_trap_after_ack"|"seek_range"){1}else{0},"expected_seeks":if matches!(mode,"seek"|"seek_repeat"|"seek_trap_after_ack"){1}else{0}}));
    }
    std::fs::write(
        root.join("animator-fault-vectors.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"profile":"cell.host.animator.task.v1","host":"bounded-reference-scene-not-runtime","cases":cases}),
        )?,
    )?;
    Ok(())
}
