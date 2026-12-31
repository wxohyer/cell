//! 按钮组 / 切换组控件（`ButtonGroup`）：无缝拼接的动作组、单选切换组与多选切换组。
//!
//! 典型场景：`[ B ][ I ][ U ]` 文本格式多选组、对齐单选组或紧贴动作按钮组。

use cell_icons::IconRef;
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiActionKind, UiActionValue,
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

/// `ButtonGroup` 交互模式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonGroupMode {
    /// 纯动作按钮组：点击只触发 `Activated`，不持久选中。
    #[default]
    Action,
    /// 互斥单选组：同时最多一项处于激活态。
    Single,
    /// 多选切换组：各项独立翻转激活态（如 `[B][I][U]`）。
    Multiple,
}

/// 按钮组单个条目。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ButtonGroupItem {
    pub id: Uuid,
    pub key: String,
    pub label: String,
    pub icon: Option<IconRef>,
    pub enabled: bool,
    pub active: bool,
}

impl ButtonGroupItem {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            key: key.into(),
            label: label.into(),
            icon: None,
            enabled: true,
            active: false,
        }
    }

    pub fn with_icon(mut self, icon: IconRef) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn with_active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// `ButtonGroup` 视觉样式快照，默认跟随当前主题。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonGroupStyle {
    pub background: Color32,
    pub hover_background: Color32,
    pub pressed_background: Color32,
    pub active_background: Color32,
    pub border_color: Color32,
    pub active_border_color: Color32,
    pub text_color: Color32,
    pub active_text_color: Color32,
    pub disabled_text_color: Color32,
    pub focus_ring_color: Color32,
    pub focus_ring_width: f32,
    pub focus_ring_gap: f32,
    pub item_height: f32,
    pub item_padding_x: f32,
    pub icon_size: f32,
    pub icon_gap: f32,
    pub font_size: f32,
    pub corner_radius: f32,
}

impl ButtonGroupStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let p = theme.palette;
        let m = theme.metrics;
        Self {
            background: p.surface,
            hover_background: lerp_color(p.surface, p.accent, 0.10),
            pressed_background: lerp_color(p.surface, p.accent, 0.20),
            active_background: multiply_alpha(p.accent, 0.20),
            border_color: p.border,
            active_border_color: p.accent,
            text_color: p.text,
            active_text_color: theme.accent_ink(),
            disabled_text_color: multiply_alpha(p.muted, 0.58),
            focus_ring_color: p.accent,
            focus_ring_width: m.focus_ring_width,
            focus_ring_gap: m.focus_ring_gap,
            item_height: m.control_height.clamp(26.0, 34.0),
            item_padding_x: 11.0,
            icon_size: 15.0,
            icon_gap: 5.0,
            font_size: 13.0,
            corner_radius: m.corner_radius,
        }
    }

    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.item_height == other.item_height
            && self.item_padding_x == other.item_padding_x
            && self.icon_size == other.icon_size
            && self.icon_gap == other.icon_gap
            && self.font_size == other.font_size
    }
}

impl Default for ButtonGroupStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// 无缝拼接的按钮组 / 切换组控件。
pub struct ButtonGroup {
    id: WidgetId,
    mode: ButtonGroupMode,
    items: Vec<ButtonGroupItem>,
    item_rects: Vec<Rect>,
    style: ButtonGroupStyle,
    theme_managed: bool,
    enabled: bool,
    bounds: Rect,
    hovered_index: Option<usize>,
    pressed_index: Option<usize>,
    focused_index: Option<usize>,
    interaction: PressableState,
    dirty: bool,
    layout_dirty: bool,
}

impl ButtonGroup {
    pub fn new(mode: ButtonGroupMode, items: Vec<ButtonGroupItem>) -> Self {
        let mut group = Self {
            id: Uuid::new_v4(),
            mode,
            items,
            item_rects: Vec::new(),
            style: ButtonGroupStyle::default(),
            theme_managed: true,
            enabled: true,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            hovered_index: None,
            pressed_index: None,
            focused_index: None,
            interaction: PressableState::default(),
            dirty: true,
            layout_dirty: true,
        };
        group.rebuild_rects();
        group
    }

    pub fn mode(&self) -> ButtonGroupMode {
        self.mode
    }

    pub fn items(&self) -> &[ButtonGroupItem] {
        &self.items
    }

    pub fn active_keys(&self) -> Vec<&str> {
        self.items
            .iter()
            .filter(|i| i.active)
            .map(|i| i.key.as_str())
            .collect()
    }

