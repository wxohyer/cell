//! MenuStyle 样式定义及菜单布局测量、键值校验与绘制辅助函数。

use super::*;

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
    /// 弹出形态（子菜单）阴影；内联菜单为 None，弹出时填 popup_shadow。
    pub shadow: Option<crate::frame::Shadow>,
    /// 子菜单弹出阴影预设（L2 档），随主题刷新。
    pub popup_shadow: crate::frame::Shadow,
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
            shadow: None,
            popup_shadow: theme.shadow(crate::ShadowLevel::Popup),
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
            selected_background: palette.selection_surface(),
            selected_text_color: theme.accent_ink(),
            danger_text_color: palette.danger,
            danger_hover_color: palette.danger,
            divider_color: palette.border,
            active_bar_color: theme.accent_ink(),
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

pub(super) fn menu_icon_bounds(row: &MenuRow, style: &MenuStyle) -> Rect {
    let origin = Vec2::new(
        row.bounds.min.x + style.item_padding.x + row.depth as f32 * style.inline_indent,
        row.bounds.min.y + (row.bounds.height() - MENU_ICON_SIZE) * 0.5,
    );
    Rect::from_min_max(origin, origin + Vec2::splat(MENU_ICON_SIZE))
}

pub(super) const MENU_DIVIDER_HEIGHT: f32 = 9.0;

pub(super) fn append_vertical_rows(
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
        let row_height = if kind == RowKind::Divider {
            MENU_DIVIDER_HEIGHT
        } else {
            style.item_height
        };
        let row_bounds = Rect::from_min_max(
            Vec2::new(bounds.min.x + style.padding.x, *cursor_y),
            Vec2::new(bounds.max.x - style.padding.x, *cursor_y + row_height),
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

pub(super) fn measure_entries(
    entries: &[MenuEntry],
    depth: usize,
    style: &MenuStyle,
    count: &mut usize,
    total_height: &mut f32,
    width: &mut f32,
) {
    for entry in entries {
        *count += 1;
        *total_height += if matches!(entry, MenuEntry::Divider) {
            MENU_DIVIDER_HEIGHT
        } else {
            style.item_height
        };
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
                measure_entries(&menu.children, depth + 1, style, count, total_height, width)
            }
            MenuEntry::Group(group) => {
                measure_entries(&group.children, depth, style, count, total_height, width)
            }
            _ => {}
        }
    }
}

pub(super) fn collect_keys<'a>(entries: &'a [MenuEntry], keys: &mut Vec<&'a str>) {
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

pub(super) fn validate_entry_keys(entry: &MenuEntry, seen: &mut Vec<String>) -> Result<(), MenuError> {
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

pub(super) fn find_item<'a>(entries: &'a [MenuEntry], key: &str) -> Option<&'a NavigationMenuItem> {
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

pub(super) fn find_item_mut<'a>(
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

pub(super) fn find_submenu_mut<'a>(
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

pub(super) fn text_origin_y(bounds: Rect, font_size: f32) -> f32 {
    bounds.min.y + (bounds.height() - font_size).max(0.0) * 0.5
}

pub(super) fn draw_chevron(renderer: &mut Renderer, bounds: Rect, open: bool, style: &MenuStyle) {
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

pub(super) fn draw_active_bar(renderer: &mut Renderer, bounds: Rect, mode: MenuMode, style: &MenuStyle) {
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

pub(super) use crate::geometry::rect_contains;

impl Menu {
    pub(super) fn apply_resolved_style(&mut self, style: MenuStyle) {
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
    pub(super) fn event_update(&self, event: MenuEvent) -> WidgetUpdate {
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

