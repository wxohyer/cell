//! Semantic input actions used by the Blueprint editor.
//!
//! Platform events are translated by `input::InputManager`; the editor only
//! observes these action names and the shared per-frame snapshot.

use input::{ActionConfig, ActionKind, BindingConfig, ContextConfig, InputConfig, ScrollUnit};

pub const PAN_POINTER: &str = "blueprint.canvas.pan_pointer";
pub const PAN_PIXEL_SCROLL: &str = "blueprint.canvas.pan_pixel_scroll";
pub const PAN_TRACKPAD: &str = "blueprint.canvas.pan_trackpad";
pub const ZOOM_WHEEL: &str = "blueprint.canvas.zoom_wheel";
pub const ZOOM_PINCH: &str = "blueprint.canvas.zoom_pinch";
pub const DISCONNECT_MODIFIER: &str = "blueprint.canvas.disconnect_modifier";
pub const RUN: &str = "blueprint.run";
pub const RESET_VIEW: &str = "blueprint.reset_view";
pub const CANCEL: &str = "blueprint.cancel";

pub fn input_config() -> InputConfig {
    let editor = ContextConfig::new("blueprint.editor")
        .with_priority(100)
        .with_action(
            ActionConfig::new(PAN_POINTER, ActionKind::Axis2D)
                .with_binding(BindingConfig::PointerDelta {
                    button: Some("Right".into()),
                    sensitivity: 1.0,
                })
                .with_binding(BindingConfig::PointerDelta {
                    button: Some("Middle".into()),
                    sensitivity: 1.0,
                }),
        )
        .with_action(
            ActionConfig::new(PAN_PIXEL_SCROLL, ActionKind::Axis2D).with_binding(
                BindingConfig::PointerScroll {
                    unit: ScrollUnit::Pixel,
                    sensitivity: 1.0,
                },
            ),
        )
        .with_action(
            ActionConfig::new(PAN_TRACKPAD, ActionKind::Axis2D)
                .with_binding(BindingConfig::TouchpadSwipe { sensitivity: 1.0 }),
        )
        .with_action(
            ActionConfig::new(ZOOM_WHEEL, ActionKind::Axis1D).with_binding(
                BindingConfig::PointerScroll {
                    unit: ScrollUnit::Line,
                    sensitivity: 1.0,
                },
            ),
        )
        .with_action(
            ActionConfig::new(ZOOM_PINCH, ActionKind::Axis1D)
                .with_binding(BindingConfig::TouchpadPinch { sensitivity: 1.0 }),
        )
        .with_action(
            ActionConfig::new(DISCONNECT_MODIFIER, ActionKind::Digital)
                .with_binding(keyboard("AltLeft"))
                .with_binding(keyboard("AltRight")),
        )
        .with_action(ActionConfig::new(RUN, ActionKind::Digital).with_binding(keyboard("Space")))
        .with_action(
            ActionConfig::new(RESET_VIEW, ActionKind::Digital).with_binding(keyboard("Digit0")),
        )
        .with_action(
            ActionConfig::new(CANCEL, ActionKind::Digital).with_binding(keyboard("Escape")),
        );

    InputConfig {
        contexts: vec![editor],
    }
}

fn keyboard(key: &str) -> BindingConfig {
    BindingConfig::Keyboard {
        key: key.into(),
        scale: 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blueprint_input_actions_form_a_valid_context() {
        input_config().validate().unwrap();
    }
}
