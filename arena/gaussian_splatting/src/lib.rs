//! Read-only Gaussian rendering research. No author state, Project import, or persistence.
pub mod app;
pub mod data;
pub mod host;
mod input_adapter;
pub mod mesh;
pub mod scene;
pub mod splat;

pub fn run() -> anyhow::Result<()> {
    eui_winit::run_app::<app::GaussianLabApp>(
        eui_winit::WindowSpec::new("Cell · Gaussian Splatting Lab", (1440, 900))
            .with_min_size(1000, 700),
    )
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn run_web() -> Result<(), wasm_bindgen::JsValue> {
    run().map_err(|e| wasm_bindgen::JsValue::from_str(&e.to_string()))
}
