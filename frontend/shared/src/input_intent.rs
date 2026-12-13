//! 将 EUI 归一化事件转换为编辑器输入词汇的窄适配层。
//!
//! 编辑器视图通过这些适配值处理输入，不各自解释平台事件。
//! PointerIntent 仍保留按钮和修饰键信息，属于输入适配合同；
//! 最终应用用例使用的高层动作及设备绑定由 Host/Input 配置决定。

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

/// 输入适配层的指针快照，保留阶段、位置和归一化按钮信息，不是作品命令。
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

/// 输入适配层的滚轮位置与增量；不持有视图状态，也不直接修改作品。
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum ZoomShortcut {
    ZoomIn,
    ZoomOut,
    FitCanvas,
    ResetZoom,
}

#[allow(dead_code)]
pub fn zoom_shortcut(event: &UiEvent) -> Option<ZoomShortcut> {
    let UiEventKind::KeyState {
        key: input::UiInputKey::Character(ch),
        pressed: true,
        modifiers,
        ..
    } = &event.kind
    else {
        return None;
    };
    if modifiers.alt {
        return None;
    }
    if !(modifiers.command || modifiers.control) {
        if (modifiers.shift && ch == "1") || ch == "!" {
            return Some(ZoomShortcut::FitCanvas);
        }
        return None;
    }
    match ch.as_str() {
        "=" | "+" => Some(ZoomShortcut::ZoomIn),
        "-" | "_" => Some(ZoomShortcut::ZoomOut),
        "0" => Some(ZoomShortcut::FitCanvas),
        "1" => Some(ZoomShortcut::ResetZoom),
        _ => None,
    }
}

#[allow(dead_code)]
pub fn duplicate_shortcut(event: &UiEvent) -> bool {
    matches!(
        &event.kind,
        UiEventKind::KeyState {
            key: input::UiInputKey::Character(ch),
            pressed: true,
            modifiers,
            ..
        } if ch.eq_ignore_ascii_case("d")
            && (modifiers.command || modifiers.control)
            && !modifiers.alt
            && !modifiers.shift
    )
}

#[allow(dead_code)]
pub fn focus_shortcut(event: &UiEvent) -> bool {
    matches!(
        &event.kind,
        UiEventKind::KeyState {
            key: input::UiInputKey::Character(ch),
            pressed: true,
            modifiers,
            ..
        } if ch.eq_ignore_ascii_case("f")
            && !modifiers.command
            && !modifiers.control
            && !modifiers.alt
            && !modifiers.shift
    )
}

#[allow(dead_code)]
pub fn space_key_state(event: &UiEvent) -> Option<bool> {
    let UiEventKind::KeyState {
        key: input::UiInputKey::Space,
        pressed,
        ..
    } = &event.kind
    else {
        return None;
    };
    Some(*pressed)
}

#[allow(dead_code)]
pub fn is_focus_out(event: &UiEvent) -> bool {
    matches!(
        event.kind,
        UiEventKind::Focus(f) if f.kind == eui::UiFocusEventKind::Out
    )
}

/// 导航、操作进行中或窗口未聚焦时，不提供被动悬停探测位置。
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
