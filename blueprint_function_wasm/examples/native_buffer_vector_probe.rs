//! Executes the sealed guest itself; algorithms live in that guest, never here.
#[cfg(not(target_arch = "wasm32"))]
mod probe {
    use cell_blueprint_function::buffer::{BufferLimits, HostCall};
    use cell_blueprint_function_wasm::{
        ValidatedModule,
        native::{
            NativeBackend, NativeBufferOutput, NativeBufferTask, NativeError, NativeErrorKind,
        },
    };
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::{
        collections::BTreeMap,
        fs,
        path::PathBuf,
        sync::Arc,
        thread,
        time::{Duration, Instant},
    };
    fn wait(task: &NativeBufferTask) -> Result<NativeBufferOutput, NativeError> {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if let Some(r) = task.try_recv() {
                return r;
            }
            assert!(Instant::now() < deadline, "native buffer probe timeout");
            thread::sleep(Duration::from_millis(1));
        }
    }
    fn hash(bytes: &[u8]) -> String {
        format!("sha256:{:x}", Sha256::digest(bytes))
    }
    pub(super) fn run() -> Result<(), Box<dyn std::error::Error>> {
        let plan_path = PathBuf::from(std::env::args().nth(1).ok_or("plan path required")?);
        let report_path = PathBuf::from(std::env::args().nth(2).ok_or("report output required")?);
        let base = plan_path.parent().unwrap();
        let plan: Value = serde_json::from_slice(&fs::read(&plan_path)?)?;
        let backend = NativeBackend::new()?;
        let mut reports = Vec::new();
        for case in plan["cases"].as_array().ok_or("cases required")? {
            let module_path = case
                .get("module")
                .or_else(|| plan.get("module"))
                .and_then(Value::as_str)
                .ok_or("module absent")?;
            let module = Arc::new(ValidatedModule::validate(
                fs::read(base.join(module_path))?.into(),
            )?);
            if let Some(expected) = case
                .get("module_digest")
                .or_else(|| plan.get("module_digest"))
            {
                assert_eq!(module.digest(), expected.as_str().unwrap());
            }
            let id = case["function_id"].as_str().ok_or("function_id absent")?;
            let entry = module.entry(id).ok_or("entry absent")?.entry_key;
            let spec = module
                .section()
                .library
                .functions
                .iter()
                .find(|s| s.id == id)
                .unwrap();
            let control = serde_json::to_vec(
                case.get("request")
                    .or_else(|| case.get("control"))
                    .ok_or("control absent")?,
            )?;
            let mut inputs = BTreeMap::new();
            for input in case["inputs"].as_array().ok_or("inputs absent")? {
                let data = fs::read(base.join(input["path"].as_str().unwrap()))?;
                inputs.insert(input["slot"].as_u64().unwrap() as u32, data);
            }
            let mut limits = BufferLimits::default();
            if let Some(capacity) = case.get("output_capacity_bytes").and_then(Value::as_u64) {
                limits.output_bytes = usize::try_from(capacity)?;
            }
            let host = HostCall::from_wire(spec, &control, inputs, limits);
            if case["expected_request_rejection"] == true {
                assert!(host.is_err());
                reports.push(json!({"name":case["name"],"module_digest":module.digest(),"passed":true,"outcome":"rejected_before_queue"}));
                continue;
            }
            let task =
                backend.submit_buffer(module.clone(), entry, host?, Box::new(()), Box::new(()))?;
            let result = wait(&task);
            let report = match result {
                Ok(output) => {
                    assert!(case.get("expected_error_wire").is_none());
                    assert_ne!(case["expected_protocol_failure"], true);
                    let expected = if case["expected"]["kind"] == "success" {
                        &case["expected"]["control"]
                    } else {
                        &case["expected"]
                    };
                    assert_eq!(
                        serde_json::from_slice::<Value>(output.control())?,
                        *expected,
                        "{}",
                        case["name"]
                    );
                    let mut hashes = BTreeMap::new();
                    for (key, data) in &output.outputs().buffers {
                        let digest = hash(data);
                        assert_eq!(digest, case["output_sha256"][key].as_str().unwrap());
                        assert_eq!(
                            *data,
                            fs::read(base.join(case["output_files"][key].as_str().unwrap()))?
                        );
                        hashes.insert(key, digest);
                    }
                    json!({"name":case["name"],"module_digest":module.digest(),"passed":true,"outcome":"success","output_sha256":hashes,"control":serde_json::from_slice::<Value>(output.control())?,"fuel_consumed":output.timings.fuel_consumed,"execution_ms":output.timings.execution.as_secs_f64()*1000.0,"host_calls":output.stats.host_calls,"processed_bytes":output.stats.copied_bytes,"output_capacity_bytes":output.stats.output_capacity_bytes,"guest_memory_bytes":output.stats.peak_memory_bytes})
                }
                Err(error) => {
                    if let Some(expected) = case.get("expected_error_wire") {
                        assert_eq!(error.kind, NativeErrorKind::Business);
                        let error = error.node_error.as_ref().unwrap();
                        let mut actual = json!({"wire_version":1,"error":{"code":error.code(),"message":error.message()}});
                        if let Some(field) = error.field() {
                            actual["error"]["field"] = json!(field);
                        }
                        assert_eq!(actual, *expected, "{}", case["name"]);
                    } else if case["expected_protocol_failure"] == true {
                        assert_ne!(error.kind, NativeErrorKind::Business);
                    } else {
                        assert_eq!(
                            format!("{:?}", error.kind),
                            case["expected"]["native_kind"].as_str().unwrap(),
                            "{}",
                            case["name"]
                        );
                    }
                    json!({"name":case["name"],"module_digest":module.digest(),"passed":true,"outcome":"error","kind":format!("{:?}",error.kind),"message":error.message})
                }
            };
            assert!(!task.is_running());
            drop(task);
            let stats = backend.buffer_transport_stats();
            assert_eq!(stats.input_bytes, 0);
            assert_eq!(stats.output_bytes, 0);
            reports.push(report);
        }
        let report = json!({"schema_version":1,"passed":reports.len(),"failed":0,"cases":reports,"final_transport":{"input_bytes":backend.buffer_transport_stats().input_bytes,"output_bytes":backend.buffer_transport_stats().output_bytes}});
        fs::write(report_path, serde_json::to_vec_pretty(&report)?)?;
        println!("{} actual Wasmtime guest cases passed", reports.len());
        Ok(())
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    probe::run()
}
#[cfg(target_arch = "wasm32")]
fn main() {}
