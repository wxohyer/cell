//! 菜单条目的稳定身份与有界原子校验，不持有布局或输入状态。
use super::ContextMenu;
use crate::IconRef;
use std::collections::HashSet;
use uuid::Uuid;

/// 菜单项的唯一标识，使用 `Uuid` 避免冲突。
pub type MenuItemId = Uuid;

/// 菜单行的展示语义；勾选值由Host投影，选择动作不等同业务设置已成功。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum MenuItemKind {
    #[default]
    Command,
    Separator,
    GroupHeading,
    /// 在多列平铺菜单中开启新的一列（仅影响布局，不可交互）。
    ColumnBreak,
    Checkbox {
        checked: bool,
    },
    Radio {
        group: String,
        checked: bool,
    },
}
/// 右键菜单中的单个条目，包含文本、状态与 ID。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub id: MenuItemId,
    pub label: String,
    pub enabled: bool,
    pub children: Vec<MenuItem>,
    pub icon: Option<IconRef>,
    /// 业务命令键，与稳定条目ID分开；声明式可据此查找行为。
    pub key: Option<String>,
    pub kind: MenuItemKind,
    pub danger: bool,
    pub shortcut: Option<String>,
}

impl MenuItem {
    /// 创建具有新稳定 ID 的可用叶子条目。
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            label: label.into(),
            enabled: true,
            children: Vec::new(),
            icon: None,
            key: None,
            kind: MenuItemKind::Command,
            danger: false,
            shortcut: None,
        }
    }

    pub fn separator() -> Self {
        let mut item = Self::new("");
        item.kind = MenuItemKind::Separator;
        item
    }
    pub fn group_heading(label: impl Into<String>) -> Self {
        let mut item = Self::new(label);
        item.kind = MenuItemKind::GroupHeading;
        item
    }
    pub fn column_break() -> Self {
        let mut item = Self::new("");
        item.kind = MenuItemKind::ColumnBreak;
        item
    }
    pub fn checkbox(label: impl Into<String>, checked: bool) -> Self {
        let mut item = Self::new(label);
        item.kind = MenuItemKind::Checkbox { checked };
        item
    }
    pub fn radio(label: impl Into<String>, group: impl Into<String>, checked: bool) -> Self {
        let mut item = Self::new(label);
        item.kind = MenuItemKind::Radio {
            group: group.into(),
            checked,
        };
        item
    }
    pub fn with_danger(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }
    pub fn with_shortcut(mut self, shortcut: impl Into<String>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }
    pub fn is_actionable(&self) -> bool {
        self.enabled
            && !matches!(
                self.kind,
                MenuItemKind::Separator | MenuItemKind::GroupHeading | MenuItemKind::ColumnBreak
            )
    }
    pub fn checked(&self) -> Option<bool> {
        match self.kind {
            MenuItemKind::Checkbox { checked } | MenuItemKind::Radio { checked, .. } => {
                Some(checked)
            }
            _ => None,
        }
    }

    pub fn with_key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// 附加子条目，将当前项配置为级联菜单入口。
    pub fn with_children(mut self, children: impl IntoIterator<Item = MenuItem>) -> Self {
        self.children.extend(children);
        self
    }

    /// 为条目附加场景注册表图标引用。
    pub fn with_icon_ref(mut self, icon: IconRef) -> Self {
        self.icon = Some(icon);
        self
    }
}

/// 菜单数据未通过有界、唯一身份校验；失败时原菜单保持不动。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContextMenuItemsError {
    DuplicateId(MenuItemId),
    InvalidKey,
    DuplicateKey(String),
    TooManyItems,
    TooDeep,
    TextBudget,
    MissingItem(MenuItemId),
    IdentityChanged(MenuItemId),
    InvalidKind,
    RadioConflict(String),
}
impl std::fmt::Display for ContextMenuItemsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid ContextMenu items: {self:?}")
    }
}
impl std::error::Error for ContextMenuItemsError {}

pub(super) fn validate_items(items: &[MenuItem]) -> Result<(), ContextMenuItemsError> {
    let mut stack = vec![(items, 1usize)];
    let mut ids = HashSet::new();
    let mut keys = HashSet::new();
    let mut checked_groups = HashSet::new();
    let mut count = 0usize;
    let mut bytes = 0usize;
    while let Some((items, depth)) = stack.pop() {
        if depth > ContextMenu::MAX_DEPTH {
            return Err(ContextMenuItemsError::TooDeep);
        }
        for item in items {
            count += 1;
            if count > ContextMenu::MAX_ITEMS {
                return Err(ContextMenuItemsError::TooManyItems);
            }
            if !ids.insert(item.id) {
                return Err(ContextMenuItemsError::DuplicateId(item.id));
            }
            if !matches!(item.kind, MenuItemKind::Command) && !item.children.is_empty() {
                return Err(ContextMenuItemsError::InvalidKind);
            }
            if let MenuItemKind::Radio { group, checked } = &item.kind {
                if group.trim().is_empty() || group.len() > 4096 {
                    return Err(ContextMenuItemsError::InvalidKind);
                }
                bytes = bytes.saturating_add(group.len());
                if *checked && !checked_groups.insert(group.as_str()) {
                    return Err(ContextMenuItemsError::RadioConflict(group.clone()));
                }
            }
            if let Some(shortcut) = &item.shortcut {
                if shortcut.len() > 256 {
                    return Err(ContextMenuItemsError::TextBudget);
                }
                bytes = bytes.saturating_add(shortcut.len());
            }
            if matches!(
                item.kind,
                MenuItemKind::Separator | MenuItemKind::GroupHeading | MenuItemKind::ColumnBreak
            ) && (item.icon.is_some() || item.shortcut.is_some() || item.danger)
            {
                return Err(ContextMenuItemsError::InvalidKind);
            }
            if let Some(key) = &item.key {
                if key.trim().is_empty() || key.len() > 4096 {
                    return Err(ContextMenuItemsError::InvalidKey);
                }
                if !keys.insert(key.as_str()) {
                    return Err(ContextMenuItemsError::DuplicateKey(key.clone()));
                }
                bytes = bytes.saturating_add(key.len());
            }
            bytes = bytes.saturating_add(item.label.len());
            if item.label.len() > 4096 || bytes > ContextMenu::MAX_TEXT_BYTES {
                return Err(ContextMenuItemsError::TextBudget);
            }
            if !item.children.is_empty() {
                stack.push((&item.children, depth + 1));
            }
        }
    }
    Ok(())
}
pub(super) fn find_item_mut(items: &mut [MenuItem], id: MenuItemId) -> Option<&mut MenuItem> {
    for item in items {
        if item.id == id {
            return Some(item);
        }
        if let Some(found) = find_item_mut(&mut item.children, id) {
            return Some(found);
        }
    }
    None
}
