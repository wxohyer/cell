use eui_winit::{WindowSpec, run_app};

use crate::ui::LayoutDemo;

/// Launch the windowed EUI layout example through the shared desktop host.
pub fn run() -> anyhow::Result<()> {
    run_app::<LayoutDemo>(
        WindowSpec::new("EUI Layout Example · Declarative XML/CSS", (1280, 800))
            .with_min_size(900, 640),
    )
}
