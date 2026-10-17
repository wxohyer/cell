//! Executes the sealed guest itself. Reference generation is an explicit, separate mode.
#[cfg(not(target_arch = "wasm32"))]
mod probe {
    use cell_blueprint_function::buffer::{BufferLimits, HostCall};
    use cell_blueprint_function_wasm::{
        ValidatedModule,
        native::{
            ENGINE_VERSION, NativeBackend, NativeBufferOutput, NativeBufferTask, NativeError,
            NativeErrorKind,
        },
    };
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::{
        collections::BTreeMap,
        fs,
        io::Write,
        path::{Path, PathBuf},
        sync::Arc,
        thread,
        time::{Duration, Instant},
    };
    type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
    fn wait(task: &NativeBufferTask) -> std::result::Result<NativeBufferOutput, NativeError> {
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
    fn us(duration: Duration) -> f64 {
        duration.as_secs_f64() * 1_000_000.0
    }
    fn decision(case: &Value, report: &mut Value, matched: bool) {
        if case["expect_observation"] == true {
            // Exploratory limit failures are observations, never passing test cases.
            report["observation_only"] = json!(true);
            report["matches_reference"] = json!(matched);
        } else {
            report["passed"] = json!(matched);
        }
    }
    fn native_error(case: &Value, error: NativeError) -> Value {
        let mut report = json!({"outcome":"error","kind":format!("{:?}",error.kind),"message":error.message,"native_timings":null,"guest_memory_bytes":null});
        if let Some(node) = &error.node_error {
            report["node_error"] = json!({"kind":format!("{:?}",node.kind()),"code":node.code(),"message":node.message(),"field":node.field()});
        }
        let mut matched = false;
        if let Some(expected) = case.get("expected_error_wire") {
            if error.kind == NativeErrorKind::Business
                && let Some(node) = &error.node_error
            {
                let mut actual =
                    json!({"wire_version":1,"error":{"code":node.code(),"message":node.message()}});
                if let Some(field) = node.field() {
                    actual["error"]["field"] = json!(field);
                }
                matched = actual == *expected;
                report["error_wire"] = actual;
            }
        } else if case["expected_protocol_failure"] == true {
            matched = error.kind != NativeErrorKind::Business;
        } else if let Some(expected) = case["expected"]["native_kind"].as_str() {
            matched = format!("{:?}", error.kind) == expected;
        }
        decision(case, &mut report, matched);
        report
    }
    fn run_case(backend: &NativeBackend, base: &Path, plan: &Value, case: &Value) -> Result<Value> {
        let total = Instant::now();
        let module_path = case
            .get("module")
            .or_else(|| plan.get("module"))
            .and_then(Value::as_str)
            .ok_or("module absent")?;
        let mut host = json!({});
        let at = Instant::now();
        let raw = fs::read(base.join(module_path))?;
        host["module_file_read_us"] = json!(us(at.elapsed()));
        let raw_module_bytes = raw.len();
        let at = Instant::now();
        let module = Arc::new(ValidatedModule::validate(raw.into())?);
        host["module_static_validation_us"] = json!(us(at.elapsed()));
        if let Some(expected) = case
            .get("module_digest")
            .or_else(|| plan.get("module_digest"))
        {
            assert_eq!(
                module.digest(),
                expected.as_str().ok_or("digest must be text")?
            );
        }
        let id = case["function_id"].as_str().ok_or("function_id absent")?;
        let entry = module.entry(id).ok_or("entry absent")?.entry_key;
        let spec = module
            .section()
            .library
            .functions
            .iter()
            .find(|s| s.id == id)
            .ok_or("spec absent")?;
        let at = Instant::now();
        let control = serde_json::to_vec(
            case.get("request")
                .or_else(|| case.get("control"))
                .ok_or("control absent")?,
        )?;
        host["request_json_encode_us"] = json!(us(at.elapsed()));
        let at = Instant::now();
        let mut inputs = BTreeMap::new();
        for input in case["inputs"].as_array().ok_or("inputs absent")? {
            let data = fs::read(base.join(input["path"].as_str().ok_or("input path absent")?))?;
            let slot = u32::try_from(input["slot"].as_u64().ok_or("input slot absent")?)?;
            if inputs.insert(slot, data).is_some() {
                return Err("duplicate input slot".into());
            }
        }
        host["input_file_read_us"] = json!(us(at.elapsed()));
        let input_bytes = inputs.values().map(Vec::len).sum::<usize>();
        let input_capacity_bytes = inputs.values().map(Vec::capacity).sum::<usize>();
        let mut limits = BufferLimits::default();
        if let Some(capacity) = case.get("output_capacity_bytes").and_then(Value::as_u64) {
            limits.output_bytes = usize::try_from(capacity)?;
        }
        let at = Instant::now();
        let prepared = HostCall::from_wire(spec, &control, inputs, limits);
        host["host_call_from_wire_us"] = json!(us(at.elapsed()));
        host["host_call_from_wire_scope"] = json!(
            "JSON decode/schema validation plus control/spec copies; input Vec payloads move, not clone"
        );
        let mut report = match prepared {
            Err(error) => {
                let mut r = json!({"outcome":"rejected_before_queue","sdk_kind":format!("{:?}",error.kind()),"code":error.code(),"message":error.message()});
                decision(case, &mut r, case["expected_request_rejection"] == true);
                r
            }
            Ok(_) if case["expected_request_rejection"] == true => {
                let mut r = json!({"outcome":"unexpected_request_acceptance"});
                decision(case, &mut r, false);
                r
            }
            Ok(prepared) => {
                let submit_at = Instant::now();
                match backend.submit_buffer(
                    module.clone(),
                    entry,
                    prepared,
                    Box::new(()),
                    Box::new(()),
                ) {
                    Err(error) => {
                        host["submit_us"] = json!(us(submit_at.elapsed()));
                        native_error(case, error)
                    }
                    Ok(task) => {
                        host["submit_us"] = json!(us(submit_at.elapsed()));
                        let result = wait(&task);
                        host["submit_to_receipt_us"] = json!(us(submit_at.elapsed()));
                        let r = match result {
                            Err(error) => native_error(case, error),
                            Ok(output) => {
                                let at = Instant::now();
                                let actual_control: Value =
                                    serde_json::from_slice(output.control())?;
                                host["result_control_json_decode_us"] = json!(us(at.elapsed()));
                                let expected = if case["expected"]["kind"] == "success" {
                                    &case["expected"]["control"]
                                } else {
                                    &case["expected"]
                                };
                                let mut matched = case.get("expected_error_wire").is_none()
                                    && case["expected_protocol_failure"] != true
                                    && actual_control == *expected;
                                let mut hashes = BTreeMap::new();
                                let mut expected_read = Duration::ZERO;
                                let mut hash_time = Duration::ZERO;
                                let mut comparison = Duration::ZERO;
                                let mut owned_copy = Duration::ZERO;
                                let mut output_len = 0usize;
                                let mut owned_copy_len = 0usize;
                                let mut owned_copy_calls = 0usize;
                                for (key, data) in &output.outputs().buffers {
                                    let at = Instant::now();
                                    let digest = hash(data);
                                    hash_time += at.elapsed();
                                    matched &= case["output_sha256"][key].as_str()
                                        == Some(digest.as_str());
                                    let at = Instant::now();
                                    let expected = fs::read(
                                        base.join(
                                            case["output_files"][key]
                                                .as_str()
                                                .ok_or("expected output file absent")?,
                                        ),
                                    )?;
                                    expected_read += at.elapsed();
                                    let at = Instant::now();
                                    matched &= *data == expected;
                                    comparison += at.elapsed();
                                    output_len += data.len();
                                    if plan["measure_owned_output_clone"] == true
                                        || case["measure_owned_output_clone"] == true
                                    {
                                        let at = Instant::now();
                                        let owned = std::hint::black_box(data.clone());
                                        owned_copy += at.elapsed();
                                        owned_copy_len += owned.len();
                                        owned_copy_calls += 1;
                                        // A separately labelled harness copy, not production output transfer.
                                        assert_eq!(owned.as_slice(), data.as_slice());
                                        drop(owned);
                                    }
                                    hashes.insert(key.clone(), digest);
                                }
                                host["expected_output_file_read_us"] = json!(us(expected_read));
                                host["output_sha256_us"] = json!(us(hash_time));
                                host["output_full_byte_compare_us"] = json!(us(comparison));
                                host["owned_output_clone_us"] = if owned_copy_calls > 0 {
                                    json!(us(owned_copy))
                                } else {
                                    Value::Null
                                };
                                host["owned_output_clone_bytes"] = json!(owned_copy_len);
                                host["owned_output_clone_calls"] = json!(owned_copy_calls);
                                if let Some(wanted) = case["expected_cache_hit"].as_bool() {
                                    matched &= output.timings.cache_hit == wanted;
                                }
                                let timing = &output.timings;
                                let mut r = json!({"outcome":"success","output_sha256":hashes,"control":actual_control,
                                    "fuel_consumed":timing.fuel_consumed,"execution_ms":timing.execution.as_secs_f64()*1000.0,
                                    "host_calls":output.stats.host_calls,"processed_bytes":output.stats.copied_bytes,
                                    "output_capacity_bytes":output.stats.output_capacity_bytes,"output_bytes":output_len,
                                    "guest_memory_bytes":output.stats.peak_memory_bytes,
                                    "native_timings":{"queue_us":us(timing.queue),"preparation_us":us(timing.preparation),
                                        "preparation_queue_us":us(timing.preparation_queue),"compilation_or_lookup_us":us(timing.compilation_or_lookup),
                                        "instantiation_us":us(timing.instantiation),"execution_us":us(timing.execution),
                                        "validation_us":null,"native_validation_field_us":us(timing.validation),"validation_partitioned":false,
                                        "cache_hit":timing.cache_hit,"fuel_consumed":timing.fuel_consumed}});
                                decision(case, &mut r, matched);
                                r
                            }
                        };
                        assert!(!task.is_running());
                        drop(task);
                        r
                    }
                }
            }
        };
        let stats = backend.buffer_transport_stats();
        assert_eq!(stats.input_bytes, 0);
        assert_eq!(stats.output_bytes, 0);
        report["name"] = case["name"].clone();
        report["sample_role"] = case["sample_role"].clone();
        report["function_id"] = json!(id);
        report["module_digest"] = json!(module.digest());
        report["raw_module_bytes"] = json!(raw_module_bytes);
        report["input_bytes"] = json!(input_bytes);
        report["input_capacity_bytes"] = json!(input_capacity_bytes);
        report["control_bytes"] = json!(control.len());
        report["host_measurements"] = host;
        report["case_total_us"] = json!(us(total.elapsed()));
        report["transport_after_drop"] =
            json!({"input_bytes":stats.input_bytes,"output_bytes":stats.output_bytes});
        Ok(report)
    }
    pub(super) fn run() -> Result<()> {
        let args = std::env::args().skip(1).collect::<Vec<_>>();
        if args
            .first()
            .is_some_and(|a| a == "--prepare-performance-ladder")
        {
            if args.len() != 3 {
                return Err("usage: native_buffer_vector_probe --prepare-performance-ladder MODULE.wasm NEW_DIRECTORY".into());
            }
            return prepare_ladder(Path::new(&args[1]), Path::new(&args[2]));
        }
        if args.len() != 2 {
            return Err("usage: native_buffer_vector_probe PLAN.json REPORT.json".into());
        }
        let plan_path = PathBuf::from(&args[0]);
        let report_path = PathBuf::from(&args[1]);
        let base = plan_path.parent().unwrap();
        let plan: Value = serde_json::from_slice(&fs::read(&plan_path)?)?;
        let backend = NativeBackend::new()?;
        let cases = plan["cases"].as_array().ok_or("cases required")?;
        if cases.is_empty() || cases.len() > 256 {
            return Err("probe requires 1..=256 cases".into());
        }
        let mut reports = Vec::new();
        for case in cases {
            reports.push(run_case(&backend, base, &plan, case)?);
        }
        let passed = reports.iter().filter(|r| r["passed"] == true).count();
        let failed = reports.iter().filter(|r| r["passed"] == false).count();
        let observed = reports
            .iter()
            .filter(|r| r["observation_only"] == true)
            .count();
        let report = json!({"schema_version":1,"passed":passed,"failed":failed,"observed":observed,"cases":reports,
            "source":plan.get("source"),"engine_version":ENGINE_VERSION,"host_debug_assertions":cfg!(debug_assertions),
            "limits":{"buffer_fuel":200000000,"guest_deadline_ms":2000,"guest_memory_bytes":33554432,"block_bytes":8388608},
            "measurement_notes":["No phase sum: preparation already includes its preparation queue and compilation/lookup.",
                "execution is a mixed guest ABI interval: guest JSON, algorithm, imported host copies and complete validation are not separately timed.",
                "Buffer NativeTimings.validation defaults to zero because validation occurs inside invoke; validation_us null means unpartitioned, not free.",
                "host_call_from_wire moves input Vec payloads and copies control/spec; its duration is not a large input-copy measurement.",
                "Optional owned_output_clone is extra harness allocation after validation, not a production copy; OS RSS includes it.",
                "submit_to_receipt includes a 1 ms polling observer; use backend phases for submillisecond work.",
                "guest_memory_bytes is linear-memory extent; transport/capacity counters are not process RSS.",
                "observation_only cases do not contribute to passed/failed; a limit rejection is not algorithm success."],
            "final_transport":{"input_bytes":backend.buffer_transport_stats().input_bytes,"output_bytes":backend.buffer_transport_stats().output_bytes}});
        fs::write(report_path, serde_json::to_vec_pretty(&report)?)?;
        println!(
            "{passed} checked cases passed; {failed} failed; {observed} observation-only cases"
        );
        if failed > 0 {
            return Err(
                "one or more strict buffer vectors failed; report retains all outcomes".into(),
            );
        }
        Ok(())
    }

    /// Offline independent flate2 reference exporter. It validates module metadata
    /// but never creates an Engine/Store or calls a WASM export.
    fn prepare_ladder(module_path: &Path, directory: &Path) -> Result<()> {
        use flate2::{Compression, GzBuilder};
        let raw = fs::read(module_path)?;
        let module = ValidatedModule::validate(raw.clone().into())?;
        if module.section().profile != "cell.buffer.v1" {
            return Err("ladder needs the buffer guest profile".into());
        }
        for id in ["gzip", "gunzip"] {
            if module.entry(id).is_none() {
                return Err(format!("module lacks {id}").into());
            }
        }
        fs::create_dir(directory)?;
        for child in ["inputs", "outputs", "code"] {
            fs::create_dir(directory.join(child))?;
        }
        fs::write(directory.join("code/buffer.wasm"), raw)?;
        let mut cases = Vec::new();
        let mut references = Vec::new();
        for size in [65536usize, 262144, 1048576, 2097152, 4194304, 8388608] {
            for pattern in ["repeated", "random"] {
                let mut input = vec![0x5a; size];
                if pattern == "random" {
                    let mut state = 0x93d571abu32;
                    for b in &mut input {
                        state ^= state << 13;
                        state ^= state >> 17;
                        state ^= state << 5;
                        *b = state as u8;
                    }
                }
                let at = Instant::now();
                let mut gzip = GzBuilder::new()
                    .mtime(0)
                    .operating_system(255)
                    .write(Vec::new(), Compression::new(6));
                gzip.write_all(&input)?;
                let compressed = gzip.finish()?;
                let reference_us = us(at.elapsed());
                let raw_path = format!("inputs/{pattern}-{size}.bin");
                let gz_path = format!("inputs/{pattern}-{size}.gz");
                fs::write(directory.join(&raw_path), &input)?;
                fs::write(directory.join(&gz_path), &compressed)?;
                references.push(json!({"pattern":pattern,"input_bytes":size,"gzip_bytes":compressed.len(),"input_sha256":hash(&input),"gzip_sha256":hash(&compressed),"reference_gzip_us":reference_us,"output_exceeds_frozen_8mib":compressed.len()>8388608}));
                for (function, source, source_len, output) in [
                    ("gzip", &raw_path, input.len(), &compressed),
                    ("gunzip", &gz_path, compressed.len(), &input),
                ] {
                    let name = format!("{function}-{pattern}-{size}");
                    let out = format!("outputs/{name}.bin");
                    fs::write(directory.join(&out), output)?;
                    let mut parameters = json!({"limit":{"kind":"integer","value":"8388608"}});
                    if function == "gzip" {
                        parameters["level"] = json!({"kind":"integer","value":"6"});
                    }
                    cases.push(json!({"name":name,"function_id":function,"expect_observation":true,
                        "request":{"wire_version":1,"inputs":{"input":{"kind":"bytes","slot":1,"length":source_len}},"parameters":parameters},
                        "inputs":[{"path":source,"slot":1}],"expected":{"wire_version":1,"outputs":{"output":{"kind":"bytes","slot":1,"length":output.len()}}},
                        "output_files":{"output":out},"output_sha256":{"output":hash(output)}}));
                }
            }
        }
        let source = json!({"module_source_path":module_path,"module_digest":module.digest(),"module_contract":module.section().library.identity(),
            "reference":"independent flate2 1.1.10 rust_backend GzBuilder mtime=0 OS=255 level=6; no guest executed", "random":"xorshift32 reset to 0x93d571ab for each size; low byte after shifts13/17/5",
            "reference_generator_build_debug_assertions":cfg!(debug_assertions),"producer_source_head":"not inferred from WASM; supply original build receipt separately"});
        let plan = json!({"schema_version":1,"profile":"cell.buffer.v1","module":"code/buffer.wasm","module_digest":module.digest(),"source":source,"measure_owned_output_clone":true,"cases":cases});
        fs::write(
            directory.join("ladder-observe.json"),
            serde_json::to_vec_pretty(&plan)?,
        )?;
        fs::write(
            directory.join("reference-generation.json"),
            serde_json::to_vec_pretty(
                &json!({"guest_executed":false,"source":source,"references":references}),
            )?,
        )?;
        // These remain observations until a real run has confirmed oracle bytes.
        for function in ["gzip", "gunzip"] {
            let name = format!("{function}-repeated-1048576");
            let case = plan["cases"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["name"] == name)
                .unwrap();
            let mut warm = plan.clone();
            let mut warmup = case.clone();
            warmup["name"] = json!(format!("{name}-warmup"));
            warmup["sample_role"] = json!("warmup");
            warmup["expected_cache_hit"] = json!(false);
            warm["cases"] = Value::Array(
                std::iter::once(warmup)
                    .chain((0..50).map(|index| {
                        let mut c = case.clone();
                        c["name"] = json!(format!("{name}-sample-{index:02}"));
                        c["expected_cache_hit"] = json!(true);
                        c["sample_role"] = json!("hot");
                        c
                    }))
                    .collect(),
            );
            fs::write(
                directory.join(format!("warm50-{function}-observe.json")),
                serde_json::to_vec_pretty(&warm)?,
            )?;
            let mut cold = plan.clone();
            cold["cases"] = json!([case]);
            fs::write(
                directory.join(format!("cold-{function}-observe.json")),
                serde_json::to_vec_pretty(&cold)?,
            )?;
        }
        println!(
            "Wrote independent references and observation-only plans; no guest executed and no success claimed."
        );
        Ok(())
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    probe::run()
}
#[cfg(target_arch = "wasm32")]
fn main() {}
