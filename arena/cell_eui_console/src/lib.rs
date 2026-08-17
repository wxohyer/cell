mod app;
mod output_view;
mod stats;
mod theme;
mod workspace;

use eui_winit::{WindowSpec, run_app};

pub use app::CellEuiConsole;

pub fn run() -> anyhow::Result<()> {
    run_app::<CellEuiConsole>(
        WindowSpec::new("Cell EUI Console · Runtime Control", (1440, 900)).with_min_size(1040, 680),
    )
}
