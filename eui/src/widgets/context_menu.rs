//! 右键或快捷操作使用的上下文菜单。

use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind, UiActionValue, UiSelectionKey,
    widget::{
        EventState, SemanticsRole, Widget, WidgetId, WidgetSemantics, WidgetUpdate,
        estimate_text_size,
    },
};
use crate::{
    motion::MotionTheme,
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 菜单项的唯一标识，使用 `Uuid` 避免冲突。
pub type MenuItemId = Uuid;

/// 右键菜单中的单个条目，包含文本、状态与 ID。
#[derive(Clone, Debug)]
pub struct MenuItem {
    pub id: MenuItemId,
    pub label: String,
    pub enabled: bool,
}

impl MenuItem {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            label: label.into(),
            enabled: true,
        }
    }
}

/// 右键菜单控件，展示一组可以点击的条目
#[derive(Clone, Debug)]
pub struct ContextMenu {
    id: WidgetId,
    items: Vec<MenuItem>,
    style: ContextMenuStyle,
    bounds: Rect,
    item_bounds: Vec<Rect>,
    visible: bool,
    highlighted: Option<usize>,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
    semantic_epoch: Uuid,
}

impl ContextMenu {
    pub fn new(style: ContextMenuStyle) -> Self {
        Self::with_theme_ownership(style, false)
    }

    pub fn themed() -> Self {
        Self::with_theme_ownership(ContextMenuStyle::from_theme(&Theme::default()), true)
    }

