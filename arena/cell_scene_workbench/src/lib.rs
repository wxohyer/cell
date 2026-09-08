//! Workbench-based composition root for the future Cell 3D Scene editor.

mod preview;
mod project_controller;
mod ui;

use eui_winit::{PlatformCapabilities, WindowSpec, run_app};
pub use ui::CellSceneWorkbench;

pub fn run() -> anyhow::Result<()> {
    let platform = PlatformCapabilities::current();
    let mut spec = WindowSpec::new(ui::APPLICATION_NAME, (1440, 900)).with_min_size(900, 620);
    #[cfg(not(target_arch = "wasm32"))]
    {
        let (rgba, width, height) = cell_icons::app::window_icon_rgba()?;
        spec = spec.with_icon_rgba(rgba, width, height)?;
    }
    if platform.supports_title_bar_overlay() {
        spec = spec.with_title_bar_overlay();
    }
    run_app::<CellSceneWorkbench>(spec)
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn run_web() -> Result<(), wasm_bindgen::JsValue> {
    console_error_panic_hook::set_once();
    run().map_err(|error| wasm_bindgen::JsValue::from_str(&error.to_string()))
}
