//! Independent, read-only PBR path tracing experiment.
pub mod adapters;
#[cfg(not(target_arch = "wasm32"))]
pub mod app;
pub mod input;
pub mod job;
pub mod prepare;
pub mod tracer;

pub fn run() -> anyhow::Result<()> {
    #[cfg(not(target_arch = "wasm32"))]
    return eui_winit::run_app::<app::RaytraceApp>(
        eui_winit::WindowSpec::new("Cell · Raytrace", (1280, 840)).with_min_size(980, 680),
    );
    #[cfg(target_arch = "wasm32")]
    anyhow::bail!("Raytrace UI host is Native-only; the portable GPU core has no browser host yet")
}
