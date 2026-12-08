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
    pressed_key: Option<String>,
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

impl Menu {
    /// 按默认主题创建空菜单，初始为垂直模式。
    pub fn new() -> Self {
        Self::themed(MenuStyle::from_theme(&Theme::default()), true)
    }

    /// 以显式视觉样式创建空菜单，不自动跟随主题。
    pub fn with_style(style: MenuStyle) -> Self {
        Self::themed(style, false)
    }

    fn themed(style: MenuStyle, theme_managed: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            entries: Vec::new(),
            style,
            mode: MenuMode::Vertical,
            activation_focus_policy: crate::ActivationFocusPolicy::Default,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            rows: Vec::new(),
            selected_key: None,
            hovered_key: None,
            pressed_key: None,
            pointer_down: false,
            selectable: true,
            horizontal_popup_owner: None,
            horizontal_popup: None,
            available_bounds: Rect::from_min_max(
                Vec2::ZERO,
                Vec2::new(f32::INFINITY, f32::INFINITY),
            ),
            theme_managed,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    /// 设置动作激活时的焦点策略；Preserve 保留编辑焦点，打开的水平子菜单可独立接管键盘、文本、IME 与剪贴板命令。
    /// 策略变化请求布局与绘制。
    pub fn set_activation_focus_policy(&mut self, policy: crate::ActivationFocusPolicy) {
        if self.activation_focus_policy != policy {
            self.activation_focus_policy = policy;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn entries(&self) -> &[MenuEntry] {
        &self.entries
    }

    /// 返回叶子命令 key 的显示标签，包括嵌套子菜单及分组内的条目。
    pub fn item_label(&self, key: &str) -> Option<&str> {
        find_item(&self.entries, key).map(|item| item.label.as_str())
    }

    pub fn item_enabled(&self, key: &str) -> Option<bool> {
        find_item(&self.entries, key).map(|item| item.enabled)
    }

    pub fn item_extra(&self, key: &str) -> Option<&str> {
        find_item(&self.entries, key).and_then(|item| item.extra.as_deref())
    }

    /// 按稳定 key 静默更新叶子可用性，变化时重建行并同步水平弹层。
    pub fn set_item_enabled(&mut self, key: &str, enabled: bool) -> bool {
        let Some(item) = find_item_mut(&mut self.entries, key) else {
            return false;
        };
        if item.enabled == enabled {
            return false;
        }
        item.enabled = enabled;
        self.rebuild_rows();
        self.sync_horizontal_popup();
        true
    }

    /// 按稳定 key 静默更新叶子辅助文本，变化时重建行并同步水平弹层。
    pub fn set_item_extra(&mut self, key: &str, extra: Option<String>) -> bool {
        let Some(item) = find_item_mut(&mut self.entries, key) else {
            return false;
        };
        if item.extra == extra {
            return false;
        }
        item.extra = extra;
        self.rebuild_rows();
        self.sync_horizontal_popup();
        true
    }

    /// 清空条目、布局行、选择与高亮，并请求布局与绘制。
    pub fn clear(&mut self) {
        self.entries.clear();
        self.rows.clear();
        self.selected_key = None;
        self.hovered_key = None;
        self.dirty = true;
        self.layout_dirty = true;
    }

    /// 追加节点，同时校验整棵菜单树中的 key 唯一性。
    pub fn push(&mut self, entry: MenuEntry) -> Result<(), MenuError> {
        validate_entry_keys(&entry, &mut Vec::new())?;
        let mut existing = Vec::new();
        collect_keys(&self.entries, &mut existing);
        let mut incoming = Vec::new();
        collect_keys(std::slice::from_ref(&entry), &mut incoming);
        if let Some(duplicate) = incoming.iter().find(|key| existing.contains(key)) {
            return Err(MenuError::DuplicateKey((*duplicate).to_string()));
        }
        self.entries.push(entry);
        self.dirty = true;
        self.layout_dirty = true;
        Ok(())
    }

    pub fn mode(&self) -> MenuMode {
        self.mode
    }

    /// 静默切换排列模式，关闭水平子菜单弹层并请求布局。
    pub fn set_mode(&mut self, mode: MenuMode) {
        if self.mode != mode {
            self.mode = mode;
            self.close_horizontal_popup();
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn selectable(&self) -> bool {
        self.selectable
    }

    /// 设置激活叶子时是否保留选中状态，变化时请求布局与绘制。
    pub fn set_selectable(&mut self, selectable: bool) {
        if self.selectable != selectable {
            self.selectable = selectable;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn selected_key(&self) -> Option<&str> {
        self.selected_key.as_deref()
    }

    /// 静默设置存在的叶子 key；未知 key 清空选择，返回是否变化。
    pub fn set_selected_key(&mut self, key: Option<&str>) -> bool {
        let valid = key.filter(|key| find_item(&self.entries, key).is_some());
        if self.selected_key.as_deref() == valid {
            return false;
        }
        self.selected_key = valid.map(str::to_owned);
        self.dirty = true;
        self.layout_dirty = true;
        true
    }

    /// 按稳定 key 静默设置子菜单展开状态，同步水平弹层并请求布局。
    pub fn set_open(&mut self, key: &str, open: bool) -> bool {
        let Some(submenu) = find_submenu_mut(&mut self.entries, key) else {
            return false;
        };
        if submenu.open == open {
            return false;
        }
        submenu.open = open;
        self.sync_horizontal_popup();
        self.dirty = true;
        self.layout_dirty = true;
        true
    }

    /// 返回已打开的水平子菜单的独立弹层边界。
    pub fn popup_bounds(&self) -> Option<Rect> {
        self.horizontal_popup.as_ref().map(|popup| popup.bounds())
    }

    pub fn style(&self) -> &MenuStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut MenuStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    /// 推进菜单导航与激活状态，区分叶子点击、选中变化和子菜单展开回执。
    pub fn update_interaction(&mut self, interaction: EventState) -> MenuEvent {
        if self.mode == MenuMode::Horizontal {
            let pointer_in_popup = interaction
                .pointer
                .zip(self.horizontal_popup.as_ref())
                .is_some_and(|(pointer, popup)| rect_contains(popup.bounds(), pointer.position));
            if pointer_in_popup {
                let released_key = interaction
                    .pointer
                    .filter(|pointer| pointer.released)
                    .and_then(|pointer| {
                        self.horizontal_popup.as_ref().and_then(|popup| {
                            popup
                                .rows
                                .iter()
                                .find(|row| {
                                    row.enabled && rect_contains(row.bounds, pointer.position)
                                })
                                .and_then(|row| row.key.clone())
                        })
                    });
                let mut event = self
                    .horizontal_popup
                    .as_mut()
                    .map(|popup| popup.update_interaction(interaction))
                    .unwrap_or_default();
                if event.clicked.is_none() {
                    event.clicked = released_key;
                }
                if let Some((key, open)) = &event.open_changed
                    && let Some(submenu) = find_submenu_mut(&mut self.entries, key)
                {
                    submenu.open = *open;
                }
                if let Some(clicked) = event.clicked.clone() {
                    if self.selectable && self.selected_key.as_deref() != Some(clicked.as_str()) {
                        self.selected_key = Some(clicked.clone());
                        event.selected = Some(clicked);
                        event.selection_changed = true;
                    }
                    self.close_horizontal_popup();
                }
                self.dirty = true;
                self.layout_dirty = true;
                return event;
            }
        }
        let mut event = MenuEvent::default();
        let pointer_key = interaction.pointer.and_then(|pointer| {
            self.rows
                .iter()
                .find(|row| row.enabled && rect_contains(row.bounds, pointer.position))
                .and_then(|row| row.key.clone())
        });

        if self.hovered_key != pointer_key {
            self.hovered_key = pointer_key.clone();
            self.dirty = true;
            self.layout_dirty = true;
        }

        if let Some(pointer) = interaction.pointer {
            if pointer.pressed && !self.pointer_down {
                self.pointer_down = true;
                self.pressed_key = pointer_key.clone();
            }
            if pointer.released {
                self.pointer_down = false;
                if self.pressed_key == pointer_key
                    && let Some(key) = pointer_key
                {
                    self.activate_key(&key, &mut event);
                }
                self.pressed_key = None;
            }
        } else {
            self.hovered_key = None;
            self.pointer_down = false;
            self.pressed_key = None;
        }

        if interaction.activate
            && interaction.focus
            && let Some(key) = self.hovered_key.clone().or(self.selected_key.clone())
        {
            self.activate_key(&key, &mut event);
        }
        event
    }

    fn activate_key(&mut self, key: &str, event: &mut MenuEvent) {
        if self.mode == MenuMode::Horizontal {
            let mut next_open = None;
            for entry in &self.entries {
                if let MenuEntry::SubMenu(menu) = entry
                    && menu.key == key
                {
                    if !menu.enabled {
                        return;
                    }
                    next_open = Some(!menu.open);
                    break;
                }
            }
            if let Some(next_open) = next_open {
                for entry in &mut self.entries {
                    if let MenuEntry::SubMenu(menu) = entry {
                        menu.open = menu.key == key && next_open;
                    }
                }
                event.open_changed = Some((key.to_owned(), next_open));
                self.rebuild_rows();
                self.sync_horizontal_popup();
                return;
            }
        }
        if let Some(submenu) = find_submenu_mut(&mut self.entries, key) {
            if !submenu.enabled {
                return;
            }
            submenu.open = !submenu.open;
            event.open_changed = Some((key.to_owned(), submenu.open));
            self.rebuild_rows();
            return;
        }
        let Some(item) = find_item(&self.entries, key) else {
            return;
        };
        if !item.enabled {
            return;
        }
        event.clicked = Some(key.to_owned());
        if self.selectable && self.selected_key.as_deref() != Some(key) {
            self.selected_key = Some(key.to_owned());
            event.selected = Some(key.to_owned());
            event.selection_changed = true;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    fn preferred_metrics(&self) -> Vec2 {
        if self.mode == MenuMode::Horizontal {
            let width = self
                .entries
                .iter()
                .map(|entry| {
                    let label = match entry {
                        MenuEntry::Item(item) => item.label.as_str(),
                        MenuEntry::SubMenu(menu) => menu.label.as_str(),
                        MenuEntry::Group(group) => group.label.as_str(),
                        MenuEntry::Divider => "",
                    };
                    estimate_text_size(label, self.style.font_size).x
                        + self.style.item_padding.x * 2.0
                        + entry.icon_width(&self.style)
                })
                .sum::<f32>();
            return Vec2::new(
                width
                    + self.style.padding.x * 2.0
                    + self.entries.len().saturating_sub(1) as f32 * self.style.item_spacing,
                self.style.item_height + self.style.padding.y * 2.0,
            );
        }

        let mut row_count = 0usize;
        let mut max_width = self.style.min_width;
        measure_entries(
            &self.entries,
            0,
            &self.style,
            &mut row_count,
            &mut max_width,
        );
        Vec2::new(
            max_width + self.style.padding.x * 2.0,
            self.style.padding.y * 2.0
                + row_count as f32 * self.style.item_height
                + row_count.saturating_sub(1) as f32 * self.style.item_spacing,
        )
    }

    fn rebuild_rows(&mut self) {
        self.rows.clear();
        if self.mode == MenuMode::Horizontal {
            let mut cursor_x = self.bounds.min.x + self.style.padding.x;
            for entry in &self.entries {
                let (kind, key, label, enabled, danger, open) = match entry {
                    MenuEntry::Item(item) => (
                        RowKind::Item,
                        Some(item.key.clone()),
                        item.label.clone(),
                        item.enabled,
                        item.danger,
                        false,
                    ),
                    MenuEntry::SubMenu(menu) => (
                        RowKind::SubMenu,
                        Some(menu.key.clone()),
                        menu.label.clone(),
                        menu.enabled,
                        false,
                        menu.open,
                    ),
                    MenuEntry::Group(group) => (
                        RowKind::Group,
                        None,
                        group.label.clone(),
                        false,
                        false,
                        false,
                    ),
                    MenuEntry::Divider => {
                        (RowKind::Divider, None, String::new(), false, false, false)
                    }
                };
                let width = estimate_text_size(&label, self.style.font_size).x
                    + self.style.item_padding.x * 2.0
                    + entry.icon_width(&self.style);
                let bounds = Rect::from_min_max(
                    Vec2::new(cursor_x, self.bounds.min.y + self.style.padding.y),
                    Vec2::new(cursor_x + width, self.bounds.max.y - self.style.padding.y),
                );
                self.rows.push(MenuRow {
                    kind,
                    key,
                    label,
                    icon: entry.legacy_icon().map(str::to_owned),
                    icon_ref: entry.icon_ref().cloned(),
                    extra: None,
                    bounds,
                    depth: 0,
                    enabled,
                    danger,
                    open,
                });
                cursor_x = bounds.max.x + self.style.item_spacing;
            }
        } else {
            let mut cursor_y = self.bounds.min.y + self.style.padding.y;
            append_vertical_rows(
                &self.entries,
                0,
                self.bounds,
                &self.style,
                &mut cursor_y,
                &mut self.rows,
            );
        }
        self.dirty = true;
        self.layout_dirty = true;
    }

    fn close_horizontal_popup(&mut self) -> Option<String> {
        let owner = self.horizontal_popup_owner.take();
        self.horizontal_popup = None;
        if let Some(owner) = &owner
            && let Some(submenu) = find_submenu_mut(&mut self.entries, owner)
        {
            submenu.open = false;
        }
        if owner.is_some() {
            self.rebuild_rows();
            self.dirty = true;
            self.layout_dirty = true;
        }
        owner
    }

    fn sync_horizontal_popup(&mut self) {
        if self.mode != MenuMode::Horizontal {
            self.horizontal_popup_owner = None;
            self.horizontal_popup = None;
            return;
        }
        let Some(submenu) = self.entries.iter().find_map(|entry| match entry {
            MenuEntry::SubMenu(menu) if menu.open => Some(menu.clone()),
            _ => None,
        }) else {
            self.horizontal_popup_owner = None;
            self.horizontal_popup = None;
            return;
        };
        let Some(trigger) = self
            .rows
            .iter()
            .find(|row| row.key.as_deref() == Some(submenu.key.as_str()))
            .map(|row| row.bounds)
        else {
            return;
        };

        let mut popup_style = self.style;
        popup_style.background = self.style.popup_background;
        popup_style.border_color = self.style.popup_border_color;
        popup_style.border_width = self.style.popup_border_width;
        popup_style.padding = Vec2::splat(4.0);
        popup_style.item_height = popup_style.item_height.max(28.0);
        popup_style.item_padding = Vec2::new(popup_style.item_padding.x.max(12.0), 0.0);
        popup_style.min_width = popup_style.min_width.max(160.0);
        popup_style.corner_radii = CornerRadii::same(6.0);
        let highlighted = self
            .horizontal_popup
            .as_ref()
            .and_then(|popup| popup.hovered_key.clone());
        let mut popup = Menu::with_style(popup_style);
        popup.set_mode(MenuMode::Vertical);
        popup.set_selectable(false);
        for entry in submenu.children {
            popup
                .push(entry)
                .expect("validated submenu entries remain unique in popup");
        }
        let size = popup.preferred_metrics();
        let mut origin = Vec2::new(trigger.min.x, self.bounds.max.y + 2.0);
        if self.available_bounds.max.x.is_finite() {
            origin.x = origin.x.clamp(
                self.available_bounds.min.x,
                (self.available_bounds.max.x - size.x).max(self.available_bounds.min.x),
            );
        }
        if self.available_bounds.max.y.is_finite() {
            origin.y = origin.y.clamp(
                self.available_bounds.min.y,
                (self.available_bounds.max.y - size.y).max(self.available_bounds.min.y),
            );
        }
        popup.layout(origin, size);
        popup.hovered_key = highlighted.filter(|key| {
            popup
                .rows
                .iter()
                .any(|row| row.enabled && row.key.as_ref() == Some(key))
        });
        self.horizontal_popup_owner = Some(submenu.key);
        self.horizontal_popup = Some(Box::new(popup));
    }
}

impl Menu {
    fn semantic_rows(&self, owner: WidgetId) -> Vec<crate::SemanticsNode> {
        let flat = self
            .rows
            .iter()
            .filter_map(|row| {
                let key = row.key.as_deref()?;
                let submenu = row.kind == RowKind::SubMenu;
                let mut actions = vec![
                    crate::SemanticsActionKind::Focus,
                    crate::SemanticsActionKind::Activate,
                ];
                if submenu {
                    actions.push(if row.open {
                        crate::SemanticsActionKind::Collapse
                    } else {
                        crate::SemanticsActionKind::Expand
                    });
                }
                Some((
                    row.depth,
                    crate::SemanticsNode {
                        id: crate::virtual_semantics_id(owner, key),
                        owner,
                        clips_children: false,
                        bounds: row.bounds,
                        enabled: row.enabled,
                        focused: self.hovered_key.as_deref().or(self.selected_key.as_deref())
                            == Some(key),
                        semantics: WidgetSemantics {
                            role: SemanticsRole::MenuItem,
                            label: Some(row.label.clone()),
                            selected: Some(self.selected_key.as_deref() == Some(key)),
                            expanded: submenu.then_some(row.open),
                            actions,
                            ..Default::default()
                        },
                        children: Vec::new(),
                    },
                ))
            })
            .collect::<Vec<_>>();
        fn nest(
            rows: &mut std::iter::Peekable<std::vec::IntoIter<(usize, crate::SemanticsNode)>>,
            depth: usize,
        ) -> Vec<crate::SemanticsNode> {
            let mut nodes = Vec::new();
            while let Some((level, mut node)) = rows.next_if(|(level, _)| *level >= depth) {
                node.children = nest(rows, level + 1);
                nodes.push(node);
            }
            nodes
        }
        nest(&mut flat.into_iter().peekable(), 0)
    }

    fn keyboard_event(&mut self, key: super::widget::UiKey) -> WidgetUpdate {
        use super::widget::UiKey;
        let mut event = MenuEvent::default();
        if key == UiKey::Escape {
            if let Some(owner) = self.close_horizontal_popup() {
                event.open_changed = Some((owner, false));
            }
        } else if let Some(popup) = self.horizontal_popup.as_mut() {
            event = popup.navigate_key(key);
            if let Some((key, open)) = &event.open_changed
                && let Some(submenu) = find_submenu_mut(&mut self.entries, key)
            {
                submenu.open = *open;
            }
            if let Some(clicked) = event.clicked.clone() {
                if self.selectable && self.selected_key.as_deref() != Some(&clicked) {
                    self.selected_key = Some(clicked.clone());
                    event.selected = Some(clicked);
                    event.selection_changed = true;
                }
                self.close_horizontal_popup();
            }
        } else if self.mode == MenuMode::Horizontal && key == UiKey::ArrowDown {
            let key = self.hovered_key.clone().or_else(|| {
                self.rows
                    .iter()
                    .find(|r| r.enabled && r.kind == RowKind::SubMenu)
                    .and_then(|r| r.key.clone())
            });
            if let Some(key) = key {
                self.activate_key(&key, &mut event);
            }
        } else {
            event = self.navigate_key(key);
        }
        let mut output = self.event_update(event);
        output.layout_requested = true;
        self.dirty = true;
        output
    }

    fn navigate_key(&mut self, key: super::widget::UiKey) -> MenuEvent {
        use super::widget::UiKey;
        let choices: Vec<_> = self
            .rows
            .iter()
            .filter(|r| r.enabled && matches!(r.kind, RowKind::Item | RowKind::SubMenu))
            .filter_map(|r| r.key.clone())
            .collect();
        let mut event = MenuEvent::default();
        if choices.is_empty() {
            return event;
        }
        let current = self
            .hovered_key
            .as_ref()
            .or(self.selected_key.as_ref())
            .and_then(|key| choices.iter().position(|k| k == key));
        let index = match key {
            UiKey::ArrowDown | UiKey::ArrowRight => {
                Some(current.map_or(0, |n| (n + 1) % choices.len()))
            }
            UiKey::ArrowUp | UiKey::ArrowLeft => Some(current.map_or(choices.len() - 1, |n| {
                (n + choices.len() - 1) % choices.len()
            })),
            UiKey::Home => Some(0),
            UiKey::End => Some(choices.len() - 1),
            _ => None,
        };
        if let Some(index) = index {
            self.hovered_key = Some(choices[index].clone());
        }
        if matches!(key, UiKey::Enter | UiKey::Space) {
            self.activate_key(&choices[current.unwrap_or(0)], &mut event);
        }
        self.dirty = true;
        event
    }
}

impl Default for Menu {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for Menu {

    fn handle_event(
        &mut self,
        ctx: &mut super::widget::EventContext<'_>,
        event: &super::widget::UiEvent,
    ) {
        use super::widget::{UiEventKind, UiEventPhase};
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if let UiEventKind::Pointer(pointer) = &event.kind {
            match pointer.kind {
                super::widget::PointerEventKind::Down => ctx.capture_pointer(),
                super::widget::PointerEventKind::Up | super::widget::PointerEventKind::Cancel => {
                    ctx.release_pointer()
                }
                _ => {}
            }
        }
        if ctx.owns_overlay_keyboard()
            && !matches!(
                event.kind,
                UiEventKind::Pointer(_) | UiEventKind::Focus(_) | UiEventKind::Wheel(_)
            )
        {
            ctx.stop_propagation();
            if let UiEventKind::Key(key) = &event.kind {
                let output = self.keyboard_event(key.key);
                ctx.apply_widget_update(output);
            }
            return;
        }
        if let UiEventKind::Key(key) = &event.kind {
            if ctx.is_focused() || ctx.is_semantic_activation() {
                ctx.stop_propagation();
                let output = self.keyboard_event(key.key);
                ctx.apply_widget_update(output);
            }
            return;
        }
        if let Some(interaction) =
            EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let event = Menu::update_interaction(self, interaction);
            let output = self.event_update(event);
            ctx.apply_widget_update(output);
        }
    }

    fn invalidation(&self) -> crate::WidgetInvalidation {
        if self.layout_dirty {
            crate::WidgetInvalidation::Layout
        } else if self.dirty {
            crate::WidgetInvalidation::Paint
        } else {
            crate::WidgetInvalidation::Clean
        }
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.preferred_metrics()
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let preferred = self.preferred_metrics();
        let width = if self.mode == MenuMode::Horizontal && max_size.x.is_finite() {
            preferred.x.min(max_size.x)
        } else if max_size.x.is_finite() {
            max_size.x.max(self.style.min_width)
        } else {
            preferred.x
        };
        let height = preferred.y.min(max_size.y.max(self.style.item_height));
        let bounds = Rect::from_min_max(origin, origin + Vec2::new(width, height));
        if self.bounds != bounds {
            self.bounds = bounds;
            self.dirty = true;
            self.layout_dirty = true;
        }
        self.rebuild_rows();
        self.sync_horizontal_popup();
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let stroke = self
            .style
            .border_color
            .map(|color| StrokeStyle::new(color, self.style.border_width));
        renderer.draw_rounded_rect(
            self.bounds,
            self.style.corner_radii,
            Some(self.style.background),
            stroke,
        );

        for row in &self.rows {
            if row.kind == RowKind::Divider {
                let center_y = (row.bounds.min.y + row.bounds.max.y) * 0.5;
                renderer.draw_polyline(
                    &[
                        Vec2::new(row.bounds.min.x, center_y),
                        Vec2::new(row.bounds.max.x, center_y),
                    ],
                    StrokeStyle::new(self.style.divider_color, 1.0),
                    false,
                );
                continue;
            }

            let key = row.key.as_deref();
            let selected = key.is_some() && key == self.selected_key.as_deref();
            let hovered = key.is_some() && key == self.hovered_key.as_deref() && row.enabled;
            let fill = if selected {
                Some(self.style.selected_background)
            } else if hovered {
                Some(self.style.hover_background)
            } else {
                None
            };
            if let Some(fill) = fill {
                renderer.draw_rounded_rect(
                    row.bounds,
                    self.style.item_corner_radii,
                    Some(fill),
                    None,
                );
            }

            let text_color = if row.kind == RowKind::Group {
                self.style.group_text_color
            } else if !row.enabled {
                self.style.disabled_text_color
            } else if row.danger {
                if hovered {
                    self.style.danger_hover_color
                } else {
                    self.style.danger_text_color
                }
            } else if selected {
                self.style.selected_text_color
            } else if hovered {
                self.style.hover_text_color
            } else {
                self.style.text_color
            };

            let mut text_x = row.bounds.min.x
                + self.style.item_padding.x
                + row.depth as f32 * self.style.inline_indent;
            if let Some(icon) = &row.icon_ref {
                renderer.draw_icon(icon, menu_icon_bounds(row, &self.style), text_color);
                text_x += MENU_ICON_SIZE + self.style.icon_gap;
            } else if let Some(icon) = &row.icon {
                renderer.draw_text(
                    Vec2::new(text_x, text_origin_y(row.bounds, self.style.font_size)),
                    icon,
                    text_color,
                    self.style.font_size,
                    None,
                );
                text_x += estimate_text_size(icon, self.style.font_size).x + self.style.icon_gap;
            }
            renderer.draw_text(
                Vec2::new(text_x, text_origin_y(row.bounds, self.style.font_size)),
                &row.label,
                text_color,
                self.style.font_size,
                None,
            );

            if let Some(extra) = &row.extra {
                let width = estimate_text_size(extra, self.style.extra_font_size).x;
                renderer.draw_text(
                    Vec2::new(
                        row.bounds.max.x - self.style.item_padding.x - width,
                        text_origin_y(row.bounds, self.style.extra_font_size),
                    ),
                    extra,
                    self.style.extra_text_color,
                    self.style.extra_font_size,
                    None,
                );
            }

            if row.kind == RowKind::SubMenu && self.mode != MenuMode::Horizontal {
                draw_chevron(renderer, row.bounds, row.open, &self.style);
            }
            if selected {
                draw_active_bar(renderer, row.bounds, self.mode, &self.style);
            }
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        if let Some(popup) = &mut self.horizontal_popup {
            popup.mark_clean();
        }
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.style = MenuStyle::from_theme(theme);
            self.sync_horizontal_popup();
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            focus_policy: if true { crate::widgets::widget::FocusPolicy::Strong } else { crate::widgets::widget::FocusPolicy::None },
            activation_focus_policy: self.activation_focus_policy,
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::OverlayWidget for Menu {
    fn captures_overlay_keyboard(&self) -> bool {
        self.activation_focus_policy == crate::ActivationFocusPolicy::Preserve
            && self.horizontal_popup.is_some()
    }

    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        let popup = self.horizontal_popup.as_ref()?;
        Some(OverlayDescriptor::popup(
            OverlayKind::CustomPopup,
            Rect::from_min_max(
                Vec2::new(
                    self.bounds.min.x.min(popup.bounds().min.x),
                    self.bounds.min.y.min(popup.bounds().min.y),
                ),
                Vec2::new(
                    self.bounds.max.x.max(popup.bounds().max.x),
                    self.bounds.max.y.max(popup.bounds().max.y),
                ),
            ),
        ))
    }

    fn dismiss_overlay(&mut self, _reason: OverlayDismissReason) -> Option<WidgetUpdate> {
        let owner = self.close_horizontal_popup()?;
        Some(
            WidgetUpdate {
                layout_requested: true,
                ..WidgetUpdate::default()
            }
            .with_action(
                UiAction::new(self.id, UiActionKind::Collapsed)
                    .with_value(UiActionValue::Text(owner)),
            ),
        )
    }

    fn prepare_overlay(&mut self, viewport: Rect) {
        if self.available_bounds != viewport {
            self.available_bounds = viewport;
            self.sync_horizontal_popup();
        }
    }

    fn render_overlay(&self, renderer: &mut Renderer) {
        if let Some(popup) = &self.horizontal_popup {
            renderer.render_widget(popup.as_ref());
        }
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for Menu {
    fn semantics_children(&self) -> Vec<crate::SemanticsNode> {
        let mut rows = self.semantic_rows(self.id);
        if let (Some(key), Some(popup)) = (&self.horizontal_popup_owner, &self.horizontal_popup)
            && let Some(header) = rows
                .iter_mut()
                .find(|node| node.id == crate::virtual_semantics_id(self.id, key))
        {
            header.children.extend(popup.semantic_rows(self.id));
        }
        rows
    }

    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        let popup_row =
            self.horizontal_popup
                .as_ref()
                .and_then(|popup| {
                    popup.rows.iter().find(|row| {
                        row.enabled
                            && row.key.as_deref().is_some_and(|key| {
                                crate::virtual_semantics_id(self.id, key) == target
                            })
                    })
                })
                .cloned();
        if let Some(row) = popup_row {
            let key = row.key?;
            if *action == crate::SemanticsAction::Focus {
                self.horizontal_popup.as_mut()?.hovered_key = Some(key);
                self.dirty = true;
                return Some(WidgetUpdate::default());
            }
            let activate = *action == crate::SemanticsAction::Activate
                || row.kind == RowKind::SubMenu
                    && matches!(
                        action,
                        crate::SemanticsAction::Expand | crate::SemanticsAction::Collapse
                    )
                    && row.open != (*action == crate::SemanticsAction::Expand);
            if activate {
                let mut event = MenuEvent::default();
                self.horizontal_popup
                    .as_mut()?
                    .activate_key(&key, &mut event);
                if let Some((key, open)) = &event.open_changed
                    && let Some(submenu) = find_submenu_mut(&mut self.entries, key)
                {
                    submenu.open = *open;
                }
                if let Some(clicked) = event.clicked.clone() {
                    if self.selectable && self.selected_key.as_deref() != Some(&clicked) {
                        self.selected_key = Some(clicked.clone());
                        event.selected = Some(clicked);
                        event.selection_changed = true;
                    }
                    self.close_horizontal_popup();
                }
                let mut output = self.event_update(event);
                output.layout_requested = true;
                return Some(output);
            }
            return None;
        }
        let row = self
            .rows
            .iter()
            .find(|row| {
                row.enabled
                    && row
                        .key
                        .as_deref()
                        .is_some_and(|key| crate::virtual_semantics_id(self.id, key) == target)
            })?
            .clone();
        let key = row.key?;
        let mut event = MenuEvent::default();
        match action {
            crate::SemanticsAction::Focus => {
                self.hovered_key = Some(key);
                self.dirty = true;
            }
            crate::SemanticsAction::Activate => self.activate_key(&key, &mut event),
            crate::SemanticsAction::Expand | crate::SemanticsAction::Collapse
                if row.kind == RowKind::SubMenu =>
            {
                if row.open != (*action == crate::SemanticsAction::Expand) {
                    self.activate_key(&key, &mut event);
                }
            }
            _ => return None,
        }
        Some(self.event_update(event))
    }

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::Menu,
            value: self.selected_key().map(str::to_owned),
            ..WidgetSemantics::default()
        }
    }
}

impl crate::widgets::widget::WidgetSurface for Menu {
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        for row in &self.rows {
            if let Some(icon) = &row.icon_ref {
                collector.request(icon, menu_icon_bounds(row, &self.style));
            }
        }
        // 水平弹层在普通子树之外绘制，
        // Scene 为活动浮层所有者提供视口裁剪。
        if let Some(popup) = &self.horizontal_popup {
            popup.collect_icon_requests(collector);
        }
    }
}

/// 菜单视觉配置。默认值参考现代导航菜单的尺寸与交互层级。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuStyle {
    pub background: Color32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub popup_background: Color32,
    pub popup_border_color: Option<Color32>,
    pub popup_border_width: f32,
    pub corner_radii: CornerRadii,
    pub item_corner_radii: CornerRadii,
    pub padding: Vec2,
    pub item_padding: Vec2,
    pub item_height: f32,
    pub item_spacing: f32,
    pub inline_indent: f32,
    pub min_width: f32,
    pub font_size: f32,
    pub extra_font_size: f32,
    pub text_color: Color32,
    pub extra_text_color: Color32,
    pub disabled_text_color: Color32,
    pub group_text_color: Color32,
    pub hover_background: Color32,
    pub hover_text_color: Color32,
    pub selected_background: Color32,
    pub selected_text_color: Color32,
    pub danger_text_color: Color32,
    pub danger_hover_color: Color32,
    pub divider_color: Color32,
    pub active_bar_color: Color32,
    pub active_bar_size: f32,
    pub icon_gap: f32,
    pub chevron_size: f32,
}

impl MenuStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        let metrics = theme.metrics;
        Self {
            background: palette.surface,
            border_color: None,
            border_width: 1.0,
            popup_background: palette.surface,
            popup_border_color: Some(palette.border),
            popup_border_width: 1.0,
            corner_radii: CornerRadii::ZERO,
            item_corner_radii: CornerRadii::same(metrics.corner_radius),
            padding: Vec2::new(4.0, 4.0),
            item_padding: Vec2::new(16.0, 0.0),
            item_height: 40.0,
            item_spacing: 4.0,
            inline_indent: 24.0,
            min_width: 180.0,
            font_size: theme.typography.text.font_size,
            extra_font_size: 12.0,
            text_color: palette.text,
            extra_text_color: palette.muted,
            disabled_text_color: palette.muted,
            group_text_color: palette.muted,
            hover_background: palette.elevated,
            hover_text_color: palette.text,
            selected_background: palette.elevated,
            selected_text_color: palette.accent,
            danger_text_color: palette.danger,
            danger_hover_color: palette.danger,
            divider_color: palette.border,
            active_bar_color: palette.accent,
            active_bar_size: 2.0,
            icon_gap: 10.0,
            chevron_size: 7.0,
        }
    }
}

impl Default for MenuStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

fn menu_icon_bounds(row: &MenuRow, style: &MenuStyle) -> Rect {
    let origin = Vec2::new(
        row.bounds.min.x + style.item_padding.x + row.depth as f32 * style.inline_indent,
        row.bounds.min.y + (row.bounds.height() - MENU_ICON_SIZE) * 0.5,
    );
    Rect::from_min_max(origin, origin + Vec2::splat(MENU_ICON_SIZE))
}

fn append_vertical_rows(
    entries: &[MenuEntry],
    depth: usize,
    bounds: Rect,
    style: &MenuStyle,
    cursor_y: &mut f32,
    rows: &mut Vec<MenuRow>,
) {
    for entry in entries {
        let (kind, key, label, icon, extra, enabled, danger, open) = match entry {
            MenuEntry::Item(item) => (
                RowKind::Item,
                Some(item.key.clone()),
                item.label.clone(),
                item.icon.clone(),
                item.extra.clone(),
                item.enabled,
                item.danger,
                false,
            ),
            MenuEntry::SubMenu(menu) => (
                RowKind::SubMenu,
                Some(menu.key.clone()),
                menu.label.clone(),
                None,
                None,
                menu.enabled,
                false,
                menu.open,
            ),
            MenuEntry::Group(group) => (
                RowKind::Group,
                None,
                group.label.clone(),
                None,
                None,
                false,
                false,
                false,
            ),
            MenuEntry::Divider => (
                RowKind::Divider,
                None,
                String::new(),
                None,
                None,
                false,
                false,
                false,
            ),
        };
        let row_bounds = Rect::from_min_max(
            Vec2::new(bounds.min.x + style.padding.x, *cursor_y),
            Vec2::new(
                bounds.max.x - style.padding.x,
                *cursor_y + style.item_height,
            ),
        );
        rows.push(MenuRow {
            kind,
            key,
            label,
            icon,
            icon_ref: entry.icon_ref().cloned(),
            extra,
            bounds: row_bounds,
            depth,
            enabled,
            danger,
            open,
        });
        *cursor_y = row_bounds.max.y + style.item_spacing;
        match entry {
            MenuEntry::SubMenu(menu) if menu.open => {
                append_vertical_rows(&menu.children, depth + 1, bounds, style, cursor_y, rows)
            }
            MenuEntry::Group(group) => {
                append_vertical_rows(&group.children, depth, bounds, style, cursor_y, rows)
            }
            _ => {}
        }
    }
}

fn measure_entries(
    entries: &[MenuEntry],
    depth: usize,
    style: &MenuStyle,
    count: &mut usize,
    width: &mut f32,
) {
    for entry in entries {
        *count += 1;
        let label = match entry {
            MenuEntry::Item(item) => &item.label,
            MenuEntry::SubMenu(menu) => &menu.label,
            MenuEntry::Group(group) => &group.label,
            MenuEntry::Divider => "",
        };
        *width = (*width).max(
            estimate_text_size(label, style.font_size).x
                + style.item_padding.x * 2.0
                + depth as f32 * style.inline_indent
                + entry.icon_width(style)
                + match entry {
                    MenuEntry::Item(item) => item.extra.as_ref().map_or(0.0, |extra| {
                        estimate_text_size(extra, style.extra_font_size).x + style.icon_gap
                    }),
                    MenuEntry::SubMenu(_) => MENU_ICON_SIZE + style.icon_gap,
                    _ => 0.0,
                },
        );
        match entry {
            MenuEntry::SubMenu(menu) if menu.open => {
                measure_entries(&menu.children, depth + 1, style, count, width)
            }
            MenuEntry::Group(group) => measure_entries(&group.children, depth, style, count, width),
            _ => {}
        }
    }
}

fn collect_keys<'a>(entries: &'a [MenuEntry], keys: &mut Vec<&'a str>) {
    for entry in entries {
        if let Some(key) = entry.key() {
            keys.push(key);
        }
        match entry {
            MenuEntry::SubMenu(menu) => collect_keys(&menu.children, keys),
            MenuEntry::Group(group) => collect_keys(&group.children, keys),
            MenuEntry::Item(_) | MenuEntry::Divider => {}
        }
    }
}

fn validate_entry_keys(entry: &MenuEntry, seen: &mut Vec<String>) -> Result<(), MenuError> {
    if let Some(key) = entry.key() {
        if key.trim().is_empty() {
            return Err(MenuError::EmptyKey);
        }
        if seen.iter().any(|existing| existing == key) {
            return Err(MenuError::DuplicateKey(key.to_owned()));
        }
        seen.push(key.to_owned());
    }
    match entry {
        MenuEntry::SubMenu(menu) => {
            for child in &menu.children {
                validate_entry_keys(child, seen)?;
            }
        }
        MenuEntry::Group(group) => {
            for child in &group.children {
                validate_entry_keys(child, seen)?;
            }
        }
        MenuEntry::Item(_) | MenuEntry::Divider => {}
    }
    Ok(())
}

fn find_item<'a>(entries: &'a [MenuEntry], key: &str) -> Option<&'a NavigationMenuItem> {
    for entry in entries {
        match entry {
            MenuEntry::Item(item) if item.key == key => return Some(item),
            MenuEntry::SubMenu(menu) => {
                if let Some(item) = find_item(&menu.children, key) {
                    return Some(item);
                }
            }
            MenuEntry::Group(group) => {
                if let Some(item) = find_item(&group.children, key) {
                    return Some(item);
                }
            }
            _ => {}
        }
    }
    None
}

fn find_item_mut<'a>(
    entries: &'a mut [MenuEntry],
    key: &str,
) -> Option<&'a mut NavigationMenuItem> {
    for entry in entries {
        match entry {
            MenuEntry::Item(item) if item.key == key => return Some(item),
            MenuEntry::SubMenu(menu) => {
                if let Some(item) = find_item_mut(&mut menu.children, key) {
                    return Some(item);
                }
            }
            MenuEntry::Group(group) => {
                if let Some(item) = find_item_mut(&mut group.children, key) {
                    return Some(item);
                }
            }
            _ => {}
        }
    }
    None
}

fn find_submenu_mut<'a>(
    entries: &'a mut [MenuEntry],
    key: &str,
) -> Option<&'a mut NavigationSubMenu> {
    for entry in entries {
        match entry {
            MenuEntry::SubMenu(menu) => {
                if menu.key == key {
                    return Some(menu);
                }
                if let Some(found) = find_submenu_mut(&mut menu.children, key) {
                    return Some(found);
                }
            }
            MenuEntry::Group(group) => {
                if let Some(found) = find_submenu_mut(&mut group.children, key) {
                    return Some(found);
                }
            }
            MenuEntry::Item(_) | MenuEntry::Divider => {}
        }
    }
    None
}

