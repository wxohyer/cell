use eui_winit::{WindowSpec, run_app};

use crate::ui::UiShowcase;

pub fn run() -> anyhow::Result<()> {
    run_app::<UiShowcase>(
        WindowSpec::new("Cell UI Lab · EUI Components Showcase", (1600, 1000))
            .with_min_size(1180, 720),
    )
}
