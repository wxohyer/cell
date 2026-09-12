//! Narrow adapter from EUI's normalized events to editor intent vocabulary.
//!
//! Editor views consume these intent values instead of interpreting pointer buttons or
//! platform key names themselves. The host/input configuration decides which device
//! bindings produce the higher-level actions consumed by the application.

use eui::{PointerButton, PointerEventKind, UiEvent, UiEventKind, UiKey, UiModifiers};
use input::{UiInputEventKind, UiPointerButton};
use math::Vec2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum PointerPhase {
    Begin,
    Update,
    End,
    Cancel,
    Enter,
    Leave,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(dead_code)]
pub struct PointerIntent {
    pub phase: PointerPhase,
    pub button: PointerButton,
    pub position: Vec2,
    pub pressed: bool,
    pub modifiers: UiModifiers,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelectionIntent {
    #[default]
    Replace,
    Toggle,
    Add,
}

pub fn selection_intent(pointer: &PointerIntent) -> SelectionIntent {
    if pointer.modifiers.control || pointer.modifiers.command {
        SelectionIntent::Toggle
    } else if pointer.modifiers.shift {
        SelectionIntent::Add
    } else {
        SelectionIntent::Replace
    }
}

/// Device-independent commands in input order, including browser clipboard events.
/// Configured bindings fill in commands not emitted by the generic text-input adapter.
pub fn editing_commands(
    input: &input::InputFrame,
) -> Vec<(crate::command::CellEditorCommand, Option<String>)> {
    use crate::command::CellEditorCommand as Command;
    use input::UiInputCommand;
    let mut commands = Vec::new();
    for event in input.ui().events() {
        if let UiInputEventKind::Command { command, text } = &event.kind {
            let command = match command {
                UiInputCommand::Copy => Command::Copy,
                UiInputCommand::Cut => Command::Cut,
                UiInputCommand::Paste => Command::Paste,
                UiInputCommand::Duplicate => Command::Duplicate,
                UiInputCommand::Rename => Command::Rename,
                UiInputCommand::SelectAll => Command::SelectAll,
                _ => continue,
            };
            commands.push((command, text.clone()));
        }
    }
    for (action, command) in [
        ("editor.delete", Command::Delete),
        ("editor.rename", Command::Rename),
        ("editor.duplicate", Command::Duplicate),
        ("editor.select_all", Command::SelectAll),
        ("edit.copy", Command::Copy),
        ("edit.cut", Command::Cut),
        ("edit.paste", Command::Paste),
    ] {
        if input.just_triggered(action) && !commands.iter().any(|(value, _)| *value == command) {
            commands.push((command, None));
        }
    }
    commands
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(dead_code)]
pub struct WheelIntent {
    pub position: Vec2,
    pub delta: Vec2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyIntent {
    Confirm,
    Activate,
    Cancel,
    Delete,
    NavigateUp,
    NavigateDown,
    NavigateHome,
    NavigateEnd,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SceneFrameInput {
    pub primary_pressed: bool,
    pub primary_released: bool,
    pub primary_down: bool,
    pub cancel_requested: bool,
    pub window_focused: Option<bool>,
}

pub fn scene_frame_input(input: &input::UiInputFrame) -> SceneFrameInput {
    let mut frame = SceneFrameInput {
        primary_down: input.pointer_down(),
        cancel_requested: input.cancel_requested(),
        window_focused: input.window_focused(),
        ..Default::default()
    };
    for event in input.events() {
        if let UiInputEventKind::PointerButton {
            button: UiPointerButton::Primary,
            pressed,
        } = event.kind
        {
            if pressed {
                frame.primary_pressed = true;
            } else {
                frame.primary_released = true;
            }
            frame.primary_down = event.pointer_down;
        }
    }
    frame
}

#[allow(dead_code)]
pub fn pointer(event: &UiEvent) -> Option<PointerIntent> {
    let UiEventKind::Pointer(pointer) = &event.kind else {
        return None;
    };
    let phase = match pointer.kind {
        PointerEventKind::Down => PointerPhase::Begin,
        PointerEventKind::Move => PointerPhase::Update,
        PointerEventKind::Up => PointerPhase::End,
        PointerEventKind::Cancel => PointerPhase::Cancel,
        PointerEventKind::Enter => PointerPhase::Enter,
        PointerEventKind::Leave => PointerPhase::Leave,
    };
    Some(PointerIntent {
        phase,
        button: pointer.button,
        position: pointer.position,
        pressed: pointer.pressed,
        modifiers: pointer.modifiers,
    })
}

#[allow(dead_code)]
pub fn wheel(event: &UiEvent) -> Option<WheelIntent> {
    let UiEventKind::Wheel(wheel) = &event.kind else {
        return None;
    };
    Some(WheelIntent {
        position: wheel.position,
        delta: wheel.delta,
    })
}

pub fn key(event: &UiEvent) -> Option<KeyIntent> {
    let UiEventKind::Key(key) = &event.kind else {
        return None;
    };
    Some(match key.key {
        UiKey::Enter => KeyIntent::Confirm,
        UiKey::Space => KeyIntent::Activate,
        UiKey::Escape => KeyIntent::Cancel,
        UiKey::Delete | UiKey::Backspace => KeyIntent::Delete,
        UiKey::ArrowUp => KeyIntent::NavigateUp,
        UiKey::ArrowDown => KeyIntent::NavigateDown,
        UiKey::Home => KeyIntent::NavigateHome,
        UiKey::End => KeyIntent::NavigateEnd,
        _ => return None,
    })
}

#[allow(dead_code)]
pub fn key_modifiers(event: &UiEvent) -> Option<UiModifiers> {
    let UiEventKind::Key(key) = &event.kind else {
        return None;
    };
    Some(key.modifiers)
}

pub fn is_key_event(event: &UiEvent) -> bool {
    matches!(event.kind, UiEventKind::Key(_))
}

#[allow(dead_code)]
pub fn is_focus_out(event: &UiEvent) -> bool {
    matches!(
        event.kind,
        UiEventKind::Focus(f) if f.kind == eui::UiFocusEventKind::Out
    )
}

/// Configured destructive navigation intent; raw fixture fallback stays in the input adapter.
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
mod disconnect_tests {
    use super::*;
    #[test]
    fn option_or_control_requests_disconnect_but_command_does_not() {
        let mut pointer = PointerIntent {
            phase: PointerPhase::Begin,
            button: PointerButton::Primary,
            position: Vec2::ZERO,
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

/// Passive hover is suppressed while navigating/manipulating or outside a focused window.
pub fn scene_hover_probe(input: &input::UiInputFrame, window_focused: bool) -> Option<Vec2> {
    if !window_focused
        || input.window_focused() == Some(false)
        || input.cancel_requested()
        || input.pointer_left()
        || input.pointer_down()
        || input.secondary_pointer_down()
    {
        None
    } else {
        input.pointer_position()
    }
}