fn text_origin_y(bounds: Rect, font_size: f32) -> f32 {
    bounds.min.y + (bounds.height() - font_size).max(0.0) * 0.5
}

fn draw_chevron(renderer: &mut Renderer, bounds: Rect, open: bool, style: &MenuStyle) {
    let center = Vec2::new(
        bounds.max.x - style.item_padding.x,
        (bounds.min.y + bounds.max.y) * 0.5,
    );
    let half = style.chevron_size * 0.5;
    let points = if open {
        [
            Vec2::new(center.x - half, center.y - half * 0.5),
            Vec2::new(center.x, center.y + half * 0.5),
            Vec2::new(center.x + half, center.y - half * 0.5),
        ]
    } else {
        [
            Vec2::new(center.x - half * 0.5, center.y - half),
            Vec2::new(center.x + half * 0.5, center.y),
            Vec2::new(center.x - half * 0.5, center.y + half),
        ]
    };
    renderer.draw_polyline(&points, StrokeStyle::new(style.text_color, 1.5), false);
}

fn draw_active_bar(renderer: &mut Renderer, bounds: Rect, mode: MenuMode, style: &MenuStyle) {
    let bar = if mode == MenuMode::Horizontal {
        Rect::from_min_max(
            Vec2::new(bounds.min.x, bounds.max.y - style.active_bar_size),
            bounds.max,
        )
    } else {
        Rect::from_min_max(
            Vec2::new(bounds.max.x - style.active_bar_size, bounds.min.y),
            bounds.max,
        )
    };
    renderer.draw_rect(bar, Some(style.active_bar_color), None);
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

impl Menu {
    fn apply_resolved_style(&mut self, style: MenuStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    pub(crate) fn set_declarative_style(&mut self, style: MenuStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl MenuStyle {
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.border_width == other.border_width
            && self.popup_border_width == other.popup_border_width
            && self.corner_radii == other.corner_radii
            && self.item_corner_radii == other.item_corner_radii
            && self.padding == other.padding
            && self.item_padding == other.item_padding
            && self.item_height == other.item_height
            && self.item_spacing == other.item_spacing
            && self.inline_indent == other.inline_indent
            && self.min_width == other.min_width
            && self.font_size == other.font_size
            && self.extra_font_size == other.extra_font_size
            && self.active_bar_size == other.active_bar_size
            && self.icon_gap == other.icon_gap
            && self.chevron_size == other.chevron_size
    }
}

impl Menu {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

impl Menu {
    fn event_update(&self, event: MenuEvent) -> WidgetUpdate {
        let mut output = WidgetUpdate {
            layout_requested: event.open_changed.is_some(),
            ..WidgetUpdate::default()
        };
        if let Some(key) = event.clicked {
            output.actions.push(
                UiAction::new(self.id, UiActionKind::Activated)
                    .with_value(UiActionValue::Text(key)),
            );
        }
        if event.selection_changed
            && let Some(key) = event.selected
        {
            output.actions.push(
                UiAction::new(self.id, UiActionKind::SelectionChanged)
                    .with_value(UiActionValue::Text(key)),
            );
        }
        if let Some((key, open)) = event.open_changed {
            output.actions.push(
                UiAction::new(
                    self.id,
                    if open {
                        UiActionKind::Expanded
                    } else {
                        UiActionKind::Collapsed
                    },
                )
                .with_value(UiActionValue::Text(key)),
            );
        }
        output
    }
}

#[cfg(test)]
mod tests {
    use crate::widgets::widget::{OverlayWidget, WidgetSurface};
    use super::*;
    use crate::widgets::{PointerState, UiInput, UiScene};

    fn sample_menu() -> Menu {
        let mut menu = Menu::new();
        menu.push(MenuEntry::item("home", "首页")).unwrap();
        menu.push(MenuEntry::SubMenu(
            NavigationSubMenu::new("assets", "素材")
                .with_children([MenuEntry::item("models", "模型")])
                .opened(true),
        ))
        .unwrap();
        menu
    }

    #[test]
    fn rejects_duplicate_keys_across_nested_entries() {
        let mut menu = sample_menu();
        let error = menu.push(MenuEntry::item("models", "重复")).unwrap_err();
        assert_eq!(error, MenuError::DuplicateKey("models".into()));
    }

    #[test]
    fn click_selects_leaf_and_submenu_click_toggles_open() {
        let mut menu = sample_menu();
        menu.layout(Vec2::ZERO, Vec2::new(240.0, 400.0));
        let home = menu.rows[0].bounds;
        let point = Vec2::new(home.min.x + 10.0, home.min.y + 10.0);
        menu.update_interaction(EventState {
            pointer: Some(PointerState {
                position: point,
                pressed: true,
                released: false,
            }),
            ..Default::default()
        });
        let event = menu.update_interaction(EventState {
            pointer: Some(PointerState {
                position: point,
                pressed: false,
                released: true,
            }),
            focus: true,
            focus_visible: true,
            ..Default::default()
        });
        assert_eq!(event.clicked.as_deref(), Some("home"));
        assert_eq!(menu.selected_key(), Some("home"));

        menu.layout(Vec2::ZERO, Vec2::new(240.0, 400.0));
        let submenu = menu
            .rows
            .iter()
            .find(|row| row.key.as_deref() == Some("assets"))
            .unwrap()
            .bounds;
        let point = Vec2::new(submenu.min.x + 10.0, submenu.min.y + 10.0);
        menu.update_interaction(EventState {
            pointer: Some(PointerState {
                position: point,
                pressed: true,
                released: false,
            }),
            ..Default::default()
        });
        let event = menu.update_interaction(EventState {
            pointer: Some(PointerState {
                position: point,
                pressed: false,
                released: true,
            }),
            ..Default::default()
        });
        assert_eq!(event.open_changed, Some(("assets".into(), false)));
    }

    #[test]
    fn registered_menu_icons_include_horizontal_popup_and_respect_clip() {
        let mut menu = Menu::new();
        menu.set_mode(MenuMode::Horizontal);
        menu.push(MenuEntry::SubMenu(
            NavigationSubMenu::new("file", "File")
                .with_icon_ref(IconRef::from_static("test/folder"))
                .with_children([MenuEntry::Item(
                    NavigationMenuItem::new("open", "Open")
                        .with_icon_ref(IconRef::from_static("test/open")),
                )]),
        ))
        .unwrap();
        menu.layout(Vec2::ZERO, Vec2::new(400.0, 30.0));
        let viewport = Rect::from_min_max(Vec2::ZERO, Vec2::new(400.0, 300.0));
        assert_eq!(IconRequestCollector::collect(&menu, viewport, 2.0).len(), 1);
        let row = &menu.rows[0];
        assert!(row.icon_ref.is_some());
        assert!(
            row.bounds.width()
                >= estimate_text_size("File", menu.style.font_size).x
                    + MENU_ICON_SIZE
                    + menu.style.icon_gap
                    + menu.style.item_padding.x * 2.0
        );
        assert!(menu.set_open("file", true));
        assert_eq!(IconRequestCollector::collect(&menu, viewport, 2.0).len(), 2);
        let popup_bounds = menu.horizontal_popup.as_ref().unwrap().bounds();
        let mut requests = IconRequestCollector::new(popup_bounds, 2.0);
        menu.collect_icon_requests(&mut requests);
        assert_eq!(
            requests.len(),
            1,
            "only detached popup intersects this clip"
        );
        menu.set_open("file", false);
        let mut requests = IconRequestCollector::new(popup_bounds, 2.0);
        menu.collect_icon_requests(&mut requests);
        assert!(
            requests.is_empty(),
            "closed popup must not prepare resources"
        );
    }

    #[test]
    fn menu_resource_replaces_glyph_and_disabled_fallback_uses_disabled_color() {
        let entry = NavigationMenuItem::new("open", "")
            .with_icon("old")
            .with_icon_ref(IconRef::from_static("test/open"))
            .disabled();
        assert!(entry.icon.is_none());
        let mut menu = Menu::new();
        menu.push(MenuEntry::Item(entry)).unwrap();
        menu.layout(Vec2::ZERO, Vec2::new(260.0, 80.0));
        let rect = menu_icon_bounds(&menu.rows[0], &menu.style);
        let mut font = crate::font::FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        menu.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert!(
            mesh.vertices.iter().any(|vertex| {
                vertex.color == menu.style.disabled_text_color
                    && vertex.pos.x >= rect.min.x - 1.0
                    && vertex.pos.x <= rect.max.x + 1.0
            }),
            "missing registered resources still render a disabled-color fallback"
        );
    }

    #[test]
    fn managed_menu_follows_runtime_theme() {
        let mut menu = Menu::new();
        menu.apply_theme(&Theme::light());
        assert_eq!(menu.style().background, Theme::light().palette.surface);
        assert_eq!(
            menu.style().selected_text_color,
            Theme::light().palette.accent
        );
    }

    #[test]
    fn horizontal_submenu_uses_a_detached_popup_and_emits_leaf_command() {
        let mut menu = Menu::new();
        menu.set_mode(MenuMode::Horizontal);
        menu.set_selectable(false);
        menu.style_mut().background = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
        menu.style_mut().popup_background = Color32::from_rgba_unmultiplied(20, 24, 31, 255);
        menu.push(MenuEntry::SubMenu(
            NavigationSubMenu::new("file", "文件").with_children([
                MenuEntry::item("file.open", "打开"),
                MenuEntry::item("file.save", "保存"),
            ]),
        ))
        .unwrap();
        menu.layout(Vec2::ZERO, Vec2::new(400.0, 28.0));
        let trigger = menu.rows[0].bounds;
        let trigger_point = (trigger.min + trigger.max) * 0.5;

        menu.update_interaction(EventState {
            pointer: Some(PointerState {
                position: trigger_point,
                pressed: true,
                released: false,
            }),
            ..Default::default()
        });
        let opened = menu.update_interaction(EventState {
            pointer: Some(PointerState {
                position: trigger_point,
                pressed: false,
                released: true,
            }),
            ..Default::default()
        });
        assert_eq!(opened.open_changed, Some(("file".into(), true)));
        assert!(menu.overlay_descriptor().is_some());
        assert_eq!(
            menu.horizontal_popup.as_ref().unwrap().style().background,
            menu.style().popup_background
        );
        assert_eq!(
            menu.horizontal_popup
                .as_ref()
                .unwrap()
                .style()
                .background
                .a(),
            255
        );

        let leaf = menu.horizontal_popup.as_ref().unwrap().rows[0].bounds;
        let leaf_point = (leaf.min + leaf.max) * 0.5;
        menu.update_interaction(EventState {
            pointer: Some(PointerState {
                position: leaf_point,
                pressed: true,
                released: false,
            }),
            ..Default::default()
        });
        menu.update_interaction(EventState {
            pointer: Some(PointerState {
                position: leaf_point,
                pressed: false,
                released: false,
            }),
            ..Default::default()
        });
        let activated = menu.update_interaction(EventState {
            pointer: Some(PointerState {
                position: leaf_point,
                pressed: false,
                released: true,
            }),
            ..Default::default()
        });
        assert_eq!(activated.clicked.as_deref(), Some("file.open"));
        assert!(menu.overlay_descriptor().is_none());
    }

    #[test]
    fn horizontal_popup_activates_leaf_on_release_when_host_consumed_press() {
        let mut menu = Menu::new();
        menu.set_mode(MenuMode::Horizontal);
        menu.set_selectable(false);
        menu.push(MenuEntry::SubMenu(
            NavigationSubMenu::new("file", "文件")
                .with_children([MenuEntry::item("file.new", "创建项目")]),
        ))
        .unwrap();
        menu.layout(Vec2::ZERO, Vec2::new(400.0, 28.0));
        let trigger = menu.rows[0].bounds;
        let trigger_point = (trigger.min + trigger.max) * 0.5;
        menu.update_interaction(EventState {
            pointer: Some(PointerState {
                position: trigger_point,
                pressed: true,
                released: false,
            }),
            ..Default::default()
        });
        menu.update_interaction(EventState {
            pointer: Some(PointerState {
                position: trigger_point,
                pressed: false,
                released: true,
            }),
            ..Default::default()
        });

        let leaf = menu.horizontal_popup.as_ref().unwrap().rows[0].bounds;
        let activated = menu.update_interaction(EventState {
            pointer: Some(PointerState {
                position: (leaf.min + leaf.max) * 0.5,
                pressed: false,
                released: true,
            }),
            ..Default::default()
        });

        assert_eq!(activated.clicked.as_deref(), Some("file.new"));
        assert!(menu.overlay_descriptor().is_none());
    }

    #[test]
    fn horizontal_menu_uses_content_width_in_a_wider_title_bar_slot() {
        let mut menu = Menu::new();
        menu.set_mode(MenuMode::Horizontal);
        menu.push(MenuEntry::sub_menu("file", "文件")).unwrap();
        menu.push(MenuEntry::sub_menu("edit", "编辑")).unwrap();
        menu.layout(Vec2::ZERO, Vec2::new(500.0, 28.0));

        assert!(menu.bounds().width() < 500.0);
        assert_eq!(menu.bounds().width(), menu.preferred_size().x);
    }

    #[test]
    fn scene_routes_horizontal_popup_leaf_back_to_the_menu_command_source() {
        let mut menu = Menu::new();
        menu.set_mode(MenuMode::Horizontal);
        menu.set_selectable(false);
        menu.push(MenuEntry::SubMenu(
            NavigationSubMenu::new("file", "文件")
                .with_children([MenuEntry::item("file.open", "打开")]),
        ))
        .unwrap();
        let menu_id = menu.id();
        let mut scene = UiScene::new(menu);
        let size = Vec2::new(480.0, 240.0);
        scene.update(size, UiInput::default());
        let trigger = scene.widget(menu_id).unwrap().bounds();
        let trigger_position = Vec2::new(trigger.min.x + 20.0, trigger.min.y + 14.0);

        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: trigger_position,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: trigger_position,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );
        let popup = scene
            .widget(menu_id)
            .and_then(|widget| widget.as_any().downcast_ref::<Menu>())
            .and_then(Menu::popup_bounds)
            .expect("horizontal submenu should open as a scene overlay");
        assert_eq!(scene.overlay_manager().entries().len(), 1);

        let item_position = Vec2::new(popup.min.x + 18.0, popup.min.y + 18.0);
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: item_position,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        let selected = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: item_position,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );
        assert!(selected.actions.iter().any(|action| {
            action.source == menu_id
                && action.kind == UiActionKind::Activated
                && action.value == UiActionValue::Text("file.open".into())
        }));
    }
}
