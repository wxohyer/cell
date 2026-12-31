//! 文本与数值编辑控件共享的内置右键编辑菜单（撤销 / 重做 / 剪切 / 复制 / 粘贴 / 删除 / 全选）。

use math::{Rect, Vec2};

use crate::{ContextMenu, MenuItem, TextEditState, Theme, Widget, WidgetId};

/// 右键编辑菜单触发的标准编辑命令。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditMenuCommand {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    Delete,
    SelectAll,
}

impl EditMenuCommand {
    /// 将菜单命令转为 `TextInput` / `InputNumber` / `DatePicker` 共用的 `TextEditState`。
    pub(crate) fn into_text_edit(self) -> TextEditState {
        match self {
            Self::Undo => TextEditState {
                undo: true,
                ..Default::default()
            },
            Self::Redo => TextEditState {
                redo: true,
                ..Default::default()
            },
            Self::Cut => TextEditState {
                cut: true,
                ..Default::default()
            },
            Self::Copy => TextEditState {
                copy: true,
                ..Default::default()
            },
            Self::Paste => TextEditState {
                paste_requested: true,
                ..Default::default()
            },
            Self::Delete => TextEditState {
                delete: 1,
                ..Default::default()
            },
            Self::SelectAll => TextEditState {
                select_all: true,
                ..Default::default()
            },
        }
    }
}

/// 描述当前编辑态下各标准编辑命令的可用性与展示形态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct EditMenuCapabilities {
    pub(crate) can_undo: bool,
    pub(crate) can_redo: bool,
    pub(crate) can_cut: bool,
    pub(crate) can_copy: bool,
    pub(crate) can_paste: bool,
    pub(crate) can_delete: bool,
    pub(crate) can_select_all: bool,
    pub(crate) show_undo_redo: bool,
    pub(crate) show_delete: bool,
    pub(crate) show_select_all: bool,
    pub(crate) copy_only: bool,
}

impl EditMenuCapabilities {
    /// 完整编辑菜单：剪切 / 复制 / 粘贴 + 分隔线 + 全选。
    pub(crate) fn full(
        can_cut: bool,
        can_copy: bool,
        can_paste: bool,
        can_select_all: bool,
    ) -> Self {
        Self {
            can_cut,
            can_copy,
            can_paste,
            can_select_all,
            show_select_all: true,
            copy_only: false,
            ..Self::default()
        }
    }

    /// 附带撤销、重做与删除项（供拥有局部编辑历史的 `TextInput` 使用）。
    pub(crate) fn with_history(mut self, can_undo: bool, can_redo: bool, can_delete: bool) -> Self {
        self.can_undo = can_undo;
        self.can_redo = can_redo;
        self.can_delete = can_delete;
        self.show_undo_redo = true;
        self.show_delete = true;
        self
    }

    /// 轻量行内编辑菜单：剪切 / 复制 / 粘贴（无独立选区时省略全选）。
    pub(crate) fn inline_edit(can_cut: bool, can_copy: bool, can_paste: bool) -> Self {
        Self {
            can_cut,
            can_copy,
            can_paste,
            show_select_all: false,
            copy_only: false,
            ..Self::default()
        }
    }

    /// 只读可复制菜单：仅展示“复制”。
    pub(crate) fn copy_only(can_copy: bool) -> Self {
        Self {
            can_copy,
            copy_only: true,
            ..Self::default()
        }
    }
}

/// 懒创建的嵌入式右键编辑菜单容器，统一管理主题同步、浮层定位与子树访问。
#[derive(Clone, Debug, Default)]
pub(crate) struct EditContextMenu {
    menu: Option<Box<ContextMenu>>,
}

impl EditContextMenu {
    pub(crate) fn as_context_menu(&self) -> Option<&ContextMenu> {
        self.menu.as_deref()
    }

    pub(crate) fn is_visible(&self) -> bool {
        self.menu.as_deref().is_some_and(ContextMenu::is_visible)
    }

    pub(crate) fn apply_theme(&mut self, theme: &Theme) {
        if let Some(menu) = &mut self.menu {
            menu.apply_theme(theme);
        }
    }

    /// 若当前菜单可见则关闭并返回 true。
    pub(crate) fn close(&mut self) -> bool {
        if let Some(menu) = &mut self.menu
            && menu.is_visible()
        {
            menu.set_visible(false);
            return true;
        }
        false
    }

