//! Narrow adapter from EUI's normalized events to editor intent vocabulary.
//!
//! Editor views consume these intent values instead of interpreting pointer buttons or
//! platform key names themselves. The host/input configuration decides which device
//! bindings produce the higher-level actions consumed by the application.

use eui::{PointerButton, PointerEventKind, UiEvent, UiEventKind, UiKey, UiModifiers};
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