    fn with_theme_ownership(style: ContextMenuStyle, theme_managed: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            items: Vec::new(),
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            item_bounds: Vec::new(),
            visible: false,
            highlighted: None,
            theme_managed,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
            semantic_epoch: Uuid::new_v4(),
        }
    }

    pub fn add_item(&mut self, item: MenuItem) -> MenuItemId {
        let id = item.id;
        self.items.push(item);
        self.item_bounds
            .resize(self.items.len(), Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
        self.dirty = true;
        self.layout_dirty = true;
        id
    }

    pub fn clear_items(&mut self) {
        self.items.clear();
        self.item_bounds.clear();
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn items(&self) -> &[MenuItem] {
        &self.items
    }

    pub fn items_mut(&mut self) -> &mut [MenuItem] {
        self.semantic_epoch = Uuid::new_v4();
        &mut self.items
    }

    pub fn item_bounds(&self, index: usize) -> Option<Rect> {
        self.item_bounds.get(index).copied()
    }

    pub fn style(&self) -> &ContextMenuStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut ContextMenuStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    pub fn set_visible(&mut self, visible: bool) {
        if visible {
            self.semantic_epoch = Uuid::new_v4();
        }
        if !visible {
            self.highlighted = None;
        }
        if self.visible != visible {
            self.visible = visible;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn update_interaction(
        &mut self,
        interaction: super::widget::EventState,
    ) -> ContextMenuEvent {
        let mut event = ContextMenuEvent::default();

        if !self.visible {
            if self.highlighted.is_some() {
                self.highlighted = None;
                self.dirty = true;
                self.layout_dirty = true;
            }
            return event;
        }

        if let Some(pointer) = interaction.pointer {
            if rect_contains(self.bounds, pointer.position) {
                let new_highlight = self
                    .item_bounds
                    .iter()
                    .position(|rect| rect_contains(*rect, pointer.position));
                if self.highlighted != new_highlight {
                    self.highlighted = new_highlight;
                    self.dirty = true;
                    self.layout_dirty = true;
                }

                if pointer.released
                    && let Some(index) = self.highlighted
                    && let Some(item) = self.items.get(index)
                    && item.enabled
                {
                    event.selected = Some(item.id);
                }
            } else {
                if self.highlighted.is_some() {
                    self.highlighted = None;
                    self.dirty = true;
                    self.layout_dirty = true;
                }
                if pointer.pressed {
                    event.dismissed = true;
                }
            }
        } else if self.highlighted.is_some()
            && !interaction.focus
            && interaction.text_edit.is_none()
        {
            self.highlighted = None;
            self.dirty = true;
            self.layout_dirty = true;
        }

        if let Some(edit) = interaction.text_edit {
            let enabled: Vec<_> = self
                .items
                .iter()
                .enumerate()
                .filter(|(_, item)| item.enabled)
                .map(|(index, _)| index)
                .collect();
            if !enabled.is_empty() {
                let current = self
                    .highlighted
                    .and_then(|index| enabled.iter().position(|candidate| *candidate == index));
                let next = if edit.move_to_start {
                    Some(0)
                } else if edit.move_to_end {
                    Some(enabled.len() - 1)
                } else if edit.move_up > 0 {
                    Some(current.map_or(enabled.len() - 1, |index| {
                        index.checked_sub(1).unwrap_or(enabled.len() - 1)
                    }))
                } else if edit.move_down > 0 {
                    Some(current.map_or(0, |index| (index + 1) % enabled.len()))
                } else {
                    current
                };
                if let Some(next) = next {
                    self.highlighted = Some(enabled[next]);
                    self.dirty = true;
                    if edit.submit {
                        event.selected = Some(self.items[enabled[next]].id);
                    }
                }
            }
        }

        if let Some(index) = self.highlighted
            && let Some(item) = self.items.get(index)
        {
            event.highlighted = Some(item.id);
        }

        event
    }

    fn recompute_item_bounds(&mut self) {
        self.item_bounds.clear();
        if self.items.is_empty() {
            return;
        }
        let mut cursor = Vec2::new(
            self.bounds.min.x + self.style.outer_padding.x,
            self.bounds.min.y + self.style.outer_padding.y,
        );
        for _item in &self.items {
            let item_rect = Rect::from_min_max(
                cursor,
                Vec2::new(
                    self.bounds.max.x - self.style.outer_padding.x,
                    cursor.y + self.style.item_height,
                ),
            );
            self.item_bounds.push(item_rect);
            cursor.y = item_rect.max.y + self.style.item_spacing;
        }
        self.dirty = true;
        self.layout_dirty = true;
    }

    fn preferred_width(&self) -> f32 {
        let mut max_width = self.style.min_width;
        for item in &self.items {
            let text_size = estimate_text_size(&item.label, self.style.font_size);
            max_width = max_width.max(text_size.x + self.style.item_padding.x * 2.0);
        }
        max_width + self.style.outer_padding.x * 2.0
    }

    fn preferred_height(&self) -> f32 {
        if self.items.is_empty() {
            return self.style.outer_padding.y * 2.0 + self.style.item_height;
        }
        let items_height = self.items.len() as f32 * self.style.item_height;
        let spacing = (self.items.len().saturating_sub(1) as f32) * self.style.item_spacing;
        items_height + spacing + self.style.outer_padding.y * 2.0
    }

    fn event_update(&self, event: ContextMenuEvent) -> WidgetUpdate {
        let mut output = WidgetUpdate::default();
        for (kind, id) in [
            (UiActionKind::Highlighted, event.highlighted),
            (UiActionKind::SelectionChanged, event.selected),
        ] {
            if let Some(id) = id
                && let Some(index) = self.items.iter().position(|item| item.id == id)
            {
                output.actions.push(UiAction::new(self.id, kind).with_value(
                    UiActionValue::Selection {
                        index,
                        key: Some(UiSelectionKey::StableId(id)),
                    },
                ));
            }
        }
        if event.dismissed {
            output
                .actions
                .push(UiAction::new(self.id, UiActionKind::Dismissed));
        }
        output
    }
}

impl Widget for ContextMenu {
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

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Menu)
    }

    fn is_focusable(&self) -> bool {
        self.visible
    }

    fn semantics_children(&self) -> Vec<crate::SemanticsNode> {
        if !self.visible {
            return Vec::new();
        }
        self.items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                Some(crate::SemanticsNode {
                    id: crate::virtual_semantics_id(
                        self.id,
                        &format!("{}:{}", self.semantic_epoch, item.id),
                    ),
                    owner: self.id,
                    bounds: self.item_bounds(index)?,
                    enabled: item.enabled,
                    focused: self.highlighted == Some(index),
                    clips_children: false,
                    semantics: WidgetSemantics {
                        role: SemanticsRole::MenuItem,
                        label: Some(item.label.clone()),
                        selected: Some(self.highlighted == Some(index)),
                        actions: if item.enabled {
                            vec![
                                crate::SemanticsActionKind::Focus,
                                crate::SemanticsActionKind::Activate,
                            ]
                        } else {
                            Vec::new()
                        },
                        ..Default::default()
                    },
                    children: Vec::new(),
                })
            })
            .collect()
    }

    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if !matches!(
            action,
            crate::SemanticsAction::Focus | crate::SemanticsAction::Activate
        ) {
            return None;
        }
        let index = self
            .semantics_children()
            .iter()
            .position(|node| node.id == target && node.enabled)?;
        self.highlighted = Some(index);
        self.dirty = true;
        let mut output = self.event_update(ContextMenuEvent {
            highlighted: Some(self.items[index].id),
            selected: (*action == crate::SemanticsAction::Activate).then_some(self.items[index].id),
            ..Default::default()
        });
        output.focus_requested = true;
        Some(output)
    }

    fn visibility(&self) -> super::widget::WidgetVisibility {
        if self.visible {
            super::widget::WidgetVisibility::Visible
        } else {
            super::widget::WidgetVisibility::Collapsed
        }
    }

    fn apply_event_state(
        &mut self,
        interaction: EventState,
        _delta_seconds: f32,
        _motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let event = ContextMenu::update_interaction(self, interaction);
        self.event_update(event)
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(self.preferred_width(), self.preferred_height())
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let preferred = self.preferred_size();
        let size = Vec2::new(preferred.x.min(max_size.x), preferred.y.min(max_size.y));
        let new_bounds =
            Rect::from_min_max(origin, Vec2::new(origin.x + size.x, origin.y + size.y));
        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
            self.layout_dirty = true;
        }
        self.recompute_item_bounds();
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if !self.visible {
            return;
        }

        let stroke = self
            .style
            .border_color
            .map(|color| StrokeStyle::new(color, self.style.border_width));
        renderer.draw_rect(self.bounds, Some(self.style.background), stroke);

        for (index, item) in self.items.iter().enumerate() {
            let rect = match self.item_bounds.get(index) {
                Some(rect) => *rect,
                None => continue,
            };

            if Some(index) == self.highlighted && item.enabled {
                renderer.draw_rect(rect, Some(self.style.highlight_color), None);
            }

            let text_color = if item.enabled {
                self.style.text_color
            } else {
                self.style.disabled_text_color
            };
            let text_size = estimate_text_size(&item.label, self.style.font_size);
            let text_origin = Vec2::new(
                rect.min.x + self.style.item_padding.x,
                rect.min.y + (self.style.item_height - text_size.y).max(0.0) * 0.5,
            );
            renderer.draw_text(
                text_origin,
                &item.label,
                text_color,
                self.style.font_size,
                None,
            );
        }
    }

    fn overlay_descriptor(&self) -> Option<super::overlay::OverlayDescriptor> {
        self.visible.then_some(super::overlay::OverlayDescriptor {
            kind: super::overlay::OverlayKind::ContextMenu,
            bounds: self.bounds,
            pointer_policy: super::overlay::OverlayPointerPolicy::BlockAll,
            dismiss_policy: super::overlay::OverlayDismissPolicy::POPUP,
            focus_scope: false,
            portal: true,
            creates_stacking_context: false,
        })
    }

    fn dismiss_overlay(
        &mut self,
        _reason: super::overlay::OverlayDismissReason,
    ) -> Option<WidgetUpdate> {
        if !self.visible {
            return None;
        }
        self.set_visible(false);
        Some(WidgetUpdate::default().with_action(UiAction::new(self.id, UiActionKind::Dismissed)))
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
    }

    fn hit_test_visible(&self) -> bool {
        self.is_visible()
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_resolved_style(ContextMenuStyle::from_theme(theme));
        }
    }
}

