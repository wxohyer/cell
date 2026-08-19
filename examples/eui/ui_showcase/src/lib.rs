//! Complete EUI and `eui_components` showcase application.
//!
//! The product shell is declarative. Widgets that intentionally remain
//! Rust-only are integrated through application-level custom factories.

mod native;
mod runtime;
mod ui;

/// Launch the showcase on the current platform.
pub fn run() -> anyhow::Result<()> {
    runtime::run()
}

/// Start the showcase when loaded as a browser WebAssembly module.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn run_web() -> Result<(), wasm_bindgen::JsValue> {
    console_error_panic_hook::set_once();
    run().map_err(|error| wasm_bindgen::JsValue::from_str(&error.to_string()))
}
