//! 通用工具栏控件（`Toolbar`）：支持分组按钮、切换按钮、分隔线、窄宽自动溢出菜单与漫游键盘导航。
//!
//! 溢出菜单复用 [`super::ContextMenu`] 浮层，自动继承视口钳制、Esc/外部点击关闭、
//! 图标、快捷键与勾选态展示。

use cell_icons::IconRef;
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    ContextMenu, MenuItem, UiActionKind, UiActionValue, UiOpenSource,
    pressable::PressableState,
    visual::{draw_focus_ring, lerp_color, multiply_alpha},
    widget::{
        BoundedSemanticsWidget, EventContext, FocusPolicy, PointerButton, PointerEventKind,
        SemanticsRole, UiEvent, UiEventKind, UiEventPhase, UiFocusEventKind, UiKey, Widget,
        WidgetId, WidgetInvalidation, WidgetPolicy, WidgetSemantics, WidgetSurface,
        estimate_text_size,
    },
};
use crate::{
    IconRequestCollector,
    geometry::rect_contains,
    layout::{LayoutSupport, MeasureInput},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 工具栏项类型。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolbarItemKind {
    Button,
    Toggle { active: bool },
    Separator,
}

/// 工具栏单个条目。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolbarItem {
    pub id: Uuid,
    pub key: String,
    pub label: String,
    pub icon: Option<IconRef>,
    pub shortcut: Option<String>,
    pub enabled: bool,
    pub kind: ToolbarItemKind,
}

impl ToolbarItem {
    pub fn button(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            key: key.into(),
            label: label.into(),
            icon: None,
            shortcut: None,
            enabled: true,
            kind: ToolbarItemKind::Button,
        }
    }

    pub fn toggle(key: impl Into<String>, label: impl Into<String>, active: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            key: key.into(),
            label: label.into(),
            icon: None,
            shortcut: None,
            enabled: true,
            kind: ToolbarItemKind::Toggle { active },
        }
    }

    pub fn separator() -> Self {
        Self {
            id: Uuid::new_v4(),
            key: String::new(),
            label: String::new(),
            icon: None,
            shortcut: None,
            enabled: false,
            kind: ToolbarItemKind::Separator,
        }
    }

    pub fn with_icon(mut self, icon: IconRef) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn with_shortcut(mut self, shortcut: impl Into<String>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn is_separator(&self) -> bool {
        matches!(self.kind, ToolbarItemKind::Separator)
    }

    pub fn is_actionable(&self) -> bool {
        self.enabled && !self.is_separator()
    }

    pub fn is_active(&self) -> bool {
        matches!(self.kind, ToolbarItemKind::Toggle { active: true })
    }
}

/// `Toolbar` 视觉样式快照，默认跟随当前主题。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToolbarStyle {
    pub background: Color32,
    pub border_color: Color32,
    pub show_background: bool,
    pub show_border: bool,
    pub item_hover_bg: Color32,
    pub item_pressed_bg: Color32,
    pub item_active_bg: Color32,
    pub item_active_border: Color32,
    pub text_color: Color32,
    pub active_text_color: Color32,
    pub disabled_text_color: Color32,
    pub separator_color: Color32,
    pub focus_ring_color: Color32,
    pub focus_ring_width: f32,
    pub focus_ring_gap: f32,
    pub padding: Vec2,
    pub item_gap: f32,
    pub item_height: f32,
    pub item_padding_x: f32,
    pub separator_width: f32,
    pub overflow_button_width: f32,
    pub icon_size: f32,
    pub icon_gap: f32,
    pub font_size: f32,
    pub corner_radius: f32,
    pub item_corner_radius: f32,
}

impl ToolbarStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let p = theme.palette;
        let m = theme.metrics;
        Self {
            background: p.surface,
            border_color: p.border,
            show_background: true,
            show_border: true,
            item_hover_bg: lerp_color(p.surface, p.accent, 0.12),
            item_pressed_bg: lerp_color(p.surface, p.accent, 0.22),
            item_active_bg: multiply_alpha(p.accent, 0.18),
            item_active_border: multiply_alpha(p.accent, 0.65),
            text_color: p.text,
            active_text_color: theme.accent_ink(),
            disabled_text_color: multiply_alpha(p.muted, 0.6),
            separator_color: p.border,
            focus_ring_color: p.accent,
            focus_ring_width: m.focus_ring_width,
            focus_ring_gap: m.focus_ring_gap,
            padding: Vec2::new(6.0, 5.0),
            item_gap: 4.0,
            item_height: m.control_height_compact.clamp(24.0, 32.0),
            item_padding_x: 9.0,
            separator_width: 9.0,
            overflow_button_width: 30.0,
            icon_size: 15.0,
            icon_gap: 5.0,
            font_size: 12.5,
            corner_radius: m.corner_radius,
            item_corner_radius: (m.corner_radius - 1.0).max(3.0),
        }
    }

    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.padding == other.padding
            && self.item_gap == other.item_gap
            && self.item_height == other.item_height
            && self.item_padding_x == other.item_padding_x
            && self.separator_width == other.separator_width
            && self.overflow_button_width == other.overflow_button_width
            && self.icon_size == other.icon_size
            && self.icon_gap == other.icon_gap
            && self.font_size == other.font_size
    }
}

