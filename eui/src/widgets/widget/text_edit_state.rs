/// 描述文本输入控件在一帧内的编辑指令。
#[derive(Clone, Debug, Default)]
pub struct TextEditState {
    /// Extend the current selection while navigating.
    pub extend_selection: bool,
    /// 新插入的文本（处理连续输入）。
    pub insert: Option<String>,
    /// 需要执行的退格次数。
    pub backspace: usize,
    /// 需要执行的删除次数。
    pub delete: usize,
    /// 光标向左移动的步数。
    pub move_left: usize,
    /// 光标向右移动的步数。
    pub move_right: usize,
    /// Vertical navigation requests retained for list-like controls.
    pub move_up: usize,
    pub move_down: usize,
    /// 是否将光标移动到文本起始。
    pub move_to_start: bool,
    /// 是否将光标移动到文本末尾。
    pub move_to_end: bool,
    /// 是否选中全部文本（macOS 上通常对应 Command+A）。
    pub select_all: bool,
    /// 是否提交当前文本内容（通常对应 Enter）。
    pub submit: bool,
    /// Current IME composition. This is visual state and is not committed text.
    pub preedit: Option<String>,
    /// Cursor range within the current IME composition.
    pub preedit_cursor: Option<(usize, usize)>,
    /// Copies the current selection to the platform clipboard.
    pub copy: bool,
    /// Copies and removes the current selection.
    pub cut: bool,
    /// Host-supplied clipboard text for a Paste command.
    pub paste: Option<String>,
    /// Requests a host read when no native paste payload has arrived.
    pub paste_requested: bool,
}
