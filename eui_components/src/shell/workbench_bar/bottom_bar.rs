use eui::{Renderer, Widget, WidgetId, WidgetInvalidation, WidgetRef};
use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::{rect_contains, rect_xywh, zero_rect};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkbenchBottomBarStyle {
    pub background: Color32,
    pub text: Color32,
}

impl WorkbenchBottomBarStyle {
    pub fn from_theme(theme: &eui::Theme) -> Self {
        Self {
            background: theme.palette.surface,
            text: theme.palette.muted,
        }
    }
}

impl Default for WorkbenchBottomBarStyle {
    fn default() -> Self {
        Self::from_theme(&eui::Theme::default())
    }
}

/// Alignment edge for structured status bar entries.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StatusBarAlignment {
    Left,
    Right,
}

/// Optional structured status bar item matching VS Code's status bar model.
#[derive(Clone, Debug, PartialEq)]
pub struct StatusBarItem {
    pub id: String,
    pub text: String,
    pub alignment: StatusBarAlignment,
    /// Higher priority items remain visible longer when the bar narrows.
    pub priority: i32,
    pub tooltip: Option<String>,
    pub action: Option<String>,
}

impl StatusBarItem {
    pub fn new(id: impl Into<String>, text: impl Into<String>, alignment: StatusBarAlignment) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            alignment,
            priority: 0,
            tooltip: None,
            action: None,
        }
    }

    pub fn with_priority(mut self, priority: i32) -> Self {
        self.priority = priority;
        self
    }

    pub fn with_tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn with_action(mut self, action: impl Into<String>) -> Self {
        self.action = Some(action.into());
        self
    }
}

