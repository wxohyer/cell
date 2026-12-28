//! Menu 菜单状态变更、展开折叠、键盘导航与条目操作实现。

use super::*;

impl Menu {
    /// 按默认主题创建空菜单，初始为垂直模式。
    pub fn new() -> Self {
        Self::themed(MenuStyle::from_theme(&Theme::default()), true)
    }

    /// 以显式视觉样式创建空菜单，不自动跟随主题。
    pub fn with_style(style: MenuStyle) -> Self {
        Self::themed(style, false)
    }

    pub(super) fn themed(style: MenuStyle, theme_managed: bool) -> Self {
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
            last_hovered_key: None,
            pressed_key: None,
            hover_motion: InteractionMotion::default(),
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

    pub(crate) fn advance_motion(&mut self, delta_seconds: f32, theme: MotionTheme) -> bool {
        let hovered_enabled = self.hovered_key.as_deref().is_some_and(|key| {
            self.rows
                .iter()
                .any(|row| row.enabled && row.key.as_deref() == Some(key))
        });
        let active_hovered = if hovered_enabled {
            self.hovered_key.as_deref()
        } else {
            None
        };
        if active_hovered.is_some() && active_hovered != self.last_hovered_key.as_deref() {
            self.last_hovered_key = active_hovered.map(str::to_owned);
            self.hover_motion.snap_to(false, false, false);
        }
        let mut changed = self.hover_motion.update(
            active_hovered.is_some(),
            self.pressed_key.is_some(),
            false,
            delta_seconds,
            theme,
        );
        if active_hovered.is_none() && self.hover_motion.hover() <= f32::EPSILON {
            self.last_hovered_key = None;
        }
        if let Some(popup) = &mut self.horizontal_popup {
            changed |= popup.advance_motion(delta_seconds, theme);
        }
        if changed {
            self.dirty = true;
        }
        changed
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

    /// Keep command identity and keyboard focus while updating contextual labels.
    pub fn set_item_label(&mut self, key: &str, label: String) -> bool {
        let Some(item) = find_item_mut(&mut self.entries, key) else {
            return false;
        };
        if item.label == label {
            return false;
        }
        item.label = label;
        self.rebuild_rows();
        self.sync_horizontal_popup();
        true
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

    /// 作为弹出命令菜单（如 Dropdown）使用时，按同心圆角与浮层描边配置外观，
    /// 同时保留主题跟随能力。
    pub(crate) fn apply_popup_chrome(&mut self, theme: &Theme) {
        if !self.theme_managed {
            return;
        }
        let inset = self.style.padding.x.min(self.style.padding.y);
        self.style.corner_radii = CornerRadii::same(theme.metrics.corner_radius + inset);
        self.style.border_color = Some(theme.palette.border);
        self.style.border_width = 1.0;
        self.dirty = true;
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

    pub(super) fn activate_key(&mut self, key: &str, event: &mut MenuEvent) {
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

    pub(super) fn preferred_metrics(&self) -> Vec2 {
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
        let mut total_height = 0.0f32;
        let mut max_width = self.style.min_width;
        measure_entries(
            &self.entries,
            0,
            &self.style,
            &mut row_count,
            &mut total_height,
            &mut max_width,
        );
        Vec2::new(
            max_width + self.style.padding.x * 2.0,
            self.style.padding.y * 2.0
                + total_height
                + row_count.saturating_sub(1) as f32 * self.style.item_spacing,
        )
    }

    pub(super) fn rebuild_rows(&mut self) {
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

    pub(super) fn close_horizontal_popup(&mut self) -> Option<String> {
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

    pub(super) fn sync_horizontal_popup(&mut self) {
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
        popup_style.corner_radii =
            CornerRadii::same(crate::Theme::default().metrics.overlay_corner_radius);
        popup_style.shadow = Some(self.style.popup_shadow);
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
    pub(super) fn semantic_rows(&self, owner: WidgetId) -> Vec<crate::SemanticsNode> {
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

    pub(super) fn keyboard_event(&mut self, key: super::super::widget::UiKey) -> WidgetUpdate {
        use super::super::widget::UiKey;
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

    pub(super) fn navigate_key(&mut self, key: super::super::widget::UiKey) -> MenuEvent {
        use super::super::widget::UiKey;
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

