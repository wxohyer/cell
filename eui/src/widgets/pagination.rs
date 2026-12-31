//! 通用分页器控件（`Pagination`）：管理总条数、页码、每页条数与页码窗口省略。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::visual::{draw_focus_ring, multiply_alpha};
use super::widget::{
    BoundedSemanticsWidget, EventContext, FocusPolicy, PointerButton, PointerEventKind,
    SemanticsRole, UiEvent, UiEventKind, UiEventPhase, UiKey, Widget, WidgetId,
    WidgetInvalidation, WidgetPolicy, WidgetSemantics, WidgetSurface,
};
use crate::{
    UiActionKind, UiActionValue,
    geometry::rect_contains,
    layout::{LayoutSupport, MeasureInput},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// `Pagination` 视觉样式快照，默认跟随当前主题。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaginationStyle {
    pub background: Color32,
    pub hover_background: Color32,
    pub active_background: Color32,
    pub border: Color32,
    pub active_border: Color32,
    pub text: Color32,
    pub active_text: Color32,
    pub disabled_text: Color32,
    pub focus_ring_color: Color32,
    pub focus_ring_width: f32,
    pub focus_ring_gap: f32,
    pub button_size: f32,
    pub gap: f32,
    pub corner_radius: f32,
    pub font_size: f32,
}

impl PaginationStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let p = theme.palette;
        let m = theme.metrics;
        Self {
            background: p.field,
            hover_background: multiply_alpha(p.accent, 0.1),
            active_background: multiply_alpha(p.accent, 0.18),
            border: p.border,
            active_border: p.accent,
            text: p.text,
            active_text: p.accent,
            disabled_text: multiply_alpha(p.muted, 0.55),
            focus_ring_color: p.accent,
            focus_ring_width: m.focus_ring_width,
            focus_ring_gap: m.focus_ring_gap,
            button_size: m.control_height.min(30.0).max(24.0),
            gap: 4.0,
            corner_radius: m.corner_radius,
            font_size: 12.5,
        }
    }
}

impl Default for PaginationStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PaginationSlot {
    Prev,
    Page(usize),
    Ellipsis,
    Next,
}

/// 通用分页器控件（页码从 1 开始）。
pub struct Pagination {
    id: WidgetId,
    bounds: Rect,
    total: usize,
    page: usize,
    page_size: usize,
    max_visible_pages: usize,
    enabled: bool,
    focused: bool,
    focus_visible: bool,
    hovered_slot: Option<usize>,
    slots: Vec<(PaginationSlot, Rect)>,
    style: PaginationStyle,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Pagination {
    pub fn new(total: usize, page_size: usize) -> Self {
        let mut p = Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            total,
            page: 1,
            page_size: page_size.max(1),
            max_visible_pages: 7,
            enabled: true,
            focused: false,
            focus_visible: false,
            hovered_slot: None,
            slots: Vec::new(),
            style: PaginationStyle::default(),
            theme_managed: true,
            dirty: true,
            layout_dirty: true,
        };
        p.rebuild_slots();
        p
    }

    pub fn total(&self) -> usize {
        self.total
    }

    /// 静默设置总条数并重新钳制当前页码。
    pub fn set_total(&mut self, total: usize) {
        if self.total != total {
            self.total = total;
            self.page = self.page.clamp(1, self.page_count());
            self.layout_dirty = true;
            self.dirty = true;
            self.rebuild_slots();
        }
    }

    pub fn page_size(&self) -> usize {
        self.page_size
    }

    /// 静默设置每页条数（最小为 1）并重新钳制当前页码。
    pub fn set_page_size(&mut self, page_size: usize) {
        let page_size = page_size.max(1);
        if self.page_size != page_size {
            self.page_size = page_size;
            self.page = self.page.clamp(1, self.page_count());
            self.layout_dirty = true;
            self.dirty = true;
            self.rebuild_slots();
        }
    }

    pub fn page_count(&self) -> usize {
        if self.total == 0 {
            1
        } else {
            self.total.div_ceil(self.page_size)
        }
    }

    pub fn page(&self) -> usize {
        self.page
    }