pub struct WorkbenchBottomBar {
    id: WidgetId,
    bounds: Rect,
    left: Option<WidgetRef>,
    center: Option<WidgetRef>,
    right: Option<WidgetRef>,
    fallback_left: String,
    fallback_center: String,
    fallback_right: String,
    items: Vec<StatusBarItem>,
    item_bounds: Vec<(String, Rect)>,
    hovered_item: Option<String>,
    style: WorkbenchBottomBarStyle,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Default for WorkbenchBottomBar {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkbenchBottomBar {
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: zero_rect(),
            left: None,
            center: None,
            right: None,
            fallback_left: "main".into(),
            fallback_center: String::new(),
            fallback_right: "Ln 1, Col 1   UTF-8".into(),
            items: Vec::new(),
            item_bounds: Vec::new(),
            hovered_item: None,
            style: WorkbenchBottomBarStyle::default(),
            theme_managed: true,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn set_left(&mut self, slot: Option<WidgetRef>) {
        self.left = slot;
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn set_center(&mut self, slot: Option<WidgetRef>) {
        self.center = slot;
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn set_right(&mut self, slot: Option<WidgetRef>) {
        self.right = slot;
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn left(&self) -> Option<&dyn Widget> {
        self.left.as_deref()
    }

    pub fn center(&self) -> Option<&dyn Widget> {
        self.center.as_deref()
    }

    pub fn right(&self) -> Option<&dyn Widget> {
        self.right.as_deref()
    }

    pub fn style(&self) -> &WorkbenchBottomBarStyle {
        &self.style
    }

    pub fn set_style(&mut self, style: WorkbenchBottomBarStyle) {
        self.theme_managed = false;
        if self.style != style {
            self.style = style;
            self.dirty = true;
        }
    }

    pub(crate) fn set_presentation(
        &mut self,
        left: &str,
        right: &str,
        style: WorkbenchBottomBarStyle,
    ) {
        self.fallback_left.clear();
        self.fallback_left.push_str(left);
        self.fallback_right.clear();
        self.fallback_right.push_str(right);
        self.style = style;
        self.dirty = true;
    }

    /// Set the centered footer text when no custom center widget is mounted.
    pub fn set_center_text(&mut self, text: String) -> bool {
        if self.fallback_center == text {
            return false;
        }
        self.fallback_center = text;
        self.dirty = true;
        true
    }

    pub fn items(&self) -> &[StatusBarItem] {
        &self.items
    }

    pub fn set_items(&mut self, items: Vec<StatusBarItem>) {
        self.items = items;
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn add_item(&mut self, item: StatusBarItem) {
        self.items.push(item);
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn clear_items(&mut self) {
        if !self.items.is_empty() {
            self.items.clear();
            self.item_bounds.clear();
            self.hovered_item = None;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn hovered_item(&self) -> Option<&StatusBarItem> {
        let id = self.hovered_item.as_deref()?;
        self.items.iter().find(|item| item.id == id)
    }

    /// Computes which structured items fit within `total_width`, collapsing lowest priority first.
    pub fn layout_items(&self, origin: Vec2, total_width: f32, height: f32) -> Vec<(String, Rect)> {
        if self.items.is_empty() {
            return Vec::new();
        }
        let pad_x = 10.0;
        let gap = 12.0;
        let available = (total_width - pad_x * 2.0).max(0.0);
        let mut measured: Vec<(usize, f32)> = self
            .items
            .iter()
            .enumerate()
            .map(|(idx, item)| {
                let w = eui::widgets::widget::estimate_text_size(&item.text, 9.5).x + 8.0;
                (idx, w)
            })
            .collect();
        // Keep highest priority items first when space is constrained.
        measured.sort_by(|(a, _), (b, _)| {
            self.items[*b]
                .priority
                .cmp(&self.items[*a].priority)
                .then_with(|| a.cmp(b))
        });
        let mut used = 0.0;
        let mut keep = vec![false; self.items.len()];
        let mut kept_count = 0usize;
        for (idx, w) in measured {
            let extra = if kept_count == 0 { w } else { w + gap };
            if used + extra <= available {
                used += extra;
                keep[idx] = true;
                kept_count += 1;
            }
        }
        let mut out = Vec::with_capacity(kept_count);
        let mut left_x = origin.x + pad_x;
        let mut right_x = origin.x + total_width - pad_x;
        for (idx, item) in self.items.iter().enumerate() {
            if !keep[idx] {
                continue;
            }
            let w = eui::widgets::widget::estimate_text_size(&item.text, 9.5).x + 8.0;
            match item.alignment {
                StatusBarAlignment::Left => {
                    out.push((item.id.clone(), rect_xywh(left_x, origin.y, w, height)));
                    left_x += w + gap;
                }
                StatusBarAlignment::Right => {
                    right_x -= w;
                    out.push((item.id.clone(), rect_xywh(right_x, origin.y, w, height)));
                    right_x -= gap;
                }
            }
        }
        out
    }

    /// Returns the tooltip text for the currently hovered structured status item, if any.
    pub fn hovered_tooltip(&self) -> Option<&str> {
        let hovered = self.hovered_item.as_deref()?;
        self.items
            .iter()
            .find(|item| item.id == hovered)
            .and_then(|item| item.tooltip.as_deref())
    }

    /// Returns the tooltip text for the structured status item at `position`, if any.
    pub fn tooltip_at(&self, position: Vec2) -> Option<&str> {
        let (id, _) = self
            .item_bounds
            .iter()
            .find(|(_, rect)| rect_contains(*rect, position))?;
        self.items
            .iter()
            .find(|item| item.id == *id)
            .and_then(|item| item.tooltip.as_deref())
    }

    fn layout_slot(slot: &mut Option<WidgetRef>, bounds: Rect, max_width: f32) {
        let Some(slot) = slot else {
            return;
        };
        let preferred = slot.preferred_size();
        let size = Vec2::new(
            preferred.x.min(max_width.max(0.0)),
            preferred.y.min(bounds.height()),
        );
        slot.layout(
            Vec2::new(
                bounds.min.x,
                bounds.min.y + (bounds.height() - size.y).max(0.0) * 0.5,
            ),
            size,
        );
    }
}

impl Widget for WorkbenchBottomBar {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(720.0, 22.0)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + max_size);
        let third = self.bounds.width() / 3.0;
        let left_bounds = rect_xywh(
            self.bounds.min.x + 8.0,
            self.bounds.min.y,
            third,
            max_size.y,
        );
        let center_bounds = rect_xywh(
            self.bounds.min.x + third,
            self.bounds.min.y,
            third,
            max_size.y,
        );
        let right_bounds = rect_xywh(
            self.bounds.max.x - third - 8.0,
            self.bounds.min.y,
            third,
            max_size.y,
        );
        Self::layout_slot(&mut self.left, left_bounds, third);
        if let Some(center) = &mut self.center {
            let preferred = center.preferred_size();
            let size = Vec2::new(
                preferred.x.min(third),
                preferred.y.min(center_bounds.height()),
            );
            center.layout(
                Vec2::new(
                    center_bounds.min.x + (center_bounds.width() - size.x) * 0.5,
                    center_bounds.min.y + (center_bounds.height() - size.y) * 0.5,
                ),
                size,
            );
        }
        if let Some(right) = &mut self.right {
            let preferred = right.preferred_size();
            let size = Vec2::new(
                preferred.x.min(third),
                preferred.y.min(right_bounds.height()),
            );
            right.layout(
                Vec2::new(
                    right_bounds.max.x - size.x,
                    right_bounds.min.y + (right_bounds.height() - size.y) * 0.5,
                ),
                size,
            );
        }
        self.item_bounds = self.layout_items(self.bounds.min, self.bounds.width(), max_size.y);
        self.layout_dirty = false;
        self.dirty = true;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(self.bounds, Some(self.style.background), None);
        let center_text =
            self.items.is_empty() && self.center.is_none() && !self.fallback_center.is_empty();
        let center_x = self.bounds.min.x + self.bounds.width() * 0.5;
        let center_width = if center_text {
            eui::widgets::widget::estimate_text_size(&self.fallback_center, 9.5)
                .x
                .min(self.bounds.width() / 3.0)
        } else {
            0.0
        };
        let center_left = center_x - center_width * 0.5;
        let center_right = center_x + center_width * 0.5;
        let draw = |renderer: &mut Renderer, text: &str, x: f32, left: f32, right: f32| {
            renderer.push_clip(rect_xywh(
                left,
                self.bounds.min.y,
                (right - left).max(0.0),
                self.bounds.height(),
            ));
            renderer.draw_text(
                Vec2::new(x, self.bounds.min.y + 6.0),
                text,
                self.style.text,
                9.5,
                None,
            );
            renderer.pop_clip();
        };
        if !self.items.is_empty() {
            for (id, rect) in &self.item_bounds {
                if let Some(item) = self.items.iter().find(|it| it.id == *id) {
                    if self.hovered_item.as_deref() == Some(id.as_str()) {
                        renderer.draw_rect(
                            *rect,
                            Some(Color32::from_rgba_unmultiplied(255, 255, 255, 22)),
                            None,
                        );
                    }
                    renderer.draw_text(
                        Vec2::new(rect.min.x + 4.0, self.bounds.min.y + 6.0),
                        &item.text,
                        self.style.text,
                        9.5,
                        None,
                    );
                }
            }
        } else if self.left.is_none() {
            let end = if center_text {
                center_left - 8.0
            } else {
                self.bounds.max.x
            };
            draw(
                renderer,
                &self.fallback_left,
                self.bounds.min.x + 10.0,
                self.bounds.min.x,
                end,
            );
        }
        if center_text {
            draw(
                renderer,
                &self.fallback_center,
                center_left,
                center_left,
                center_right,
            );
        }
        if self.items.is_empty() && self.right.is_none() {
            let start = if center_text {
                center_right + 8.0
            } else {
                self.bounds.min.x
            };
            draw(
                renderer,
                &self.fallback_right,
                (self.bounds.max.x - 178.0).max(start),
                start,
                self.bounds.max.x,
            );
        }
        for slot in [&self.left, &self.center, &self.right]
            .into_iter()
            .flatten()
        {
            renderer.render_widget(slot.as_ref());
        }
        if let Some(id) = self.hovered_item.as_deref()
            && let Some((_, item_rect)) = self.item_bounds.iter().find(|(item_id, _)| item_id == id)
            && let Some(tooltip) = self
                .items
                .iter()
                .find(|item| item.id == id)
                .and_then(|item| item.tooltip.as_deref())
        {
            let font_size = 10.0;
            let measured = eui::widgets::widget::estimate_text_size(tooltip, font_size);
            let tip_w = measured.x + 12.0;
            let tip_h = measured.y + 8.0;
            let max_x = (self.bounds.max.x - tip_w - 4.0).max(self.bounds.min.x + 4.0);
            let tip_x = item_rect.min.x.clamp(self.bounds.min.x + 4.0, max_x);
            let tip_y = self.bounds.min.y - tip_h - 4.0;
            let tip_rect = rect_xywh(tip_x, tip_y, tip_w, tip_h);
            renderer.draw_rounded_rect(
                tip_rect,
                math::CornerRadii::same(4.0),
                Some(self.style.background),
                Some(eui::StrokeStyle::new(
                    Color32::from_rgba_unmultiplied(255, 255, 255, 36),
                    1.0,
                )),
            );
            renderer.draw_text(
                Vec2::new(tip_rect.min.x + 6.0, tip_rect.min.y + 4.0),
                tooltip,
                self.style.text,
                font_size,
                None,
            );
        }
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty
            || self.left.as_ref().is_some_and(|slot| slot.is_dirty())
            || self.center.as_ref().is_some_and(|slot| slot.is_dirty())
            || self.right.as_ref().is_some_and(|slot| slot.is_dirty())
        {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        for slot in [&mut self.left, &mut self.center, &mut self.right]
            .into_iter()
            .flatten()
        {
            slot.mark_clean();
        }
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for slot in [&self.left, &self.center, &self.right]
            .into_iter()
            .flatten()
        {
            visitor(slot.as_ref());
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for slot in [&mut self.left, &mut self.center, &mut self.right]
            .into_iter()
            .flatten()
        {
            visitor(slot.as_mut());
        }
    }

    fn apply_theme(&mut self, theme: &eui::Theme) {
        if self.theme_managed {
            self.style = WorkbenchBottomBarStyle::from_theme(theme);
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    fn handle_event(&mut self, ctx: &mut eui::EventContext<'_>, event: &eui::UiEvent) {
        if self.items.is_empty() || ctx.phase() != eui::UiEventPhase::Target {
            return;
        }
        if let eui::UiEventKind::Pointer(pointer) = &event.kind {
            let hit = self
                .item_bounds
                .iter()
                .find(|(_, rect)| rect_contains(*rect, pointer.position))
                .map(|(id, _)| id.clone());
            match pointer.kind {
                eui::PointerEventKind::Leave | eui::PointerEventKind::Cancel => {
                    if self.hovered_item.take().is_some() {
                        self.dirty = true;
                        ctx.request_paint();
                    }
                }
                eui::PointerEventKind::Enter | eui::PointerEventKind::Move => {
                    if self.hovered_item != hit {
                        self.hovered_item = hit;
                        self.dirty = true;
                        ctx.request_paint();
                    }
                }
                eui::PointerEventKind::Down if pointer.button == eui::PointerButton::Primary => {
                    if let Some(id) = hit
                        && let Some(item) = self.items.iter().find(|it| it.id == id)
                    {
                        let value = item.action.clone().unwrap_or_else(|| item.id.clone());
                        ctx.emit_action_value(
                            eui::UiActionKind::Activated,
                            eui::UiActionValue::Text(value),
                        );
                        ctx.stop_propagation();
                    }
                }
                _ => {}
            }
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
            layout_support: eui::LayoutSupport::Slot,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::WidgetSurface for WorkbenchBottomBar {
    fn measure_with(&self, input: eui::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
}

