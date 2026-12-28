pub mod code_block;
pub mod declarative_assemble;
pub mod frame_effects_lab;
pub mod inspect_tool;
pub mod pages;
pub mod registry;
pub mod shell;
pub mod studio_widgets;
pub mod surface_lab;

#[cfg(test)]
mod tests;

use eui_winit::{WindowSpec, run_app};
use shell::EuiStudio;

pub fn run() -> anyhow::Result<()> {
    run_app::<EuiStudio>(
        WindowSpec::new("EUI Studio — 声明式组件库与演练场", (1600, 1000))
            .with_min_size(960, 680)
            .with_title_bar_overlay(),
    )
}
