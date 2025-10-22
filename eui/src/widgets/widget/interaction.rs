use super::{pointer_state::PointerState, text_edit_state::TextEditState};

/// 控件更新交互时使用的统一结构。
#[derive(Clone, Debug, Default)]
pub struct WidgetInteraction {
    pub pointer: Option<PointerState>,
    pub focus: bool,
    pub activate: bool,
    pub text_edit: Option<TextEditState>,
}
