//! Native SDK microbenchmark; build separately from the timed executable run.
//! Requires --output /absolute/new-report.json; never writes a default report.
#[cfg(all(feature = "macros", not(target_arch = "wasm32")))]
mod benchmark {
    use cell_blueprint_function::*;
    use serde_json::{Value, json};
    use std::{
        collections::BTreeMap,
        error::Error,
        fs::{self, OpenOptions},
        hint::black_box,
        io::{self, Write},
        path::PathBuf,
        time::Instant,
    };
    type BenchResult<T> = Result<T, Box<dyn Error>>;
    const MAX_ITERATIONS: usize = 1_000_000;
    const LERP_CASES: [(f64, f64, f64, f64); 4] = [
        (10., 30., 0.25, 15.),
        (-10., 10., 0.5, 0.),
        (1., 9., 0.75, 7.),
        (2.5, 6.5, 0.125, 3.),
    ];
    const DESCRIBE_CASES: [(&str, f64, &str, i64, f64); 4] = [
        ("Cell", 2.5, "Cell:2.500", 4, 3.75),
        ("蓝图", 3., "蓝图:3.000", 2, 4.5),
        ("λ🙂", 0.125, "λ🙂:0.125", 2, 0.1875),
        ("Native", -4., "Native:-4.000", 6, -6.),
    ];

