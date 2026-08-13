//! Self-contained declarative EUI layout example.
//!
//! The example keeps the workspace root untouched and builds a standalone
//! Cargo package under `examples/eui/layout`. UI structure and visual styling
//! are declared in `ui/layout_demo.eui.xml` and `ui/layout_demo.eui.css`.

pub mod runtime;
pub mod ui;

/// Launch the windowed layout example.
pub fn run() -> anyhow::Result<()> {
    runtime::run()
}
