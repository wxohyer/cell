//! Single authoritative Wasmtime sandbox configuration and shared Engine pool.
//!
//! All native Wasmtime execution paths (`native`, `sync_reuse`, `controlled_native`)
//! must obtain their `Engine` here so stack, memory reservation, CoW, and fuel
//! limits cannot drift between profiles.

use std::sync::OnceLock;
use wasmtime::{Config, Engine, WasmFeatures};

pub(crate) const MAX_WASM_STACK_BYTES: usize = 512 * 1024;
pub(crate) const TASK_MEMORY_RESERVATION_BYTES: u64 = 32 * 1024 * 1024;
pub(crate) const MEMORY_GUARD_SIZE_BYTES: u64 = 65536;

fn task_engine_config(epoch_interruption: bool) -> Config {
    let mut config = Config::new();
    config
        .wasm_features(WasmFeatures::all(), false)
        .wasm_features(crate::scalar_features(), true)
        .consume_fuel(true)
        .epoch_interruption(epoch_interruption)
        .max_wasm_stack(MAX_WASM_STACK_BYTES)
        .memory_reservation(TASK_MEMORY_RESERVATION_BYTES)
        .memory_reservation_for_growth(0)
        .memory_guard_size(MEMORY_GUARD_SIZE_BYTES)
        .memory_init_cow(false);
    config
}

fn sync_engine_config() -> Config {
    let mut config = Config::new();
    // The certified sync policy uses only MVP control/direct calls/i32 plus f64.
    // Keep the exact same stack and CoW sandbox bounds as task engines, with no
    // memory reservation because certified sync modules are memoryless.
    config
        .wasm_features(WasmFeatures::all(), false)
        .wasm_features(WasmFeatures::FLOATS, true)
        .consume_fuel(true)
        .max_wasm_stack(MAX_WASM_STACK_BYTES)
        .memory_reservation(0)
        .memory_reservation_for_growth(0)
        .memory_guard_size(MEMORY_GUARD_SIZE_BYTES)
        .memory_init_cow(false);
    config
}

/// Creates a fresh task `Engine` with epoch interruption enabled (used by `NativeBackend`,
/// which runs its own dedicated epoch ticker thread per backend instance).
pub(crate) fn new_epoch_task_engine() -> Result<Engine, String> {
    Engine::new(&task_engine_config(true)).map_err(|e| e.to_string())
}

/// Returns a process-shared task `Engine` without epoch interruption (for bounded
/// single-shot controlled host task runners).
#[cfg(all(unix, feature = "native-process-profiles"))]
pub(crate) fn shared_controlled_task_engine() -> Result<Engine, String> {
    static ENGINE: OnceLock<Result<Engine, String>> = OnceLock::new();
    ENGINE
        .get_or_init(|| Engine::new(&task_engine_config(false)).map_err(|e| e.to_string()))
        .clone()
}

/// Returns a process-shared `Engine` for certified sync number modules so preparing
/// multiple `PreparedSyncCode` instances does not allocate a new Cranelift compiler
/// and virtual memory pool per function.
pub(crate) fn shared_sync_engine() -> Result<Engine, String> {
    static ENGINE: OnceLock<Result<Engine, String>> = OnceLock::new();
    ENGINE
        .get_or_init(|| Engine::new(&sync_engine_config()).map_err(|e| e.to_string()))
        .clone()
}
