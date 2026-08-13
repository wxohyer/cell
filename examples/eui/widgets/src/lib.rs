//! Self-contained declarative EUI widget showcase.
//!
//! The example keeps the workspace root untouched and builds a standalone
//! Cargo package under `examples/eui/widgets`. UI structure and visual styling
//! are declared in `ui/widgets_demo.eui.xml` and `ui/widgets_demo.eui.css`.

pub mod runtime;
pub mod ui;

/// Launch the windowed widgets example.
pub fn run() -> anyhow::Result<()> {
    runtime::run()
}
