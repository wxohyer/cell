mod interaction;
#[cfg(test)]
mod tests;
mod types;
mod widget;

use eui::WidgetId;
use math::{Rect, Vec2};
use uuid::Uuid;

pub use types::{
    ActivityBadge, ActivityBarState, ActivityBarStyle, ActivityBarStylePatch, ActivityGroup,
    ActivityIcon, ActivityItem, ActivityTarget,
};
use types::{ActivityDrag, ActivityDragCandidate, ActivityDropTarget, ActivityPopup};

pub struct ActivityBar {
    id: WidgetId,
    items: Vec<ActivityItem>,
    style: ActivityBarStyle,
    style_patch: ActivityBarStylePatch,
    bounds: Rect,
    item_bounds: Vec<Option<Rect>>,
    overflow_bounds: Option<Rect>,
    overflow_keys: Vec<String>,
    popup: Option<ActivityPopup>,
    popup_bounds: Rect,
    popup_rows: Vec<Rect>,
    hovered: Option<usize>,
    hovered_popup_row: Option<usize>,
    pressed: Option<usize>,
    overflow_pressed: bool,
    drag_candidate: Option<ActivityDragCandidate>,
    drag: Option<ActivityDrag>,
    drop_target: Option<ActivityDropTarget>,
    focused: Option<usize>,
    focus_visible: bool,
    active_key: Option<String>,
    sidebar_visible: bool,
    viewport: Rect,
    theme_managed: bool,
    indicator_on_right: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl ActivityBar {
    fn apply_resolved_style(&mut self, style: ActivityBarStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !(self.style.width == style.width
            && self.style.item_height == style.item_height
            && self.style.icon_size == style.icon_size
            && self.style.indicator_width == style.indicator_width);
        self.style = style;
        self.dirty = true;
    }

    pub(crate) fn declarative_patch_state(&self) -> (ActivityBarStylePatch, bool) {
        (self.style_patch, !self.theme_managed)
    }

    pub fn new() -> Self {
        Self::themed(ActivityBarStyle::default(), true)
    }

    pub fn with_style(style: ActivityBarStyle) -> Self {
        Self::themed(style, false)
    }

    fn themed(style: ActivityBarStyle, theme_managed: bool) -> Self {
        let zero = Rect::from_min_max(Vec2::ZERO, Vec2::ZERO);
        Self {
            id: Uuid::new_v4(),
            items: Vec::new(),
            style,
            style_patch: ActivityBarStylePatch::default(),
            bounds: zero,
            item_bounds: Vec::new(),
            overflow_bounds: None,
            overflow_keys: Vec::new(),
            popup: None,
            popup_bounds: zero,
            popup_rows: Vec::new(),
            hovered: None,
            hovered_popup_row: None,
            pressed: None,
            overflow_pressed: false,
            drag_candidate: None,
            drag: None,
            drop_target: None,
            focused: None,
            focus_visible: false,
            active_key: None,
            sidebar_visible: true,
            viewport: zero,
            theme_managed,
            indicator_on_right: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn id(&self) -> WidgetId {
        self.id
    }

    pub fn set_indicator_on_right(&mut self, on_right: bool) {
        if self.indicator_on_right != on_right {
            self.indicator_on_right = on_right;
            self.dirty = true;
        }
    }

    pub fn style(&self) -> &ActivityBarStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut ActivityBarStyle {
        self.theme_managed = false;
        self.layout_dirty = true;
        self.dirty = true;
        &mut self.style
    }

    pub fn apply_style_patch(&mut self, patch: ActivityBarStylePatch) {
        self.style_patch.merge(patch);
        let mut style = self.style;
        patch.apply_to(&mut style);
        self.apply_resolved_style(style);
    }

    pub fn add_item(&mut self, item: ActivityItem) -> bool {
        if item.key.is_empty() || self.items.iter().any(|existing| existing.key == item.key) {
            return false;
        }
        self.items.push(item);
        self.sort_items();
        self.item_bounds.resize(self.items.len(), None);
        self.layout_dirty = true;
        self.dirty = true;
        true
    }

    pub fn items(&self) -> &[ActivityItem] {
        &self.items
    }

    pub fn items_mut(&mut self) -> &mut [ActivityItem] {
        self.layout_dirty = true;
        self.dirty = true;
        &mut self.items
    }

    pub(crate) fn dragged_key(&self) -> Option<&str> {
        self.drag.as_ref().map(|drag| drag.key.as_str())
    }

    pub fn item_bounds_for_key(&self, key: &str) -> Option<Rect> {
        let index = self.items.iter().position(|item| item.key == key)?;
        self.item_bounds.get(index).copied().flatten()
    }

    pub(crate) fn cancel_drag(&mut self) {
        self.drag_candidate = None;
        self.drag = None;
        self.drop_target = None;
        self.pressed = None;
        self.overflow_pressed = false;
        self.dirty = true;
    }

    pub fn active_key(&self) -> Option<&str> {
        self.active_key.as_deref()
    }

    pub fn active_target(&self) -> Option<ActivityTarget> {
        let key = self.active_key.as_deref()?;
        self.items
            .iter()
            .find(|item| item.key == key && item.visible)
            .map(|item| item.target)
    }

    pub fn set_active_key(&mut self, key: Option<&str>) -> bool {
        if let Some(key) = key
            && !self
                .items
                .iter()
                .any(|item| item.key == key && item.visible)
        {
            return false;
        }
        let next = key.map(str::to_owned);
        if self.active_key != next {
            self.active_key = next;
            self.layout_dirty = true;
            self.dirty = true;
        }
        true
    }

    pub fn sidebar_visible(&self) -> bool {
        self.sidebar_visible
    }

    pub fn set_sidebar_visible(&mut self, visible: bool) {
        if self.sidebar_visible != visible {
            self.sidebar_visible = visible;
            self.dirty = true;
        }
    }

    pub fn set_badge(&mut self, key: &str, badge: Option<ActivityBadge>) -> bool {
        let Some(item) = self.items.iter_mut().find(|item| item.key == key) else {
            return false;
        };
        if item.badge != badge {
            item.badge = badge;
            self.dirty = true;
        }
        true
    }

    /// Updates the visible label and icon without changing the stable item key.
    pub fn set_item_presentation(
        &mut self,
        key: &str,
        label: impl Into<String>,
        icon: ActivityIcon,
    ) -> bool {
        let Some(item) = self.items.iter_mut().find(|item| item.key == key) else {
            return false;
        };
        let label = label.into();
        if item.label != label || !item.icon.same_presentation(&icon) {
            item.label = label;
            item.icon = icon;
            self.dirty = true;
        }
        true
    }

    pub fn set_pinned(&mut self, key: &str, pinned: bool) -> bool {
        let Some(item) = self.items.iter_mut().find(|item| item.key == key) else {
            return false;
        };
        if item.pinned != pinned {
            item.pinned = pinned;
            self.layout_dirty = true;
            self.dirty = true;
        }
        true
    }

    pub fn set_visible(&mut self, key: &str, visible: bool) -> bool {
        let Some(item) = self.items.iter_mut().find(|item| item.key == key) else {
            return false;
        };
        if item.visible != visible {
            item.visible = visible;
            if !visible && self.active_key.as_deref() == Some(key) {
                self.active_key = None;
                self.sidebar_visible = false;
            }
            self.layout_dirty = true;
            self.dirty = true;
        }
        true
    }

    pub fn move_item(&mut self, key: &str, new_index: usize) -> bool {
        let Some(index) = self.items.iter().position(|item| item.key == key) else {
            return false;
        };
        let item = self.items.remove(index);
        let target = new_index.min(self.items.len());
        self.items.insert(target, item);
        for (order, item) in self.items.iter_mut().enumerate() {
            item.order = order as i32;
        }
        self.layout_dirty = true;
        self.dirty = true;
        true
    }

    pub fn state(&self) -> ActivityBarState {
        ActivityBarState {
            active_key: self.active_key.clone(),
            sidebar_visible: self.sidebar_visible,
            item_order: self.items.iter().map(|item| item.key.clone()).collect(),
            hidden_items: self
                .items
                .iter()
                .filter(|item| !item.visible)
                .map(|item| item.key.clone())
                .collect(),
            pinned_items: self
                .items
                .iter()
                .filter(|item| item.pinned)
                .map(|item| item.key.clone())
                .collect(),
        }
    }

    pub fn restore_state(&mut self, state: &ActivityBarState) {
        let mut reordered = Vec::with_capacity(self.items.len());
        for key in &state.item_order {
            if let Some(index) = self.items.iter().position(|item| &item.key == key) {
                reordered.push(self.items.remove(index));
            }
        }
        reordered.append(&mut self.items);
        self.items = reordered;
        for item in &mut self.items {
            item.visible = !state.hidden_items.contains(&item.key);
            item.pinned = state.pinned_items.contains(&item.key);
        }
        self.active_key = state
            .active_key
            .as_ref()
            .filter(|key| {
                self.items
                    .iter()
                    .any(|item| item.visible && &item.key == *key)
            })
            .cloned();
        self.sidebar_visible = state.sidebar_visible && self.active_key.is_some();
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn open_context_menu(&mut self, key: &str) -> bool {
        if !self.items.iter().any(|item| item.key == key) {
            return false;
        }
        self.popup = Some(ActivityPopup::Context {
            key: key.to_owned(),
        });
        self.recompute_popup_geometry();
        self.dirty = true;
        true
    }

    fn sort_items(&mut self) {
        self.items.sort_by_key(|item| {
            let group = match item.group {
                ActivityGroup::Primary => 0,
                ActivityGroup::Global => 1,
            };
            (group, item.order)
        });
    }

}

impl Default for ActivityBar {
    fn default() -> Self {
        Self::new()
    }
}


use crate::support::rect_contains;

