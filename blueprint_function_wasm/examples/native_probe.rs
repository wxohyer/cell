//! Scalar Native probe; stdout is one JSON report, failures have a nonzero exit.
#[cfg(not(target_arch = "wasm32"))]
fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn run() -> Result<(), Box<dyn std::error::Error>> {
    use cell_blueprint_function_wasm::{
        ValidatedModule,
        native::{ENGINE_VERSION, NativeBackend},
    };
    use std::{
        sync::Arc,
        time::{Duration, Instant},
    };
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if !(3..=4).contains(&args.len()) {
        return Err("usage: native_probe module.wasm entry_key request.json [iterations=1]".into());
    }
    let entry = args[1].parse::<u32>()?;
    let count = args
        .get(3)
        .map(|value| value.parse::<usize>())
        .transpose()?
        .unwrap_or(1);
    if !(1..=1000).contains(&count) {
        return Err("iterations must be 1..=1000".into());
    }
    let validated = Arc::new(ValidatedModule::validate(
        read_bounded(&args[0], 8 * 1024 * 1024)?.into(),
    )?);
    let request = read_bounded(&args[2], 64 * 1024)?;
    let backend = NativeBackend::new()?;
    let mut samples = Vec::with_capacity(count);
    let mut failed = false;
    for _ in 0..count {
        let started = Instant::now();
        let task = match backend.submit(validated.clone(), entry, request.clone()) {
            Ok(task) => task,
            Err(error) => {
                failed = true;
                samples.push(serde_json::json!({"ok":false,"kind":format!("{:?}",error.kind),"error":error.message}));
                break;
            }
        };
        let result = loop {
            if let Some(result) = task.try_recv() {
                break result;
            }
            if started.elapsed() > Duration::from_secs(15) {
                task.cancel();
                break task.try_recv().unwrap();
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        match result {
            Ok(output)=>samples.push(serde_json::json!({
                "ok":true,"response":serde_json::from_slice::<serde_json::Value>(&output.wire)?,
                "cache_hit":output.timings.cache_hit,"queue_us":output.timings.queue.as_micros(),
                "preparation_us":output.timings.preparation.as_micros(),
                "preparation_queue_us":output.timings.preparation_queue.as_micros(),
                "compile_or_lookup_us":output.timings.compilation_or_lookup.as_micros(),"instantiate_us":output.timings.instantiation.as_micros(),
                "abi_us":output.timings.execution.as_micros(),"validate_us":output.timings.validation.as_micros(),
                "total_us":started.elapsed().as_micros(),"fuel_consumed":output.timings.fuel_consumed,
            })),
            Err(error)=>{failed=true;samples.push(serde_json::json!({"ok":false,"kind":format!("{:?}",error.kind),"error":error.message,"node_error":error.node_error,"total_us":started.elapsed().as_micros()}));}
        }
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "module_digest":validated.digest(),"raw_module_bytes":validated.bytes().len(),"engine":"wasmtime","engine_version":ENGINE_VERSION,
            "profile":"cell.scalar.v1","fuel_limit":10_000_000,"guest_deadline_ms":2000,"epoch_ms":10,
            "samples":samples,
        }))?
    );
    if failed {
        Err("one or more native probe calls failed".into())
    } else {
        Ok(())
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn read_bounded(path: &str, limit: usize) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(format!("input exceeds {limit} bytes: {path}").into());
    }
    Ok(bytes)
}
