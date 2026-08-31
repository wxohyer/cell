//! EUI integration showcase for the UI-independent `animation` crate.

mod ui;

use eui_winit::{WindowSpec, run_app};
use ui::AnimationShowcase;

pub fn run() -> anyhow::Result<()> {
    run_app::<AnimationShowcase>(
        WindowSpec::new("Cell Animation Showcase", (960, 620)).with_min_size(760, 520),
    )
}
