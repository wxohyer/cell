use cell_blueprint_function_wasm::{
    ValidatedModule,
    native::{
        ENGINE_VERSION, NativeBackend, NativeError, NativeErrorKind, NativeOutput, NativeTask,
        NativeTimings, NativeTypedOutput, NativeTypedTask,
    },
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeSet, VecDeque},
    error::Error,
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
type ProbeResult<T> = Result<T, Box<dyn Error>>;
const PLAN_BYTES: usize = 1024 * 1024;
const MODULE_BYTES: usize = 8 * 1024 * 1024;
const REQUEST_BYTES: usize = 1024 * 1024;
enum ProbeOutput {
    Scalar(NativeOutput),
    Typed(NativeTypedOutput),
}
impl ProbeOutput {
    fn wire(&self) -> &[u8] {
        match self {
            Self::Scalar(o) => &o.wire,
            Self::Typed(o) => o.wire(),
        }
    }
    fn timings(&self) -> &NativeTimings {
        match self {
            Self::Scalar(o) => &o.timings,
            Self::Typed(o) => o.timings(),
        }
    }
}
enum ProbeTask {
    Scalar(NativeTask),
    Typed(NativeTypedTask),
}
impl ProbeTask {
    fn try_recv(&self) -> Option<Result<ProbeOutput, NativeError>> {
        match self {
            Self::Scalar(t) => t.try_recv().map(|r| r.map(ProbeOutput::Scalar)),
            Self::Typed(t) => t.try_recv().map(|r| r.map(ProbeOutput::Typed)),
        }
    }
    fn cancel(&self) {
        match self {
            Self::Scalar(t) => t.cancel(),
            Self::Typed(t) => t.cancel(),
        }
    }
    fn is_running(&self) -> bool {
        match self {
            Self::Scalar(t) => t.is_running(),
            Self::Typed(t) => t.is_running(),
        }
    }
}
#[derive(Deserialize)]
struct Plan {
    schema_version: u32,
    profile: Option<String>,
    module: Option<String>,
    module_digest: Option<String>,
    source: Option<Value>,
    cases: Vec<Case>,
    #[serde(default)]
    fault_cases: Vec<Case>,
    performance: Option<Performance>,
}
#[derive(Deserialize)]
struct Performance {
    case: String,
    #[serde(default = "fifty")]
    iterations: usize,
}
fn fifty() -> usize {
    50
}
#[derive(Deserialize)]
struct Case {
    name: String,
    module: Option<String>,
    module_digest: Option<String>,
    function_id: Option<String>,
    entry_key: Option<u32>,
    request: Option<Value>,
    request_text: Option<String>,
    expected: Option<Value>,
    expected_error: Option<Value>,
    expected_error_wire: Option<Value>,
    expected_native_kind: Option<String>,
    expect_host_kind: Option<String>,
    tolerance: Option<f64>,
    cancel_after_ms: Option<f64>,
    direct_error_code: Option<String>,
    direct_error_kind: Option<String>,
}
struct RawCache {
    root: PathBuf,
    items: VecDeque<(String, String, Arc<ValidatedModule>)>,
    bytes: usize,
}
impl RawCache {
    fn get(&mut self, path: &str, digest: &str) -> ProbeResult<Arc<ValidatedModule>> {
        validate_relative(path)?;
        if !path.ends_with(".wasm") {
            return Err("module path must end in .wasm".into());
        }
        if digest.len() != 71
            || !digest.starts_with("sha256:")
            || !digest[7..]
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err("case requires an exact lowercase SHA-256 digest".into());
        }
        if let Some(index) = self
            .items
            .iter()
            .position(|item| item.0 == path && item.1 == digest)
        {
            let hit = self.items.remove(index).unwrap();
            let result = hit.2.clone();
            self.items.push_back(hit);
            return Ok(result);
        }
        let file = confined_file(&self.root, path)?;
        let bytes = read_bounded(&file, MODULE_BYTES)?;
        // Verify bytes even for an intentionally invalid module: otherwise any
        // unrelated invalid file could falsely satisfy a static rejection vector.
        if format!("sha256:{:x}", Sha256::digest(&bytes)) != digest {
            return Err(format!("module digest differs from plan: {path}").into());
        }
        let verified = Arc::new(ValidatedModule::validate(bytes.into())?);
        while self.items.len() >= 8 || self.bytes + verified.bytes().len() > 32 * 1024 * 1024 {
            let Some(old) = self.items.pop_front() else {
                break;
            };
            self.bytes -= old.2.bytes().len();
        }
        self.bytes += verified.bytes().len();
        self.items
            .push_back((path.into(), digest.into(), verified.clone()));
        Ok(verified)
    }
}
fn validate_relative(path: &str) -> ProbeResult<()> {
    if path.is_empty()
        || path.len() > 240
        || path.contains('\\')
        || path.contains(':')
        || path.split('/').any(|part| {
            part.is_empty()
                || part == "."
                || part == ".."
                || !part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
    {
        return Err(
            "probe module paths must be bounded relative ASCII paths without dot traversal".into(),
        );
    }
    if Path::new(path)
        .components()
        .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err("module must remain within the plan directory".into());
    }
    Ok(())
}
fn confined_file(root: &Path, path: &str) -> ProbeResult<PathBuf> {
    validate_relative(path)?;
    let mut current = root.to_owned();
    for segment in path.split('/') {
        current.push(segment);
        if fs::symlink_metadata(&current)?.file_type().is_symlink() {
            return Err("symlinks are not accepted in probe module paths".into());
        }
    }
    let canonical = current.canonicalize()?;
    if !canonical.starts_with(root) || !fs::metadata(&canonical)?.is_file() {
        return Err("probe module is not a regular file under the plan directory".into());
    }
    Ok(canonical)
}
fn read_bounded(path: &Path, limit: usize) -> ProbeResult<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(format!("{} exceeds {limit} bytes", path.display()).into());
    }
    Ok(bytes)
}
fn validate_case(case: &Case) -> ProbeResult<()> {
    if case.name.is_empty() || case.name.len() > 256 {
        return Err("case name must contain 1..=256 bytes".into());
    }
    if case
        .tolerance
        .is_some_and(|value| !value.is_finite() || value < 0.)
    {
        return Err("invalid numeric comparison tolerance".into());
    }
    if case
        .cancel_after_ms
        .is_some_and(|value| !value.is_finite() || !(0.0..=2000.0).contains(&value))
    {
        return Err("cancellation timing must be 0..=2000 ms".into());
    }
    if case.request.is_none() && case.request_text.is_none() {
        return Err("case requires request or request_text".into());
    }
    let success = case.expected.is_some();
    let business = case.expected_error.is_some() || case.expected_error_wire.is_some();
    let host = case.expected_native_kind.is_some() || case.expect_host_kind.is_some();
    if (success as usize) + (business as usize) + (host as usize) != 1 {
        return Err(
            "case needs exactly one explicit success, business-error, or host-error expectation"
                .into(),
        );
    }
    Ok(())
}
fn equivalent(actual: &Value, expected: &Value, tolerance: f64) -> bool {
    match (actual, expected) {
        (Value::Number(a), Value::Number(b)) => {
            a == b
                || ((a.is_f64() || b.is_f64() || tolerance > 0.)
                    && a.as_f64().zip(b.as_f64()).is_some_and(|(a, b)| {
                        a.is_finite()
                            && b.is_finite()
                            && (a == b || (a - b).abs() <= tolerance * a.abs().max(b.abs()).max(1.))
                    }))
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| equivalent(a, b, tolerance))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter().all(|(key, value)| {
                    b.get(key)
                        .is_some_and(|expected| equivalent(value, expected, tolerance))
                })
        }
        _ => actual == expected,
    }
}
fn normalize_kind(kind: &str) -> String {
    kind.chars()
        .filter(|character| *character != '_' && *character != '-')
        .flat_map(char::to_lowercase)
        .collect()
}
fn expected_host(case: &Case, kind: &str) -> bool {
    if let Some(expected) = &case.expected_native_kind {
        return normalize_kind(expected) == normalize_kind(kind);
    }
    let translated = match case.expect_host_kind.as_deref() {
        Some("protocol") => return matches!(normalize_kind(kind).as_str(), "abi" | "wire"),
        Some("input" | "output") => "Wire",
        Some("budget") => "Budget",
        Some("timeout") => "Deadline",
        Some("prepare_timeout") => "PreparationDeadline",
        Some("cancelled") => "Cancelled",
        Some("queue_full") => "QueueFull",
        Some("unavailable") => "Closed",
        Some("trap") => "Trap",
        Some("validation") => "Validation",
        _ => return false,
    };
    normalize_kind(translated) == normalize_kind(kind)
}
fn business_wire(error: &NativeError) -> Option<Value> {
    if error.kind != NativeErrorKind::Business {
        return None;
    }
    let node = error.node_error.as_ref()?;
    let mut result =
        json!({"wire_version":1,"error":{"code":node.code(),"message":node.message()}});
    if let Some(field) = node.field() {
        result["error"]["field"] = field.into();
    }
    Some(result)
}
fn check_business(case: &Case, wire: &Value) -> bool {
    if let Some(expected) = &case.expected_error_wire {
        return equivalent(wire, expected, 0.);
    }
    match &case.expected_error {
        Some(Value::String(code)) => wire["error"]["code"].as_str() == Some(code.as_str()),
        Some(Value::Object(error)) => error
            .iter()
            .all(|(key, value)| wire["error"].get(key) == Some(value)),
        _ => false,
    }
}
fn timing(output: &ProbeOutput, total: Duration) -> Value {
    let timings = output.timings();
    json!({
        "queue_us":timings.queue.as_micros(),"preparation_us":timings.preparation.as_micros(),"preparation_queue_us":timings.preparation_queue.as_micros(),
        "compile_or_lookup_us":timings.compilation_or_lookup.as_micros(),"instantiate_us":timings.instantiation.as_micros(),"abi_us":timings.execution.as_micros(),
        "validate_us":timings.validation.as_micros(),"cache_hit":timings.cache_hit,"fuel_consumed":timings.fuel_consumed,"total_us":total.as_micros(),
    })
}
fn run_case(backend: &NativeBackend, cache: &mut RawCache, plan: &Plan, case: &Case) -> Value {
    let start = Instant::now();
    let path = case.module.as_ref().or(plan.module.as_ref());
    let digest = case.module_digest.as_ref().or(plan.module_digest.as_ref());
    let mut record = json!({"name":case.name,"function_id":case.function_id,"module":path,"module_digest":digest,"pass":false,"direct_error_code":case.direct_error_code,"direct_error_kind":case.direct_error_kind});
    let run = (|| -> ProbeResult<Result<ProbeOutput, NativeError>> {
        validate_case(case)?;
        let module = cache.get(
            path.ok_or("missing module path")?,
            digest.ok_or("missing module digest")?,
        )?;
        if plan
            .profile
            .as_ref()
            .is_some_and(|profile| profile != &module.section().profile)
        {
            return Err("probe profile differs from actual sealed module".into());
        }
        let entry = if let Some(function) = &case.function_id {
            let entry = module
                .entry(function)
                .ok_or("function is absent from frozen module")?
                .entry_key;
            if case.entry_key.is_some_and(|provided| provided != entry) {
                return Err("entry key disagrees with frozen function identity".into());
            }
            entry
        } else {
            case.entry_key
                .ok_or("function_id or entry_key is required")?
        };
        let request = if let Some(text) = &case.request_text {
            text.as_bytes().to_vec()
        } else {
            serde_json::to_vec(case.request.as_ref().unwrap())?
        };
        if request.len() > REQUEST_BYTES {
            return Err("request exceeds 1 MiB probe ceiling".into());
        }
        let submission = if module.section().profile == "cell.typed.v1" {
            backend
                .submit_typed(module, entry, request)
                .map(ProbeTask::Typed)
        } else {
            backend
                .submit(module, entry, request)
                .map(ProbeTask::Scalar)
        };
        let task = match submission {
            Ok(task) => task,
            Err(error) => return Ok(Err(error)),
        };
        let mut running_at = None;
        let mut cancel_at = None;
        loop {
            if let Some(result) = task.try_recv() {
                if let Some(cancel) = cancel_at {
                    record["cancel_latency_us"] =
                        json!(Instant::now().duration_since(cancel).as_micros());
                }
                return Ok(result);
            }
            if task.is_running() && running_at.is_none() {
                running_at = Some(Instant::now());
            }
            if let (Some(ms), Some(running)) = (case.cancel_after_ms, running_at) {
                if cancel_at.is_none() && running.elapsed() >= Duration::from_secs_f64(ms / 1000.) {
                    cancel_at = Some(Instant::now());
                    task.cancel();
                }
            }
            if start.elapsed() > Duration::from_secs(15) {
                task.cancel();
                return Err("native probe timed out waiting for a terminal result".into());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    })();
    match run {
        Ok(Ok(output)) => match serde_json::from_slice::<Value>(output.wire()) {
            Ok(reply) => {
                record["pass"] = json!(case.expected.as_ref().is_some_and(|expected| equivalent(
                    &reply,
                    expected,
                    case.tolerance.unwrap_or(0.)
                )));
                record["reply"] = reply;
                record["timings"] = timing(&output, start.elapsed());
            }
            Err(error) => record["error"] = json!({"kind":"Probe","message":error.to_string()}),
        },
        Ok(Err(error)) => {
            let kind = format!("{:?}", error.kind);
            if let Some(wire) = business_wire(&error) {
                record["pass"] = json!(check_business(case, &wire));
                record["reply"] = wire;
            } else {
                record["pass"] = json!(expected_host(case, &kind));
            }
            record["error"] =
                json!({"kind":kind,"message":error.message,"node_error":error.node_error});
        }
        Err(error) => {
            // A missing file, wrong approved digest or probe timeout must never
            // masquerade as the expected rejection of an actual malformed module.
            let static_rejection = error
                .downcast_ref::<cell_blueprint_function_wasm::ModuleError>()
                .is_some();
            record["error"] = json!({"kind":if static_rejection { "Validation" } else { "ProbePlan" },"message":error.to_string()});
            record["pass"] = json!(static_rejection && expected_host(case, "Validation"));
        }
    }
    record["elapsed_us"] = json!(start.elapsed().as_micros());
    record
}

pub fn run() -> ProbeResult<bool> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.len() != 1 {
        return Err("usage: native_vector_probe /path/to/probe-vectors.json".into());
    }
    let path = Path::new(&args[0]);
    if fs::symlink_metadata(path)?.file_type().is_symlink() || !fs::metadata(path)?.is_file() {
        return Err("plan must be a regular file, not a symlink".into());
    }
    let root = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()?;
    let plan: Plan = serde_json::from_slice(&read_bounded(path, PLAN_BYTES)?)?;
    let count = plan.cases.len() + plan.fault_cases.len();
    if plan.schema_version != 1 || !(1..=256).contains(&count) {
        return Err("expected schema 1 and 1..=256 total vector cases".into());
    }
    let mut names = BTreeSet::new();
    for case in plan.cases.iter().chain(&plan.fault_cases) {
        validate_case(case)?;
        if !names.insert(&case.name) {
            return Err("duplicate vector case name".into());
        }
    }
    let backend = NativeBackend::new()?;
    let mut cache = RawCache {
        root,
        items: VecDeque::new(),
        bytes: 0,
    };
    let cases = plan
        .cases
        .iter()
        .chain(&plan.fault_cases)
        .map(|case| run_case(&backend, &mut cache, &plan, case))
        .collect::<Vec<_>>();
    let mut report = json!({"schema_version":1,"profile":plan.profile.as_deref().unwrap_or("cell.scalar.v1"),"configuration":if plan.profile.as_deref()==Some("cell.typed.v1"){"typed-task-1"}else{"scalar-probe-1"},"source":plan.source,"engine":"wasmtime","engine_version":ENGINE_VERSION,"limits":{"fuel":10_000_000,"wall_ms":2000,"preparation_ms":10000,"epoch_ms":10,"active":2,"queued":16,"cache_entries":8,"cache_raw_bytes":32*1024*1024},"cases":cases});
    if let Some(performance) = &plan.performance {
        if !(1..=100).contains(&performance.iterations) {
            return Err("performance iterations must be 1..=100".into());
        }
        let case = plan
            .cases
            .iter()
            .find(|case| case.name == performance.case && case.expected.is_some())
            .ok_or("performance must name a successful case with direct expected result")?;
        // Faults can evict the main module: an explicitly checked warmup prepares it
        // again before collecting the requested hot samples.
        let warmup = run_case(&backend, &mut cache, &plan, case);
        let sample_count = if warmup["pass"] == true {
            performance.iterations
        } else {
            0
        };
        let samples = (0..sample_count)
            .map(|index| {
                let mut sample = run_case(&backend, &mut cache, &plan, case);
                sample["index"] = index.into();
                sample
            })
            .collect::<Vec<_>>();
        let pass = warmup["pass"] == true
            && samples
                .iter()
                .all(|sample| sample["pass"] == true && sample["timings"]["cache_hit"] == true);
        let mut times = samples
            .iter()
            .filter_map(|sample| sample["elapsed_us"].as_u64())
            .collect::<Vec<_>>();
        times.sort_unstable();
        report["performance"] = json!({"name":format!("warm-{}",case.name),"iterations":performance.iterations,"pass":pass,"warmup":warmup,"samples":samples,"median_us":times.get(times.len()/2),"p95_us":times.get((times.len()*95).div_ceil(100).saturating_sub(1)),"min_us":times.first(),"max_us":times.last()});
    }
    let pass = report["cases"]
        .as_array()
        .unwrap()
        .iter()
        .all(|case| case["pass"] == true)
        && report
            .get("performance")
            .is_none_or(|performance| performance["pass"] == true);
    report["pass"] = pass.into();
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(pass)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn confined_names_and_strict_expected_values() {
        for path in [
            "../module.wasm",
            "/module.wasm",
            "a//b.wasm",
            "./x.wasm",
            "a/../b.wasm",
            "a\\b.wasm",
            "https:x.wasm",
        ] {
            assert!(validate_relative(path).is_err(), "{path}");
        }
        assert!(validate_relative("faults/invokeloop.wasm").is_ok());
        assert!(!equivalent(
            &json!({"outputs":{"n":"9007199254740993"}}),
            &json!({"outputs":{"n":"9007199254740992"}}),
            0.
        ));
        assert!(!equivalent(
            &json!({"result":1,"extra":0}),
            &json!({"result":1}),
            0.
        ));
    }
}
