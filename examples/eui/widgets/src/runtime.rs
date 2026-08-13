use eui_winit::{WindowSpec, run_app};

use crate::ui::WidgetsDemo;

/// Launch the windowed EUI widgets example through the shared desktop host.
pub fn run() -> anyhow::Result<()> {
    run_app::<WidgetsDemo>(
        WindowSpec::new("EUI Widgets Showcase · Declarative XML/CSS", (1280, 820))
            .with_min_size(900, 640),
    )
}