impl Default for ContextMenu {
    fn default() -> Self {
        Self::themed()
    }
}

/// 右键菜单的外观配置，包括配色、尺寸与间距等参数。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContextMenuStyle {
    pub background: Color32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub text_color: Color32,
    pub disabled_text_color: Color32,
    pub highlight_color: Color32,
    pub font_size: f32,
    pub item_height: f32,
    pub item_spacing: f32,
    pub outer_padding: Vec2,
    pub item_padding: Vec2,
    pub min_width: f32,
}

impl ContextMenuStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        Self {
            background: palette.elevated,
            border_color: Some(palette.border),
            border_width: 1.0,
            text_color: palette.text,
            disabled_text_color: palette.muted,
            highlight_color: palette.surface,
            font_size: theme.typography.text.font_size,
            item_height: theme.metrics.control_height_compact,
            item_spacing: 2.0,
            outer_padding: Vec2::new(6.0, 6.0),
            item_padding: Vec2::new(10.0, 4.0),
            min_width: 160.0,
        }
    }
}

impl Default for ContextMenuStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// 菜单交互产生的事件，包含高亮、选中与关闭信息。
#[derive(Clone, Debug, Default)]
pub struct ContextMenuEvent {
    pub highlighted: Option<MenuItemId>,
    pub selected: Option<MenuItemId>,
    pub dismissed: bool,
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

impl ContextMenu {
    fn apply_resolved_style(&mut self, style: ContextMenuStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    pub(crate) fn set_declarative_style(&mut self, style: ContextMenuStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl ContextMenuStyle {
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.border_width == other.border_width
            && self.font_size == other.font_size
            && self.item_height == other.item_height
            && self.item_spacing == other.item_spacing
            && self.outer_padding == other.outer_padding
            && self.item_padding == other.item_padding
            && self.min_width == other.min_width
    }
}

impl ContextMenu {
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_context_items_match_keyboard_and_pointer_actions_and_expire_when_reopened() {
        let mut menu = ContextMenu::themed();
        let item = menu.add_item(MenuItem::new("Open"));
        let mut disabled = MenuItem::new("Disabled");
        disabled.enabled = false;
        menu.add_item(disabled);
        menu.layout(Vec2::new(10., 20.), menu.preferred_size());
        menu.set_visible(true);
        let nodes = menu.semantics_children();
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].bounds, menu.item_bounds(0).unwrap());
        assert_eq!(nodes[0].owner, menu.id());
        assert!(!nodes[1].enabled);
        assert!(
            menu.perform_semantics_action(nodes[1].id, &crate::SemanticsAction::Activate)
                .is_none()
        );
        let semantic = menu
            .perform_semantics_action(nodes[0].id, &crate::SemanticsAction::Activate)
            .unwrap();
        let keyboard = menu.apply_event_state(
            EventState {
                focus: true,
                text_edit: Some(super::super::widget::TextEditState {
                    submit: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
            0.,
            MotionTheme::default(),
        );
        let bounds = menu.item_bounds(0).unwrap();
        let pointer = menu.apply_event_state(
            EventState {
                pointer: Some(super::super::widget::PointerState {
                    position: (bounds.min + bounds.max) * 0.5,
                    pressed: false,
                    released: true,
                }),
                ..Default::default()
            },
            0.,
            MotionTheme::default(),
        );
        assert_eq!(semantic.actions, keyboard.actions);
        assert_eq!(semantic.actions, pointer.actions);
        assert!(semantic.actions.iter().any(|action| action.kind
            == UiActionKind::SelectionChanged
            && action.value
                == UiActionValue::Selection {
                    index: 0,
                    key: Some(UiSelectionKey::StableId(item))
                }));
        menu.set_visible(false);
        assert!(
            menu.perform_semantics_action(nodes[0].id, &crate::SemanticsAction::Activate)
                .is_none()
        );
        menu.set_visible(true);
        assert_ne!(menu.semantics_children()[0].id, nodes[0].id);
        assert!(
            menu.perform_semantics_action(nodes[0].id, &crate::SemanticsAction::Activate)
                .is_none()
        );
    }

    #[test]
    fn actual_scene_dispatches_virtual_menu_activate_and_rejects_hidden_or_expired_items() {
        let mut menu = ContextMenu::themed();
        menu.add_item(MenuItem::new("Run"));
        menu.set_visible(true);
        let id = menu.id();
        let mut runtime = crate::UiRuntime::new(crate::UiScene::new(menu));
        let size = Vec2::new(240., 140.);
        runtime.update(size);
        let target = runtime.scene().semantics_tree().unwrap().children[0].id;
        runtime.perform_semantics_action(crate::SemanticsActionRequest {
            target,
            action: crate::SemanticsAction::Activate,
        });
        let frame = runtime.update(size);
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|action| action.kind == UiActionKind::SelectionChanged)
                .count(),
            1
        );
        runtime.scene_mut().with_widget_mut(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<ContextMenu>()
                .unwrap()
                .set_visible(false)
        });
        runtime.update(size);
        runtime.perform_semantics_action(crate::SemanticsActionRequest {
            target,
            action: crate::SemanticsAction::Activate,
        });
        assert!(runtime.update(size).actions.is_empty());
    }

    #[test]
    fn managed_context_menu_follows_runtime_theme() {
        let mut menu = ContextMenu::themed();
        menu.apply_theme(&Theme::light());
        assert_eq!(menu.style().background, Theme::light().palette.elevated);
        assert_eq!(menu.style().text_color, Theme::light().palette.text);
    }
}
