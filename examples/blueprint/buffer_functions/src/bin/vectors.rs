use blueprint_buffer_functions::*;
use cell_blueprint_function::{
    buffer::{self, HostCall, InputValue},
    *,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::PathBuf};
fn hash(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}
fn args(data: Vec<u8>, parameters: BTreeMap<String, ScalarValue>) -> buffer::CallArguments {
    buffer::CallArguments {
        inputs: [("input".into(), InputValue::Bytes(data))].into(),
        parameters,
    }
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = PathBuf::from(std::env::args().nth(1).ok_or("give output directory")?);
    std::fs::create_dir_all(path.join("inputs"))?;
    std::fs::create_dir_all(path.join("outputs"))?;
    let library = blueprint_library(
        "buffer-direct-1",
        vec![LibraryTarget::Native, LibraryTarget::Web],
    )?;
    let mut random = vec![0u8; 65536];
    let mut state = 0x93d571abu32;
    for b in &mut random {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        *b = state as u8;
    }
    let samples = vec![
        ("empty", vec![]),
        ("binary", (0..=255).collect()),
        ("repetitive", vec![42; 32768]),
        ("random", random),
        ("large", vec![0x5a; 1024 * 1024]),
    ];
    let mut records: Vec<(String, String, Vec<u8>, BTreeMap<String, ScalarValue>)> = vec![];
    let mut gzip_samples = BTreeMap::new();
    for (name, data) in &samples {
        records.push((
            format!("gzip-{name}"),
            "gzip".into(),
            data.clone(),
            BTreeMap::new(),
        ));
        let gzip = library
            .invoke_buffer_task_exact(
                &library.exact_ref("gzip")?,
                args(data.clone(), BTreeMap::new()),
                Default::default(),
            )?
            .buffers
            .remove("output")
            .unwrap();
        gzip_samples.insert(name.to_string(), gzip.clone());
        records.push((
            format!("gunzip-{name}"),
            "gunzip".into(),
            gzip,
            BTreeMap::new(),
        ));
    }
    let compressed = &gzip_samples["repetitive"];
    let mut header = compressed.clone();
    header[0] = 0;
    let mut crc = compressed.clone();
    let n = crc.len();
    crc[n - 8] ^= 1;
    let mut trailing = compressed.clone();
    trailing.push(0xaa);
    for (name, data) in [
        ("bad-header", header),
        ("bad-crc", crc),
        ("truncated", compressed[..compressed.len() - 2].to_vec()),
        ("trailing", trailing),
    ] {
        records.push((
            format!("gunzip-{name}"),
            "gunzip".into(),
            data,
            BTreeMap::new(),
        ));
    }
    for (name, id, data, limit) in [
        ("bomb", "gunzip", compressed.clone(), 32767),
        (
            "empty-limit-zero",
            "gunzip",
            gzip_samples["empty"].clone(),
            0,
        ),
        ("gzip-limit-zero", "gzip", vec![], 0),
        ("gzip-limit-small", "gzip", samples[1].1.clone(), 1),
    ] {
        records.push((
            name.into(),
            id.into(),
            data,
            [("limit".into(), ScalarValue::Integer(limit))].into(),
        ));
    }
    records.push((
        "byte-info-binary".into(),
        "byte_info".into(),
        samples[1].1.clone(),
        BTreeMap::new(),
    ));
    let mut cases = vec![];
    for (name, id, data, parameters) in records {
        let spec = library
            .spec()
            .functions
            .iter()
            .find(|s| s.id == id)
            .unwrap();
        let call = HostCall::prepare(
            spec,
            args(data.clone(), parameters.clone()),
            Default::default(),
        )?;
        let request: Value = serde_json::from_slice(call.control())?;
        let input_path = format!("inputs/{name}.bin");
        std::fs::write(path.join(&input_path), &data)?;
        let result = library.invoke_buffer_task_exact(
            &library.exact_ref(&id)?,
            args(data, parameters),
            Default::default(),
        );
        let mut case = json!({"name":name,"function_id":id,"request":request,"inputs":[{"slot":1,"path":input_path}]});
        match result {
            Ok(outputs) => {
                let mut control = BTreeMap::new();
                let mut hashes = BTreeMap::new();
                let mut files = BTreeMap::new();
                let mut slot = 1;
                for field in &spec.outputs {
                    if let Some(bytes) = outputs.buffers.get(&field.key) {
                        let file = format!("outputs/{name}-{}.bin", field.key);
                        std::fs::write(path.join(&file), bytes)?;
                        control.insert(
                            field.key.clone(),
                            json!({"kind":"bytes","slot":slot,"length":bytes.len()}),
                        );
                        hashes.insert(field.key.clone(), hash(bytes));
                        files.insert(field.key.clone(), file);
                        slot += 1;
                    } else {
                        control.insert(
                            field.key.clone(),
                            json!({"kind":"scalar","value":outputs.scalars[&field.key]}),
                        );
                    }
                }
                case["expected"] = json!({"wire_version":1,"outputs":control});
                case["output_sha256"] = json!(hashes);
                case["output_files"] = json!(files);
            }
            Err(error) if error.kind() == NodeErrorKind::Business => {
                case["expected_error_wire"] = json!({"wire_version":1,"error":{"code":error.code(),"message":error.message()}});
            }
            Err(error) => {
                case["expected_protocol_failure"] = json!(true);
                case["direct_error"] = json!({"kind":format!("{:?}",error.kind()),"code":error.code(),"message":error.message()});
            }
        }
        cases.push(case);
    }
    for (name, id, arguments) in [
        (
            "from-utf8-unicode",
            "from_utf8",
            buffer::CallArguments {
                inputs: [(
                    "text".into(),
                    InputValue::Scalar(ScalarValue::String("Hello，Cell 函数库！🙂\n".into())),
                )]
                .into(),
                parameters: Default::default(),
            },
        ),
        (
            "from-utf8-empty",
            "from_utf8",
            buffer::CallArguments {
                inputs: [(
                    "text".into(),
                    InputValue::Scalar(ScalarValue::String(String::new())),
                )]
                .into(),
                parameters: Default::default(),
            },
        ),
        (
            "to-utf8-unicode",
            "to_utf8",
            args(
                "Hello，Cell 函数库！🙂\n".as_bytes().to_vec(),
                BTreeMap::new(),
            ),
        ),
        ("to-utf8-empty", "to_utf8", args(vec![], BTreeMap::new())),
        (
            "to-utf8-invalid",
            "to_utf8",
            args(vec![0xff, 0xfe], BTreeMap::new()),
        ),
    ] {
        let spec = library
            .spec()
            .functions
            .iter()
            .find(|f| f.id == id)
            .unwrap();
        // This bounded fixture creates a second small caller DTO for direct
        // comparison; large payload vectors above keep their separate raw files.
        let cloned = buffer::CallArguments {
            inputs: arguments
                .inputs
                .iter()
                .map(|(key, value)| {
                    (
                        key.clone(),
                        match value {
                            InputValue::Scalar(v) => InputValue::Scalar(v.clone()),
                            InputValue::Bytes(b) => InputValue::Bytes(b.clone()),
                        },
                    )
                })
                .collect(),
            parameters: arguments.parameters.clone(),
        };
        let call = HostCall::prepare(spec, cloned, Default::default())?;
        let request: Value = serde_json::from_slice(call.control())?;
        let mut input_files = vec![];
        for (slot, bytes) in call.inputs() {
            let file = format!("inputs/{name}-{slot}.bin");
            std::fs::write(path.join(&file), bytes)?;
            input_files.push(json!({"slot":slot,"path":file}));
        }
        let mut case = json!({"name":name,"function_id":id,"request":request,"inputs":input_files});
        match library.invoke_buffer_task_exact(
            &library.exact_ref(id)?,
            arguments,
            Default::default(),
        ) {
            Ok(outputs) => {
                let mut control = BTreeMap::new();
                let mut hashes = BTreeMap::new();
                let mut files = BTreeMap::new();
                let mut slot = 1;
                for field in &spec.outputs {
                    if let Some(bytes) = outputs.buffers.get(&field.key) {
                        let file = format!("outputs/{name}-{}.bin", field.key);
                        std::fs::write(path.join(&file), bytes)?;
                        control.insert(
                            field.key.clone(),
                            json!({"kind":"bytes","slot":slot,"length":bytes.len()}),
                        );
                        hashes.insert(field.key.clone(), hash(bytes));
                        files.insert(field.key.clone(), file);
                        slot += 1;
                    } else {
                        control.insert(
                            field.key.clone(),
                            json!({"kind":"scalar","value":outputs.scalars[&field.key]}),
                        );
                    }
                }
                case["expected"] = json!({"wire_version":1,"outputs":control});
                case["output_sha256"] = json!(hashes);
                case["output_files"] = json!(files);
            }
            Err(error) if error.kind() == NodeErrorKind::Business => {
                case["expected_error_wire"] = json!({"wire_version":1,"error":{"code":error.code(),"message":error.message()}})
            }
            Err(error) => return Err(Box::new(error)),
        }
        cases.push(case);
    }
    // A wrong Bytes/scalar request must be refused before a guest is queued.
    cases.push(json!({"name":"wrong-input-type","function_id":"gzip","request":{"wire_version":1,"inputs":{"input":{"kind":"scalar","value":{"kind":"integer","value":"1"}}},"parameters":{"level":{"kind":"integer","value":"6"},"limit":{"kind":"integer","value":"8388608"}}},"inputs":[],"expected_request_rejection":true}));
    let plan = json!({"schema_version":1,"profile":"cell.buffer.v1","module":"buffer.wasm","library":library.spec(),"cases":cases});
    std::fs::write(
        path.join("probe-vectors.json"),
        serde_json::to_vec_pretty(&plan)?,
    )?;
    std::fs::write(path.join("raw-record.bin"), blueprint_guest_record())?;
    println!(
        "{} cases, raw bytes {}",
        plan["cases"].as_array().unwrap().len(),
        blueprint_guest_record().len()
    );
    Ok(())
}
