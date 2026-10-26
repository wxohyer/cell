//! 所有保留控件共享的类型擦除交互输出。

use crate::widgets::{CursorIcon, UiAction};

/// 控件产生的一次保留交互更新结果；汇集 Action 与宿主服务请求，
/// 不拥有场景焦点、剪贴板或作品状态。
#[derive(Clone, Debug, Default)]
pub struct WidgetUpdate {
    pub actions: Vec<UiAction>,
    pub focus_requested: bool,
    pub clipboard_text: Option<String>,
    pub clipboard_intents: Vec<crate::ClipboardIntent>,
    /// 交互改变期望尺寸后，请求本帧再次布局。
    pub layout_requested: bool,
    /// 当前指针下的控件请求的平台光标。
    pub cursor_icon: Option<CursorIcon>,
}

impl WidgetUpdate {
    pub fn with_action(mut self, action: UiAction) -> Self {
        self.actions.push(action);
        self
    }
}
