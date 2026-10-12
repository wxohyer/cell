//! Independent, read-only PBR path tracing experiment.
pub mod adapters;
#[cfg(not(target_arch = "wasm32"))]
pub mod app;
#[cfg(not(target_arch = "wasm32"))]
pub mod asset_prep;
#[cfg(not(target_arch = "wasm32"))]
pub mod batch_diagnostics;
#[cfg(not(target_arch = "wasm32"))]
pub mod capture;
#[cfg(not(target_arch = "wasm32"))]
pub mod catalog;
#[cfg(not(target_arch = "wasm32"))]
pub mod comparison;
pub mod cpu_budget;
pub mod cpu_image;
mod cpu_json;
pub mod cpu_prepare;
mod cpu_resources;
pub mod cpu_scene;
#[cfg(not(target_arch = "wasm32"))]
pub mod denoise;
pub mod environment_decode;
pub mod job;
#[cfg(not(target_arch = "wasm32"))]
pub mod loader;
#[cfg(not(target_arch = "wasm32"))]
pub mod navigation_diagnostics;
#[cfg(not(target_arch = "wasm32"))]
pub mod preparation_diagnostics;
#[cfg(not(target_arch = "wasm32"))]
mod raster;
#[cfg(not(target_arch = "wasm32"))]
pub mod raster_source;
#[cfg(not(target_arch = "wasm32"))]
pub mod work_diagnostics;
// Procedural choices belong to the Native Host; portable core tests also use
// these read-only fixtures, but a browser Host has not adopted them.
#[cfg(any(not(target_arch = "wasm32"), test))]
pub mod samples;
#[cfg(not(target_arch = "wasm32"))]
pub mod snapshot;
pub mod source_camera;
#[cfg(not(target_arch = "wasm32"))]
pub mod source_diagnostics;
pub mod source_observation;
pub mod stage;

// Transitional module names re-export the sole implementation owned by render.
pub use render::pathtrace::{input, prepare, tracer};

pub fn run() -> anyhow::Result<()> {
    #[cfg(not(target_arch = "wasm32"))]
    return eui_winit::run_app::<app::RaytraceApp>(
        eui_winit::WindowSpec::new("Cell · Raytrace", (1280, 840)).with_min_size(980, 680),
    );
    #[cfg(target_arch = "wasm32")]
    anyhow::bail!("Raytrace UI host is Native-only; the portable GPU core has no browser host yet")
}
