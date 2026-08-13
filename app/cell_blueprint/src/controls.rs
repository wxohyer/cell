//! Semantic input actions used by the Blueprint editor.
//!
//! Platform events are translated by `input::InputManager`; the editor only
//! observes these action names and the shared per-frame snapshot.

use input::{InputConfig, InputConfigError, InputManager};

const INPUT_CONFIG: &str = include_str!("../input.ron");

pub const PAN_POINTER: &str = "blueprint.canvas.pan_pointer";
pub const PAN_PIXEL_SCROLL: &str = "blueprint.canvas.pan_pixel_scroll";
pub const PAN_TRACKPAD: &str = "blueprint.canvas.pan_trackpad";
pub const ZOOM_WHEEL: &str = "blueprint.canvas.zoom_wheel";
pub const ZOOM_PINCH: &str = "blueprint.canvas.zoom_pinch";
pub const DISCONNECT_MODIFIER: &str = "blueprint.canvas.disconnect_modifier";
pub const RUN: &str = "blueprint.run";
pub const RESET_VIEW: &str = "blueprint.reset_view";
pub const CANCEL: &str = "blueprint.cancel";

/// Parses the same RON mapping on desktop and Web without runtime filesystem access.
pub fn input_config() -> Result<InputConfig, InputConfigError> {
    InputConfig::from_ron_str(INPUT_CONFIG)
}

pub fn configure(manager: &mut InputManager) -> Result<(), InputConfigError> {
    manager.apply_config(input_config()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blueprint_input_actions_form_a_valid_context() {
        let config = input_config().unwrap();
        assert_eq!(config.contexts.len(), 1);
        assert_eq!(config.contexts[0].name, "blueprint.editor");
        assert_eq!(config.contexts[0].actions.len(), 9);
        let configured = config.contexts[0]
            .action_configs()
            .map(|action| action.name.as_str())
            .collect::<Vec<_>>();
        for action in [
            PAN_POINTER,
            PAN_PIXEL_SCROLL,
            PAN_TRACKPAD,
            ZOOM_WHEEL,
            ZOOM_PINCH,
            DISCONNECT_MODIFIER,
            RUN,
            RESET_VIEW,
            CANCEL,
        ] {
            assert!(configured.contains(&action), "missing action {action}");
        }
    }
}
