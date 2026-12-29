/// 单个归一事件携带的文本编辑指令；由具体控件应用，不持有跨事件编辑缓冲。
#[derive(Clone, Debug, Default)]
pub struct TextEditState {
    /// 导航时扩展当前选择。
    pub extend_selection: bool,
    /// 按词粒度执行左右跳转或删除（macOS 为 Alt，Win/Linux 为 Ctrl）。
    pub word_motion: bool,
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
    /// 为列表类控件保留的纵向导航请求。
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
    /// 当前 IME 组合文本，仅为视觉状态，尚未提交为正文。
    pub preedit: Option<String>,
    /// 当前 IME 组合文本内的光标区间。
    pub preedit_cursor: Option<(usize, usize)>,
    /// 将当前选中文本复制到平台剪贴板。
    pub copy: bool,
    /// 复制并删除当前选中文本。
    pub cut: bool,
    /// 宿主为 Paste 命令提供的剪贴板文本。
    pub paste: Option<String>,
    /// 原生粘贴负载尚未到达时，请求宿主读取剪贴板。
    pub paste_requested: bool,
    /// 请求局部输入缓冲撤销（不代表应用级作品 Undo）。
    pub undo: bool,
    /// 请求局部输入缓冲重做（不代表应用级作品 Redo）。
    pub redo: bool,
}
