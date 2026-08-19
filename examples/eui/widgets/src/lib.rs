//! Self-contained declarative EUI widget showcase.
//!
//! The example keeps the workspace root untouched and builds a standalone
//! Cargo package under `examples/eui/widgets`. UI structure and visual styling
//! are declared in `ui/widgets_demo.eui.xml` and `ui/widgets_demo.eui.css`.

pub mod ui;

use crate::ui::WidgetsDemo;
use eui_winit::{run_app, WindowSpec};

/// Launch the windowed widgets example.
pub fn run() -> anyhow::Result<()> {
    run_app::<WidgetsDemo>(
        WindowSpec::new("EUI Widgets Showcase · Declarative XML/CSS", (1280, 820))
            .with_min_size(900, 640),
    )
}
