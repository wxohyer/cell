//! Production helper: exactly one parent-created job, never a fault-driver mode.
#[cfg(all(unix, not(target_arch = "wasm32"), feature = "native-process-profiles"))]
fn main() {
    if cell_blueprint_function_wasm::real_profiles::helper_main().is_err() {
        std::process::exit(70);
    }
}
#[cfg(not(all(unix, not(target_arch = "wasm32"), feature = "native-process-profiles")))]
fn main() {
    std::process::exit(78);
}
