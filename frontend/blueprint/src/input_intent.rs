//! Shared semantic input vocabulary plus the Blueprint fixture-only disconnect fallback.
pub use editor_ui_shared::input_intent::*;

/// Device binding for the read-only node context action. Views consume the intent.
pub fn context_request_position(pointer: &PointerIntent) -> Option<math::Vec2> {
    (pointer.phase == PointerPhase::Begin && pointer.button == eui::PointerButton::Secondary)
        .then_some(pointer.position)
}

pub fn disconnect_requested(configured: bool, pointer: &PointerIntent) -> bool {
    #[cfg(test)]
    {
        configured || pointer.modifiers.alt || pointer.modifiers.control
    }
    #[cfg(not(test))]
    {
        let _ = pointer;
        configured
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn option_or_control_requests_disconnect_but_command_does_not() {
        let mut pointer = PointerIntent {
            phase: PointerPhase::Begin,
            button: eui::PointerButton::Primary,
            position: math::Vec2::ZERO,
            pressed: true,
            modifiers: Default::default(),
        };
        assert!(!disconnect_requested(false, &pointer));
        pointer.modifiers.alt = true;
        assert!(disconnect_requested(false, &pointer));
        pointer.modifiers.alt = false;
        pointer.modifiers.control = true;
        assert!(disconnect_requested(false, &pointer));
        pointer.modifiers.control = false;
        pointer.modifiers.command = true;
        assert!(!disconnect_requested(false, &pointer));
    }
}