    #[blueprint_function(
        id = "lerp",
        version = "1.0.0",
        name = "Performance lerp",
        pure,
        call = "function",
        deterministic,
        inputs(a(id = "a"), b(id = "b"), t(id = "t", min = 0.0, max = 1.0)),
        outputs(result(id = "result"))
    )]
    fn lerp(a: f64, b: f64, t: f64) -> f64 {
        a + (b - a) * t
    }

    #[blueprint_function(
        id = "describe",
        version = "1.0.0",
        name = "Performance describe",
        pure,
        call = "function",
        deterministic,
        inputs(label(id = "label", max_bytes = 256), value(id = "value")),
        outputs(
            text(id = "text"),
            characters(id = "characters"),
            weighted(id = "weighted")
        )
    )]
    fn describe(label: String, value: f64) -> (String, i64, f64) {
        let characters = label.chars().count() as i64;
        (format!("{label}:{value:.3}"), characters, value * 1.5)
    }

    blueprint_library! {
        id: "org.cell.sdk_function_performance",
        namespace: "713d1ed7-c7d6-42da-925f-42542fb5ec0c",
        version: "1.0.0",
        name: "Native SDK function performance",
        functions: [lerp, describe],
    }

    struct Config {
        output: PathBuf,
        iterations: usize,
        samples: usize,
        warmup: usize,
    }
    fn invalid(message: impl Into<String>) -> Box<dyn Error> {
        io::Error::new(io::ErrorKind::InvalidInput, message.into()).into()
    }
    fn require(condition: bool, message: &'static str) -> BenchResult<()> {
        if condition {
            Ok(())
        } else {
            Err(io::Error::other(message).into())
        }
    }
    fn config() -> BenchResult<Config> {
        let usage = "usage: native_function_performance --output /absolute/new.json [--iterations 100000] [--samples 25] [--warmup 5000]";
        let mut output = None;
        let mut iterations = 100_000;
        let mut samples = None;
        let mut warmup = None;
        let mut seen = std::collections::BTreeSet::new();
        let mut args = std::env::args().skip(1);
        while let Some(flag) = args.next() {
            if !seen.insert(flag.clone()) {
                return Err(invalid("duplicate benchmark option"));
            }
            if !matches!(
                flag.as_str(),
                "--output" | "--iterations" | "--samples" | "--warmup"
            ) {
                return Err(invalid(usage));
            }
            let value = args.next().ok_or_else(|| invalid(usage))?;
            match flag.as_str() {
                "--output" => output = Some(PathBuf::from(value)),
                "--iterations" => iterations = value.parse()?,
                "--samples" => samples = Some(value.parse::<usize>()?),
                "--warmup" => warmup = Some(value.parse::<usize>()?),
                _ => unreachable!(),
            }
        }
        let output = output.ok_or_else(|| invalid(usage))?;
        if !output.is_absolute() || output.file_name().is_none() {
            return Err(invalid(
                "--output must identify an explicit absolute JSON file",
            ));
        }
        if !(1..=MAX_ITERATIONS).contains(&iterations) {
            return Err(invalid(
                "--iterations must be 1..=1000000 per workload/mode",
            ));
        }
        let samples = samples.unwrap_or(iterations.min(25));
        if !(1..=101).contains(&samples) || samples > iterations {
            return Err(invalid("--samples must be 1..=min(iterations, 101)"));
        }
        let warmup = warmup.unwrap_or(iterations.min(5_000));
        if warmup > 100_000 {
            return Err(invalid("--warmup must be <=100000 per workload/mode"));
        }
        Ok(Config {
            output,
            iterations,
            samples,
            warmup,
        })
    }
    fn library() -> NodeResult<NativeLibrary> {
        blueprint_library("native-function-performance-1", vec![LibraryTarget::Native])
    }
    fn lerp_args(index: usize) -> CallArguments {
        let (a, b, t, _) = black_box(LERP_CASES[index % LERP_CASES.len()]);
        CallArguments {
            inputs: [
                ("a".into(), ScalarValue::Number(a)),
                ("b".into(), ScalarValue::Number(b)),
                ("t".into(), ScalarValue::Number(t)),
            ]
            .into(),
            parameters: BTreeMap::new(),
        }
    }
    fn describe_args(index: usize) -> CallArguments {
        let (label, value, ..) = black_box(DESCRIBE_CASES[index % DESCRIBE_CASES.len()]);
        CallArguments {
            inputs: [
                ("label".into(), ScalarValue::String(label.to_owned())),
                ("value".into(), ScalarValue::Number(value)),
            ]
            .into(),
            parameters: BTreeMap::new(),
        }
    }
    fn verify_lerp(output: &OwnedOutputs, index: usize) -> BenchResult<()> {
        require(output.values().len() == 1, "SDK lerp output tuple differs")?;
        let Some(ScalarValue::Number(value)) = output.values().get("result") else {
            return Err(invalid("SDK lerp omitted its exact Number result"));
        };
        require(
            value.to_bits() == LERP_CASES[index % LERP_CASES.len()].3.to_bits(),
            "SDK lerp result mismatch",
        )
    }
    fn verify_description(text: &str, count: i64, weighted: f64, index: usize) -> BenchResult<()> {
        let (_, _, expected_text, expected_count, expected_weighted) =
            DESCRIBE_CASES[index % DESCRIBE_CASES.len()];
        require(
            text == expected_text
                && count == expected_count
                && weighted.to_bits() == expected_weighted.to_bits(),
            "describe result mismatch",
        )
    }
    fn verify_describe(output: &OwnedOutputs, index: usize) -> BenchResult<()> {
        require(
            output.values().len() == 3,
            "SDK describe output tuple differs",
        )?;
        let (
            Some(ScalarValue::String(text)),
            Some(ScalarValue::Integer(count)),
            Some(ScalarValue::Number(weighted)),
        ) = (
            output.values().get("text"),
            output.values().get("characters"),
            output.values().get("weighted"),
        )
        else {
            return Err(invalid("SDK describe output types differ"));
        };
        verify_description(text, *count, *weighted, index)
    }
    fn validate_registration(library: &NativeLibrary) -> BenchResult<()> {
        require(
            library.spec().functions.len() == 2,
            "registered function count differs",
        )?;
        let lerp_result = library.invoke_exact(
            &library.exact_ref("lerp")?,
            lerp_args(0),
            NativeCallContext::None,
            Default::default(),
        )?;
        verify_lerp(&lerp_result, 0)?;
        let describe_result = library.invoke_exact(
            &library.exact_ref("describe")?,
            describe_args(0),
            NativeCallContext::None,
            Default::default(),
        )?;
        verify_describe(&describe_result, 0)
    }
    fn distribution(mut values: Vec<f64>) -> Value {
        values.sort_by(f64::total_cmp);
        let count = values.len();
        let percentile = |percent: usize| values[(count * percent).div_ceil(100).saturating_sub(1)];
        json!({"mean": values.iter().sum::<f64>() / count as f64,
            "p50": percentile(50), "p95": percentile(95),
            "min": values[0], "max": values[count - 1]})
    }
    fn measure(
        config: &Config,
        mut operation: impl FnMut(usize) -> BenchResult<()>,
    ) -> BenchResult<Value> {
        for index in 0..config.warmup {
            operation(index)?;
        }
        let mut offset = 0usize;
        let mut elapsed = Vec::with_capacity(config.samples);
        let mut per_call = Vec::with_capacity(config.samples);
        let mut calls = Vec::with_capacity(config.samples);
        for sample in 0..config.samples {
            let count = config.iterations / config.samples
                + usize::from(sample < config.iterations % config.samples);
            let started = Instant::now();
            for index in offset..offset + count {
                operation(index)?;
            }
            let nanos = started.elapsed().as_nanos();
            elapsed.push(nanos);
            calls.push(count);
            per_call.push(nanos as f64 / count as f64);
            offset += count;
        }
        let total: u128 = elapsed.iter().sum();
        Ok(json!({"timed_calls": offset, "warmup_calls":config.warmup,
            "samples":config.samples, "sample_calls":calls,"sample_elapsed_ns":elapsed,
            "sample_mean_ns_per_call":per_call,
            "mean_ns_per_call":total as f64 / offset as f64,
            "total_elapsed_ns":total, "batch_mean_ns_per_call_distribution":distribution(per_call),
            "correctness_checked_every_call":true}))
    }
    fn logical_payload_bytes(values: &BTreeMap<String, ScalarValue>) -> usize {
        values
            .iter()
            .map(|(key, value)| {
                key.len()
                    + match value {
                        ScalarValue::Boolean(_) => 1,
                        ScalarValue::Integer(_) | ScalarValue::Number(_) => 8,
                        ScalarValue::String(value) => value.len(),
                    }
            })
            .sum()
    }
    fn encode_cost(config: &Config, outputs: &OwnedOutputs) -> BenchResult<Value> {
        let expected = serde_json::to_vec(outputs.values())?;
        let mut measured = measure(config, |_| {
            let bytes = black_box(serde_json::to_vec(black_box(outputs.values()))?);
            require(
                bytes.as_slice() == expected.as_slice(),
                "JSON output bytes changed",
            )
        })?;
        measured["encoded_bytes"] = json!(expected.len());
        measured["logical_payload_bytes"] = json!(logical_payload_bytes(outputs.values()));
        measured["representation"] =
            json!("serde JSON of prebuilt OwnedOutputs.values; separate from Wire encoding");
        Ok(measured)
    }
    fn run(config: &Config) -> BenchResult<Value> {
        let first_started = Instant::now();
        let registered = library()?;
        let first_registration = first_started.elapsed().as_nanos();
        validate_registration(&registered)?;
        let mut registration = Vec::with_capacity(config.samples);
        for _ in 0..config.samples {
            let started = Instant::now();
            let fresh = library()?;
            registration.push(started.elapsed().as_nanos());
            // Validate both wrappers outside the registration timer.
            validate_registration(&fresh)?;
        }
        let lerp_reference = registered.exact_ref("lerp")?;
        let describe_reference = registered.exact_ref("describe")?;
        let direct_lerp = measure(config, |index| {
            let (a, b, t, expected) = black_box(LERP_CASES[index % LERP_CASES.len()]);
            let value = black_box(lerp(black_box(a), black_box(b), black_box(t)));
            require(
                value.to_bits() == expected.to_bits(),
                "direct Rust lerp mismatch",
            )
        })?;
        let sdk_lerp = measure(config, |index| {
            let output = black_box(registered.invoke_exact(
                &lerp_reference,
                lerp_args(index),
                NativeCallContext::None,
                Default::default(),
            )?);
            verify_lerp(&output, index)
        })?;
        let direct_describe = measure(config, |index| {
            let (label, value, ..) = black_box(DESCRIBE_CASES[index % DESCRIBE_CASES.len()]);
            let (text, count, weighted) =
                black_box(describe(black_box(label.to_owned()), black_box(value)));
            verify_description(&text, count, weighted, index)
        })?;
        let sdk_describe = measure(config, |index| {
            let output = black_box(registered.invoke_exact(
                &describe_reference,
                describe_args(index),
                NativeCallContext::None,
                Default::default(),
            )?);
            verify_describe(&output, index)
        })?;
        let lerp_output = registered.invoke_exact(
            &lerp_reference,
            lerp_args(0),
            NativeCallContext::None,
            Default::default(),
        )?;
        verify_lerp(&lerp_output, 0)?;
        let describe_output = registered.invoke_exact(
            &describe_reference,
            describe_args(0),
            NativeCallContext::None,
            Default::default(),
        )?;
        verify_describe(&describe_output, 0)?;
        Ok(json!({
            "schema":"cell.sdk-native-function-performance.v1", "pass":true,
            "scope":"Native SDK synchronous Function registration/invoke_exact with actual Rust macro wrappers",
            "environment":{"os":std::env::consts::OS,"arch":std::env::consts::ARCH,"sdk_version":env!("CARGO_PKG_VERSION"),"debug_assertions":cfg!(debug_assertions)},
            "configuration":{"iterations_per_workload_mode":config.iterations,"warmup_per_workload_mode":config.warmup,"samples":config.samples,"max_iterations":MAX_ITERATIONS},
            "method":{"timer":"std::time::Instant","percentiles":"p50/p95 of sampled batch mean ns/call, not individual-call tail latency",
                "timed_scope":"Each loop includes correctness checks and output destruction. SDK loops also construct owned input/key maps, validate, invoke, and verify the complete owned result tuple. Frozen exact-reference lookup is outside the hot loops.",
                "describe_direct_scope":"Direct Rust includes owned String input construction, Unicode character counting, formatting, multiple outputs, validation and destruction.",
                "json_scope":"Independent encoding of one prebuilt SDK output tuple per workload; output validation still occurs each iteration. No library invoke or input construction inside encoding timing.",
                "memory":"logical_payload_bytes counts UTF-8 keys/String length plus scalar payload widths only; excludes containers, capacity and allocator overhead. RSS is not measured by this executable.",
                "platform_boundary":"No Blueprint VM, Runtime scheduling, WASM guest or browser measurements in this report."},
            "registration":{"process_first_ns":first_registration,"repeated_fresh_samples_ns":registration,
                "repeated_fresh_distribution_ns":distribution(registration.iter().map(|n|*n as f64).collect()),
                "scope":"Factory construction/validation/hash/registration only; wrapper validation invokes and library destruction excluded. Repeated samples reuse the process allocator and are not machine-cold measurements.",
                "verification_invocations_outside_timer":2*(config.samples+1)},
            "exact_references":{"lerp":lerp_reference,"describe":describe_reference},
            "workloads":{"lerp":{"direct_rust":direct_lerp,"sdk_invoke_exact":sdk_lerp,"json_encode_prebuilt_output":encode_cost(config,&lerp_output)?},
                "describe":{"direct_rust":direct_describe,"sdk_invoke_exact":sdk_describe,"json_encode_prebuilt_output":encode_cost(config,&describe_output)?}}
        }))
    }
    pub(super) fn main() -> BenchResult<()> {
        let config = config()?;
        if let Some(parent) = config.output.parent() {
            fs::create_dir_all(parent)?;
        }
        // Refuse overwrite before doing benchmark work. All diagnostics go only
        // to the explicitly requested new report; stdout stays one short line.
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&config.output)?;
        let result = run(&config);
        let report = match &result {
            Ok(report) => report.clone(),
            Err(error) => {
                json!({"schema":"cell.sdk-native-function-performance.v1","pass":false,"error":error.to_string(),
                "configuration":{"iterations":config.iterations,"samples":config.samples,"warmup":config.warmup}})
            }
        };
        serde_json::to_writer_pretty(&mut file, &report)?;
        file.write_all(b"\n")?;
        file.flush()?;
        println!("{}", config.output.display());
        result.map(|_| ())
    }
}

#[cfg(all(feature = "macros", not(target_arch = "wasm32")))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    benchmark::main()
}

#[cfg(any(not(feature = "macros"), target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    Err("native_function_performance requires a Native target and the SDK macros feature".into())
}
