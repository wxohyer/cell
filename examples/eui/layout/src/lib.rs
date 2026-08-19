//! Self-contained declarative EUI layout example.
//!
//! The example keeps the workspace root untouched and builds a standalone
//! Cargo package under `examples/eui/layout`. UI structure and visual styling
//! are declared in `ui/layout_demo.eui.xml` and `ui/layout_demo.eui.css`.

pub mod ui;

use crate::ui::LayoutDemo;
use eui_winit::{run_app, WindowSpec};

/// Launch the windowed layout example.
pub fn run() -> anyhow::Result<()> {
    run_app::<LayoutDemo>(
        WindowSpec::new("EUI Layout Example · Declarative XML/CSS", (1280, 800))
            .with_min_size(900, 640),
    )
}
