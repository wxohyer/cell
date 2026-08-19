//! 右键或快捷操作使用的上下文菜单。

use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind, UiActionValue, UiSelectionKey,
    widget::{
        SemanticsRole, Widget, WidgetId, WidgetInteraction, WidgetSemantics, WidgetUpdate,
        estimate_text_size,
    },
};
use crate::{
    motion::MotionTheme,
    renderer::{Renderer, StrokeStyle},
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
    dirty: bool,
}

impl ContextMenu {
    pub fn new(style: ContextMenuStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            items: Vec::new(),
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            item_bounds: Vec::new(),
            visible: false,
            highlighted: None,
            dirty: true,
        }
    }

    pub fn add_item(&mut self, item: MenuItem) -> MenuItemId {
        let id = item.id;
        self.items.push(item);
        self.item_bounds
            .resize(self.items.len(), Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
        self.dirty = true;
        id
    }

    pub fn clear_items(&mut self) {
        self.items.clear();
        self.item_bounds.clear();
        self.dirty = true;
    }

    pub fn items(&self) -> &[MenuItem] {
        &self.items
    }

    pub fn items_mut(&mut self) -> &mut [MenuItem] {
        &mut self.items
    }

    pub fn style(&self) -> &ContextMenuStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut ContextMenuStyle {
        &mut self.style
    }

    pub fn set_visible(&mut self, visible: bool) {
        if !visible {
            self.highlighted = None;
        }
        if self.visible != visible {
            self.visible = visible;
            self.dirty = true;
        }
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn update_interaction(
        &mut self,
        interaction: super::widget::WidgetInteraction,
    ) -> ContextMenuEvent {
        let mut event = ContextMenuEvent::default();

        if !self.visible {
            if self.highlighted.is_some() {
                self.highlighted = None;
                self.dirty = true;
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
                }
                if pointer.pressed {
                    event.dismissed = true;
                }
            }
        } else if self.highlighted.is_some() {
            self.highlighted = None;
            self.dirty = true;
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
}

impl Widget for ContextMenu {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Menu)
    }

    fn visibility(&self) -> super::widget::WidgetVisibility {
        if self.visible {
            super::widget::WidgetVisibility::Visible
        } else {
            super::widget::WidgetVisibility::Collapsed
        }
    }

    fn update_runtime(
        &mut self,
        interaction: WidgetInteraction,
        _delta_seconds: f32,
        _motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let event = ContextMenu::update_interaction(self, interaction);
        let mut output = WidgetUpdate::default();
        if let Some(id) = event.highlighted
            && let Some(index) = self.items.iter().position(|item| item.id == id)
        {
            output.actions.push(
                UiAction::new(self.id, UiActionKind::Highlighted).with_value(
                    UiActionValue::Selection {
                        index,
                        key: Some(UiSelectionKey::StableId(id)),
                    },
                ),
            );
        }
        if let Some(id) = event.selected
            && let Some(index) = self.items.iter().position(|item| item.id == id)
        {
            output.actions.push(
                UiAction::new(self.id, UiActionKind::SelectionChanged).with_value(
                    UiActionValue::Selection {
                        index,
                        key: Some(UiSelectionKey::StableId(id)),
                    },
                ),
            );
        }
        if event.dismissed {
            output
                .actions
                .push(UiAction::new(self.id, UiActionKind::Dismissed));
        }
        output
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
    }

    fn hit_test_visible(&self) -> bool {
        self.is_visible()
    }
}

/// 右键菜单的外观配置，包括配色、尺寸与间距等参数。
#[derive(Clone, Copy, Debug)]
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

impl Default for ContextMenuStyle {
    fn default() -> Self {
        Self {
            background: Color32::from_rgb(40, 40, 48),
            border_color: Some(Color32::from_rgb(80, 80, 90)),
            border_width: 1.0,
            text_color: Color32::white(),
            disabled_text_color: Color32::from_rgb(140, 140, 150),
            highlight_color: Color32::from_rgb(60, 90, 140),
            font_size: 18.0,
            item_height: 28.0,
            item_spacing: 2.0,
            outer_padding: Vec2::new(6.0, 6.0),
            item_padding: Vec2::new(10.0, 4.0),
            min_width: 160.0,
        }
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
