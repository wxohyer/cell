//! 所有控件共享的保留状态与辅助功能语义。

use math::Rect;

use super::{WidgetId, WidgetInvalidation};

/// 控件参与布局、绘制、命中测试和语义的可见性策略。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WidgetVisibility {
    /// 控件参与全部 UI 阶段。
    #[default]
    Visible,
    /// 保留布局占位，但不参与绘制、输入、焦点和语义。
    Hidden,
    /// 控件及其布局占位退出活动树；保留对象仍可由完整子树遍历访问。
    Collapsed,
}

impl WidgetVisibility {
    pub fn is_visible(self) -> bool {
        self == Self::Visible
    }

    pub fn participates_in_layout(self) -> bool {
        self != Self::Collapsed
    }
}

/// 声明子节点是否占据父级正常布局流的空间。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LayoutParticipation {
    #[default]
    Flow,
    Overlay,
}

/// 控件进入全局键盘焦点链的方式。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FocusPolicy {
    /// 控件不拥有键盘焦点。
    #[default]
    None,
    /// 指针交互可聚焦该控件，顺序导航跳过它。
    Click,
    /// 顺序导航可聚焦该控件。
    Tab,
    /// 指针和顺序键盘导航均可聚焦该控件。
    Strong,
}

impl FocusPolicy {
    pub fn accepts_pointer(self) -> bool {
        matches!(self, Self::Click | Self::Strong)
    }

    pub fn accepts_tab(self) -> bool {
        matches!(self, Self::Tab | Self::Strong)
    }

    pub fn accepts_programmatic(self) -> bool {
        self != Self::None
    }
}

/// 激活动作是否隐式转移键盘焦点；显式 Focus 请求和顺序键盘导航不受此策略控制。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ActivationFocusPolicy {
    #[default]
    Default,
    Preserve,
    /// 仅在本控件自身命中时，按指针位置判断是否保留焦点。
    TargetPosition,
}

/// 用于构建辅助功能语义树的平台无关角色。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SemanticsRole {
    #[default]
    Generic,
    Group,
    Button,
    CheckBox,
    RadioButton,
    Switch,
    Slider,
    SpinButton,
    Text,
    TextInput,
    ComboBox,
    List,
    ListItem,
    Tree,
    TreeItem,
    TabList,
    Tab,
    Menu,
    MenuItem,
    Dialog,
    Alert,
    ProgressIndicator,
    Separator,
}

/// 辅助功能公开的三态选中值，包含独立的混合状态。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CheckedState {
    False,
    True,
    Mixed,
}

/// 单个保留控件的平台无关辅助功能快照，持有观察值而不接管控件状态。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WidgetSemantics {
    pub role: SemanticsRole,
    pub label: Option<String>,
    pub description: Option<String>,
    pub value: Option<String>,
    pub checked: Option<CheckedState>,
    pub selected: Option<bool>,
    pub expanded: Option<bool>,
    /// 受保护的可编辑内容；不得向观察者暴露值或文本选择。
    pub sensitive: bool,
    pub read_only: bool,
    pub required: bool,
    /// 当前输入或状态是否校验失败。
    pub invalid: bool,
    /// 校验失败时的错误说明文案。
    pub error_message: Option<String>,
    /// 控件是否处于加载或忙状态。
    pub busy: bool,
    /// 数值控件下限（`Slider`、`InputNumber`、`ProgressBar` 等）。
    pub value_min: Option<f64>,
    /// 数值控件上限。
    pub value_max: Option<f64>,
    /// 数值控件步进。
    pub value_step: Option<f64>,
    pub actions: Vec<crate::SemanticsActionKind>,
    /// 可编辑文本中的 UTF-8 字节偏移。
    pub text_selection: Option<(usize, usize)>,
    /// 可编辑文本的逐行逻辑几何运行段（供原生无障碍计算逐字/选区包围盒）。
    pub text_runs: Vec<SemanticsTextRun>,
}

