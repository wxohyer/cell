//! Complete EUI and `eui_components` showcase application.
//!
//! The product shell is declarative. Widgets that intentionally remain
//! Rust-only are integrated through application-level custom factories.

mod border_beam_demo;
mod button_demo;
mod checkbox_demo;
mod formula_lab;
mod icon_lab;
mod native;
mod plot_lab;
mod segmented_demo;
mod splitter_demo;
mod switch_demo;
mod text_input_demo;
mod time_picker_demo;
mod ui;
mod vector_lab;

pub use crate::ui::UiShowcase;
use eui_winit::{WindowSpec, run_app};

/// Launch the showcase on the current platform.
pub fn run() -> anyhow::Result<()> {
    run_app::<UiShowcase>(
        WindowSpec::new("Cell UI Lab · EUI Components Showcase", (1600, 1000))
            .with_min_size(1180, 720),
    )
}

/// Start the showcase when loaded as a browser WebAssembly module.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn run_web() -> Result<(), wasm_bindgen::JsValue> {
    console_error_panic_hook::set_once();
    run().map_err(|error| wasm_bindgen::JsValue::from_str(&error.to_string()))
}
