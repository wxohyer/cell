//! [`super::UiFrame`] 输出的控件无关应用动作。

use super::WidgetId;
use uuid::Uuid;

/// 描述控件向应用报告的交互种类及编辑生命周期。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiActionKind {
    Pressed,
    Released,
    Activated,
    ContextRequested,
    /// 保留式值编辑租约开始；此动作本身不修改作品。
    EditStarted,
    /// 保留式值编辑租约在所有更新后确认最终值。
    EditConfirmed,
    /// 保留式值编辑租约取消，宿主必须丢弃待确认更新。
    EditCancelled,
    ValueChanged,
    Incremented,
    Decremented,
    SelectionChanged,
    Highlighted,
    Opened,
    Closed,
    CloseRequested,
    Submitted,
    Cleared,
    Confirmed,
    Cancelled,
    Dismissed,
    Completed,
    ViewChanged,
    Moved,
    Resized,
    Expanded,
    Collapsed,
    Custom,
}

/// 承载控件无关的动作数据，保留选择身份、区间与属性值的语义。
#[derive(Clone, Debug, PartialEq)]
pub enum UiActionValue {
    None,
    Bool(bool),
    Number(f64),
    /// 有序数值区间，在绑定间保留范围语义。
    Range {
        start: f64,
        end: f64,
    },
    Index(usize),
    Selection {
        index: usize,
        key: Option<UiSelectionKey>,
    },
    SelectionSet {
        keys: Vec<UiSelectionKey>,
        primary: Option<UiSelectionKey>,
    },
    Item {
        index: usize,
        id: Uuid,
        key: Option<String>,
    },
    Expansion {
        key: String,
        active_keys: Vec<String>,
    },
    Time {
        hour: u8,
        minute: u8,
        second: u8,
    },
    Date {
        year: u16,
        month: u8,
        day: u8,
    },
    CalendarPanel {
        year: u16,
        month: u8,
    },
    Color {
        rgba: [u8; 4],
        source: Option<UiColorSource>,
    },
    Message {
        id: u64,
        key: Option<String>,
        reason: Option<UiCloseReason>,
    },
    Property {
        key: String,
        value: UiPropertyValue,
    },
    DockSize {
        region: UiDockRegion,
        size: f32,
    },
    /// 按顺序排列的面板逻辑像素尺寸，只描述保留式布局结果；
    /// 不表示通用 UiValue 数组，也不直接写入作者文档。
    Splitter {
        separator: usize,
        sizes: Vec<f32>,
        collapsed: Vec<bool>,
    },
    OpenSource(UiOpenSource),
    Text(String),
    Widget(WidgetId),
}

/// 选择动作携带的应用稳定身份。
#[derive(Clone, Debug, PartialEq)]
pub enum UiSelectionKey {
    Text(String),
    StableId(Uuid),
}

/// 浮层打开状态变化的来源，不依赖具体控件。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiOpenSource {
    Trigger,
    Content,
    Outside,
    Escape,
    Programmatic,
}

/// 产生颜色值变化的编辑器语义部位。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiColorSource {
    Palette,
    Hue,
    Alpha,
    Format,
    Preset(usize),
    Clear,
}

/// 区分消息过期、用户关闭、队列淘汰与显式销毁。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiCloseReason {
    Expired,
    Dismissed,
    Evicted,
    Destroyed,
}

/// 标识停靠尺寸动作对应的视口边缘。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiDockRegion {
    Top,
    Bottom,
    Left,
    Right,
}

/// 承载属性编辑器向应用报告的类型化属性值。
#[derive(Clone, Debug, PartialEq)]
pub enum UiPropertyValue {
    Text(String),
    Number(f64),
    Boolean(bool),
    Vector2([f64; 2]),
    Vector3([f64; 3]),
    Choice {
        selected: usize,
        options: Vec<String>,
    },
    ReadOnly(String),
}

/// 将来源控件、动作种类和数据交付应用，并标记观察者必须脱敏的值。
#[derive(Clone, PartialEq)]
pub struct UiAction {
    pub source: WidgetId,
    pub kind: UiActionKind,
    pub value: UiActionValue,
    /// 可信业务代码可读取 `value`；诊断与外部观察者必须将其脱敏。
    pub sensitive: bool,
}

impl UiAction {
    /// 创建来自指定控件的动作，默认不携带数据且不标记敏感值。
    pub fn new(source: WidgetId, kind: UiActionKind) -> Self {
        Self {
            source,
            kind,
            value: UiActionValue::None,
            sensitive: false,
        }
    }

    /// 设置诊断与外部观察者是否必须脱敏该动作值。
    pub fn with_sensitive(mut self, sensitive: bool) -> Self {
        self.sensitive = sensitive;
        self
    }

    /// 附加类型化动作数据，不改变来源和动作种类。
    pub fn with_value(mut self, value: UiActionValue) -> Self {
        self.value = value;
        self
    }
}

impl std::fmt::Debug for UiAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut debug = f.debug_struct("UiAction");
        debug
            .field("source", &self.source)
            .field("kind", &self.kind);
        if self.sensitive {
            debug.field("value", &"<redacted>");
        } else {
            debug.field("value", &self.value);
        }
        debug.field("sensitive", &self.sensitive).finish()
    }
}
