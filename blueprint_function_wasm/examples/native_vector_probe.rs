//! Execute the browser's bounded vector plan with one NativeBackend and raw-byte cache.
#[cfg(not(target_arch = "wasm32"))]
#[path = "support/native_vector_plan.rs"]
mod probe;
#[cfg(not(target_arch = "wasm32"))]
fn main() {
    match probe::run() {
        Ok(true) => {}
        Ok(false) => {
            eprintln!("one or more native vector cases failed");
            std::process::exit(1);
        }
        Err(error) => {
            println!(
                "{}",
                serde_json::json!({"pass":false,"error":{"kind":"ProbePlan","message":error.to_string()}})
            );
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn main() {}
