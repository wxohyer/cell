pub mod app;

pub use app::CellApp;

#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(target_arch = "wasm32")]
pub use web::start as start_web_app;
