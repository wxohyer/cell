//! E1 observational baseline. Never reuses a Store/Instance or opens a pool.
#[cfg(all(unix, not(target_arch = "wasm32")))]
mod probe {
    use cell_blueprint_function::buffer::{BufferLimits, HostCall};
    use cell_blueprint_function_wasm::{
        ValidatedModule,
        native::{NativeBackend, NativeTimings},
        process::{Admission, HelperPlan, Supervisor},
        real_profiles::{CheckedOutcome, ProcessBackend},
    };
    use serde::Deserialize;
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::{
        collections::BTreeMap,
        fs::{self, OpenOptions},
        io::{Read, Write},
        path::{Path, PathBuf},
        sync::Arc,
        thread,
        time::{Duration, Instant},
    };
    type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Asset {
        slot: u32,
        path: String,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Plan {
        schema_version: u32,
        package: String,
        module: String,
        module_digest: String,
        package_digest: String,
        function_id: String,
        request_wire: String,
        expected_wire: String,
        inputs: Vec<Asset>,
        expected_outputs: Vec<Asset>,
        work_units: u64,
        work_unit: String,
        warmup: usize,
        samples: usize,
        budget_ms: u64,
        reference_provenance: String,
    }
    fn read(path: &Path, limit: usize) -> Result<Vec<u8>> {
        let file = fs::File::open(path)?;
        let mut bytes = Vec::new();
        file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
        if bytes.len() > limit {
            return Err("asset exceeds baseline budget".into());
        }
        Ok(bytes)
    }
    fn assets(base: &Path, list: &[Asset]) -> Result<BTreeMap<u32, Vec<u8>>> {
        if list.len() > 256 {
            return Err("too many assets".into());
        }
        let mut result = BTreeMap::new();
        let mut total = 0;
        for asset in list {
            let bytes = read(&base.join(&asset.path), 8 * 1024 * 1024)?;
            total += bytes.len();
            if asset.slot == 0
                || total > 16 * 1024 * 1024
                || result.insert(asset.slot, bytes).is_some()
            {
                return Err("invalid/duplicate slot or asset total budget exceeded".into());
            }
        }
        Ok(result)
    }
    fn digest(bytes: &[u8]) -> String {
        format!("sha256:{:x}", Sha256::digest(bytes))
    }
    fn ms(d: Duration) -> f64 {
        d.as_secs_f64() * 1000.0
    }
    fn timings(t: &NativeTimings) -> Value {
        json!({"queue_ms":ms(t.queue),"preparation_ms":ms(t.preparation),
            "preparation_queue_ms":ms(t.preparation_queue),"compile_or_lookup_ms":ms(t.compilation_or_lookup),
            "instantiate_ms":ms(t.instantiation),"abi_ms":ms(t.execution),"validation_ms":ms(t.validation),
            "cache_hit":t.cache_hit,"fuel_consumed":t.fuel_consumed})
    }
    fn wait<T, E: std::fmt::Debug>(
        mut poll: impl FnMut() -> Option<std::result::Result<T, E>>,
        cancel: impl Fn(),
    ) -> Result<T> {
        let at = Instant::now();
        loop {
            if let Some(result) = poll() {
                return result.map_err(|e| format!("{e:?}").into());
            }
            if at.elapsed() > Duration::from_secs(18) {
                cancel();
                return Err("18s harness deadline; cancellation requested; external supervisor must bound process exit".into());
            }
            thread::sleep(Duration::from_micros(200));
        }
    }
    fn check(
        wire: &[u8],
        outputs: BTreeMap<u32, &[u8]>,
        expected_wire: &[u8],
        expected: &BTreeMap<u32, Vec<u8>>,
    ) -> Value {
        let at = Instant::now();
        let passed = wire == expected_wire
            && outputs.len() == expected.len()
            && outputs.iter().all(|(slot, bytes)| {
                expected
                    .get(slot)
                    .is_some_and(|want| bytes == &want.as_slice())
            });
        let compare_ms = ms(at.elapsed());
        json!({"passed":passed,"wire_sha256":digest(wire),"output_bytes":outputs.values().map(|b| b.len()).sum::<usize>(),
            "output_sha256":outputs.iter().map(|(s,b)| (s.to_string(),digest(b))).collect::<BTreeMap<_,_>>(),
            "full_byte_compare_ms":compare_ms})
    }
    #[allow(clippy::too_many_arguments)]
    fn native(
        backend: &NativeBackend,
        module: Arc<ValidatedModule>,
        entry: u32,
        request: &[u8],
        inputs: &BTreeMap<u32, Vec<u8>>,
        expected_wire: &[u8],
        expected: &BTreeMap<u32, Vec<u8>>,
    ) -> Result<Value> {
        let at = Instant::now();
        let profile = module.section().profile.as_str();
        let (mut result, t, receipt_ms, memory, copied) = match profile {
            "cell.scalar.v1" => {
                let task = backend.submit(module, entry, request.to_vec())?;
                let output = wait(|| task.try_recv(), || task.cancel())?;
                let receipt = ms(at.elapsed());
                (
                    check(&output.wire, BTreeMap::new(), expected_wire, expected),
                    timings(&output.timings),
                    receipt,
                    None,
                    None,
                )
            }
            "cell.typed.v1" => {
                let task = backend.submit_typed(module, entry, request.to_vec())?;
                let output = wait(|| task.try_recv(), || task.cancel())?;
                let receipt = ms(at.elapsed());
                (
                    check(output.wire(), BTreeMap::new(), expected_wire, expected),
                    timings(output.timings()),
                    receipt,
                    None,
                    None,
                )
            }
            "cell.buffer.v1" => {
                let binding = module
                    .section()
                    .entries
                    .iter()
                    .find(|e| e.entry_key == entry)
                    .ok_or("entry missing")?;
                let spec = module
                    .section()
                    .library
                    .functions
                    .iter()
                    .find(|f| f.id == binding.function_id)
                    .ok_or("spec missing")?;
                let host =
                    HostCall::from_wire(spec, request, inputs.clone(), BufferLimits::default())?;
                let task = backend.submit_buffer(
                    module.clone(),
                    entry,
                    host,
                    Box::new(()),
                    Box::new(()),
                )?;
                let output = wait(|| task.try_recv(), || task.cancel())?;
                let receipt = ms(at.elapsed());
                let control: Value = serde_json::from_slice(output.control())?;
                let mut buffers = BTreeMap::new();
                for (key, bytes) in &output.outputs().buffers {
                    let slot = u32::try_from(
                        control["outputs"][key]["slot"]
                            .as_u64()
                            .ok_or("output slot missing")?,
                    )?;
                    if buffers.insert(slot, bytes.as_slice()).is_some() {
                        return Err("duplicate output slot".into());
                    }
                }
                (
                    check(output.control(), buffers, expected_wire, expected),
                    timings(&output.timings),
                    receipt,
                    Some(output.stats.peak_memory_bytes),
                    Some(output.stats.copied_bytes),
                )
            }
            _ => return Err("unknown profile".into()),
        };
        result["timings"] = t;
        result["submit_to_receipt_ms"] = json!(receipt_ms);
        result["guest_memory_bytes"] = json!(memory);
        result["host_import_cumulative_processed_bytes"] = json!(copied);
        result["rss_bytes"] = Value::Null;
        Ok(result)
    }
    #[allow(clippy::too_many_arguments)]
    fn process(
        backend: &ProcessBackend,
        module: Arc<ValidatedModule>,
        entry: u32,
        package: [u8; 32],
        request: &[u8],
        inputs: &BTreeMap<u32, Vec<u8>>,
        expected_wire: &[u8],
        expected: &BTreeMap<u32, Vec<u8>>,
    ) -> Result<Value> {
        let at = Instant::now();
        // Synthetic probe identities/empty guards hold no app authority or real Runtime credit.
        let call = backend
            .submit(
                Admission::begin(),
                [7; 16],
                module,
                entry,
                package,
                [0; 48],
                request.to_vec(),
                inputs.clone(),
                Box::new(()),
                Box::new(()),
            )
            .map_err(|e| format!("{e:?}"))?;
        let mut observations = Vec::new();
        let mut last = None;
        let output = wait(
            || {
                let phase = call.phase();
                if last != Some(phase) {
                    observations
                        .push(json!({"phase":format!("{phase:?}"),"observed_ms":ms(at.elapsed())}));
                    last = Some(phase);
                }
                call.try_recv()
            },
            || call.cancel(),
        )?;
        let receipt_ms = ms(at.elapsed());
        if matches!(output.outcome(), CheckedOutcome::Business(_)) {
            return Err("business outcome is not a successful cost-baseline sample".into());
        }
        let wire = if matches!(output.outcome(), CheckedOutcome::Typed(_)) {
            output
                .payloads()
                .get(&1)
                .ok_or("typed slot missing")?
                .as_slice()
        } else {
            output.control()
        };
        let buffers = if matches!(output.outcome(), CheckedOutcome::Buffer(_)) {
            output
                .payloads()
                .iter()
                .map(|(s, b)| (*s, b.as_slice()))
                .collect()
        } else {
            BTreeMap::new()
        };
        let mut result = check(wire, buffers, expected_wire, expected);
        let executed = observations
            .iter()
            .find(|p| p["phase"] == "Executing")
            .and_then(|p| p["observed_ms"].as_f64());
        result["pid"] = json!(output.pid());
        result["submit_to_actual_reap_receipt_ms"] = json!(receipt_ms);
        result["submit_to_observed_executing_ms"] = json!(executed);
        result["observed_executing_to_reap_receipt_ms"] = json!(executed.map(|v| receipt_ms - v));
        result["phase_observations"] = json!(observations);
        result["internal_compile_ms"] = Value::Null;
        result["internal_instantiate_ms"] = Value::Null;
        result["internal_abi_ms"] = Value::Null;
        result["isolated_ipc_or_reap_ms"] = Value::Null;
        result["rss_bytes"] = Value::Null;
        Ok(result)
    }
    fn summary(rows: &[Value], key: &str) -> Value {
        let mut values: Vec<f64> = rows
            .iter()
            .filter(|r| r["warmup"] == false && r["passed"] == true)
            .filter_map(|r| r.pointer(key).and_then(Value::as_f64))
            .collect();
        values.sort_by(f64::total_cmp);
        if values.is_empty() {
            return Value::Null;
        }
        let rank = |p: f64| values[((values.len() as f64 * p).ceil() as usize).saturating_sub(1)];
        json!({"count":values.len(),"p50":rank(0.50),"p95":rank(0.95),"min":values[0],"max":values[values.len()-1],"unit":"ms","method":"nearest-rank; successful non-warmup samples only; failures retained separately"})
    }
    pub fn run() -> Result<()> {
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        if args.len() != 3 {
            return Err(
                "usage: native_instance_baseline PLAN.json ABSOLUTE_HELPER NEW_REPORT.json".into(),
            );
        }
        let plan_path = PathBuf::from(&args[0]);
        let base = plan_path.parent().unwrap_or(Path::new("."));
        let plan: Plan = serde_json::from_slice(&read(&plan_path, 65536)?)?;
        if plan.schema_version != 1
            || !(1..=100).contains(&plan.samples)
            || plan.warmup > 10
            || !(1000..=600000).contains(&plan.budget_ms)
            || plan.work_units == 0
            || plan.reference_provenance.is_empty()
        {
            return Err("invalid bounded baseline plan".into());
        }
        let start = Instant::now();
        let package_bytes = read(&base.join(&plan.package), 16 * 1024 * 1024 + 256 * 1024)?;
        let release = cell_blueprint_function_wasm::package::read_zip(&package_bytes)?;
        if release.digest() != plan.package_digest {
            return Err("validated package digest mismatch".into());
        }
        let module = Arc::new(ValidatedModule::validate(
            read(&base.join(&plan.module), 8 * 1024 * 1024)?.into(),
        )?);
        if module.digest() != plan.module_digest {
            return Err("module digest mismatch".into());
        }
        if !release
            .modules()
            .values()
            .any(|m| m.digest() == module.digest() && m.bytes() == module.bytes())
        {
            return Err("module absent from exact validated release".into());
        }
        let static_ms = ms(start.elapsed());
        let entry = module
            .entry(&plan.function_id)
            .ok_or("function missing")?
            .entry_key;
        let request = read(&base.join(&plan.request_wire), 1024 * 1024)?;
        let expected_wire = read(&base.join(&plan.expected_wire), 1024 * 1024)?;
        let inputs = assets(base, &plan.inputs)?;
        let expected = assets(base, &plan.expected_outputs)?;
        if module.section().profile != "cell.buffer.v1"
            && (!inputs.is_empty() || !expected.is_empty())
        {
            return Err("payload assets require buffer profile".into());
        }
        let package_hex = plan
            .package_digest
            .strip_prefix("sha256:")
            .ok_or("package sha256 prefix required")?;
        if package_hex.len() != 64 || !package_hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("package digest encoding".into());
        }
        let mut package = [0u8; 32];
        for (i, b) in package.iter_mut().enumerate() {
            *b = u8::from_str_radix(&package_hex[2 * i..2 * i + 2], 16)?;
        }
        let helper = fs::canonicalize(&args[1])?;
        let mut hash = Sha256::new();
        let mut file = fs::File::open(&helper)?;
        let mut chunk = [0u8; 32768];
        loop {
            let n = file.read(&mut chunk)?;
            if n == 0 {
                break;
            }
            hash.update(&chunk[..n]);
        }
        let helper_hash: [u8; 32] = hash.finalize().into();
        let child = ProcessBackend::new(Supervisor::new(
            HelperPlan::new(helper.clone(), helper_hash, vec![]).map_err(|e| format!("{e:?}"))?,
        ));
        let native = NativeBackend::new()?;
        let prepare_at = Instant::now();
        let preparation = native.prepare(module.clone())?;
        let prep = wait(|| preparation.try_recv(), || preparation.cancel())?;
        let prepare_total_ms = ms(prepare_at.elapsed());
        let mut rows = Vec::new();
        let mut failed = false;
        for index in 0..plan.warmup + plan.samples {
            // Alternate within each pair; every invocation is fresh, only Native compiled Module is hot.
            for backend in if index % 2 == 0 {
                ["native", "child"]
            } else {
                ["child", "native"]
            } {
                if ms(start.elapsed()) >= plan.budget_ms as f64 {
                    failed = true;
                    rows.push(json!({"backend":backend,"index":index,"warmup":index<plan.warmup,"passed":false,"error":"total admission budget exhausted"}));
                    break;
                }
                let result = if backend == "native" {
                    self::native(
                        &native,
                        module.clone(),
                        entry,
                        &request,
                        &inputs,
                        &expected_wire,
                        &expected,
                    )
                } else {
                    process(
                        &child,
                        module.clone(),
                        entry,
                        package,
                        &request,
                        &inputs,
                        &expected_wire,
                        &expected,
                    )
                };
                let mut row =
                    result.unwrap_or_else(|e| json!({"passed":false,"error":e.to_string()}));
                row["backend"] = json!(backend);
                row["index"] = json!(index);
                row["warmup"] = json!(index < plan.warmup);
                failed |= row["passed"] != true;
                rows.push(row);
            }
            if failed {
                break;
            }
        }
        let native_rows: Vec<_> = rows
            .iter()
            .filter(|r| r["backend"] == "native")
            .cloned()
            .collect();
        let child_rows: Vec<_> = rows
            .iter()
            .filter(|r| r["backend"] == "child")
            .cloned()
            .collect();
        let native_summary: BTreeMap<_, _> = [
            "/submit_to_receipt_ms",
            "/timings/queue_ms",
            "/timings/preparation_ms",
            "/timings/compile_or_lookup_ms",
            "/timings/instantiate_ms",
            "/timings/abi_ms",
            "/timings/validation_ms",
        ]
        .into_iter()
        .map(|k| (k, summary(&native_rows, k)))
        .collect();
        let child_summary: BTreeMap<_, _> = [
            "/submit_to_actual_reap_receipt_ms",
            "/submit_to_observed_executing_ms",
            "/observed_executing_to_reap_receipt_ms",
        ]
        .into_iter()
        .map(|k| (k, summary(&child_rows, k)))
        .collect();
        let report = json!({"schema_version":1,"stage":"M6E1-candidate-not-qualified","passed":!failed,
            "module_digest":module.digest(),"profile":module.section().profile,"package_digest":plan.package_digest,"function_id":plan.function_id,
            "package_archive_sha256":digest(&package_bytes),"package_identity":"ValidatedPackage read_zip + exact module bytes membership",
            "input_sha256":inputs.iter().map(|(s,b)|(s.to_string(),digest(b))).collect::<BTreeMap<_,_>>(),
            "input_bytes":inputs.values().map(Vec::len).sum::<usize>(),"harness_submit_copy_bytes_per_call":request.len()+inputs.values().map(Vec::len).sum::<usize>(),
            "request_sha256":digest(&request),"expected_wire_sha256":digest(&expected_wire),"reference_provenance":plan.reference_provenance,
            "helper":helper,"helper_sha256":format!("sha256:{}",helper_hash.iter().map(|b|format!("{b:02x}")).collect::<String>()),
            "work_units":plan.work_units,"work_unit":plan.work_unit,"poll_interval_us":200,"package_module_read_validation_ms":static_ms,
            "native_prepare":{"total_ms":prepare_total_ms,"backend_elapsed_ms":ms(prep.elapsed),"compile_or_lookup_ms":ms(prep.compilation_or_lookup),"cache_hit":prep.cache_hit},
            "summary":{"native":native_summary,"child":child_summary},
            "rows":rows,"elapsed_ms":ms(start.elapsed()),"memory_hard_cap":null,
            "copy_scope":"request.to_vec and input clone per submit are harness-owned copies included in receipt time; Native buffer import processed bytes are cumulative traffic, not RSS; child IPC copy totals unavailable",
            "native_transport_after":{"input_bytes":native.buffer_transport_stats().input_bytes,"output_bytes":native.buffer_transport_stats().output_bytes}});
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&args[2])?;
        serde_json::to_writer_pretty(&mut output, &report)?;
        output.write_all(b"\n")?;
        if failed {
            return Err("baseline failed; inspect retained report".into());
        }
        Ok(())
    }
}
fn main() {
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    if let Err(error) = probe::run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
    #[cfg(not(all(unix, not(target_arch = "wasm32"))))]
    {
        eprintln!("native_instance_baseline requires a Unix Native target");
        std::process::exit(2);
    }
}