    /// 按当前能力刷新菜单项并在指定场景坐标打开。
    pub(crate) fn open(
        &mut self,
        owner_id: WidgetId,
        namespace: &str,
        theme: &Theme,
        scene_position: Vec2,
        capabilities: EditMenuCapabilities,
    ) {
        let locale = crate::locale::current_locale();
        let undo_key = crate::UiLocale::format_shortcut(true, false, false, "Z");
        let redo_key = crate::UiLocale::format_shortcut(true, true, false, "Z");
        let cut_key = crate::UiLocale::format_shortcut(true, false, false, "X");
        let copy_key = crate::UiLocale::format_shortcut(true, false, false, "C");
        let paste_key = crate::UiLocale::format_shortcut(true, false, false, "V");
        let select_all_key = crate::UiLocale::format_shortcut(true, false, false, "A");

        let mut items = Vec::with_capacity(9);
        if capabilities.copy_only {
            let mut copy = MenuItem::new(locale.text(crate::UiTextKey::EditCopy))
                .with_key("copy")
                .with_shortcut(copy_key);
            copy.enabled = capabilities.can_copy;
            items.push(copy);
        } else {
            if capabilities.show_undo_redo {
                let mut undo = MenuItem::new(locale.text(crate::UiTextKey::EditUndo))
                    .with_key("undo")
                    .with_shortcut(undo_key);
                undo.enabled = capabilities.can_undo;
                let mut redo = MenuItem::new(locale.text(crate::UiTextKey::EditRedo))
                    .with_key("redo")
                    .with_shortcut(redo_key);
                redo.enabled = capabilities.can_redo;
                items.push(undo);
                items.push(redo);
                items.push(MenuItem::separator());
            }
            let mut cut = MenuItem::new(locale.text(crate::UiTextKey::EditCut))
                .with_key("cut")
                .with_shortcut(cut_key);
            cut.enabled = capabilities.can_cut;
            let mut copy = MenuItem::new(locale.text(crate::UiTextKey::EditCopy))
                .with_key("copy")
                .with_shortcut(copy_key);
            copy.enabled = capabilities.can_copy;
            let mut paste = MenuItem::new(locale.text(crate::UiTextKey::EditPaste))
                .with_key("paste")
                .with_shortcut(paste_key);
            paste.enabled = capabilities.can_paste;
            items.push(cut);
            items.push(copy);
            items.push(paste);
            if capabilities.show_delete {
                let mut delete = MenuItem::new(locale.text(crate::UiTextKey::EditDelete))
                    .with_key("delete")
                    .with_shortcut("Delete");
                delete.enabled = capabilities.can_delete;
                items.push(delete);
            }
            if capabilities.show_select_all {
                let mut select_all = MenuItem::new(locale.text(crate::UiTextKey::EditSelectAll))
                    .with_key("select_all")
                    .with_shortcut(select_all_key);
                select_all.enabled = capabilities.can_select_all;
                items.push(MenuItem::separator());
                items.push(select_all);
            }
        }

        let menu = self.menu.get_or_insert_with(|| {
            let mut menu =
                ContextMenu::themed_with_id(crate::virtual_semantics_id(owner_id, namespace));
            menu.set_global_overlay(true);
            menu.set_capture_keyboard(true);
            menu.apply_theme(theme);
            Box::new(menu)
        });
        menu.apply_theme(theme);
        let _ = menu.set_items(items);
        // 使用宽松初始视口定位，随后 Scene 的 prepare_overlays 会按实际窗口矩形精确钳制。
        let fallback_viewport = Rect::from_min_max(Vec2::ZERO, Vec2::new(4096.0, 4096.0));
        menu.open_at(scene_position, fallback_viewport);
    }

    /// 在 Bubble 阶段消费菜单项激活，关闭菜单并返回对应编辑命令。
    pub(crate) fn take_command(&mut self) -> Option<EditMenuCommand> {
        let menu = self.menu.as_mut()?;
        let selected_id = menu.take_last_selected()?;
        let command = match menu.key_for(selected_id) {
            Some("undo") => Some(EditMenuCommand::Undo),
            Some("redo") => Some(EditMenuCommand::Redo),
            Some("cut") => Some(EditMenuCommand::Cut),
            Some("copy") => Some(EditMenuCommand::Copy),
            Some("paste") => Some(EditMenuCommand::Paste),
            Some("delete") => Some(EditMenuCommand::Delete),
            Some("select_all") => Some(EditMenuCommand::SelectAll),
            _ => None,
        };
        menu.set_visible(false);
        command
    }

    pub(crate) fn visit_visible(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(menu) = &self.menu
            && menu.is_visible()
        {
            visitor(menu.as_ref());
        }
    }

    pub(crate) fn visit_visible_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(menu) = &mut self.menu
            && menu.is_visible()
        {
            visitor(menu.as_mut());
        }
    }

    pub(crate) fn visit_all(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(menu) = &self.menu {
            visitor(menu.as_ref());
        }
    }

    pub(crate) fn visit_all_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(menu) = &mut self.menu {
            visitor(menu.as_mut());
        }
    }

    pub(crate) fn visible_widget(&self) -> Option<&dyn Widget> {
        self.menu
            .as_deref()
            .filter(|menu| menu.is_visible())
            .map(|menu| menu as &dyn Widget)
    }

    pub(crate) fn visible_widget_mut(&mut self) -> Option<&mut dyn Widget> {
        self.menu
            .as_deref_mut()
            .filter(|menu| menu.is_visible())
            .map(|menu| menu as &mut dyn Widget)
    }
}