    /// 静默设置当前页码（钳制至 `1..=page_count()`），不发出用户动作。
    pub fn set_page(&mut self, page: usize) {
        let clamped = page.clamp(1, self.page_count());
        if self.page != clamped {
            self.page = clamped;
            self.dirty = true;
            self.layout_dirty = true;
            self.rebuild_slots();
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            if !enabled {
                self.hovered_slot = None;
                self.focused = false;
                self.focus_visible = false;
            }
            self.dirty = true;
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn style(&self) -> &PaginationStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut PaginationStyle {
        self.theme_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    fn slot_items(&self) -> Vec<PaginationSlot> {
        let count = self.page_count();
        let mut items = Vec::with_capacity(self.max_visible_pages + 4);
        items.push(PaginationSlot::Prev);
        if count <= self.max_visible_pages {
            for p in 1..=count {
                items.push(PaginationSlot::Page(p));
            }
        } else {
            items.push(PaginationSlot::Page(1));
            let window = self.max_visible_pages.saturating_sub(4).max(1);
            let half = window / 2;
            let mut start = self.page.saturating_sub(half).max(2);
            let end = (start + window - 1).min(count - 1);
            if end == count - 1 {
                start = (end + 1).saturating_sub(window).max(2);
            }
            if start > 2 {
                items.push(PaginationSlot::Ellipsis);
            }
            for p in start..=end {
                items.push(PaginationSlot::Page(p));
            }
            if end < count - 1 {
                items.push(PaginationSlot::Ellipsis);
            }
            items.push(PaginationSlot::Page(count));
        }
        items.push(PaginationSlot::Next);
        items
    }

    fn rebuild_slots(&mut self) {
        let items = self.slot_items();
        let size = self.style.button_size;
        let gap = self.style.gap;
        let mut x = self.bounds.min.x;
        let y = self.bounds.min.y + ((self.bounds.height() - size) * 0.5).max(0.0);
        self.slots.clear();
        for item in items {
            let rect = Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + size, y + size));
            self.slots.push((item, rect));
            x += size + gap;
        }
    }

    fn apply_user_page(&mut self, next: usize, ctx: &mut EventContext<'_>) {
        let clamped = next.clamp(1, self.page_count());
        if clamped != self.page {
            self.page = clamped;
            self.rebuild_slots();
            self.dirty = true;
            ctx.emit_action_value(UiActionKind::ValueChanged, UiActionValue::Index(clamped));
            ctx.request_paint();
        }
    }

    fn slot_enabled(&self, slot: PaginationSlot) -> bool {
        if !self.enabled {
            return false;
        }
        match slot {
            PaginationSlot::Prev => self.page > 1,
            PaginationSlot::Next => self.page < self.page_count(),
            PaginationSlot::Page(_) => true,
            PaginationSlot::Ellipsis => false,
        }
    }
}

impl Widget for Pagination {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target || !self.enabled {
            return;
        }
        match &event.kind {
            UiEventKind::Focus(focus) => {
                self.focused = focus.kind == crate::UiFocusEventKind::In;
                self.focus_visible = self.focused && ctx.is_focus_visible();
                self.dirty = true;
                ctx.request_paint();
            }
            UiEventKind::Pointer(pointer) => {
                let hit = self
                    .slots
                    .iter()
                    .position(|(_, rect)| rect_contains(*rect, pointer.position));
                match pointer.kind {
                    PointerEventKind::Leave | PointerEventKind::Cancel => {
                        if self.hovered_slot.take().is_some() {
                            self.dirty = true;
                            ctx.request_paint();
                        }
                    }
                    PointerEventKind::Enter | PointerEventKind::Move => {
                        if self.hovered_slot != hit {
                            self.hovered_slot = hit;
                            self.dirty = true;
                            ctx.request_paint();
                        }
                        let clickable = hit
                            .and_then(|i| self.slots.get(i))
                            .is_some_and(|(slot, _)| self.slot_enabled(*slot));
                        ctx.set_cursor_icon(if clickable {
                            crate::CursorIcon::Pointer
                        } else {
                            crate::CursorIcon::Default
                        });
                    }
                    PointerEventKind::Down if pointer.button == PointerButton::Primary => {
                        if let Some((slot, _)) = hit.and_then(|i| self.slots.get(i).copied())
                            && self.slot_enabled(slot)
                        {
                            ctx.request_focus();
                            match slot {
                                PaginationSlot::Prev => {
                                    self.apply_user_page(self.page.saturating_sub(1), ctx)
                                }
                                PaginationSlot::Next => {
                                    self.apply_user_page(self.page.saturating_add(1), ctx)
                                }
                                PaginationSlot::Page(target) => self.apply_user_page(target, ctx),
                                PaginationSlot::Ellipsis => {}
                            }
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
                match key.key {
                    UiKey::ArrowLeft => {
                        self.apply_user_page(self.page.saturating_sub(1), ctx);
                        ctx.stop_propagation();
                    }
                    UiKey::ArrowRight => {
                        self.apply_user_page(self.page.saturating_add(1), ctx);
                        ctx.stop_propagation();
                    }
                    UiKey::Home => {
                        self.apply_user_page(1, ctx);
                        ctx.stop_propagation();
                    }
                    UiKey::End => {
                        self.apply_user_page(self.page_count(), ctx);
                        ctx.stop_propagation();
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn preferred_size(&self) -> Vec2 {
        let n = self.slot_items().len();
        let w = n as f32 * self.style.button_size + n.saturating_sub(1) as f32 * self.style.gap;
        Vec2::new(w, self.style.button_size)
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
            self.rebuild_slots();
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
        let radii = CornerRadii::same(self.style.corner_radius);
        for (idx, (slot, rect)) in self.slots.iter().enumerate() {
            if *slot == PaginationSlot::Ellipsis {
                let layout = renderer.layout_text("…", self.style.font_size, Vec2::ZERO, None);
                let x = (rect.min.x + rect.max.x - layout.bounds.width()) * 0.5;
                let y = rect.min.y + ((rect.height() - self.style.font_size) * 0.5).max(0.0);
                renderer.draw_text(
                    Vec2::new(x, y),
                    "…",
                    self.style.disabled_text,
                    self.style.font_size,
                    None,
                );
                continue;
            }
            let active = *slot == PaginationSlot::Page(self.page);
            let enabled = self.slot_enabled(*slot);
            let hovered = enabled && self.hovered_slot == Some(idx);
            let bg = if active {
                self.style.active_background
            } else if hovered {
                self.style.hover_background
            } else {
                self.style.background
            };
            let border = if active {
                self.style.active_border
            } else {
                self.style.border
            };
            renderer.draw_rounded_rect_aa(
                *rect,
                radii,
                Some(bg),
                Some(StrokeStyle::new(border, 1.0)),
            );
            let label = match *slot {
                PaginationSlot::Prev => "‹".to_string(),
                PaginationSlot::Next => "›".to_string(),
                PaginationSlot::Page(p) => p.to_string(),
                PaginationSlot::Ellipsis => unreachable!(),
            };
            let color = if !enabled {
                self.style.disabled_text
            } else if active {
                self.style.active_text
            } else {
                self.style.text
            };
            let layout = renderer.layout_text(&label, self.style.font_size, Vec2::ZERO, None);
            let x = (rect.min.x + rect.max.x - layout.bounds.width()) * 0.5;
            let y = rect.min.y + ((rect.height() - self.style.font_size) * 0.5).max(0.0);
            renderer.draw_text(Vec2::new(x, y), &label, color, self.style.font_size, None);
        }
        if self.enabled && self.focus_visible {
            draw_focus_ring(
                renderer,
                self.bounds,
                radii,
                self.style.focus_ring_color,
                self.style.focus_ring_width,
                self.style.focus_ring_gap,
                1.0,
            );
        }
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            let next = PaginationStyle::from_theme(theme);
            if self.style != next {
                self.style = next;
                self.layout_dirty = true;
                self.dirty = true;
                self.rebuild_slots();
            }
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

impl WidgetSurface for Pagination {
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
        if self.bounds != rect {
            self.bounds = rect;
            self.rebuild_slots();
            self.dirty = true;
        }
    }
}

impl BoundedSemanticsWidget for Pagination {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::Group,
            value: Some(format!("{}/{}", self.page, self.page_count())),
            value_min: Some(1.0),
            value_max: Some(self.page_count() as f64),
            value_step: Some(1.0),
            ..WidgetSemantics::default()
        }
    }

    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(WidgetSemantics {
            role: SemanticsRole::Group,
            value: Some(budget.copy_text(&format!("{}/{}", self.page, self.page_count()))?),
            value_min: Some(1.0),
            value_max: Some(self.page_count() as f64),
            value_step: Some(1.0),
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
        runtime.update_with_input(size, &input.next_frame_with_delta(None, 0.0))
    }

    #[test]
    fn pagination_clamps_windows_with_ellipsis_and_handles_keyboard_navigation() {
        let mut p = Pagination::new(200, 10);
        assert_eq!(p.page_count(), 20);
        p.set_page(10);
        assert!(p.slot_items().contains(&PaginationSlot::Ellipsis));
        assert_eq!(p.page(), 10);
        p.set_total(25);
        assert_eq!(p.page_count(), 3);
        assert_eq!(p.page(), 3);

        let p = Pagination::new(50, 10);
        let id = p.id();
        let size = Vec2::new(320.0, 60.0);
        let mut runtime = UiRuntime::new(UiScene::new(p));
        runtime.update(size);
        runtime.focus_widget(id);
        runtime.update(size);
        let next = key(&mut runtime, size, UiInputKey::ArrowRight);
        assert!(next.actions.iter().any(|a| a.source == id
            && a.kind == UiActionKind::ValueChanged
            && a.value == UiActionValue::Index(2)));
        let end = key(&mut runtime, size, UiInputKey::End);
        assert!(end.actions.iter().any(|a| a.source == id
            && a.kind == UiActionKind::ValueChanged
            && a.value == UiActionValue::Index(5)));
        // Repeating End at last page emits no redundant change.
        assert!(key(&mut runtime, size, UiInputKey::End).actions.is_empty());
        let home = key(&mut runtime, size, UiInputKey::Home);
        assert!(home.actions.iter().any(|a| a.source == id
            && a.kind == UiActionKind::ValueChanged
            && a.value == UiActionValue::Index(1)));
    }
}