    pub fn is_active(&self, key: &str) -> bool {
        self.items
            .iter()
            .find(|i| i.key == key)
            .is_some_and(|i| i.active)
    }

    /// 静默设置某项激活状态（不发出用户动作）。
    pub fn set_active(&mut self, key: &str, active: bool) -> bool {
        let mut changed = false;
        if self.mode == ButtonGroupMode::Single && active {
            for item in &mut self.items {
                let next = item.key == key;
                if item.active != next {
                    item.active = next;
                    changed = true;
                }
            }
        } else if let Some(item) = self.items.iter_mut().find(|i| i.key == key)
            && item.active != active
        {
            item.active = active;
            changed = true;
        }
        if changed {
            self.dirty = true;
        }
        changed
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            if !enabled {
                self.hovered_index = None;
                self.pressed_index = None;
                self.focused_index = None;
                self.interaction.reset();
            }
            self.dirty = true;
        }
    }

    pub fn style(&self) -> &ButtonGroupStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut ButtonGroupStyle {
        self.theme_managed = false;
        self.layout_dirty = true;
        self.dirty = true;
        &mut self.style
    }

    fn item_width(&self, item: &ButtonGroupItem) -> f32 {
        let icon_w = if item.icon.is_some() {
            self.style.icon_size
                + if item.label.is_empty() {
                    0.0
                } else {
                    self.style.icon_gap
                }
        } else {
            0.0
        };
        let text_w = if item.label.is_empty() {
            0.0
        } else {
            estimate_text_size(&item.label, self.style.font_size).x
        };
        (self.style.item_padding_x * 2.0 + icon_w + text_w + 2.0).max(self.style.item_height)
    }

    fn rebuild_rects(&mut self) {
        self.item_rects.clear();
        if self.items.is_empty() {
            return;
        }
        let widths: Vec<f32> = self.items.iter().map(|i| self.item_width(i)).collect();
        let total: f32 = widths.iter().sum();
        let avail_w = self.bounds.width().max(0.0);
        let scale = if avail_w > 0.0 && total > avail_w {
            avail_w / total
        } else {
            1.0
        };
        let mut x = self.bounds.min.x;
        let h = self.style.item_height.min(self.bounds.height().max(0.0));
        let y = self.bounds.min.y + ((self.bounds.height() - h) * 0.5).max(0.0);
        for (idx, w) in widths.into_iter().enumerate() {
            let cw = w * scale;
            let right = if idx + 1 == self.items.len() && scale < 1.0 {
                self.bounds.max.x
            } else {
                x + cw
            };
            self.item_rects
                .push(Rect::from_min_max(Vec2::new(x, y), Vec2::new(right, y + h)));
            x = right;
        }
    }

    fn enabled_indices(&self) -> Vec<usize> {
        self.items
            .iter()
            .enumerate()
            .filter_map(|(i, it)| it.enabled.then_some(i))
            .collect()
    }

    fn activate(&mut self, index: usize, ctx: &mut EventContext<'_>) {
        let Some(item) = self.items.get(index) else {
            return;
        };
        if !item.enabled {
            return;
        }
        let id = item.id;
        let key = (!item.key.is_empty()).then(|| item.key.clone());
        let mut kind = UiActionKind::Activated;
        match self.mode {
            ButtonGroupMode::Action => {}
            ButtonGroupMode::Single => {
                if !self.items[index].active {
                    for (i, it) in self.items.iter_mut().enumerate() {
                        it.active = i == index;
                    }
                    kind = UiActionKind::SelectionChanged;
                }
            }
            ButtonGroupMode::Multiple => {
                self.items[index].active = !self.items[index].active;
                kind = UiActionKind::SelectionChanged;
            }
        }
        self.dirty = true;
        ctx.emit_action_value(kind, UiActionValue::Item { index, id, key });
        ctx.request_paint();
    }
}

