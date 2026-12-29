use crate::widgets::focus::FocusOrigin;

use super::{
    pointer_event::{PointerButton, PointerEventKind},
    pointer_state::PointerState,
    text_edit_state::TextEditState,
    ui_event::{UiCommand, UiEvent, UiEventKind, UiFocusEventKind, UiKey},
};

/// 保留控件状态机共享的单事件归一快照；不累计跨事件输入。
#[derive(Clone, Debug, Default)]
pub struct EventState {
    pub pointer: Option<PointerState>,
    /// 用于编辑和激活的逻辑键盘焦点。
    pub focus: bool,
    /// 当前输入方式下是否应绘制焦点提示。
    pub focus_visible: bool,
    pub activate: bool,
    pub text_edit: Option<TextEditState>,
}

impl EventState {
    /// 将单个路由事件转换为通用保留状态表示。
    pub fn from_event(event: &UiEvent, focused: bool, focus_visible: bool) -> Option<Self> {
        let mut interaction = Self {
            focus: focused,
            focus_visible: focused && focus_visible,
            ..Self::default()
        };
        match &event.kind {
            UiEventKind::Frame { .. }
            | UiEventKind::Zoom { .. }
            | UiEventKind::TouchpadScroll { .. }
            | UiEventKind::Keypad { .. }
            | UiEventKind::KeyState { .. }
            | UiEventKind::Modifiers(_) => {
                return None;
            }
            UiEventKind::Pointer(pointer) if pointer.button != PointerButton::Primary => {
                return None;
            }
            UiEventKind::Pointer(pointer) => match pointer.kind {
                // Enter 是路由边界通知，不构成保留输入事务；
                // 后续 Down／Move 携带相同位置。
                PointerEventKind::Enter => return None,
                PointerEventKind::Down | PointerEventKind::Move => {
                    interaction.pointer = Some(PointerState {
                        position: pointer.position,
                        pressed: pointer.pressed || pointer.kind == PointerEventKind::Down,
                        released: false,
                    });
                }
                PointerEventKind::Up => {
                    interaction.pointer = Some(PointerState {
                        position: pointer.position,
                        pressed: false,
                        released: true,
                    });
                }
                PointerEventKind::Leave | PointerEventKind::Cancel => {}
            },
            UiEventKind::Key(key) => {
                let word_motion = if cfg!(target_os = "macos") {
                    key.modifiers.alt
                } else {
                    key.modifiers.control
                };
                match key.key {
                // 取消由 Overlay Manager 或控件直接实现的路由处理器负责。
                UiKey::Escape | UiKey::PageUp | UiKey::PageDown => return None,
                UiKey::Enter => {
                    interaction.text_edit = Some(TextEditState {
                        submit: true,
                        ..TextEditState::default()
                    });
                }
                UiKey::Space => interaction.activate = true,
                UiKey::Backspace => {
                    interaction.text_edit = Some(TextEditState {
                        word_motion,
                        backspace: key.repeat_count as usize,
                        ..TextEditState::default()
                    });
                }
                UiKey::Delete => {
                    interaction.text_edit = Some(TextEditState {
                        word_motion,
                        delete: key.repeat_count as usize,
                        ..TextEditState::default()
                    });
                }
                UiKey::ArrowLeft => {
                    interaction.text_edit = Some(TextEditState {
                        extend_selection: key.modifiers.shift,
                        word_motion,
                        move_left: key.repeat_count as usize,
                        ..TextEditState::default()
                    });
                }
                UiKey::ArrowRight => {
                    interaction.text_edit = Some(TextEditState {
                        extend_selection: key.modifiers.shift,
                        word_motion,
                        move_right: key.repeat_count as usize,
                        ..TextEditState::default()
                    });
                }
                UiKey::ArrowUp => {
                    interaction.text_edit = Some(TextEditState {
                        extend_selection: key.modifiers.shift,
                        move_up: key.repeat_count as usize,
                        ..TextEditState::default()
                    });
                }
                UiKey::ArrowDown => {
                    interaction.text_edit = Some(TextEditState {
                        extend_selection: key.modifiers.shift,
                        move_down: key.repeat_count as usize,
                        ..TextEditState::default()
                    });
                }
                UiKey::Home => {
                    interaction.text_edit = Some(TextEditState {
                        extend_selection: key.modifiers.shift,
                        move_to_start: true,
                        ..TextEditState::default()
                    });
                }
                UiKey::End => {
                    interaction.text_edit = Some(TextEditState {
                        extend_selection: key.modifiers.shift,
                        move_to_end: true,
                        ..TextEditState::default()
                    });
                }
                }
            }
            UiEventKind::Text(text) => {
                interaction.text_edit = Some(TextEditState {
                    insert: Some(text.text.clone()),
                    ..TextEditState::default()
                });
            }
            UiEventKind::Ime(ime) => {
                interaction.text_edit = Some(TextEditState {
                    preedit: Some(ime.preedit.clone()),
                    preedit_cursor: ime.cursor,
                    ..TextEditState::default()
                });
            }
            UiEventKind::Command(command) => {
                interaction.text_edit = Some(match command.command {
                    UiCommand::SelectAll => TextEditState {
                        select_all: true,
                        ..TextEditState::default()
                    },
                    UiCommand::Copy => TextEditState {
                        copy: true,
                        ..TextEditState::default()
                    },
                    UiCommand::Cut => TextEditState {
                        cut: true,
                        ..TextEditState::default()
                    },
                    UiCommand::Paste => TextEditState {
                        paste_requested: true,
                        insert: command.text.clone(),
                        paste: command.text.clone(),
                        ..TextEditState::default()
                    },
                    UiCommand::Undo => TextEditState {
                        undo: true,
                        ..TextEditState::default()
                    },
                    UiCommand::Redo => TextEditState {
                        redo: true,
                        ..TextEditState::default()
                    },
                });
            }
            UiEventKind::Focus(focus) => {
                interaction.focus = focus.kind == UiFocusEventKind::In;
                interaction.focus_visible =
                    interaction.focus && focus.origin == FocusOrigin::Keyboard;
            }
            UiEventKind::FocusNavigation(_) => return None,
            UiEventKind::Wheel(_) => {}
        }
        Some(interaction)
    }
}