/// 文本编辑控件单行语义运行段，提供与渲染一致的字符位置与宽度（相对控件 `bounds.min`）。
#[derive(Clone, Debug, PartialEq)]
pub struct SemanticsTextRun {
    /// 本行在 `WidgetSemantics::value` 中的 UTF-8 字节范围 `[start, end)`。
    pub byte_range: (usize, usize),
    /// 本行相对控件 `bounds.min` 的局部包围盒。
    pub bounds: Rect,
    /// 本行内每个字符（按 `value[start..end].chars()`）相对 `bounds.min.x` 的起始 x 偏移。
    pub character_positions: Vec<f32>,
    /// 本行内每个字符对应的逻辑宽度。
    pub character_widths: Vec<f32>,
}

/// 由 [`crate::UiScene`] 生成的平台无关辅助功能树节点；
/// 持有本次观察的几何、状态和子树，不拥有实际控件。
#[derive(Clone, Debug, PartialEq)]
pub struct SemanticsNode {
    pub id: WidgetId,
    /// 为此节点执行动作的保留控件，包括虚拟子节点的所有者。
    pub owner: WidgetId,
    pub clips_children: bool,
    pub bounds: Rect,
    /// 虚拟条目的可用性由其 owner 按业务策略计算；Scene 仍统一施加真实 owner
    /// 及结构祖先的禁用门禁。语义父条目本身禁用，不会自动覆盖独立子条目的策略。
    pub enabled: bool,
    pub focused: bool,
    pub semantics: WidgetSemantics,
    pub children: Vec<SemanticsNode>,
}

impl SemanticsNode {
    pub fn find(&self, id: WidgetId) -> Option<&Self> {
        if self.id == id {
            return Some(self);
        }
        self.children.iter().find_map(|child| child.find(id))
    }
}

impl WidgetSemantics {
    pub fn with_role(role: SemanticsRole) -> Self {
        Self {
            role,
            ..Self::default()
        }
    }

    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }
}

/// 场景服务使用的权威公共状态快照。
/// 具体控件可保留专用视觉与编辑状态，但焦点、命中、诊断和辅助功能
/// 必须读取此协议，不通过向具体控件转型获取公共状态。
#[derive(Clone, Debug, PartialEq)]
pub struct WidgetState {
    pub id: WidgetId,
    pub bounds: Rect,
    pub visibility: WidgetVisibility,
    pub layout_participation: LayoutParticipation,
    pub enabled: bool,
    pub hit_test_visible: bool,
    pub invalidation: WidgetInvalidation,
    pub focus_policy: FocusPolicy,
    pub activation_focus_policy: ActivationFocusPolicy,
    pub tab_index: i32,
    pub semantics: WidgetSemantics,
}

impl WidgetState {
    pub fn accepts_pointer(&self) -> bool {
        self.visibility.is_visible() && self.enabled && self.hit_test_visible
    }

    pub fn accepts_pointer_focus(&self) -> bool {
        self.accepts_pointer() && self.focus_policy.accepts_pointer()
    }

    pub fn accepts_tab_focus(&self) -> bool {
        self.visibility.is_visible() && self.enabled && self.focus_policy.accepts_tab()
    }

    pub fn accepts_programmatic_focus(&self) -> bool {
        self.visibility.is_visible() && self.enabled && self.focus_policy.accepts_programmatic()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_and_disabled_widgets_do_not_accept_input_or_focus() {
        let mut state = WidgetState {
            id: WidgetId::from_u128(1),
            bounds: Rect::from_min_max(math::Vec2::ZERO, math::Vec2::ZERO),
            visibility: WidgetVisibility::Visible,
            layout_participation: LayoutParticipation::Flow,
            enabled: true,
            hit_test_visible: true,
            invalidation: WidgetInvalidation::Clean,
            focus_policy: FocusPolicy::Strong,
            activation_focus_policy: ActivationFocusPolicy::Default,
            tab_index: 0,
            semantics: WidgetSemantics::default(),
        };
        assert!(state.accepts_pointer());
        assert!(state.accepts_pointer_focus());
        assert!(state.accepts_tab_focus());

        state.enabled = false;
        assert!(!state.accepts_pointer());
        assert!(!state.accepts_tab_focus());

        state.enabled = true;
        state.visibility = WidgetVisibility::Hidden;
        assert!(!state.accepts_pointer());
        assert!(!state.accepts_programmatic_focus());
    }
}