impl Default for ToolbarStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ToolbarFocusTarget {
    Item(usize),
    Overflow,
}

#[derive(Clone, Copy, Debug)]
struct VisibleSlot {
    item_index: usize,
    rect: Rect,
}

/// 通用水平工具栏控件，支持窄宽自动折叠至溢出菜单及漫游键盘导航。
pub struct Toolbar {
    id: WidgetId,
    items: Vec<ToolbarItem>,
    style: ToolbarStyle,
    theme: Theme,
    theme_managed: bool,
    enabled: bool,
    bounds: Rect,
    visible_slots: Vec<VisibleSlot>,
    overflow_indices: Vec<usize>,
    overflow_rect: Option<Rect>,
    hovered_target: Option<ToolbarFocusTarget>,
    pressed_target: Option<ToolbarFocusTarget>,
    focused_target: Option<ToolbarFocusTarget>,
    interaction: PressableState,
    overflow_menu: Option<Box<ContextMenu>>,
    dirty: bool,
    layout_dirty: bool,
}

impl Toolbar {
    pub fn new(items: Vec<ToolbarItem>) -> Self {
        let theme = Theme::default();
        let mut toolbar = Self {
            id: Uuid::new_v4(),
            items,
            style: ToolbarStyle::from_theme(&theme),
            theme,
            theme_managed: true,
            enabled: true,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            visible_slots: Vec::new(),
            overflow_indices: Vec::new(),
            overflow_rect: None,
            hovered_target: None,
            pressed_target: None,
            focused_target: None,
            interaction: PressableState::default(),
            overflow_menu: None,
            dirty: true,
            layout_dirty: true,
        };
        toolbar.rebuild_layout();
        toolbar
    }

    pub fn items(&self) -> &[ToolbarItem] {
        &self.items
    }

    pub fn set_items(&mut self, items: Vec<ToolbarItem>) {
        if self.items != items {
            self.items = items;
            self.hovered_target = None;
            self.pressed_target = None;
            self.focused_target = None;
            self.close_overflow_menu();
            self.layout_dirty = true;
            self.dirty = true;
            self.rebuild_layout();
        }
    }

    pub fn is_item_active(&self, key: &str) -> bool {
        self.items
            .iter()
            .find(|item| item.key == key)
            .is_some_and(ToolbarItem::is_active)
    }

    /// 静默设置切换项激活状态（不发出用户动作）。
    pub fn set_item_active(&mut self, key: &str, active: bool) -> bool {
        let Some(item) = self.items.iter_mut().find(|item| item.key == key) else {
            return false;
        };
        if let ToolbarItemKind::Toggle { active: current } = &mut item.kind
            && *current != active
        {
            *current = active;
            self.dirty = true;
            return true;
        }
        false
    }