impl Widget for ButtonGroup {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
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
                    let enabled = self.enabled_indices();
                    if self.focused_index.is_none_or(|i| !enabled.contains(&i)) {
                        self.focused_index = enabled.first().copied();
                    }
                } else {
                    self.pressed_index = None;
                }
                self.dirty = true;
                ctx.request_paint();
            }
            UiEventKind::Pointer(pointer) => {
                let hit = self
                    .item_rects
                    .iter()
                    .position(|r| rect_contains(*r, pointer.position));
                match pointer.kind {
                    PointerEventKind::Leave | PointerEventKind::Cancel => {
                        let had =
                            self.hovered_index.take().is_some() || self.pressed_index.take().is_some();
                        if pointer.kind == PointerEventKind::Cancel {
                            ctx.release_pointer();
                        }
                        if had {
                            self.dirty = true;
                            ctx.request_paint();
                        }
                    }
                    PointerEventKind::Enter | PointerEventKind::Move => {
                        if self.hovered_index != hit {
                            self.hovered_index = hit;
                            self.dirty = true;
                            ctx.request_paint();
                        }
                        let clickable = hit.is_some_and(|i| self.items[i].enabled);
                        ctx.set_cursor_icon(if clickable {
                            crate::CursorIcon::Pointer
                        } else {
                            crate::CursorIcon::Default
                        });
                    }
                    PointerEventKind::Down if pointer.button == PointerButton::Primary => {
                        if let Some(i) = hit
                            && self.items[i].enabled
                        {
                            ctx.request_focus();
                            self.focused_index = Some(i);
                            self.pressed_index = Some(i);
                            ctx.capture_pointer();
                            self.dirty = true;
                            ctx.request_paint();
                            ctx.stop_propagation();
                        }
                    }
                    PointerEventKind::Up if pointer.button == PointerButton::Primary => {
                        if let Some(pressed) = self.pressed_index.take() {
                            ctx.release_pointer();
                            if hit == Some(pressed) {
                                self.activate(pressed, ctx);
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
                let enabled = self.enabled_indices();
                if enabled.is_empty() {
                    return;
                }
                match key.key {
                    UiKey::ArrowRight => {
                        let pos = self
                            .focused_index
                            .and_then(|i| enabled.iter().position(|c| *c == i))
                            .unwrap_or(0);
                        self.focused_index = Some(enabled[(pos + 1) % enabled.len()]);
                        self.dirty = true;
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    UiKey::ArrowLeft => {
                        let pos = self
                            .focused_index
                            .and_then(|i| enabled.iter().position(|c| *c == i))
                            .unwrap_or(0);
                        self.focused_index =
                            Some(enabled[(pos + enabled.len() - 1) % enabled.len()]);
                        self.dirty = true;
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    UiKey::Home => {
                        self.focused_index = enabled.first().copied();
                        self.dirty = true;
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    UiKey::End => {
                        self.focused_index = enabled.last().copied();
                        self.dirty = true;
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    UiKey::Enter | UiKey::Space if !is_repeat => {
                        let idx = self.focused_index.unwrap_or(enabled[0]);
                        self.activate(idx, ctx);
                        ctx.stop_propagation();
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn preferred_size(&self) -> Vec2 {
        let w: f32 = self.items.iter().map(|i| self.item_width(i)).sum();
        Vec2::new(w, self.style.item_height)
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
            self.rebuild_rects();
            self.layout_dirty = false;
            self.dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.bounds.width() <= 0.0 || self.bounds.height() <= 0.0 || self.items.is_empty() {
            return;
        }
        let s = &self.style;
        let outer_radii = CornerRadii::same(s.corner_radius);
        let len = self.items.len();

        renderer.draw_rounded_rect_aa(self.bounds, outer_radii, Some(s.background), None);

        for (i, (item, rect)) in self.items.iter().zip(&self.item_rects).enumerate() {
            let enabled = self.enabled && item.enabled;
            let hovered = enabled && self.hovered_index == Some(i);
            let pressed = enabled && self.pressed_index == Some(i);
            let bg = if pressed {
                Some(s.pressed_background)
            } else if item.active {
                Some(s.active_background)
            } else if hovered {
                Some(s.hover_background)
            } else {
                None
            };
            let radii = CornerRadii {
                top_left: if i == 0 { s.corner_radius } else { 0.0 },
                bottom_left: if i == 0 { s.corner_radius } else { 0.0 },
                top_right: if i + 1 == len { s.corner_radius } else { 0.0 },
                bottom_right: if i + 1 == len { s.corner_radius } else { 0.0 },
            };
            if let Some(fill) = bg {
                renderer.draw_rounded_rect_aa(*rect, radii, Some(fill), None);
            }
            if i > 0 {
                let div_color = if item.active || self.items[i - 1].active {
                    s.active_border_color
                } else {
                    s.border_color
                };
                renderer.draw_polyline_aa(
                    &[
                        Vec2::new(rect.min.x, rect.min.y),
                        Vec2::new(rect.min.x, rect.max.y),
                    ],
                    StrokeStyle::new(div_color, 1.0),
                );
            }
            let fg = if !enabled {
                s.disabled_text_color
            } else if item.active {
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
            let mut x = rect.min.x + ((rect.width() - (icon_w + text_w)) * 0.5).max(2.0);
            let cy = (rect.min.y + rect.max.y) * 0.5;
            if let Some(icon) = &item.icon {
                let icon_rect = Rect::from_min_max(
                    Vec2::new(x, cy - s.icon_size * 0.5),
                    Vec2::new(x + s.icon_size, cy + s.icon_size * 0.5),
                );
                renderer.draw_icon(icon, icon_rect, fg);
                x += icon_w;
            }
            if let Some(mut layout) = text_layout {
                let dx = x - layout.bounds.min.x;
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

        renderer.draw_rounded_rect_aa(
            self.bounds,
            outer_radii,
            None,
            Some(StrokeStyle::new(
                if self.enabled {
                    s.border_color
                } else {
                    multiply_alpha(s.border_color, 0.55)
                },
                1.0,
            )),
        );

        if self.enabled
            && self.interaction.focus_visible()
            && let Some(idx) = self.focused_index
            && let Some(rect) = self.item_rects.get(idx)
        {
            let radii = CornerRadii {
                top_left: if idx == 0 { s.corner_radius } else { 0.0 },
                bottom_left: if idx == 0 { s.corner_radius } else { 0.0 },
                top_right: if idx + 1 == len { s.corner_radius } else { 0.0 },
                bottom_right: if idx + 1 == len { s.corner_radius } else { 0.0 },
            };
            draw_focus_ring(
                renderer,
                *rect,
                radii,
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
        if self.theme_managed {
            let next = ButtonGroupStyle::from_theme(theme);
            if self.style != next {
                self.layout_dirty |= !self.style.same_layout(&next);
                self.style = next;
                self.rebuild_rects();
                self.dirty = true;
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

impl WidgetSurface for ButtonGroup {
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
            self.rebuild_rects();
            self.layout_dirty = false;
            self.dirty = true;
        }
    }

    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        for (item, rect) in self.items.iter().zip(&self.item_rects) {
            if let Some(icon) = &item.icon {
                let cy = (rect.min.y + rect.max.y) * 0.5;
                let x = rect.min.x + self.style.item_padding_x;
                collector.request(
                    icon,
                    Rect::from_min_max(
                        Vec2::new(x, cy - self.style.icon_size * 0.5),
                        Vec2::new(x + self.style.icon_size, cy + self.style.icon_size * 0.5),
                    ),
                );
            }
        }
    }
}

impl BoundedSemanticsWidget for ButtonGroup {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::Group,
            value: Some(self.active_keys().join(",")),
            ..WidgetSemantics::default()
        }
    }

    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(WidgetSemantics {
            role: SemanticsRole::Group,
            value: Some(budget.copy_text(&self.active_keys().join(","))?),
            ..WidgetSemantics::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{UiRuntime, UiScene};
    use input::{UiInputCollector, UiInputKey};

    fn key(rt: &mut UiRuntime, size: Vec2, k: UiInputKey) -> crate::UiFrame {
        let mut c = UiInputCollector::default();
        c.key_input(k.clone(), true, false);
        c.key_input(k, false, false);
        rt.update_with_input(size, &c.next_frame_with_delta(None, 0.016))
    }

    #[test]
    fn multiple_and_single_toggle_modes_behave_consistently() {
        let g = ButtonGroup::new(
            ButtonGroupMode::Multiple,
            vec![
                ButtonGroupItem::new("b", "B"),
                ButtonGroupItem::new("i", "I").with_active(true),
                ButtonGroupItem::new("u", "U"),
            ],
        );
        let id = g.id();
        let size = Vec2::new(240.0, 60.0);
        let mut rt = UiRuntime::new(UiScene::new(g));
        rt.update(size);
        rt.focus_widget(id);
        rt.update(size);

        let act = key(&mut rt, size, UiInputKey::Enter);
        assert!(act
            .actions
            .iter()
            .any(|a| a.source == id && a.kind == UiActionKind::SelectionChanged));
        let active = rt
            .scene()
            .with_widget(id, |w| {
                w.as_any()
                    .downcast_ref::<ButtonGroup>()
                    .unwrap()
                    .active_keys()
                    .into_iter()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap();
        assert_eq!(active, vec!["b", "i"]);

        let mut single = ButtonGroup::new(
            ButtonGroupMode::Single,
            vec![
                ButtonGroupItem::new("l", "L").with_active(true),
                ButtonGroupItem::new("c", "C"),
            ],
        );
        single.set_active("c", true);
        assert_eq!(single.active_keys(), vec!["c"]);
    }
}
