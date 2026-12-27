//! 菜单组件门面：定义导航菜单条目、模式、事件与 Menu 状态结构，并拆分行为逻辑、Widget 实现、样式辅助与单元测试子模块。

//! 页面导航菜单，支持水平、垂直和内嵌三种排列模式。
//!
//! `Menu` 是常驻在页面结构中的导航控件；临时弹出的右键菜单仍由
//! [`crate::widgets::ContextMenu`] 负责。菜单项使用稳定字符串 `key`，方便
//! 声明式 XML、ViewModel 和业务路由之间传递选择结果。

use std::fmt;

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind, UiActionValue,
    overlay::{OverlayDescriptor, OverlayDismissReason, OverlayKind},
    widget::{
        EventState, SemanticsRole, Widget, WidgetId, WidgetSemantics, WidgetUpdate,
        estimate_text_size,
    },
};
use crate::{
    motion::{InteractionMotion, MotionTheme},
    IconRef, IconRequestCollector,
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

const MENU_ICON_SIZE: f32 = 16.0;

/// 菜单的排列方式，与常见导航菜单的 horizontal、vertical、inline 对应。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuMode {
    Horizontal,
    #[default]
    Vertical,
    Inline,
}

/// 可选择的叶子菜单项。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavigationMenuItem {
    pub key: String,
    pub label: String,
    pub enabled: bool,
    pub danger: bool,
    /// 兼容旧调用方的前缀字符；优先使用 `with_icon_ref` 注册资源。
    pub icon: Option<String>,
    pub icon_ref: Option<IconRef>,
    /// 右侧补充内容，例如快捷键提示。
    pub extra: Option<String>,
}

impl NavigationMenuItem {
    /// 创建具有稳定 key 的可用叶子命令项。
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            enabled: true,
            danger: false,
            icon: None,
            icon_ref: None,
            extra: None,
        }
    }

    /// 将该命令项配置为禁用。
    pub fn disabled(mut self) -> Self {
        self.enabled = false;
        self
    }

    /// 将该命令项标记为危险操作。
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// 配置文字图标并清除互斥的注册表图标引用。
    pub fn with_icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self.icon_ref = None;
        self
    }

    /// 配置注册表图标引用并清除互斥的文字图标。
    pub fn with_icon_ref(mut self, icon: IconRef) -> Self {
        self.icon_ref = Some(icon);
        self.icon = None;
        self
    }

    /// 附加快捷键或辅助提示文本。
    pub fn with_extra(mut self, extra: impl Into<String>) -> Self {
        self.extra = Some(extra.into());
        self
    }
}

/// 可展开的子菜单。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavigationSubMenu {
    pub icon_ref: Option<IconRef>,
    pub key: String,
    pub label: String,
    pub children: Vec<MenuEntry>,
    pub enabled: bool,
    pub open: bool,
}

impl NavigationSubMenu {
    /// 创建具有稳定 key 的空子菜单，初始收起。
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            children: Vec::new(),
            icon_ref: None,
            enabled: true,
            open: false,
        }
    }

    /// 按给定顺序追加子菜单条目。
    pub fn with_children(mut self, children: impl IntoIterator<Item = MenuEntry>) -> Self {
        self.children.extend(children);
        self
    }

    /// 为子菜单标题配置注册表图标引用。
    pub fn with_icon_ref(mut self, icon: IconRef) -> Self {
        self.icon_ref = Some(icon);
        self
    }

    /// 配置子菜单初始展开状态。
    pub fn opened(mut self, open: bool) -> Self {
        self.open = open;
        self
    }
}

/// 菜单分组，只承担视觉分组，不会产生选择事件。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavigationMenuGroup {
    pub label: String,
    pub children: Vec<MenuEntry>,
}

impl NavigationMenuGroup {
    /// 创建仅承担视觉分组的空菜单组。
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            children: Vec::new(),
        }
    }

    /// 按给定顺序追加分组内条目。
    pub fn with_children(mut self, children: impl IntoIterator<Item = MenuEntry>) -> Self {
        self.children.extend(children);
        self
    }
}

