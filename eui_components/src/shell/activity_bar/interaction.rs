use eui::{
    EventState, PointerEventKind, Renderer, StrokeStyle, UiAction, UiActionKind, UiActionValue,
    UiSelectionKey, WidgetUpdate,
};
use math::{Color32, CornerRadii, Rect, Vec2};

use super::*;

impl ActivityBar {
    pub(super) fn displayed_indices(&self) -> Vec<usize> {
        self.item_bounds
            .iter()
            .enumerate()
            .filter_map(|(index, bounds)| bounds.map(|_| index))
            .collect()
    }

    pub(super) fn recompute_item_geometry(&mut self) {
        self.item_bounds.clear();
        self.item_bounds.resize(self.items.len(), None);
        self.overflow_bounds = None;
        self.overflow_keys.clear();

        let global = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.visible && item.group == ActivityGroup::Global)
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        let primary = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                item.visible
                    && item.group == ActivityGroup::Primary
                    && (item.pinned || self.active_key.as_deref() == Some(item.key.as_str()))
            })
            .map(|(index, _)| index)
            .collect::<Vec<_>>();

        let item_height = self.style.item_height.max(1.0);
        let global_height = global.len() as f32 * item_height;
        let primary_height = (self.bounds.height() - global_height).max(0.0);
        let mut slots = (primary_height / item_height).floor() as usize;
        let overflow_needed = primary.len() > slots;
        if overflow_needed {
            slots = slots.saturating_sub(1);
        }
        let mut visible_primary = primary.iter().take(slots).copied().collect::<Vec<_>>();
        if let Some(active) = primary
            .iter()
            .copied()
            .find(|index| self.active_key.as_deref() == Some(self.items[*index].key.as_str()))
            && !visible_primary.contains(&active)
            && !visible_primary.is_empty()
        {
            visible_primary.pop();
            visible_primary.push(active);
        }

        let mut y = self.bounds.min.y;
        for index in &visible_primary {
            let rect = Rect::from_min_max(
                Vec2::new(self.bounds.min.x, y),
                Vec2::new(self.bounds.max.x, y + item_height),
            );
            self.item_bounds[*index] = Some(rect);
            y += item_height;
        }
        if overflow_needed {
            self.overflow_bounds = Some(Rect::from_min_max(
                Vec2::new(self.bounds.min.x, y),
                Vec2::new(self.bounds.max.x, y + item_height),
            ));
            self.overflow_keys = primary
                .iter()
                .filter(|index| !visible_primary.contains(index))
                .map(|index| self.items[*index].key.clone())
                .collect();
        }

        let mut global_y = self.bounds.max.y - global_height;
        for index in global {
            self.item_bounds[index] = Some(Rect::from_min_max(
                Vec2::new(self.bounds.min.x, global_y),
                Vec2::new(self.bounds.max.x, global_y + item_height),
            ));
            global_y += item_height;
        }
        self.layout_dirty = false;
        self.recompute_popup_geometry();
    }

    pub(super) fn item_at(&self, position: Vec2) -> Option<usize> {
        self.item_bounds
            .iter()
            .enumerate()
            .find_map(|(index, bounds)| {
                bounds
                    .filter(|bounds| rect_contains(*bounds, position))
                    .map(|_| index)
            })
    }

    pub(super) fn activity_drop_target_at(&self, position: Vec2, source: usize) -> Option<ActivityDropTarget> {
        let group = self.items.get(source)?.group;
        let candidates = self
            .item_bounds
            .iter()
            .enumerate()
            .filter_map(|(index, bounds)| {
                (self.items[index].group == group).then_some((index, bounds.as_ref().copied()?))
            })
            .collect::<Vec<_>>();
        let &(index, bounds) = candidates.iter().min_by(|(_, left), (_, right)| {
            let left_distance = (position.y - (left.min.y + left.max.y) * 0.5).abs();
            let right_distance = (position.y - (right.min.y + right.max.y) * 0.5).abs();
            left_distance.total_cmp(&right_distance)
        })?;
        let marker_y = if index < source {
            bounds.min.y
        } else if index > source {
            bounds.max.y
        } else if position.y < (bounds.min.y + bounds.max.y) * 0.5 {
            bounds.min.y
        } else {
            bounds.max.y
        };
        Some(ActivityDropTarget { index, marker_y })
    }

    pub(super) fn update_activity_drag(&mut self, kind: PointerEventKind, position: Vec2) -> Option<UiAction> {
        match kind {
            PointerEventKind::Down => {
                self.drag_candidate = self.item_at(position).map(|index| ActivityDragCandidate {
                    index,
                    origin: position,
                });
            }
            PointerEventKind::Move => {
                if self.drag.is_none()
                    && let Some(candidate) = self.drag_candidate
                    && (position - candidate.origin).length_squared() >= 36.0
                {
                    let item = &self.items[candidate.index];
                    self.drag = Some(ActivityDrag {
                        index: candidate.index,
                        key: item.key.clone(),
                        label: item.label.clone(),
                        position,
                    });
                }
                let drag_index = if let Some(drag) = &mut self.drag {
                    drag.position = position;
                    Some(drag.index)
                } else {
                    None
                };
                if let Some(drag_index) = drag_index {
                    self.drop_target = self.activity_drop_target_at(position, drag_index);
                    self.hovered = None;
                    self.dirty = true;
                }
            }
            PointerEventKind::Up => {
                if self.drag.is_none()
                    && let Some(candidate) = self.drag_candidate
                    && (position - candidate.origin).length_squared() >= 36.0
                {
                    let item = &self.items[candidate.index];
                    self.drag = Some(ActivityDrag {
                        index: candidate.index,
                        key: item.key.clone(),
                        label: item.label.clone(),
                        position,
                    });
                    self.drop_target = self.activity_drop_target_at(position, candidate.index);
                }
                let drag = self.drag.take();
                let target = self.drop_target.take();
                self.drag_candidate = None;
                self.dirty = true;
                if let Some(drag) = drag {
                    self.pressed = None;
                    self.overflow_pressed = false;
                    if let Some(target) = target
                        && self.move_item(&drag.key, target.index)
                    {
                        return Some(UiAction::new(self.id, UiActionKind::Moved).with_value(
                            UiActionValue::Selection {
                                index: target.index,
                                key: Some(UiSelectionKey::Text(drag.key)),
                            },
                        ));
                    }
                }
            }
            PointerEventKind::Cancel => {
                self.drag_candidate = None;
                self.drag = None;
                self.drop_target = None;
                self.pressed = None;
                self.overflow_pressed = false;
                self.dirty = true;
            }
            PointerEventKind::Enter | PointerEventKind::Leave => {}
        }
        None
    }

    pub(super) fn activate_index(&mut self, index: usize) -> Vec<UiAction> {
        let item = &self.items[index];
        if !item.enabled {
            return Vec::new();
        }
        let key = item.key.clone();
        let value = UiActionValue::Selection {
            index,
            key: Some(UiSelectionKey::Text(key.clone())),
        };
        if self.active_key.as_deref() == Some(key.as_str()) {
            self.sidebar_visible = !self.sidebar_visible;
            self.dirty = true;
            let kind = if self.sidebar_visible {
                UiActionKind::Expanded
            } else {
                UiActionKind::Collapsed
            };
            return vec![UiAction::new(self.id, kind).with_value(value)];
        }
        self.active_key = Some(key);
        self.sidebar_visible = true;
        self.layout_dirty = true;
        self.dirty = true;
        vec![UiAction::new(self.id, UiActionKind::SelectionChanged).with_value(value)]
    }

    pub(super) fn navigate_focus(&mut self, delta: isize) {
        let displayed = self.displayed_indices();
        if displayed.is_empty() {
            self.focused = None;
            return;
        }
        let current = self
            .focused
            .and_then(|focused| displayed.iter().position(|index| *index == focused))
            .unwrap_or(0);
        let next = (current as isize + delta).clamp(0, displayed.len() as isize - 1) as usize;
        if self.focused != Some(displayed[next]) {
            self.focused = Some(displayed[next]);
            self.dirty = true;
        }
    }

    pub(super) fn tooltip_bounds(&self) -> Option<Rect> {
        let index = self.hovered?;
        let item = self.items.get(index)?;
        let item_bounds = self.item_bounds.get(index).and_then(|bounds| *bounds)?;
        let width = (item.label.chars().count() as f32 * 7.0 + 24.0).clamp(96.0, 240.0);
        let height = 30.0;
        let mut min = Vec2::new(item_bounds.max.x + 8.0, item_bounds.min.y + 9.0);
        if self.viewport.width() > 0.0 {
            min.x = min
                .x
                .min((self.viewport.max.x - width - 4.0).max(self.viewport.min.x));
            min.y = min
                .y
                .min((self.viewport.max.y - height - 4.0).max(self.viewport.min.y));
        }
        Some(Rect::from_min_max(min, min + Vec2::new(width, height)))
    }

    pub(super) fn drag_ghost_bounds(&self) -> Option<Rect> {
        let drag = self.drag.as_ref()?;
        let width = (drag.label.chars().count() as f32 * 7.0 + 50.0).clamp(120.0, 240.0);
        Some(Rect::from_min_max(
            drag.position + Vec2::new(14.0, 14.0),
            drag.position + Vec2::new(14.0 + width, 50.0),
        ))
    }

    pub(super) fn popup_labels(&self) -> Vec<String> {
        match &self.popup {
            Some(ActivityPopup::Overflow) => self
                .overflow_keys
                .iter()
                .filter_map(|key| self.items.iter().find(|item| &item.key == key))
                .map(|item| item.label.clone())
                .collect(),
            Some(ActivityPopup::Context { key }) => self
                .items
                .iter()
                .find(|item| &item.key == key)
                .map(|item| {
                    vec![
                        if item.pinned {
                            "取消固定"
                        } else {
                            "固定"
                        }
                        .to_owned(),
                        "隐藏".to_owned(),
                    ]
                })
                .unwrap_or_default(),
            None => Vec::new(),
        }
    }

    pub(super) fn recompute_popup_geometry(&mut self) {
        self.popup_rows.clear();
        if self.popup.is_none() {
            self.popup_bounds = Rect::from_min_max(Vec2::ZERO, Vec2::ZERO);
            return;
        }
        let labels = self.popup_labels();
        let width = 180.0;
        let row_height = 30.0;
        let height = labels.len() as f32 * row_height + 8.0;
        let anchor_y = match &self.popup {
            Some(ActivityPopup::Overflow) => self
                .overflow_bounds
                .map(|bounds| bounds.min.y)
                .unwrap_or(self.bounds.min.y),
            Some(ActivityPopup::Context { key }) => self
                .items
                .iter()
                .position(|item| &item.key == key)
                .and_then(|index| self.item_bounds.get(index).and_then(|bounds| *bounds))
                .map(|bounds| bounds.min.y)
                .unwrap_or(self.bounds.min.y),
            None => self.bounds.min.y,
        };
        let mut min = Vec2::new(self.bounds.max.x + 6.0, anchor_y);
        if self.viewport.width() > 0.0 {
            min.x = min
                .x
                .min((self.viewport.max.x - width - 4.0).max(self.viewport.min.x));
            min.y = min
                .y
                .min((self.viewport.max.y - height - 4.0).max(self.viewport.min.y));
        }
        self.popup_bounds = Rect::from_min_max(min, min + Vec2::new(width, height));
        let mut y = min.y + 4.0;
        for _ in labels {
            self.popup_rows.push(Rect::from_min_max(
                Vec2::new(min.x + 4.0, y),
                Vec2::new(min.x + width - 4.0, y + row_height),
            ));
            y += row_height;
        }
    }

    pub(super) fn handle_popup_pointer(&mut self, interaction: &EventState) -> Option<Vec<UiAction>> {
        let pointer = interaction.pointer?;
        if self.popup.is_none() || !rect_contains(self.popup_bounds, pointer.position) {
            return None;
        }
        let hovered = self
            .popup_rows
            .iter()
            .position(|bounds| rect_contains(*bounds, pointer.position));
        if self.hovered_popup_row != hovered {
            self.hovered_popup_row = hovered;
            self.dirty = true;
        }
        if !pointer.released {
            return Some(Vec::new());
        }
        let Some(row) = hovered else {
            return Some(Vec::new());
        };
        let popup = self.popup.take();
        self.hovered_popup_row = None;
        self.dirty = true;
        match popup {
            Some(ActivityPopup::Overflow) => {
                let Some(key) = self.overflow_keys.get(row).cloned() else {
                    return Some(Vec::new());
                };
                let Some(index) = self.items.iter().position(|item| item.key == key) else {
                    return Some(Vec::new());
                };
                Some(self.activate_index(index))
            }
            Some(ActivityPopup::Context { key }) => {
                if row == 0 {
                    if let Some(item) = self.items.iter_mut().find(|item| item.key == key) {
                        item.pinned = !item.pinned;
                    }
                } else if row == 1 {
                    self.set_visible(&key, false);
                }
                self.layout_dirty = true;
                Some(vec![
                    UiAction::new(self.id, UiActionKind::ViewChanged)
                        .with_value(UiActionValue::Text(key)),
                ])
            }
            None => Some(Vec::new()),
        }
    }

    pub(super) fn render_icon(&self, renderer: &mut Renderer, index: usize, rect: Rect, color: Color32) {
        self.items[index]
            .icon
            .render(renderer, rect, self.style.icon_size, color);
    }

    pub(super) fn render_badge(&self, renderer: &mut Renderer, index: usize, rect: Rect) {
        let Some(badge) = self.items[index].badge else {
            return;
        };
        let center = Vec2::new(rect.max.x - 10.0, rect.min.y + 12.0);
        match badge {
            ActivityBadge::Dot => renderer.draw_circle(
                center,
                4.0,
                Some(self.style.badge_background),
                Some(StrokeStyle::new(self.style.background, 1.5)),
            ),
            ActivityBadge::Count(count) => {
                let text = if count > 999 {
                    "999+".to_owned()
                } else {
                    count.to_string()
                };
                let width = (text.len() as f32 * 6.0 + 8.0).max(16.0);
                let badge_rect = Rect::from_center_size(center, Vec2::new(width, 16.0));
                renderer.draw_rounded_rect(
                    badge_rect,
                    CornerRadii::same(8.0),
                    Some(self.style.badge_background),
                    Some(StrokeStyle::new(self.style.background, 1.0)),
                );
                renderer.draw_text(
                    badge_rect.min + Vec2::new(4.0, 3.0),
                    &text,
                    self.style.badge_foreground,
                    9.0,
                    Some((width - 8.0).max(0.0)),
                );
            }
        }
    }

    pub(super) fn apply_event_state(&mut self, interaction: EventState) -> WidgetUpdate {
        let mut actions = Vec::new();
        if self.focus_visible != interaction.focus_visible {
            self.focus_visible = interaction.focus_visible;
            self.dirty = true;
        }

        if let Some(popup_actions) = self.handle_popup_pointer(&interaction) {
            return WidgetUpdate {
                actions: popup_actions,
                layout_requested: self.layout_dirty,
                ..WidgetUpdate::default()
            };
        }

        if let Some(pointer) = interaction.pointer {
            let hovered = self.item_at(pointer.position);
            if self.hovered != hovered {
                self.hovered = hovered;
                self.dirty = true;
            }
            if pointer.pressed {
                self.pressed = hovered;
                self.overflow_pressed = self
                    .overflow_bounds
                    .is_some_and(|bounds| rect_contains(bounds, pointer.position));
                self.dirty = true;
            }
            if pointer.released {
                if let Some(index) = self.pressed.take()
                    && hovered == Some(index)
                {
                    actions.extend(self.activate_index(index));
                    self.focused = Some(index);
                } else if self.overflow_pressed
                    && self
                        .overflow_bounds
                        .is_some_and(|bounds| rect_contains(bounds, pointer.position))
                {
                    self.popup = Some(ActivityPopup::Overflow);
                    self.recompute_popup_geometry();
                    self.dirty = true;
                }
                self.overflow_pressed = false;
            }
        } else if self.hovered.take().is_some() {
            self.dirty = true;
        }

        if interaction.focus {
            if self.focused.is_none() {
                self.focused = self
                    .active_key
                    .as_deref()
                    .and_then(|key| self.items.iter().position(|item| item.key == key))
                    .or_else(|| self.displayed_indices().first().copied());
            }
            if let Some(edit) = interaction.text_edit {
                for _ in 0..edit.move_up.max(edit.move_left) {
                    self.navigate_focus(-1);
                }
                for _ in 0..edit.move_down.max(edit.move_right) {
                    self.navigate_focus(1);
                }
                if edit.move_to_start {
                    self.focused = self.displayed_indices().first().copied();
                    self.dirty = true;
                }
                if edit.move_to_end {
                    self.focused = self.displayed_indices().last().copied();
                    self.dirty = true;
                }
                if edit.submit
                    && let Some(index) = self.focused
                {
                    actions.extend(self.activate_index(index));
                }
            }
            if interaction.activate
                && let Some(index) = self.focused
            {
                actions.extend(self.activate_index(index));
            }
        }

        WidgetUpdate {
            actions,
            layout_requested: self.layout_dirty,
            ..WidgetUpdate::default()
        }
    }
}

