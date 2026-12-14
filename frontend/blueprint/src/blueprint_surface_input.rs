//! Host keyboard/shortcut intent routing for the Blueprint canvas surface.

use super::State;
use crate::input_intent as editor_input;
use eui::UiEvent;

/// Host 输入路由提供的画布动作状态，用于接入通用作者快捷操作。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlueprintInputActions {
    /// 作者快捷键归应用管理，独立视图夹具保留本地路由。
    pub author_shortcuts_managed: bool,
    pub disconnect: bool,
    /// Host 按当前有序主指针边沿解释的创建节点意图。
    pub spawn_node: Option<blueprint_editor::NodeTemplate>,
    /// Host 按当前有序键盘边沿解释的加注释意图。
    pub create_comment: bool,
    pub focus_selection: bool,
    /// Input 提供的无歧义修饰键配置；在窄适配器按当前指针事件求值。
    pub disconnect_modifiers: Option<eui::UiModifiers>,
    pub confirm: bool,
    pub cancel: bool,
    pub delete: bool,
    pub navigate_up: bool,
    pub navigate_down: bool,
    pub navigate_home: bool,
    pub navigate_end: bool,
}

#[derive(Clone, Copy)]
pub(super) enum BlueprintKeyAction {
    Confirm,
    Cancel,
    Delete,
    NavigateUp,
    NavigateDown,
    NavigateHome,
    NavigateEnd,
}

pub(super) fn key_action(s: &State, event: &UiEvent, action: BlueprintKeyAction) -> bool {
    let Some(key) = editor_input::key(event) else {
        return false;
    };
    let configured = match action {
        BlueprintKeyAction::Confirm => s.input_actions.confirm,
        BlueprintKeyAction::Cancel => s.input_actions.cancel,
        BlueprintKeyAction::Delete => s.input_actions.delete,
        BlueprintKeyAction::NavigateUp => s.input_actions.navigate_up,
        BlueprintKeyAction::NavigateDown => s.input_actions.navigate_down,
        BlueprintKeyAction::NavigateHome => s.input_actions.navigate_home,
        BlueprintKeyAction::NavigateEnd => s.input_actions.navigate_end,
    };
    if configured {
        return true;
    }
    #[cfg(test)]
    return matches!(
        (action, key),
        (
            BlueprintKeyAction::Confirm,
            editor_input::KeyIntent::Confirm
        ) | (BlueprintKeyAction::Cancel, editor_input::KeyIntent::Cancel)
            | (BlueprintKeyAction::Delete, editor_input::KeyIntent::Delete)
            | (
                BlueprintKeyAction::NavigateUp,
                editor_input::KeyIntent::NavigateUp
            )
            | (
                BlueprintKeyAction::NavigateDown,
                editor_input::KeyIntent::NavigateDown
            )
            | (
                BlueprintKeyAction::NavigateHome,
                editor_input::KeyIntent::NavigateHome
            )
            | (
                BlueprintKeyAction::NavigateEnd,
                editor_input::KeyIntent::NavigateEnd
            )
    );
    #[cfg(not(test))]
    let _ = key;
    #[cfg(not(test))]
    false
}