/// 菜单树中的节点类型。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuEntry {
    Item(NavigationMenuItem),
    SubMenu(NavigationSubMenu),
    Group(NavigationMenuGroup),
    Divider,
}

impl MenuEntry {
    pub fn item(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self::Item(NavigationMenuItem::new(key, label))
    }

    pub fn sub_menu(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self::SubMenu(NavigationSubMenu::new(key, label))
    }

    fn icon_ref(&self) -> Option<&IconRef> {
        match self {
            Self::Item(item) => item.icon_ref.as_ref(),
            Self::SubMenu(menu) => menu.icon_ref.as_ref(),
            _ => None,
        }
    }

    fn legacy_icon(&self) -> Option<&str> {
        match self {
            Self::Item(item) if item.icon_ref.is_none() => item.icon.as_deref(),
            _ => None,
        }
    }

    fn icon_width(&self, style: &MenuStyle) -> f32 {
        if self.icon_ref().is_some() {
            MENU_ICON_SIZE + style.icon_gap
        } else {
            self.legacy_icon().map_or(0.0, |icon| {
                estimate_text_size(icon, style.font_size).x + style.icon_gap
            })
        }
    }

    fn key(&self) -> Option<&str> {
        match self {
            Self::Item(item) => Some(&item.key),
            Self::SubMenu(menu) => Some(&menu.key),
            Self::Group(_) | Self::Divider => None,
        }
    }
}

/// 菜单结构错误。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuError {
    EmptyKey,
    DuplicateKey(String),
}

impl fmt::Display for MenuError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyKey => formatter.write_str("menu key cannot be empty"),
            Self::DuplicateKey(key) => write!(formatter, "duplicate menu key '{key}'"),
        }
    }
}

impl std::error::Error for MenuError {}

/// 一帧内产生的菜单事件。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuEvent {
    /// 用户点击的叶子项；重复点击当前选中项也会产生 clicked。
    pub clicked: Option<String>,
    /// 选择确实发生变化时的新 key。
    pub selected: Option<String>,
    pub selection_changed: bool,
    /// 子菜单展开状态发生变化时的 `(key, open)`。
    pub open_changed: Option<(String, bool)>,
}

impl MenuEvent {
    pub fn is_empty(&self) -> bool {
        self.clicked.is_none() && !self.selection_changed && self.open_changed.is_none()
    }
}

/// 区分菜单布局行中的命令项、子菜单、分组与分隔线。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowKind {
    Item,
    SubMenu,
    Group,
    Divider,
}

/// 保存菜单树投影出的可见行、稳定 key、布局边界和交互状态。
#[derive(Clone, Debug)]
struct MenuRow {
    kind: RowKind,
    key: Option<String>,
    label: String,
    icon: Option<String>,
    icon_ref: Option<IconRef>,
    extra: Option<String>,
    bounds: Rect,
    depth: usize,
    enabled: bool,
    danger: bool,
    open: bool,
}

/// 常驻导航菜单控件。
#[derive(Clone, Debug)]
pub struct Menu {
    id: WidgetId,
    entries: Vec<MenuEntry>,
    style: MenuStyle,
    mode: MenuMode,
    activation_focus_policy: crate::ActivationFocusPolicy,
    bounds: Rect,
    rows: Vec<MenuRow>,
    selected_key: Option<String>,
    hovered_key: Option<String>,
    last_hovered_key: Option<String>,
    pressed_key: Option<String>,
    hover_motion: InteractionMotion,
    pointer_down: bool,
    selectable: bool,
    horizontal_popup_owner: Option<String>,
    horizontal_popup: Option<Box<Menu>>,
    available_bounds: Rect,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}


mod behavior;
mod style_and_helpers;
mod widget_impl;
#[cfg(test)]
mod tests;

pub use style_and_helpers::MenuStyle;
use style_and_helpers::{
    append_vertical_rows, collect_keys, draw_active_bar, draw_chevron, find_item, find_item_mut,
    find_submenu_mut, measure_entries, menu_icon_bounds, rect_contains, text_origin_y,
    validate_entry_keys,
};
