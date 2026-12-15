//! Shell-specific input command routing and Scene frame policy.
pub use editor_ui_shared::input_intent::*;
use input::{UiInputEventKind, UiPointerButton};

/// 保持像素滚动累计距离与缩放比例的对应关系，避免批次大小改变缩放速度。
pub fn canvas_scroll_zoom_factor(delta: f32) -> f32 {
    (delta * 0.003).clamp(-4., 4.).exp()
}

pub struct EditingCommand {
    pub command: crate::command::CellEditorCommand,
    pub delivered_text: Option<String>,
    /// Pointer sample from the command itself, before later events in this batch.
    pub position: Option<math::Vec2>,
}

/// Device-independent commands in input order, including browser clipboard events.
/// Configured bindings fill in commands not emitted by the generic text-input adapter.
pub fn editing_commands(input: &input::InputFrame) -> Vec<EditingCommand> {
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
            commands.push(EditingCommand {
                command,
                delivered_text: text.clone(),
                position: event.pointer_position,
            });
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
        if input.just_triggered(action) && !commands.iter().any(|edit| edit.command == command) {
            commands.push(EditingCommand {
                command,
                delivered_text: None,
                position: input.pointer_position(),
            });
        }
    }
    commands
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
