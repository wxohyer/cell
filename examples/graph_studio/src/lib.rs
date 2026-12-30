//! Standalone debug & benchmark studio for `graph_canvas` (zero blueprint/db/vm dependencies).

use eui::{Label, Theme, UiFrame, UiRuntime, UiScene};
use eui_winit::{EuiApplication, FrameOutput, WindowSpec, run_app};
use graph_canvas::{GridStyleTokens, WireQualityConfig, WireStyleTokens};
use math::Vec2;

pub struct GraphStudioApp {
    runtime: UiRuntime,
    wire_style: WireStyleTokens,
    wire_quality: WireQualityConfig,
    grid_style: GridStyleTokens,
}

impl EuiApplication for GraphStudioApp {
    fn init() -> Self {
        let mut scene = UiScene::new(Label::new("Graph Studio — graph_canvas standalone host"));
        let _ = scene.set_theme(Theme::dark());
        let runtime = UiRuntime::new(scene);
        Self {
            runtime,
            wire_style: WireStyleTokens::dark(),
            wire_quality: WireQualityConfig::high(),
            grid_style: GridStyleTokens::dark(),
        }
    }

    fn runtime(&self) -> &UiRuntime {
        &self.runtime
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        &mut self.runtime
    }

    fn process_frame(&mut self, frame: UiFrame, _size: Vec2) -> FrameOutput {
        FrameOutput::with_overlay(frame.mesh, frame.overlay_mesh, frame.mesh_changed)
    }
}

impl GraphStudioApp {
    pub fn wire_style(&self) -> &WireStyleTokens {
        &self.wire_style
    }

    pub fn wire_quality(&self) -> &WireQualityConfig {
        &self.wire_quality
    }

    pub fn grid_style(&self) -> &GridStyleTokens {
        &self.grid_style
    }
}

pub fn run() -> anyhow::Result<()> {
    run_app::<GraphStudioApp>(
        WindowSpec::new("Graph Studio — graph_canvas 调试与压测台", (1480, 920))
            .with_min_size(960, 640)
            .with_title_bar_overlay(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_tokens_align_with_theme() {
        let dark = WireStyleTokens::dark().to_uniform(0.0);
        let light = WireStyleTokens::light().to_uniform(0.0);
        assert_eq!(dark.style_flags[2], 0.0);
        assert_eq!(light.style_flags[2], 1.0);
    }
}
