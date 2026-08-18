//! Complete EUI and `eui_components` showcase application.
//!
//! The product shell is declarative. Widgets that intentionally remain
//! Rust-only are integrated through application-level custom factories.

mod native;
mod runtime;
mod ui;

/// Launch the desktop showcase.
pub fn run() -> anyhow::Result<()> {
    runtime::run()
}
