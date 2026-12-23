use std::collections::BTreeMap;

use animation::{Easing, Transition};
use eui::{
    DeclarativeUi, FontAtlas, UiActionKind, UiFrame, UiRuntime, UiValue, WidgetFactoryRegistry,
};
use eui_winit::{EuiApplication, FrameOutput};
use math::{Color32, Vec2};

const SHOWCASE_XML: &str = include_str!("../ui/animation_showcase.eui.xml");
const SHOWCASE_CSS: &str = include_str!("../ui/animation_showcase.eui.css");
const INITIAL_SIZE: Vec2 = Vec2::new(960.0, 620.0);
const DURATION_SECONDS: f32 = 1.2;

pub struct AnimationShowcase {
    declarative: DeclarativeUi,
    transition: Transition<f32>,
}

impl AnimationShowcase {
    pub fn new() -> Self {
        Self::new_with_size(INITIAL_SIZE)
    }

    fn new_with_size(_size: Vec2) -> Self {
        let declarative = DeclarativeUi::new(
            SHOWCASE_XML,
            SHOWCASE_CSS,
            &WidgetFactoryRegistry::new(),
            default_view_model(),
            Color32::from_rgb(15, 18, 24),
            FontAtlas::default(),
        )
        .expect("failed to build animation showcase");

        Self {
            declarative,
            transition: Transition::new(0.0),
        }
    }

    fn execute(&mut self, command: &str) -> bool {
        match command {
            "play-forward" => {
                self.transition
                    .retarget(100.0, DURATION_SECONDS, Easing::CubicOut);
                self.set_state("播放中 · CubicOut · 0 → 100");
                true
            }
            "play-reverse" => {
                self.transition
                    .retarget(0.0, DURATION_SECONDS, Easing::CubicInOut);
                self.set_state("播放中 · CubicInOut · 当前值 → 0");
                true
            }
            "restart" => {
                self.transition.snap_to(0.0);
                self.transition
                    .retarget(100.0, DURATION_SECONDS, Easing::CubicOut);
                self.sync_view_model();
                self.set_state("已重播 · CubicOut · 0 → 100");
                true
            }
            _ => false,
        }
    }

    fn advance(&mut self, delta_seconds: f32) -> bool {
        let was_active = self.transition.is_active();
        let changed = self.transition.advance(delta_seconds);
        if changed {
            self.sync_view_model();
        }
        if was_active && !self.transition.is_active() {
            self.set_state("完成 · animation 已把精确目标值写回宿主状态");
        }
        changed
    }

    fn sync_view_model(&mut self) {
        let value = self.transition.value();
        self.declarative
            .view_model_mut()
            .insert("animation.progress".into(), UiValue::Number(value as f64));
        self.declarative.view_model_mut().insert(
            "animation.value".into(),
            UiValue::Text(format!("{value:05.1}%")),
        );
    }

    fn set_state(&mut self, state: impl Into<String>) {
        self.declarative
            .view_model_mut()
            .insert("animation.state".into(), UiValue::Text(state.into()));
    }
}

impl EuiApplication for AnimationShowcase {
    fn init() -> Self {
        Self::new()
    }

    fn runtime(&self) -> &UiRuntime {
        self.declarative.runtime()
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.declarative.runtime_mut()
    }

    fn needs_continuous_redraw(&self) -> bool {
        self.transition.is_active()
    }

    fn update(&mut self, input: &eui::UiInputFrame, size: Vec2) -> UiFrame {
        if self.advance(input.delta_seconds()) {
            self.declarative.apply_bindings();
        }
        self.declarative
            .runtime_mut()
            .update_with_input(size, input)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let mut changed = self.declarative.capture_bindings(&frame);

        for action in &frame.actions {
            if action.kind == UiActionKind::Activated
                && let Some(command) = self
                    .declarative
                    .command_for(action.source)
                    .map(str::to_owned)
            {
                changed |= self.execute(&command);
            }
        }

        let mesh_changed = changed || frame.mesh_changed;
        let (mesh, overlay_mesh) = if changed {
            self.declarative.apply_bindings();
            self.declarative.runtime_mut().render_split(size)
        } else {
            (frame.mesh, frame.overlay_mesh)
        };
        FrameOutput::with_overlay(mesh, overlay_mesh, mesh_changed)
    }
}

fn default_view_model() -> BTreeMap<String, UiValue> {
    BTreeMap::from([
        ("animation.progress".into(), UiValue::Number(0.0)),
        ("animation.value".into(), UiValue::Text("000.0%".into())),
        (
            "animation.state".into(),
            UiValue::Text("就绪 · 点击正向播放开始补间".into()),
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn showcase_builds_and_renders_visible_content() {
        let mut showcase = AnimationShowcase::new_with_size(INITIAL_SIZE);
        let mesh = showcase.declarative.runtime_mut().render(INITIAL_SIZE);
        assert!(!mesh.vertices.is_empty() || !mesh.glyphs.is_empty());
    }

    #[test]
    fn play_command_drives_animation_and_updates_binding_model() {
        let mut showcase = AnimationShowcase::new_with_size(INITIAL_SIZE);
        assert!(showcase.execute("play-forward"));
        assert!(showcase.needs_continuous_redraw());
        assert!(showcase.advance(DURATION_SECONDS));
        assert_eq!(showcase.transition.value(), 100.0);
        assert!(!showcase.needs_continuous_redraw());
        assert_eq!(
            showcase.declarative.view_model().get("animation.progress"),
            Some(&UiValue::Number(100.0))
        );
    }

    #[test]
    fn reverse_retargets_from_the_current_sample() {
        let mut showcase = AnimationShowcase::new_with_size(INITIAL_SIZE);
        showcase.execute("play-forward");
        showcase.advance(DURATION_SECONDS / 2.0);
        let current = showcase.transition.value();
        showcase.execute("play-reverse");
        assert_eq!(showcase.transition.value(), current);
        assert_eq!(showcase.transition.target(), 0.0);
    }
}
