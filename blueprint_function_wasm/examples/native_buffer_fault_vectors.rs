#[path = "../tests/support/buffer_faults.rs"]
mod buffer_faults;
use cell_blueprint_function::buffer::{BufferLimits, CallArguments, HostCall, InputValue};
use serde_json::json;
use std::{fs, path::PathBuf};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from(std::env::args().nth(1).ok_or("output directory required")?);
    fs::create_dir_all(&dir)?;
    let mut cases = Vec::new();
    let modes: Vec<&str> = if std::env::args().nth(2).as_deref() == Some("bytes_twocap") {
        vec!["bytes_twocap"]
    } else {
        vec![
            "ok",
            "grow",
            "double",
            "status",
            "missing",
            "input",
            "negative",
            "overflow",
            "calls",
            "fuel",
            "bytes_ok",
            "bytes_input",
            "bytes_unsealed",
            "bytes_duplicate",
            "bytes_bomb",
            "bytes_capacity",
        ]
    };
    for mode in modes {
        let module = buffer_faults::module(mode);
        let mut arguments = CallArguments::default();
        if mode.starts_with("bytes_") {
            arguments
                .inputs
                .insert("input".into(), InputValue::Bytes(vec![1, 2, 3]));
            fs::write(dir.join(format!("{mode}.bin")), [1, 2, 3])?;
        }
        let host = HostCall::prepare(
            &module.section().library.functions[0],
            arguments,
            BufferLimits::default(),
        )?;
        fs::write(dir.join(format!("{mode}.wasm")), module.bytes().as_ref())?;
        let kind = match mode {
            "ok" | "grow" | "bytes_ok" | "bytes_capacity" => "Success",
            "input" | "bytes_input" | "bytes_unsealed" | "bytes_duplicate" => "Wire",
            "calls" | "bytes_bomb" | "bytes_twocap" => "Budget",
            "fuel" => "Fuel",
            _ => "Abi",
        };
        let bytes = mode.starts_with("bytes_");
        let expected = if bytes {
            json!({"wire_version":1,"outputs":{"result":{"kind":"bytes","slot":1,"length":3}}})
        } else {
            serde_json::from_str::<serde_json::Value>(buffer_faults::RESPONSE)?
        };
        let mut case = json!({"name":mode,"module":format!("{mode}.wasm"),"module_digest":module.digest(),"entry":0,"function_id":"lerp","control":serde_json::from_slice::<serde_json::Value>(host.control())?,"inputs":if bytes {json!([{"slot":1,"path":format!("{mode}.bin")}])}else{json!([])},"expected":{"kind":if kind=="Success"{"success"}else{"error"},"native_kind":kind,"control":if kind=="Success"{expected}else{serde_json::Value::Null}}});
        if mode == "bytes_twocap" {
            case["output_capacity_bytes"] = json!(8388608);
        }
        if bytes && kind == "Success" {
            use sha2::{Digest, Sha256};
            fs::write(dir.join(format!("{mode}-output.bin")), b"abc")?;
            case["output_sha256"] = json!({"result":format!("sha256:{:x}",Sha256::digest(b"abc"))});
            case["output_files"] = json!({"result":format!("{mode}-output.bin")});
        }
        cases.push(case);
    }
    fs::write(
        dir.join("plan.json"),
        serde_json::to_vec_pretty(&json!({"schema_version":1,"cases":cases}))?,
    )?;
    Ok(())
}
