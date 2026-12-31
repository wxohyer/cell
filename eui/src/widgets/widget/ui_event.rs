use input::UiModifiers;
use math::Vec2;

use crate::widgets::focus::FocusOrigin;

use super::{pointer_event::PointerEvent, widget_id::WidgetId};

/// 具有保留式 UI 语义的平台无关按键。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiKey {
    Escape,
    Enter,
    Space,
    Backspace,
    Delete,
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    ArrowDown,
    Home,
    End,
    PageUp,
    PageDown,
}

/// 归一按键事件快照，保存按键、重复次数和修饰键，不读取平台键盘状态。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UiKeyEvent {
    pub key: UiKey,
    pub repeat_count: u32,
    pub modifiers: UiModifiers,
}

/// 逻辑像素滚轮输入快照，携带位置与双轴增量。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiWheelEvent {
    pub position: Vec2,
    pub delta: Vec2,
}

/// 已提交的文本输入负载；与尚未提交的 IME 组合文本分离。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UiTextEvent {
    pub text: String,
}

/// 当前 IME 组合文本及其可选光标范围，不表示已提交正文。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UiImeEvent {
    pub preedit: String,
    pub cursor: Option<(usize, usize)>,
}

/// 控件逻辑焦点进入或退出的通知类型。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiFocusEventKind {
    In,
    Out,
}

/// 焦点变化快照，同时记录变化方向和焦点来源。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UiFocusEvent {
    pub kind: UiFocusEventKind,
    pub origin: FocusOrigin,
}

/// 平台无关的通用文本编辑命令，不属于领域作品命令。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiCommand {
    SelectAll,
    Copy,
    Cut,
    Paste,
    /// 局部输入缓冲撤销（不代表应用级作品 Undo）。
    Undo,
    /// 局部输入缓冲重做（不代表应用级作品 Redo）。
    Redo,
}

/// 文本编辑命令负载；Paste 可携带宿主读取的文本，否则由后续剪贴板协议补齐。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UiCommandEvent {
    pub command: UiCommand,
    /// 宿主为 Paste 提供的文本；其他命令留空。
    pub text: Option<String>,
}

/// UI 事件类型的统一枚举。
#[derive(Clone, Debug, PartialEq)]
pub enum UiEventKind {
    Pointer(PointerEvent),
    Wheel(UiWheelEvent),
    /// 精确滚动可作为双指手势，未被控件接收时回退为普通滚动。
    TouchpadScroll {
        position: Vec2,
        delta: Vec2,
        modifiers: UiModifiers,
    },
    /// 锚定于逻辑像素位置的语义缩放；factor 必须有限且为正数。
    Zoom {
        position: Vec2,
        factor: f64,
    },
    /// 设备无关的键盘焦点导航，在外围导航前优先委托。
    FocusNavigation(input::UiFocusNavigation),
    Key(UiKeyEvent),
    /// 小键盘的物理位置供快捷键使用，文本输入仍从原来的事件取得字符。
    Keypad {
        key: input::UiKeypadKey,
        modifiers: UiModifiers,
        repeat: bool,
    },
    /// 有序字符按键边沿、命名键释放及激活／导航键（Enter、Space、方向键、Home／End、PageUp／PageDown）重复元数据。
    /// 命名键按下激活仍经 Key，文本编辑仍经 Text／IME；
    /// 领域用例不得直接消费这些低层 UI 通知。
    KeyState {
        key: input::UiInputKey,
        pressed: bool,
        repeat: bool,
        modifiers: UiModifiers,
    },
    Modifiers(UiModifiers),
    Text(UiTextEvent),
    Ime(UiImeEvent),
    Focus(UiFocusEvent),
    Command(UiCommandEvent),
    /// 每帧推进动画与计时器的统一事件。
    Frame {
        delta_seconds: f32,
    },
}

/// UI 事件对象，记录事件类型与目标控件。
#[derive(Clone, Debug, PartialEq)]
pub struct UiEvent {
    pub kind: UiEventKind,
    pub target: WidgetId,
}