    /// 静默设置工具栏项启用状态（不发出用户动作）。
    pub fn set_item_enabled(&mut self, key: &str, enabled: bool) -> bool {
        let Some(item) = self.items.iter_mut().find(|item| item.key == key) else {
            return false;
        };
        if item.is_separator() || item.enabled == enabled {
            return false;
        }
        item.enabled = enabled;
        self.dirty = true;
        true
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            if !enabled {
                self.hovered_target = None;
                self.pressed_target = None;
                self.focused_target = None;
                self.interaction.reset();
                self.close_overflow_menu();
            }
            self.dirty = true;
        }
    }

    pub fn has_overflow(&self) -> bool {
        !self.overflow_indices.is_empty()
    }

    pub fn overflow_item_count(&self) -> usize {
        self.overflow_indices.len()
    }

    pub fn is_overflow_open(&self) -> bool {
        self.overflow_menu
            .as_deref()
            .is_some_and(ContextMenu::is_visible)
    }

    pub fn style(&self) -> &ToolbarStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut ToolbarStyle {
        self.theme_managed = false;
        self.layout_dirty = true;
        self.dirty = true;
        &mut self.style
    }

    fn item_width(&self, item: &ToolbarItem) -> f32 {
        if item.is_separator() {
            return self.style.separator_width;
        }
        let icon_w = if item.icon.is_some() {
            self.style.icon_size + if item.label.is_empty() { 0.0 } else { self.style.icon_gap }
        } else {
            0.0
        };
        let text_w = if item.label.is_empty() {
            0.0
        } else {
            estimate_text_size(&item.label, self.style.font_size).x
        };
        let raw = self.style.item_padding_x * 2.0 + icon_w + text_w + 2.0;
        raw.max(self.style.item_height)
    }

    fn rebuild_layout(&mut self) {
        self.visible_slots.clear();
        self.overflow_indices.clear();
        self.overflow_rect = None;

        if self.items.is_empty() {
            return;
        }
        let s = &self.style;
        let inner_w = (self.bounds.width() - s.padding.x * 2.0).max(0.0);
        let y = self.bounds.min.y + ((self.bounds.height() - s.item_height) * 0.5).max(0.0);
        let widths: Vec<f32> = self.items.iter().map(|it| self.item_width(it)).collect();
        let total_w: f32 = widths.iter().sum::<f32>()
            + self.items.len().saturating_sub(1) as f32 * s.item_gap;

        let needs_overflow = self.bounds.width() > 0.0 && total_w > inner_w + 0.5;
        let limit_w = if needs_overflow {
            (inner_w - s.overflow_button_width - s.item_gap).max(0.0)
        } else {
            f32::INFINITY
        };

        let mut x = self.bounds.min.x + s.padding.x;
        let mut used = 0.0;
        let mut split_at = self.items.len();

        for (index, item) in self.items.iter().enumerate() {
            let w = widths[index];
            let gap = if self.visible_slots.is_empty() {
                0.0
            } else {
                s.item_gap
            };
            if needs_overflow && used + gap + w > limit_w {
                split_at = index;
                break;
            }
            let rect = Rect::from_min_max(
                Vec2::new(x + gap, y),
                Vec2::new(x + gap + w, y + s.item_height),
            );
            self.visible_slots.push(VisibleSlot {
                item_index: index,
                rect,
            });
            x += gap + w;
            used += gap + w;
            let _ = item;
        }

        if split_at < self.items.len() {
            // 避免可见区域以孤立分隔线收尾。
            while self
                .visible_slots
                .last()
                .is_some_and(|slot| self.items[slot.item_index].is_separator())
            {
                self.visible_slots.pop();
            }
            for index in split_at..self.items.len() {
                if !self.items[index].is_separator() {
                    self.overflow_indices.push(index);
                }
            }
        }

        if !self.overflow_indices.is_empty() {
            let btn_w = s.overflow_button_width.min(inner_w.max(s.overflow_button_width));
            let rx = (self.bounds.max.x - s.padding.x - btn_w).max(self.bounds.min.x);
            let rect = Rect::from_min_max(
                Vec2::new(rx, y),
                Vec2::new((rx + btn_w).min(self.bounds.max.x), y + s.item_height),
            );
            self.overflow_rect = Some(rect);
            if let Some(menu) = &mut self.overflow_menu {
                menu.set_trigger_bounds(Some(rect));
            }
        } else {
            self.close_overflow_menu();
        }
    }

    fn focusable_targets(&self) -> Vec<ToolbarFocusTarget> {
        let mut targets = Vec::with_capacity(self.visible_slots.len() + 1);
        for slot in &self.visible_slots {
            if self.items[slot.item_index].is_actionable() {
                targets.push(ToolbarFocusTarget::Item(slot.item_index));
            }
        }
        if self.overflow_rect.is_some() && !self.overflow_indices.is_empty() {
            targets.push(ToolbarFocusTarget::Overflow);
        }
        targets
    }

    fn hit_target(&self, pos: Vec2) -> Option<ToolbarFocusTarget> {
        if let Some(rect) = self.overflow_rect
            && rect_contains(rect, pos)
        {
            return Some(ToolbarFocusTarget::Overflow);
        }
        self.visible_slots
            .iter()
            .find(|slot| !self.items[slot.item_index].is_separator() && rect_contains(slot.rect, pos))
            .map(|slot| ToolbarFocusTarget::Item(slot.item_index))
    }

    fn open_overflow_menu(&mut self) {
        let Some(rect) = self.overflow_rect else {
            return;
        };
        if self.overflow_indices.is_empty() || !self.enabled {
            return;
        }
        let mut menu_items = Vec::with_capacity(self.overflow_indices.len());
        for &idx in &self.overflow_indices {
            let item = &self.items[idx];
            let mut m = match item.kind {
                ToolbarItemKind::Toggle { active } => MenuItem::checkbox(&item.label, active),
                ToolbarItemKind::Button => MenuItem::new(&item.label),
                ToolbarItemKind::Separator => MenuItem::separator(),
            };
            m.id = item.id;
            m.enabled = item.enabled;
            m.icon = item.icon.clone();
            m.shortcut = item.shortcut.clone();
            m.key = (!item.key.is_empty()).then(|| item.key.clone());
            menu_items.push(m);
        }
        let theme = self.theme.clone();
        let owner_id = self.id;
        let menu = self.overflow_menu.get_or_insert_with(|| {
            let mut m =
                ContextMenu::themed_with_id(crate::virtual_semantics_id(owner_id, "overflow"));
            m.set_global_overlay(true);
            m.set_capture_keyboard(true);
            m.apply_theme(&theme);
            Box::new(m)
        });
        menu.apply_theme(&theme);
        menu.set_trigger_bounds(Some(rect));
        let _ = menu.set_items(menu_items);
        let anchor = Vec2::new(rect.min.x, rect.max.y + 4.0);
        let fallback_viewport = Rect::from_min_max(Vec2::ZERO, Vec2::new(4096.0, 4096.0));
        menu.open_at(anchor, fallback_viewport);
        self.dirty = true;
    }

    fn close_overflow_menu(&mut self) -> bool {
        if let Some(menu) = &mut self.overflow_menu
            && menu.is_visible()
        {
            menu.set_visible(false);
            self.dirty = true;
            return true;
        }
        false
    }

    fn activate_item(&mut self, index: usize, ctx: &mut EventContext<'_>) {
        let Some(item) = self.items.get_mut(index) else {
            return;
        };
        if !item.is_actionable() {
            return;
        }
        if let ToolbarItemKind::Toggle { active } = &mut item.kind {
            *active = !*active;
        }
        let id = item.id;
        let key = (!item.key.is_empty()).then(|| item.key.clone());
        self.dirty = true;
        ctx.emit_action_value(UiActionKind::Activated, UiActionValue::Item { index, id, key });
        ctx.request_paint();
    }

    fn rect_for_target(&self, target: ToolbarFocusTarget) -> Option<Rect> {
        match target {
            ToolbarFocusTarget::Item(index) => self
                .visible_slots
                .iter()
                .find(|s| s.item_index == index)
                .map(|s| s.rect),
            ToolbarFocusTarget::Overflow => self.overflow_rect,
        }
    }
}

