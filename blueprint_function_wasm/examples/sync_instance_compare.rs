//! Same formal release/independent IEEE754 oracle as the real Chrome E3 harness.
#[cfg(not(target_arch = "wasm32"))]
#[path = "../tests/support/sync_pool_fixture.rs"]
mod fixture;
#[cfg(not(target_arch = "wasm32"))]
fn run() -> Result<(), Box<dyn std::error::Error>> {
    use cell_blueprint_function_wasm::sync_reuse::*;
    use serde_json::json;
    use std::{fs, path::PathBuf, sync::Arc, time::Instant};
    let output = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("usage: sync_instance_compare NEW_OUTPUT_DIRECTORY")?,
    );
    fs::create_dir(&output)?;
    let release = fixture::release(fixture::Program::Identity);
    let identity = fixture::identity(&release.certificate);
    let at = Instant::now();
    let prepared = Arc::new(PreparedSyncCode::compile(&release.certificate)?);
    let compile_ms = at.elapsed().as_secs_f64() * 1000.0;
    let mut fresh =
        NativeSyncRuntime::from_prepared(prepared.clone(), identity.clone(), ReuseMode::Fresh)?;
    let mut reuse =
        NativeSyncRuntime::from_prepared(prepared, identity.clone(), ReuseMode::QualifiedOneSlot)?;
    let mut fresh_ledger = fixture::ledger(&release.certificate);
    let mut reuse_ledger = fixture::ledger(&release.certificate);
    let mut rows = Vec::new();
    for index in 0..6 {
        let input = index as f64 + 0.125;
        for mode in if index % 2 == 0 {
            ["fresh", "reuse"]
        } else {
            ["reuse", "fresh"]
        } {
            let (runtime, ledger) = if mode == "fresh" {
                (&mut fresh, &mut fresh_ledger)
            } else {
                (&mut reuse, &mut reuse_ledger)
            };
            let result = runtime.invoke(
                CallAdmission::begin(),
                &identity,
                input,
                CallBudget::default(),
                ledger,
                Cancellation::default(),
                Arc::new(|_| true),
                |_, _| Ok(()),
                Box::new(()),
                Box::new(()),
            );
            rows.push(fixture::sample(index, mode, input, result));
        }
    }
    let passed = rows.iter().all(|r| r["passed"] == true)
        && fresh.statistics().instances_created == 6
        && reuse.statistics().instances_created == 1
        && reuse.statistics().instances_reused == 5;
    let report = json!({"schema_version":1,"stage":"M6E3-candidate-not-qualified","platform":"Native","passed":passed,
        "identity":fixture::release_identity(&release),"compile_ms":compile_ms,"warmup":1,"samples_per_mode":5,"rows":rows,
        "summary":{"fresh_total":fixture::summary(&rows,"fresh","total_ms"),"reuse_total":fixture::summary(&rows,"reuse","total_ms"),"fresh_instantiate":fixture::summary(&rows,"fresh","instantiate_ms"),"reuse_execution":fixture::summary(&rows,"reuse","execution_ms")},
        "instances":{"fresh_created":fresh.statistics().instances_created,"reuse_created":reuse.statistics().instances_created,"reuse_calls":reuse.statistics().instances_reused},
        "memory_hard_cap":null,"rss_bytes":null,"scope":"backend primitive identity call only; not App/VM throughput; semantic initialization charged each call"});
    fs::write(output.join("identity.cellfn"), &release.archive)?;
    fs::write(
        output.join("raw-native.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    if !passed {
        return Err("Native baseline failed; inspect raw-native.json".into());
    }
    Ok(())
}
fn main() {
    #[cfg(not(target_arch = "wasm32"))]
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
    #[cfg(target_arch = "wasm32")]
    {
        panic!("sync_instance_compare requires Native; use sync_web_pool browser harness");
    }
}
