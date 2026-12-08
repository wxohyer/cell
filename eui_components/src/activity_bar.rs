use std::sync::Arc;

use cell_graphics::{SvgIcon, SvgIconOptions};
use eui::{
    EventContext, EventState, IconRef, IconRequestCollector, OverlayDescriptor,
    OverlayDismissPolicy, OverlayDismissReason, OverlayKind, OverlayPointerPolicy, PointerButton,
    PointerEventKind, Renderer, SemanticsRole, StrokeStyle, UiAction, UiActionKind, UiActionValue,
    UiEvent, UiEventKind, UiEventPhase, UiSelectionKey, Widget, WidgetId, WidgetInvalidation,
    WidgetSemantics, WidgetUpdate,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActivityGroup {
    Primary,
    Global,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ActivityTarget {
    #[default]
    PrimarySideBar,
    Panel,
}

#[derive(Clone, Debug)]
pub enum ActivityIcon {
    Ref(IconRef),
    Glyph(String),
    Svg(Arc<SvgIcon>),
    SvgStroke { icon: Arc<SvgIcon>, width: f32 },
}

impl ActivityIcon {
    fn same_presentation(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Ref(a), Self::Ref(b)) => a == b,
            (Self::Glyph(a), Self::Glyph(b)) => a == b,
            (Self::Svg(a), Self::Svg(b)) => Arc::ptr_eq(a, b),
            (Self::SvgStroke { icon: a, width: aw }, Self::SvgStroke { icon: b, width: bw }) => {
                Arc::ptr_eq(a, b) && aw == bw
            }
            _ => false,
        }
    }
    pub fn reference(icon: IconRef) -> Self {
        Self::Ref(icon)
    }

    pub fn icon_ref(&self) -> Option<&IconRef> {
        match self {
            Self::Ref(icon) => Some(icon),
            _ => None,
        }
    }

    pub(crate) fn collect_icon_request(
        &self,
        collector: &mut IconRequestCollector,
        rect: Rect,
        size: f32,
    ) {
        if let Self::Ref(icon) = self {
            collector.request(
                icon,
                Rect::from_center_size((rect.min + rect.max) * 0.5, Vec2::splat(size)),
            );
        }
    }

    pub fn glyph(value: impl Into<String>) -> Self {
        Self::Glyph(value.into())
    }

    pub fn svg(icon: Arc<SvgIcon>) -> Self {
        Self::Svg(icon)
    }

    pub fn svg_stroke(icon: Arc<SvgIcon>, width: f32) -> Self {
        Self::SvgStroke {
            icon,
            width: width.max(0.1),
        }
    }

    pub(crate) fn render(&self, renderer: &mut Renderer, rect: Rect, size: f32, color: Color32) {
        let icon_rect = Rect::from_center_size((rect.min + rect.max) * 0.5, Vec2::splat(size));
        match self {
            Self::Ref(icon) => renderer.draw_icon(icon, icon_rect, color),
            Self::Glyph(symbol) => {
                let mut layout = renderer.layout_text(symbol, size, Vec2::ZERO, None);
                let offset = (icon_rect.min + icon_rect.max) * 0.5
                    - (layout.bounds.min + layout.bounds.max) * 0.5;
                for glyph in &mut layout.glyphs {
                    glyph.rect =
                        Rect::from_min_max(glyph.rect.min + offset, glyph.rect.max + offset);
                }
                layout.bounds =
                    Rect::from_min_max(layout.bounds.min + offset, layout.bounds.max + offset);
                renderer
                    .draw_text_layout(&layout, color)
                    .expect("layout created by this renderer");
            }
            Self::Svg(svg) => {
                let _ = renderer.draw_svg_icon(
                    svg,
                    icon_rect,
                    SvgIconOptions {
                        fill: Some(color),
                        ..SvgIconOptions::default()
                    },
                );
            }
            Self::SvgStroke { icon, width } => {
                let _ = renderer.draw_svg_icon(
                    icon,
                    icon_rect,
                    SvgIconOptions {
                        fill: None,
                        stroke_color: Some(color),
                        stroke_width: Some((*width).max(0.1)),
                        ..SvgIconOptions::default()
                    },
                );
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActivityBadge {
    Dot,
    Count(u64),
}

#[derive(Clone, Debug)]
pub struct ActivityItem {
    pub key: String,
    pub label: String,
    pub keybinding: Option<String>,
    pub icon: ActivityIcon,
    pub badge: Option<ActivityBadge>,
    pub group: ActivityGroup,
    pub target: ActivityTarget,
    pub enabled: bool,
    pub visible: bool,
    pub pinned: bool,
    pub order: i32,
}

impl ActivityItem {
    pub fn new(key: impl Into<String>, label: impl Into<String>, icon: ActivityIcon) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            keybinding: None,
            icon,
            badge: None,
            group: ActivityGroup::Primary,
            target: ActivityTarget::PrimarySideBar,
            enabled: true,
            visible: true,
            pinned: true,
            order: 0,
        }
    }

    pub fn with_group(mut self, group: ActivityGroup) -> Self {
        self.group = group;
        self
    }

    pub fn with_target(mut self, target: ActivityTarget) -> Self {
        self.target = target;
        self
    }

    pub fn with_badge(mut self, badge: ActivityBadge) -> Self {
        self.badge = Some(badge);
        self
    }

    pub fn with_keybinding(mut self, keybinding: impl Into<String>) -> Self {
        self.keybinding = Some(keybinding.into());
        self
    }

    pub fn with_order(mut self, order: i32) -> Self {
        self.order = order;
        self
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct ActivityBarState {
    pub active_key: Option<String>,
    pub sidebar_visible: bool,
    pub item_order: Vec<String>,
    pub hidden_items: Vec<String>,
    pub pinned_items: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActivityBarStyle {
    pub width: f32,
    pub item_height: f32,
    pub icon_size: f32,
    pub indicator_width: f32,
    pub background: Color32,
    pub hover_background: Color32,
    pub pressed_background: Color32,
    pub active_foreground: Color32,
    pub inactive_foreground: Color32,
    pub disabled_foreground: Color32,
    pub indicator: Color32,
    pub focus: Color32,
    pub badge_background: Color32,
    pub badge_foreground: Color32,
    pub popup_background: Color32,
    pub popup_hover: Color32,
    pub popup_border: Color32,
    pub popup_text: Color32,
}

impl ActivityBarStyle {
    pub fn from_theme(theme: &eui::Theme) -> Self {
        Self {
            width: 48.0,
            item_height: 48.0,
            icon_size: 24.0,
            indicator_width: 2.0,
            background: theme.palette.surface,
            hover_background: theme.palette.elevated,
            pressed_background: theme.palette.field,
            active_foreground: theme.palette.text,
            inactive_foreground: theme.palette.muted,
            disabled_foreground: Color32::from_rgba_unmultiplied(
                theme.palette.muted.r(),
                theme.palette.muted.g(),
                theme.palette.muted.b(),
                90,
            ),
            indicator: theme.palette.text,
            focus: theme.palette.accent,
            badge_background: theme.palette.accent,
            badge_foreground: theme.palette.on_accent,
            popup_background: theme.palette.elevated,
            popup_hover: theme.palette.surface,
            popup_border: theme.palette.border,
            popup_text: theme.palette.text,
        }
    }
}

impl Default for ActivityBarStyle {
    fn default() -> Self {
        Self::from_theme(&eui::Theme::default())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ActivityBarStylePatch {
    pub width: Option<f32>,
    pub item_height: Option<f32>,
    pub icon_size: Option<f32>,
}

impl ActivityBarStylePatch {
    fn apply_to(self, style: &mut ActivityBarStyle) {
        if let Some(value) = self.width {
            style.width = value;
        }
        if let Some(value) = self.item_height {
            style.item_height = value;
        }
        if let Some(value) = self.icon_size {
            style.icon_size = value;
        }
    }

    fn merge(&mut self, newer: Self) {
        if newer.width.is_some() {
            self.width = newer.width;
        }
        if newer.item_height.is_some() {
            self.item_height = newer.item_height;
        }
        if newer.icon_size.is_some() {
            self.icon_size = newer.icon_size;
        }
    }
}

#[derive(Clone, Debug)]
enum ActivityPopup {
    Overflow,
    Context { key: String },
}

#[derive(Clone, Copy, Debug)]
struct ActivityDragCandidate {
    index: usize,
    origin: Vec2,
}

#[derive(Clone, Debug)]
struct ActivityDrag {
    index: usize,
    key: String,
    label: String,
    position: Vec2,
}

#[derive(Clone, Copy, Debug)]
struct ActivityDropTarget {
    index: usize,
    marker_y: f32,
}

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
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn id(&self) -> WidgetId {
        self.id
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

    fn displayed_indices(&self) -> Vec<usize> {
        self.item_bounds
            .iter()
            .enumerate()
            .filter_map(|(index, bounds)| bounds.map(|_| index))
            .collect()
    }

    fn recompute_item_geometry(&mut self) {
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

    fn item_at(&self, position: Vec2) -> Option<usize> {
        self.item_bounds
            .iter()
            .enumerate()
            .find_map(|(index, bounds)| {
                bounds
                    .filter(|bounds| rect_contains(*bounds, position))
                    .map(|_| index)
            })
    }

    fn activity_drop_target_at(&self, position: Vec2, source: usize) -> Option<ActivityDropTarget> {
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

    fn update_activity_drag(&mut self, kind: PointerEventKind, position: Vec2) -> Option<UiAction> {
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

    fn activate_index(&mut self, index: usize) -> Vec<UiAction> {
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

    fn navigate_focus(&mut self, delta: isize) {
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

    fn tooltip_bounds(&self) -> Option<Rect> {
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

    fn drag_ghost_bounds(&self) -> Option<Rect> {
        let drag = self.drag.as_ref()?;
        let width = (drag.label.chars().count() as f32 * 7.0 + 50.0).clamp(120.0, 240.0);
        Some(Rect::from_min_max(
            drag.position + Vec2::new(14.0, 14.0),
            drag.position + Vec2::new(14.0 + width, 50.0),
        ))
    }

    fn popup_labels(&self) -> Vec<String> {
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

    fn recompute_popup_geometry(&mut self) {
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

    fn handle_popup_pointer(&mut self, interaction: &EventState) -> Option<Vec<UiAction>> {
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

    fn render_icon(&self, renderer: &mut Renderer, index: usize, rect: Rect, color: Color32) {
        self.items[index]
            .icon
            .render(renderer, rect, self.style.icon_size, color);
    }

    fn render_badge(&self, renderer: &mut Renderer, index: usize, rect: Rect) {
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

    fn apply_event_state(&mut self, interaction: EventState) -> WidgetUpdate {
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

impl Default for ActivityBar {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for ActivityBar {

    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(
            self.style.width,
            self.items.len() as f32 * self.style.item_height,
        )
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = Vec2::new(
            self.style.width.min(max_size.x).max(0.0),
            max_size.y.max(0.0),
        );
        let next = Rect::from_min_max(origin, origin + size);
        if self.bounds != next {
            self.bounds = next;
            self.layout_dirty = true;
            self.dirty = true;
        }
        if self.layout_dirty {
            self.recompute_item_geometry();
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == UiEventPhase::Target
            && let UiEventKind::Pointer(pointer) = &event.kind
        {
            if pointer.button == PointerButton::Secondary {
                if pointer.kind == PointerEventKind::Up
                    && let Some(index) = self.item_at(pointer.position)
                {
                    let key = self.items[index].key.clone();
                    self.open_context_menu(&key);
                    ctx.request_paint();
                }
                return;
            }
            if pointer.button == PointerButton::Primary {
                let was_dragging = self.drag.is_some();
                if pointer.kind == PointerEventKind::Down {
                    self.update_activity_drag(pointer.kind, pointer.position);
                } else if self.drag_candidate.is_some() || self.drag.is_some() {
                    let moved = self.update_activity_drag(pointer.kind, pointer.position);
                    let completed_drag = moved.is_some();
                    if let Some(action) = moved {
                        ctx.emit_action_value(action.kind, action.value);
                        ctx.request_layout();
                    } else {
                        ctx.request_paint();
                    }
                    match pointer.kind {
                        PointerEventKind::Up | PointerEventKind::Cancel => ctx.release_pointer(),
                        PointerEventKind::Move if self.drag.is_some() => ctx.capture_pointer(),
                        PointerEventKind::Enter
                        | PointerEventKind::Leave
                        | PointerEventKind::Move
                        | PointerEventKind::Down => {}
                    }
                    if completed_drag
                        || was_dragging
                        || self.drag.is_some()
                        || matches!(
                            pointer.kind,
                            PointerEventKind::Move | PointerEventKind::Cancel
                        )
                    {
                        ctx.stop_propagation();
                        return;
                    }
                }
            }
            match pointer.kind {
                PointerEventKind::Down => ctx.capture_pointer(),
                PointerEventKind::Up | PointerEventKind::Cancel => ctx.release_pointer(),
                PointerEventKind::Enter | PointerEventKind::Move | PointerEventKind::Leave => {}
            }
        }
        if let Some(interaction) =
            EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let update = self.apply_event_state(interaction);
            ctx.apply_widget_update(update);
        }
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(self.bounds, Some(self.style.background), None);
        for (index, bounds) in self.item_bounds.iter().enumerate() {
            let Some(bounds) = *bounds else {
                continue;
            };
            if self.pressed == Some(index) {
                renderer.draw_rect(bounds, Some(self.style.pressed_background), None);
            } else if self.hovered == Some(index) {
                renderer.draw_rect(bounds, Some(self.style.hover_background), None);
            }
            let active = self.active_key.as_deref() == Some(self.items[index].key.as_str());
            if active {
                renderer.draw_rect(
                    Rect::from_min_max(
                        bounds.min,
                        Vec2::new(bounds.min.x + self.style.indicator_width, bounds.max.y),
                    ),
                    Some(self.style.indicator),
                    None,
                );
            }
            if self.focus_visible && self.focused == Some(index) {
                renderer.draw_rect(
                    Rect::from_min_max(
                        bounds.min + Vec2::splat(2.0),
                        bounds.max - Vec2::splat(2.0),
                    ),
                    None,
                    Some(StrokeStyle::new(self.style.focus, 1.0)),
                );
            }
            let color = if !self.items[index].enabled {
                self.style.disabled_foreground
            } else if active || self.hovered == Some(index) {
                self.style.active_foreground
            } else {
                self.style.inactive_foreground
            };
            self.render_icon(renderer, index, bounds, color);
            self.render_badge(renderer, index, bounds);
        }
        if let Some(bounds) = self.overflow_bounds {
            if self.overflow_pressed {
                renderer.draw_rect(bounds, Some(self.style.pressed_background), None);
            }
            renderer.draw_text(
                bounds.min + Vec2::new(13.0, 10.0),
                "…",
                self.style.inactive_foreground,
                24.0,
                None,
            );
        }
        if let Some(target) = self.drop_target {
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(self.bounds.min.x + 5.0, target.marker_y - 1.0),
                    Vec2::new(self.bounds.max.x - 5.0, target.marker_y + 1.0),
                ),
                Some(self.style.focus),
                None,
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

    fn apply_theme(&mut self, theme: &eui::Theme) {
        if self.theme_managed {
            let mut style = ActivityBarStyle::from_theme(theme);
            self.style_patch.apply_to(&mut style);
            self.apply_resolved_style(style);
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            focus_policy: if true { eui::FocusPolicy::Strong } else { eui::FocusPolicy::None },
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::OverlayWidget for ActivityBar {

    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        if let Some(bounds) = self.drag_ghost_bounds() {
            return Some(OverlayDescriptor {
                kind: OverlayKind::DragPreview,
                bounds,
                pointer_policy: OverlayPointerPolicy::PassThrough,
                dismiss_policy: OverlayDismissPolicy::MANUAL,
                focus_scope: false,
                portal: false,
                creates_stacking_context: false,
            });
        }
        if self.popup.is_some() {
            return Some(OverlayDescriptor {
                kind: OverlayKind::ContextMenu,
                bounds: self.popup_bounds,
                pointer_policy: OverlayPointerPolicy::BlockAll,
                dismiss_policy: OverlayDismissPolicy::POPUP,
                focus_scope: false,
                portal: true,
                creates_stacking_context: false,
            });
        }
        self.tooltip_bounds().map(|bounds| OverlayDescriptor {
            kind: OverlayKind::CustomTransient,
            bounds,
            pointer_policy: OverlayPointerPolicy::PassThrough,
            dismiss_policy: OverlayDismissPolicy::MANUAL,
            focus_scope: false,
            portal: true,
            creates_stacking_context: false,
        })
    }

    fn dismiss_overlay(&mut self, _reason: OverlayDismissReason) -> Option<WidgetUpdate> {
        self.popup.take()?;
        self.hovered_popup_row = None;
        self.dirty = true;
        Some(WidgetUpdate::default().with_action(UiAction::new(self.id, UiActionKind::Dismissed)))
    }

    fn prepare_overlay(&mut self, viewport: Rect) {
        if self.viewport != viewport {
            self.viewport = viewport;
            self.recompute_popup_geometry();
            self.dirty = true;
        }
    }

    fn render_overlay(&self, renderer: &mut Renderer) {
        if let (Some(drag), Some(ghost)) = (&self.drag, self.drag_ghost_bounds()) {
            renderer.draw_rounded_rect(
                ghost,
                CornerRadii::same(5.0),
                Some(self.style.popup_background),
                Some(StrokeStyle::new(self.style.focus, 1.0)),
            );
            let icon_slot = Rect::from_min_max(
                ghost.min + Vec2::new(4.0, 3.0),
                ghost.min + Vec2::new(34.0, 33.0),
            );
            self.render_icon(
                renderer,
                drag.index,
                icon_slot,
                self.style.active_foreground,
            );
            renderer.draw_text(
                ghost.min + Vec2::new(38.0, 11.0),
                &drag.label,
                self.style.popup_text,
                11.0,
                Some((ghost.width() - 46.0).max(0.0)),
            );
            return;
        }
        if self.popup.is_some() {
            renderer.draw_rounded_rect(
                self.popup_bounds,
                CornerRadii::same(5.0),
                Some(self.style.popup_background),
                Some(StrokeStyle::new(self.style.popup_border, 1.0)),
            );
            for (index, (bounds, label)) in
                self.popup_rows.iter().zip(self.popup_labels()).enumerate()
            {
                if self.hovered_popup_row == Some(index) {
                    renderer.draw_rounded_rect(
                        *bounds,
                        CornerRadii::same(3.0),
                        Some(self.style.popup_hover),
                        None,
                    );
                }
                renderer.draw_text(
                    bounds.min + Vec2::new(8.0, 8.0),
                    &label,
                    self.style.popup_text,
                    12.0,
                    Some((bounds.width() - 16.0).max(0.0)),
                );
            }
            return;
        }
        let Some(bounds) = self.tooltip_bounds() else {
            return;
        };
        let Some(index) = self.hovered else {
            return;
        };
        let item = &self.items[index];
        renderer.draw_rounded_rect(
            bounds,
            CornerRadii::same(4.0),
            Some(self.style.popup_background),
            Some(StrokeStyle::new(self.style.popup_border, 1.0)),
        );
        let label = item
            .keybinding
            .as_deref()
            .map(|keybinding| format!("{} ({keybinding})", item.label))
            .unwrap_or_else(|| item.label.clone());
        renderer.draw_text(
            bounds.min + Vec2::new(10.0, 8.0),
            &label,
            self.style.popup_text,
            12.0,
            Some((bounds.width() - 20.0).max(0.0)),
        );
    }
}

impl eui::BoundedSemanticsWidget for ActivityBar {

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::TabList,
            label: Some("Activity Bar".to_owned()),
            value: self.active_key.clone(),
            expanded: Some(self.sidebar_visible),
            ..WidgetSemantics::default()
        }
    }
}

impl eui::WidgetSurface for ActivityBar {
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        for (item, bounds) in self.items.iter().zip(&self.item_bounds) {
            if let Some(bounds) = bounds {
                item.icon
                    .collect_icon_request(collector, *bounds, self.style.icon_size);
            }
        }
        if let (Some(drag), Some(ghost)) = (&self.drag, self.drag_ghost_bounds()) {
            let slot = Rect::from_min_max(
                ghost.min + Vec2::new(4.0, 3.0),
                ghost.min + Vec2::new(34.0, 33.0),
            );
            self.items[drag.index]
                .icon
                .collect_icon_request(collector, slot, self.style.icon_size);
        }
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

#[cfg(test)]
mod tests {
    use eui::WidgetSurface;
    use eui::{PointerState, UiInput, UiScene};

    use super::*;

    #[test]
    fn refresh_audit_same_presentation_keeps_the_clean_mesh_and_actual_change_paints() {
        let mut bar = ActivityBar::new();
        bar.add_item(ActivityItem::new(
            "project",
            "Project",
            ActivityIcon::glyph("P"),
        ));
        let id = bar.id();
        let mut scene = UiScene::new(bar);
        let size = Vec2::new(48., 480.);
        scene.update(size, UiInput::default());
        scene.with_widget_mut_preserving_structure(id, |widget| {
            assert!(
                widget
                    .as_any_mut()
                    .downcast_mut::<ActivityBar>()
                    .unwrap()
                    .set_item_presentation("project", "Project", ActivityIcon::glyph("P"))
            );
        });
        let unchanged = scene.update(size, UiInput::default());
        assert_eq!(unchanged.timings.layout_passes, 0);
        assert!(unchanged.timings.base_mesh_reused);
        scene.with_widget_mut_preserving_structure(id, |widget| {
            assert!(
                widget
                    .as_any_mut()
                    .downcast_mut::<ActivityBar>()
                    .unwrap()
                    .set_item_presentation("project", "Files", ActivityIcon::glyph("F"))
            );
        });
        let changed = scene.update(size, UiInput::default());
        assert_eq!(changed.timings.layout_passes, 0);
        assert!(changed.mesh_changed);
        assert!(!changed.timings.base_mesh_reused);
        assert_eq!(
            scene.with_widget(id, |widget| widget
                .as_any()
                .downcast_ref::<ActivityBar>()
                .unwrap()
                .items[0]
                .label
                .clone()),
            Some("Files".into())
        );
    }

    fn item(key: &str, group: ActivityGroup) -> ActivityItem {
        ActivityItem::new(key, key, ActivityIcon::glyph("■")).with_group(group)
    }

    #[test]
    fn icon_collection_prepares_visible_items_but_not_overflow_entries() {
        let mut bar = ActivityBar::new();
        for key in ["explorer", "search", "settings"] {
            bar.add_item(ActivityItem::new(
                key,
                key,
                ActivityIcon::Ref(IconRef::parse(format!("test/{key}")).unwrap()),
            ));
        }
        bar.layout(Vec2::ZERO, Vec2::new(48.0, 96.0));
        let mut requests = IconRequestCollector::new(bar.bounds(), 2.0);
        bar.collect_icon_requests(&mut requests);
        assert_eq!(requests.len(), 1);
        assert_eq!(bar.overflow_keys.len(), 2);
        bar.layout(Vec2::ZERO, Vec2::new(48.0, 192.0));
        let mut requests = IconRequestCollector::new(bar.bounds(), 2.0);
        bar.collect_icon_requests(&mut requests);
        assert_eq!(requests.len(), 3);
    }

    #[test]
    fn standard_geometry_groups_primary_and_global_actions() {
        let mut bar = ActivityBar::new();
        bar.add_item(item("explorer", ActivityGroup::Primary));
        bar.add_item(item("search", ActivityGroup::Primary));
        bar.add_item(item("settings", ActivityGroup::Global));
        bar.layout(Vec2::ZERO, Vec2::new(48.0, 240.0));

        assert_eq!(bar.bounds.width(), 48.0);
        assert_eq!(bar.item_bounds[0].unwrap().height(), 48.0);
        assert_eq!(bar.item_bounds[2].unwrap().max.y, 240.0);
    }

    #[test]
    fn clicking_the_active_item_toggles_sidebar_visibility() {
        let mut bar = ActivityBar::new();
        bar.add_item(item("explorer", ActivityGroup::Primary));
        bar.layout(Vec2::ZERO, Vec2::new(48.0, 120.0));
        bar.set_active_key(Some("explorer"));

        let actions = bar.activate_index(0);
        assert_eq!(actions[0].kind, UiActionKind::Collapsed);
        assert!(!bar.sidebar_visible());
        let actions = bar.activate_index(0);
        assert_eq!(actions[0].kind, UiActionKind::Expanded);
        assert!(bar.sidebar_visible());
    }

    #[test]
    fn dragging_vertical_item_reorders_without_activating_it() {
        let mut activity = ActivityBar::new();
        activity.add_item(ActivityItem::new("a", "A", ActivityIcon::glyph("A")));
        activity.add_item(ActivityItem::new("b", "B", ActivityIcon::glyph("B")));
        activity.add_item(ActivityItem::new("c", "C", ActivityIcon::glyph("C")));
        let id = activity.id();
        let size = Vec2::new(48.0, 260.0);
        let mut scene = UiScene::new(activity);
        scene.update(size, UiInput::default());
        let (start, target) = scene
            .with_widget(id, |widget| {
                let activity = widget.as_any().downcast_ref::<ActivityBar>().unwrap();
                let first = activity.item_bounds[0].unwrap();
                let third = activity.item_bounds[2].unwrap();
                ((first.min + first.max) * 0.5, (third.min + third.max) * 0.5)
            })
            .unwrap();
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: start,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        let move_frame = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: target,
                    pressed: true,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        assert!(move_frame.actions.is_empty());
        assert!(
            scene
                .with_widget(id, |widget| widget
                    .as_any()
                    .downcast_ref::<ActivityBar>()
                    .unwrap()
                    .drag
                    .is_some())
                .unwrap()
        );
        let drag_overlay = scene
            .with_widget(id, |widget| widget.overlay_descriptor())
            .flatten()
            .unwrap();
        assert_eq!(drag_overlay.kind, OverlayKind::DragPreview);
        assert!(!drag_overlay.portal);
        assert_eq!(
            drag_overlay.pointer_policy,
            OverlayPointerPolicy::PassThrough
        );
        let release = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: target,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );

        assert!(
            release
                .actions
                .iter()
                .any(|action| { action.source == id && action.kind == UiActionKind::Moved })
        );
        assert!(!release.actions.iter().any(|action| {
            action.source == id && action.kind == UiActionKind::SelectionChanged
        }));
        let state = scene
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ActivityBar>()
                    .unwrap()
                    .state()
            })
            .unwrap();
        assert_eq!(state.item_order, vec!["b", "c", "a"]);
        assert!(state.active_key.is_none());
    }

    #[test]
    fn click_candidate_still_activates_when_drag_threshold_is_not_crossed() {
        let mut activity = ActivityBar::new();
        activity.add_item(ActivityItem::new("a", "A", ActivityIcon::glyph("A")));
        activity.add_item(ActivityItem::new("b", "B", ActivityIcon::glyph("B")));
        activity.set_active_key(Some("a"));
        let id = activity.id();
        let size = Vec2::new(48.0, 180.0);
        let mut scene = UiScene::new(activity);
        scene.update(size, UiInput::default());
        let target = scene
            .with_widget(id, |widget| {
                let activity = widget.as_any().downcast_ref::<ActivityBar>().unwrap();
                let bounds = activity.item_bounds_for_key("b").unwrap();
                (bounds.min + bounds.max) * 0.5
            })
            .unwrap();
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: target,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        let released = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: target,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );
        assert!(released.actions.iter().any(|action| {
            action.source == id && action.kind == UiActionKind::SelectionChanged
        }));
        assert_eq!(
            scene
                .with_widget(id, |widget| widget
                    .as_any()
                    .downcast_ref::<ActivityBar>()
                    .unwrap()
                    .active_key()
                    .map(str::to_owned))
                .flatten()
                .as_deref(),
            Some("b")
        );
    }

    #[test]
    fn overflow_keeps_the_active_item_visible() {
        let mut bar = ActivityBar::new();
        for key in ["one", "two", "three", "four"] {
            bar.add_item(item(key, ActivityGroup::Primary));
        }
        bar.set_active_key(Some("four"));
        bar.layout(Vec2::ZERO, Vec2::new(48.0, 144.0));

        let active = bar
            .items
            .iter()
            .position(|item| item.key == "four")
            .unwrap();
        assert!(bar.item_bounds[active].is_some());
        assert!(bar.overflow_bounds.is_some());
        assert!(!bar.overflow_keys.is_empty());
    }

    #[test]
    fn state_round_trip_restores_order_visibility_and_pin_status() {
        let mut bar = ActivityBar::new();
        bar.add_item(item("explorer", ActivityGroup::Primary));
        bar.add_item(item("search", ActivityGroup::Primary));
        bar.set_active_key(Some("search"));
        bar.set_visible("explorer", false);
        bar.set_pinned("search", false);
        let state = bar.state();

        let mut restored = ActivityBar::new();
        restored.add_item(item("explorer", ActivityGroup::Primary));
        restored.add_item(item("search", ActivityGroup::Primary));
        restored.restore_state(&state);

        assert_eq!(restored.state(), state);
    }

    #[test]
    fn item_presentation_updates_without_changing_its_stable_key() {
        let mut bar = ActivityBar::new();
        bar.add_item(ActivityItem::new(
            "container",
            "OLD",
            ActivityIcon::glyph("O"),
        ));

        assert!(bar.set_item_presentation("container", "NEW", ActivityIcon::glyph("N")));

        let item = bar
            .items()
            .iter()
            .find(|item| item.key == "container")
            .unwrap();
        assert_eq!(item.key, "container");
        assert_eq!(item.label, "NEW");
        assert!(matches!(item.icon, ActivityIcon::Glyph(ref icon) if icon == "N"));
    }

    #[test]
    fn declarative_size_patch_keeps_activity_bar_theme_managed() {
        let mut bar = ActivityBar::new();
        bar.apply_style_patch(ActivityBarStylePatch {
            width: Some(52.0),
            item_height: Some(44.0),
            icon_size: Some(22.0),
        });
        let light = eui::Theme::light();
        bar.apply_theme(&light);

        assert_eq!(bar.style().width, 52.0);
        assert_eq!(bar.style().item_height, 44.0);
        assert_eq!(bar.style().icon_size, 22.0);
        assert_eq!(bar.style().background, light.palette.surface);
        assert_eq!(bar.style().inactive_foreground, light.palette.muted);
    }

    #[test]
    fn secondary_click_opens_the_item_context_menu_through_the_scene() {
        let mut bar = ActivityBar::new();
        let id = bar.id();
        bar.add_item(item("explorer", ActivityGroup::Primary));
        let mut scene = UiScene::new(bar);
        scene.render(Vec2::new(48.0, 120.0));
        let pointer = PointerState {
            position: Vec2::new(24.0, 24.0),
            pressed: false,
            released: false,
        };
        scene.update(
            Vec2::new(48.0, 120.0),
            UiInput {
                pointer: Some(pointer),
                secondary_pointer_pressed: true,
                ..UiInput::default()
            },
        );
        scene.update(
            Vec2::new(48.0, 120.0),
            UiInput {
                pointer: Some(pointer),
                secondary_pointer_released: true,
                ..UiInput::default()
            },
        );

        assert!(
            scene.with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ActivityBar>()
                    .is_some_and(|bar| matches!(bar.popup, Some(ActivityPopup::Context { .. })))
            }) == Some(true)
        );
    }

    #[test]
    fn vertical_keyboard_navigation_activates_the_focused_item() {
        let mut bar = ActivityBar::new();
        bar.add_item(item("explorer", ActivityGroup::Primary));
        bar.add_item(item("search", ActivityGroup::Primary));
        bar.layout(Vec2::ZERO, Vec2::new(48.0, 120.0));
        bar.focused = Some(0);

        let update = bar.apply_event_state(EventState {
            focus: true,
            focus_visible: true,
            text_edit: Some(eui::TextEditState {
                move_down: 1,
                submit: true,
                ..eui::TextEditState::default()
            }),
            ..EventState::default()
        });

        assert_eq!(bar.active_key(), Some("search"));
        assert_eq!(update.actions[0].kind, UiActionKind::SelectionChanged);
    }
}