impl Widget for Toolbar {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(menu) = &self.overflow_menu
            && menu.is_visible()
        {
            visitor(menu.as_ref());
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(menu) = &mut self.overflow_menu
            && menu.is_visible()
        {
            visitor(menu.as_mut());
        }
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == UiEventPhase::Bubble {
            if self
                .overflow_menu
                .as_deref_mut()
                .is_some_and(ContextMenu::take_trigger_dismissed)
            {
                self.dirty = true;
                ctx.emit_action_value(
                    UiActionKind::Closed,
                    UiActionValue::OpenSource(UiOpenSource::Trigger),
                );
                ctx.request_layout();
                ctx.request_paint();
                ctx.stop_propagation();
                return;
            }
            if let Some(menu) = &mut self.overflow_menu
                && let Some(selected_id) = menu.take_last_selected()
            {
                menu.set_visible(false);
                if let Some(index) = self.items.iter().position(|it| it.id == selected_id) {
                    self.activate_item(index, ctx);
                }
                ctx.request_layout();
                ctx.request_paint();
                ctx.stop_propagation();
            }
            return;
        }
        if ctx.phase() != UiEventPhase::Target || !self.enabled {
            return;
        }
        let is_repeat = self.interaction.activation_repeat(event);
        match &event.kind {
            UiEventKind::Focus(focus) => {
                let focused = focus.kind == UiFocusEventKind::In;
                self.interaction
                    .set_focused(focused, focused && ctx.is_focus_visible());
                if focused {
                    let targets = self.focusable_targets();
                    if self
                        .focused_target
                        .is_none_or(|t| !targets.contains(&t))
                    {
                        self.focused_target = targets.first().copied();
                    }
                } else {
                    self.pressed_target = None;
                }
                self.dirty = true;
                ctx.request_paint();
            }
            UiEventKind::Pointer(pointer) => {
                let hit = self.hit_target(pointer.position);
                match pointer.kind {
                    PointerEventKind::Leave | PointerEventKind::Cancel => {
                        let had = self.hovered_target.take().is_some()
                            || self.pressed_target.take().is_some();
                        if pointer.kind == PointerEventKind::Cancel {
                            ctx.release_pointer();
                        }
                        if had {
                            self.dirty = true;
                            ctx.request_paint();
                        }
                    }
                    PointerEventKind::Enter | PointerEventKind::Move => {
                        if self.hovered_target != hit {
                            self.hovered_target = hit;
                            self.dirty = true;
                            ctx.request_paint();
                        }
                        let interactive = match hit {
                            Some(ToolbarFocusTarget::Overflow) => true,
                            Some(ToolbarFocusTarget::Item(i)) => self.items[i].is_actionable(),
                            None => false,
                        };
                        ctx.set_cursor_icon(if interactive {
                            crate::CursorIcon::Pointer
                        } else {
                            crate::CursorIcon::Default
                        });
                    }
                    PointerEventKind::Down if pointer.button == PointerButton::Primary => {
                        if let Some(target) = hit {
                            match target {
                                ToolbarFocusTarget::Overflow => {
                                    ctx.request_focus();
                                    self.focused_target = Some(target);
                                    self.pressed_target = Some(target);
                                    if self.is_overflow_open() {
                                        self.close_overflow_menu();
                                        ctx.emit_action_value(
                                            UiActionKind::Closed,
                                            UiActionValue::OpenSource(UiOpenSource::Trigger),
                                        );
                                    } else {
                                        self.open_overflow_menu();
                                        ctx.emit_action_value(
                                            UiActionKind::Opened,
                                            UiActionValue::OpenSource(UiOpenSource::Trigger),
                                        );
                                    }
                                    ctx.request_layout();
                                    ctx.request_paint();
                                    ctx.stop_propagation();
                                }
                                ToolbarFocusTarget::Item(index)
                                    if self.items[index].is_actionable() =>
                                {
                                    ctx.request_focus();
                                    self.focused_target = Some(target);
                                    self.pressed_target = Some(target);
                                    self.close_overflow_menu();
                                    ctx.capture_pointer();
                                    self.dirty = true;
                                    ctx.request_paint();
                                    ctx.stop_propagation();
                                }
                                _ => {}
                            }
                        }
                    }
                    PointerEventKind::Up if pointer.button == PointerButton::Primary => {
                        if let Some(pressed) = self.pressed_target.take() {
                            match pressed {
                                ToolbarFocusTarget::Overflow => {}
                                ToolbarFocusTarget::Item(index) => {
                                    ctx.release_pointer();
                                    if hit == Some(pressed) {
                                        self.activate_item(index, ctx);
                                    }
                                }
                            }
                            self.dirty = true;
                            ctx.request_paint();
                            ctx.stop_propagation();
                        }
                    }
                    _ => {}
                }
            }
            UiEventKind::Key(key) if ctx.is_focused() => {
                if key.modifiers.control || key.modifiers.alt || key.modifiers.command {
                    return;
                }
                let targets = self.focusable_targets();
                if targets.is_empty() {
                    return;
                }
                match key.key {
                    UiKey::ArrowRight => {
                        let next = match self
                            .focused_target
                            .and_then(|t| targets.iter().position(|c| *c == t))
                        {
                            Some(pos) => targets[(pos + 1) % targets.len()],
                            None => targets[0],
                        };
                        self.focused_target = Some(next);
                        self.dirty = true;
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    UiKey::ArrowLeft => {
                        let next = match self
                            .focused_target
                            .and_then(|t| targets.iter().position(|c| *c == t))
                        {
                            Some(pos) => targets[(pos + targets.len() - 1) % targets.len()],
                            None => *targets.last().unwrap(),
                        };
                        self.focused_target = Some(next);
                        self.dirty = true;
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    UiKey::Home => {
                        self.focused_target = targets.first().copied();
                        self.dirty = true;
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    UiKey::End => {
                        self.focused_target = targets.last().copied();
                        self.dirty = true;
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    UiKey::Enter | UiKey::Space if !is_repeat => {
                        match self.focused_target.unwrap_or(targets[0]) {
                            ToolbarFocusTarget::Item(index) => self.activate_item(index, ctx),
                            ToolbarFocusTarget::Overflow => {
                                if self.is_overflow_open() {
                                    self.close_overflow_menu();
                                } else {
                                    self.open_overflow_menu();
                                    ctx.emit_action_value(
                                        UiActionKind::Opened,
                                        UiActionValue::OpenSource(UiOpenSource::Trigger),
                                    );
                                }
                                ctx.request_layout();
                                ctx.request_paint();
                            }
                        }
                        ctx.stop_propagation();
                    }
                    UiKey::ArrowDown
                        if self.focused_target == Some(ToolbarFocusTarget::Overflow) =>
                    {
                        if !self.is_overflow_open() {
                            self.open_overflow_menu();
                            ctx.emit_action_value(
                                UiActionKind::Opened,
                                UiActionValue::OpenSource(UiOpenSource::Trigger),
                            );
                            ctx.request_layout();
                            ctx.request_paint();
                        }
                        ctx.stop_propagation();
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn preferred_size(&self) -> Vec2 {
        let s = &self.style;
        let items_w: f32 = self.items.iter().map(|it| self.item_width(it)).sum::<f32>()
            + self.items.len().saturating_sub(1) as f32 * s.item_gap;
        let w = items_w + s.padding.x * 2.0;
        let h = s.item_height + s.padding.y * 2.0;
        Vec2::new(w, h)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let pref = self.preferred_size();
        let width = pref.x.min(if max_size.x.is_finite() {
            max_size.x.max(0.0)
        } else {
            pref.x
        });
        let height = pref.y.min(if max_size.y.is_finite() {
            max_size.y.max(0.0)
        } else {
            pref.y
        });
        let next = Rect::from_min_max(origin, origin + Vec2::new(width, height));
        if self.bounds != next || self.layout_dirty {
            self.bounds = next;
            self.rebuild_layout();
            self.layout_dirty = false;
            self.dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.bounds.width() <= 0.0 || self.bounds.height() <= 0.0 {
            return;
        }
        let s = &self.style;
        let bar_radii = CornerRadii::same(s.corner_radius);
        let bg = s.show_background.then_some(s.background);
        let border = s.show_border.then(|| StrokeStyle::new(s.border_color, 1.0));
        if bg.is_some() || border.is_some() {
            renderer.draw_rounded_rect_aa(self.bounds, bar_radii, bg, border);
        }

        let item_radii = CornerRadii::same(s.item_corner_radius);
        for slot in &self.visible_slots {
            let item = &self.items[slot.item_index];
            let rect = slot.rect;
            if item.is_separator() {
                let cx = (rect.min.x + rect.max.x) * 0.5;
                let inset = (rect.height() * 0.18).max(3.0);
                renderer.draw_polyline_aa(
                    &[
                        Vec2::new(cx, rect.min.y + inset),
                        Vec2::new(cx, rect.max.y - inset),
                    ],
                    StrokeStyle::new(s.separator_color, 1.0),
                );
                continue;
            }
            let target = ToolbarFocusTarget::Item(slot.item_index);
            let enabled = self.enabled && item.enabled;
            let active = item.is_active();
            let hovered = enabled && self.hovered_target == Some(target);
            let pressed = enabled && self.pressed_target == Some(target);

            let (item_bg, item_border) = if pressed {
                (Some(s.item_pressed_bg), None)
            } else if active {
                (
                    Some(s.item_active_bg),
                    Some(StrokeStyle::new(s.item_active_border, 1.0)),
                )
            } else if hovered {
                (Some(s.item_hover_bg), None)
            } else {
                (None, None)
            };
            if item_bg.is_some() || item_border.is_some() {
                renderer.draw_rounded_rect_aa(rect, item_radii, item_bg, item_border);
            }

            let fg = if !enabled {
                s.disabled_text_color
            } else if active {
                s.active_text_color
            } else {
                s.text_color
            };
            let icon_w = if item.icon.is_some() {
                s.icon_size + if item.label.is_empty() { 0.0 } else { s.icon_gap }
            } else {
                0.0
            };
            let text_layout = if item.label.is_empty() {
                None
            } else {
                Some(renderer.layout_text(&item.label, s.font_size, Vec2::ZERO, None))
            };
            let text_w = text_layout.as_ref().map_or(0.0, |l| l.bounds.width());
            let total_w = icon_w + text_w;
            let mut cursor_x = rect.min.x + ((rect.width() - total_w) * 0.5).max(2.0);
            let cy = (rect.min.y + rect.max.y) * 0.5;
            if let Some(icon) = &item.icon {
                let icon_rect = Rect::from_min_max(
                    Vec2::new(cursor_x, cy - s.icon_size * 0.5),
                    Vec2::new(cursor_x + s.icon_size, cy + s.icon_size * 0.5),
                );
                renderer.draw_icon(icon, icon_rect, fg);
                cursor_x += icon_w;
            }
            if let Some(mut layout) = text_layout {
                let dx = cursor_x - layout.bounds.min.x;
                layout.origin.x += dx;
                layout.bounds.min.x += dx;
                layout.bounds.max.x += dx;
                for g in &mut layout.glyphs {
                    g.rect.min.x += dx;
                    g.rect.max.x += dx;
                }
                super::text_helpers::center_text_layout_vertically(&mut layout, cy);
                let _ = renderer.draw_text_layout(&layout, fg);
            }
        }

        if let Some(rect) = self.overflow_rect {
            let hovered = self.enabled && self.hovered_target == Some(ToolbarFocusTarget::Overflow);
            let pressed = self.enabled
                && (self.pressed_target == Some(ToolbarFocusTarget::Overflow)
                    || self.is_overflow_open());
            let bg = if pressed {
                Some(s.item_pressed_bg)
            } else if hovered {
                Some(s.item_hover_bg)
            } else {
                None
            };
            if bg.is_some() {
                renderer.draw_rounded_rect_aa(rect, item_radii, bg, None);
            }
            let fg = if self.enabled {
                s.text_color
            } else {
                s.disabled_text_color
            };
            let cx = (rect.min.x + rect.max.x) * 0.5;
            let cy = (rect.min.y + rect.max.y) * 0.5;
            for offset in [-5.0_f32, 0.0, 5.0] {
                renderer.draw_circle(Vec2::new(cx + offset, cy), 1.5, Some(fg), None);
            }
        }

        if self.enabled
            && self.interaction.focus_visible()
            && let Some(target) = self.focused_target
            && let Some(focus_rect) = self.rect_for_target(target)
        {
            draw_focus_ring(
                renderer,
                focus_rect,
                item_radii,
                s.focus_ring_color,
                s.focus_ring_width,
                s.focus_ring_gap,
                1.0,
            );
        }
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        self.theme = theme.clone();
        if self.theme_managed {
            let next = ToolbarStyle::from_theme(theme);
            if self.style != next {
                self.layout_dirty |= !self.style.same_layout(&next);
                self.style = next;
                self.rebuild_layout();
                self.dirty = true;
            }
        }
        if let Some(menu) = &mut self.overflow_menu {
            menu.apply_theme(theme);
        }
    }

    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
            focus_policy: if self.enabled {
                FocusPolicy::Strong
            } else {
                FocusPolicy::None
            },
            enabled: self.enabled,
            layout_support: LayoutSupport::Slot,
            ..WidgetPolicy::DEFAULT
        }
    }

    fn as_surface(&self) -> Option<&dyn WidgetSurface> {
        Some(self)
    }

    fn as_surface_mut(&mut self) -> Option<&mut dyn WidgetSurface> {
        Some(self)
    }

    fn as_bounded_semantics(&self) -> Option<&dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl WidgetSurface for Toolbar {
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        let pref = self.preferred_size();
        Vec2::new(
            pref.x.min(if input.constraints.max.x.is_finite() {
                input.constraints.max.x.max(0.0)
            } else {
                pref.x
            }),
            pref.y.min(if input.constraints.max.y.is_finite() {
                input.constraints.max.y.max(0.0)
            } else {
                pref.y
            }),
        )
    }

    fn arrange(&mut self, rect: Rect) {
        if self.bounds != rect || self.layout_dirty {
            self.bounds = rect;
            self.rebuild_layout();
            self.layout_dirty = false;
            self.dirty = true;
        }
    }

    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        for slot in &self.visible_slots {
            let item = &self.items[slot.item_index];
            if let Some(icon) = &item.icon {
                let cy = (slot.rect.min.y + slot.rect.max.y) * 0.5;
                let x = slot.rect.min.x + self.style.item_padding_x;
                let rect = Rect::from_min_max(
                    Vec2::new(x, cy - self.style.icon_size * 0.5),
                    Vec2::new(x + self.style.icon_size, cy + self.style.icon_size * 0.5),
                );
                collector.request(icon, rect);
            }
        }
    }

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(menu) = &self.overflow_menu {
            visitor(menu.as_ref());
        }
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(menu) = &mut self.overflow_menu {
            visitor(menu.as_mut());
        }
    }
}

impl BoundedSemanticsWidget for Toolbar {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::Group,
            value: Some(format!("{}", self.items.iter().filter(|i| !i.is_separator()).count())),
            ..WidgetSemantics::default()
        }
    }

    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        let count = self.items.iter().filter(|i| !i.is_separator()).count();
        Ok(WidgetSemantics {
            role: SemanticsRole::Group,
            value: Some(budget.copy_text(&count.to_string())?),
            ..WidgetSemantics::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{UiRuntime, UiScene};
    use input::{UiInputCollector, UiInputKey};

    fn key(runtime: &mut UiRuntime, size: Vec2, k: UiInputKey) -> crate::UiFrame {
        let mut input = UiInputCollector::default();
        input.key_input(k.clone(), true, false);
        input.key_input(k, false, false);
        runtime.update_with_input(size, &input.next_frame_with_delta(None, 0.016))
    }

    fn click(runtime: &mut UiRuntime, size: Vec2, pos: Vec2) -> crate::UiFrame {
        let mut input = UiInputCollector::default();
        input.pointer_moved(pos);
        input.pointer_button(input::UiPointerButton::Primary, true, false);
        input.pointer_button(input::UiPointerButton::Primary, false, false);
        runtime.update_with_input(size, &input.next_frame_with_delta(None, 0.016))
    }

    fn sample_items() -> Vec<ToolbarItem> {
        vec![
            ToolbarItem::button("new", "新建"),
            ToolbarItem::button("open", "打开"),
            ToolbarItem::separator(),
            ToolbarItem::toggle("bold", "加粗", false),
            ToolbarItem::button("disabled", "禁用项").with_enabled(false),
            ToolbarItem::toggle("italic", "斜体", true),
        ]
    }

    #[test]
    fn roving_keyboard_navigation_skips_separators_and_disabled_items() {
        let toolbar = Toolbar::new(sample_items());
        let id = toolbar.id();
        let size = Vec2::new(640.0, 60.0);
        let mut runtime = UiRuntime::new(UiScene::new(toolbar));
        runtime.update(size);
        runtime.focus_widget(id);
        runtime.update(size);

        // First focusable is "new" (index 0); ArrowRight -> "open" (1) -> "bold" (3) -> "italic" (5).
        key(&mut runtime, size, UiInputKey::ArrowRight);
        key(&mut runtime, size, UiInputKey::ArrowRight);
        let toggle = key(&mut runtime, size, UiInputKey::Enter);
        assert!(toggle.actions.iter().any(|a| a.source == id
            && a.kind == UiActionKind::Activated
            && matches!(&a.value, UiActionValue::Item { key: Some(k), .. } if k == "bold")));
        let bold_active = runtime
            .scene()
            .with_widget(id, |w| {
                w.as_any()
                    .downcast_ref::<Toolbar>()
                    .unwrap()
                    .is_item_active("bold")
            })
            .unwrap();
        assert!(bold_active);

        // End jumps to "italic" (last enabled).
        key(&mut runtime, size, UiInputKey::End);
        let italic_toggle = key(&mut runtime, size, UiInputKey::Space);
        assert!(italic_toggle.actions.iter().any(|a| a.source == id
            && a.kind == UiActionKind::Activated
            && matches!(&a.value, UiActionValue::Item { key: Some(k), .. } if k == "italic")));
    }

    #[test]
    fn narrow_toolbar_collapses_items_into_overflow_menu_without_trailing_separator() {
        let toolbar = Toolbar::new(sample_items());
        let id = toolbar.id();
        let size = Vec2::new(165.0, 220.0);
        let mut runtime = UiRuntime::new(UiScene::new(toolbar));
        runtime.update(size);

        let (overflow_count, overflow_center, ends_with_sep) = runtime
            .scene()
            .with_widget(id, |w| {
                let tb = w.as_any().downcast_ref::<Toolbar>().unwrap();
                let rect = tb.overflow_rect.expect("narrow toolbar should show overflow button");
                let ends_sep = tb
                    .visible_slots
                    .last()
                    .is_some_and(|s| tb.items[s.item_index].is_separator());
                (
                    tb.overflow_item_count(),
                    (rect.min + rect.max) * 0.5,
                    ends_sep,
                )
            })
            .unwrap();

        assert!(overflow_count > 0);
        assert!(!ends_with_sep);

        let open = click(&mut runtime, size, overflow_center);
        assert!(open
            .actions
            .iter()
            .any(|a| a.source == id && a.kind == UiActionKind::Opened));
        assert!(runtime
            .scene()
            .with_widget(id, |w| {
                w.as_any()
                    .downcast_ref::<Toolbar>()
                    .unwrap()
                    .is_overflow_open()
            })
            .unwrap());
    }

    #[test]
    fn disabled_and_zero_size_toolbar_follow_conformance_rules() {
        let mut tb = Toolbar::new(sample_items());
        tb.set_enabled(false);
        assert!(!tb.widget_policy().enabled);
        assert_eq!(tb.widget_policy().focus_policy, FocusPolicy::None);

        tb.set_enabled(true);
        let mut scene = UiScene::new(tb);
        let mesh = scene.render(Vec2::ZERO);
        assert!(mesh.vertices.is_empty());
    }
}
