//! Cross-platform Cell Blueprint editor application.

mod controls;
mod layout;
mod runtime;
mod shape;
mod ui;

use anyhow::Result;

/// Start the desktop or Web blueprint editor.
pub fn run() -> Result<()> {
    runtime::run()
}

pub fn blueprint_status() -> &'static str {
    "cell_blueprint editor ready"
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start_web() {
    if let Err(error) = run() {
        log::error!("failed to start cell_blueprint: {error:#}");
    }
}
