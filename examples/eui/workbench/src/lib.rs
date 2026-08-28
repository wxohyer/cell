//! Interactive, business-neutral validation program for `eui_components::Workbench`.

mod ui;

use eui_winit::{WindowSpec, run_app};
pub use ui::WorkbenchDemo;

pub fn run() -> anyhow::Result<()> {
    run_app::<WorkbenchDemo>(
        WindowSpec::new("Cell Workbench · VS Code Layout Lab", (1440, 900)).with_min_size(900, 620),
    )
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn run_web() -> Result<(), wasm_bindgen::JsValue> {
    console_error_panic_hook::set_once();
    run().map_err(|error| wasm_bindgen::JsValue::from_str(&error.to_string()))
}
