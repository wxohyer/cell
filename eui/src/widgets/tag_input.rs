//! 多选标签输入框 / `MultiSelect` 控件（`TagInput`）：内联芯片、`Backspace` 删末项、`+N` 溢出折叠与下拉多选。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    ContextMenu, MenuItem, UiActionKind, UiActionValue, UiOpenSource,
    visual::{draw_focus_ring, lerp_color, multiply_alpha},
    widget::{
        BoundedSemanticsWidget, EventContext, FocusPolicy, PointerButton, PointerEventKind,
        SemanticsRole, UiEvent, UiEventKind, UiEventPhase, UiFocusEventKind, UiKey, Widget,
        WidgetId, WidgetInvalidation, WidgetPolicy, WidgetSemantics, WidgetSurface,
        estimate_text_size,
    },
};
use crate::{
    geometry::rect_contains,
    layout::{LayoutSupport, MeasureInput},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// `TagInput` 视觉样式快照，默认跟随当前主题。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TagInputStyle {
    pub background: Color32,
    pub border_color: Color32,
    pub focused_border_color: Color32,
    pub chip_bg: Color32,
    pub chip_border: Color32,
    pub chip_text: Color32,
    pub text_color: Color32,
    pub placeholder_color: Color32,
    pub muted_color: Color32,
    pub focus_ring_color: Color32,
    pub focus_ring_width: f32,
    pub focus_ring_gap: f32,
    pub height: f32,
    pub width: f32,
    pub padding_x: f32,
    pub chip_height: f32,
    pub chip_gap: f32,
    pub font_size: f32,
    pub corner_radius: f32,
}

impl TagInputStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let p = theme.palette;
        let m = theme.metrics;
        Self {
            background: p.field,
            border_color: p.border,
            focused_border_color: p.accent,
            chip_bg: multiply_alpha(p.accent, 0.16),
            chip_border: multiply_alpha(p.accent, 0.42),
            chip_text: theme.accent_ink(),
            text_color: p.text,
            placeholder_color: p.muted,
            muted_color: p.muted,
            focus_ring_color: p.accent,
            focus_ring_width: m.focus_ring_width,
            focus_ring_gap: m.focus_ring_gap,
            height: m.control_height.clamp(30.0, 36.0),
            width: 320.0,
            padding_x: 7.0,
            chip_height: 22.0,
            chip_gap: 5.0,
            font_size: 12.5,
            corner_radius: m.corner_radius,
        }
    }
}

impl Default for TagInputStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// 内联标签输入 / 多选下拉控件。
pub struct TagInput {
    id: WidgetId,
    tags: Vec<String>,
    options: Vec<String>,
    draft: String,
    placeholder: String,
    max_visible_tags: Option<usize>,
    allow_custom: bool,
    enabled: bool,
    focused: bool,
    focus_visible: bool,
    style: TagInputStyle,
    theme: Theme,
    theme_managed: bool,
    bounds: Rect,
    chip_close_rects: Vec<(usize, Rect)>,
    chip_rects: Vec<(usize, Rect)>,
    overflow_chip: Option<(usize, Rect)>,
    trigger_bounds: Option<Rect>,
    menu: Option<Box<ContextMenu>>,
    dirty: bool,
    layout_dirty: bool,
}

impl TagInput {
    pub fn new<I, S>(tags: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut ti = Self {
            id: Uuid::new_v4(),
            tags: tags.into_iter().map(Into::into).collect(),
            options: Vec::new(),
            draft: String::new(),
            placeholder: "输入后回车添加".into(),
            max_visible_tags: None,
            allow_custom: true,
            enabled: true,
            focused: false,
            focus_visible: false,
            style: TagInputStyle::default(),
            theme: Theme::default(),
            theme_managed: true,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            chip_close_rects: Vec::new(),
            chip_rects: Vec::new(),
            overflow_chip: None,
            trigger_bounds: None,
            menu: None,
            dirty: true,
            layout_dirty: true,
        };
        ti.rebuild_layout();
        ti
    }

    pub fn with_options<I, S>(mut self, options: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.options = options.into_iter().map(Into::into).collect();
        self.rebuild_layout();
        self
    }

    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self.dirty = true;
        self
    }

    pub fn with_max_visible_tags(mut self, max: Option<usize>) -> Self {
        self.max_visible_tags = max;
        self.rebuild_layout();
        self.dirty = true;
        self
    }

    pub fn with_allow_custom(mut self, allow: bool) -> Self {
        self.allow_custom = allow;
        self
    }

    pub fn tags(&self) -> &[String] {
        &self.tags
    }

    pub fn set_tags(&mut self, tags: Vec<String>) {
        if self.tags != tags {
            self.tags = tags;
            self.rebuild_layout();
            self.dirty = true;
        }
    }

    pub fn is_open(&self) -> bool {
        self.menu.as_deref().is_some_and(ContextMenu::is_visible)
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            if !enabled {
                self.focused = false;
                self.focus_visible = false;
                self.close_menu();
            }
            self.dirty = true;
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn style(&self) -> &TagInputStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut TagInputStyle {
        self.theme_managed = false;
        self.layout_dirty = true;
        self.dirty = true;
        &mut self.style
    }

    fn toggle_tag(&mut self, tag: &str, ctx: &mut EventContext<'_>) {
        if let Some(pos) = self.tags.iter().position(|t| t == tag) {
            self.tags.remove(pos);
        } else {
            self.tags.push(tag.to_owned());
        }
        self.rebuild_layout();
        self.dirty = true;
        ctx.emit_action_value(
            UiActionKind::ValueChanged,
            UiActionValue::Text(self.tags.join(",")),
        );
        ctx.request_paint();
    }

    fn rebuild_layout(&mut self) {
        self.chip_rects.clear();
        self.chip_close_rects.clear();
        self.overflow_chip = None;

        let s = &self.style;
        let has_options = !self.options.is_empty();
        let right_edge = if has_options {
            let tw = 24.0;
            let tr = Rect::from_min_max(
                Vec2::new((self.bounds.max.x - tw).max(self.bounds.min.x), self.bounds.min.y),
                self.bounds.max,
            );
            self.trigger_bounds = Some(tr);
            if let Some(menu) = &mut self.menu {
                menu.set_trigger_bounds(Some(tr));
            }
            tr.min.x - 4.0
        } else {
            self.trigger_bounds = None;
            self.bounds.max.x - s.padding_x
        };

        let cy = (self.bounds.min.y + self.bounds.max.y) * 0.5;
        let ch = s.chip_height.min((self.bounds.height() - 6.0).max(16.0));
        let y0 = cy - ch * 0.5;
        let y1 = cy + ch * 0.5;

        let visible_cap = self.max_visible_tags.unwrap_or(self.tags.len());
        let mut x = self.bounds.min.x + s.padding_x;
        let mut shown = 0usize;

        for (i, tag) in self.tags.iter().enumerate() {
            if shown >= visible_cap {
                break;
            }
            let text_w = estimate_text_size(tag, s.font_size - 0.5).x;
            let chip_w = text_w + 26.0;
            if i > 0 && x + chip_w > right_edge - 24.0 {
                break;
            }
            let rect = Rect::from_min_max(Vec2::new(x, y0), Vec2::new(x + chip_w, y1));
            let close_rect = Rect::from_min_max(
                Vec2::new(rect.max.x - 16.0, rect.min.y),
                rect.max,
            );
            self.chip_rects.push((i, rect));
            self.chip_close_rects.push((i, close_rect));
            x += chip_w + s.chip_gap;
            shown += 1;
        }

        let hidden = self.tags.len().saturating_sub(shown);
        if hidden > 0 {
            let label = format!("+{hidden}");
            let w = estimate_text_size(&label, s.font_size - 0.5).x + 12.0;
            let rect = Rect::from_min_max(Vec2::new(x, y0), Vec2::new((x + w).min(right_edge), y1));
            self.overflow_chip = Some((hidden, rect));
        }
    }

    fn build_menu_items(&self) -> Vec<MenuItem> {
        self.options
            .iter()
            .map(|opt| {
                let checked = self.tags.iter().any(|t| t == opt);
                MenuItem::checkbox(opt, checked).with_key(opt)
            })
            .collect()
    }

    fn open_menu(&mut self) {
        if !self.enabled || self.options.is_empty() {
            return;
        }
        let items = self.build_menu_items();
        let owner_id = self.id;
        let theme = self.theme.clone();
        let trigger = self.trigger_bounds;
        let anchor = Vec2::new(self.bounds.min.x, self.bounds.max.y + 4.0);
        let menu = self.menu.get_or_insert_with(|| {
            let mut m = ContextMenu::themed_with_id(crate::virtual_semantics_id(owner_id, "menu"));
            m.set_global_overlay(true);
            m.set_capture_keyboard(true);
            m.apply_theme(&theme);
            Box::new(m)
        });
        menu.apply_theme(&theme);
        menu.set_trigger_bounds(trigger);
        let _ = menu.set_items(items);
        menu.open_at(
            anchor,
            Rect::from_min_max(Vec2::ZERO, Vec2::new(4096.0, 4096.0)),
        );
        self.dirty = true;
    }

    fn close_menu(&mut self) {
        if let Some(menu) = &mut self.menu
            && menu.is_visible()
        {
            menu.set_visible(false);
            self.dirty = true;
        }
    }
}

impl Widget for TagInput {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(menu) = &self.menu
            && menu.is_visible()
        {
            visitor(menu.as_ref());
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(menu) = &mut self.menu
            && menu.is_visible()
        {
            visitor(menu.as_mut());
        }
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == UiEventPhase::Bubble {
            if self
                .menu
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
            let selected = self
                .menu
                .as_deref_mut()
                .and_then(|m| m.take_last_selected().map(|id| m.key_for(id).map(str::to_owned)));
            if let Some(key_opt) = selected {
                if let Some(val) = key_opt {
                    self.toggle_tag(&val, ctx);
                }
                self.close_menu();
                ctx.request_layout();
                ctx.request_paint();
                ctx.stop_propagation();
            }
            return;
        }
        if ctx.phase() != UiEventPhase::Target || !self.enabled {
            return;
        }
        match &event.kind {
            UiEventKind::Focus(focus) => {
                self.focused = focus.kind == UiFocusEventKind::In;
                self.focus_visible = self.focused && ctx.is_focus_visible();
                self.dirty = true;
                ctx.request_paint();
            }
            UiEventKind::Pointer(pointer) => {
                if pointer.kind == PointerEventKind::Down && pointer.button == PointerButton::Primary {
                    ctx.request_focus();
                    if let Some((idx, _)) = self
                        .chip_close_rects
                        .iter()
                        .find(|(_, r)| rect_contains(*r, pointer.position))
                        .copied()
                    {
                        if idx < self.tags.len() {
                            self.tags.remove(idx);
                            self.rebuild_layout();
                            self.dirty = true;
                            ctx.emit_action_value(
                                UiActionKind::ValueChanged,
                                UiActionValue::Text(self.tags.join(",")),
                            );
                            ctx.request_paint();
                        }
                        ctx.stop_propagation();
                        return;
                    }
                    if let Some(tr) = self.trigger_bounds
                        && rect_contains(tr, pointer.position)
                    {
                        if self.is_open() {
                            self.close_menu();
                            ctx.emit_action_value(
                                UiActionKind::Closed,
                                UiActionValue::OpenSource(UiOpenSource::Trigger),
                            );
                        } else {
                            self.open_menu();
                            ctx.emit_action_value(
                                UiActionKind::Opened,
                                UiActionValue::OpenSource(UiOpenSource::Trigger),
                            );
                        }
                        ctx.request_layout();
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                }
            }
            UiEventKind::Text(text) if ctx.is_focused() && self.allow_custom => {
                let filtered: String = text
                    .text
                    .chars()
                    .filter(|c| *c != '\r' && *c != '\n')
                    .collect();
                if !filtered.is_empty() {
                    self.draft.push_str(&filtered);
                    self.dirty = true;
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
            }
            UiEventKind::Key(key) if ctx.is_focused() => {
                if key.modifiers.control || key.modifiers.command || key.modifiers.alt {
                    return;
                }
                match key.key {
                    UiKey::Enter if self.allow_custom => {
                        let trimmed = self.draft.trim().to_owned();
                        if !trimmed.is_empty() {
                            self.draft.clear();
                            if !self.tags.iter().any(|t| t == &trimmed) {
                                self.tags.push(trimmed);
                                self.rebuild_layout();
                                ctx.emit_action_value(
                                    UiActionKind::ValueChanged,
                                    UiActionValue::Text(self.tags.join(",")),
                                );
                            }
                            self.dirty = true;
                            ctx.request_paint();
                        }
                        ctx.stop_propagation();
                    }
                    UiKey::Backspace => {
                        if !self.draft.is_empty() {
                            self.draft.pop();
                            self.dirty = true;
                            ctx.request_paint();
                        } else if self.tags.pop().is_some() {
                            self.rebuild_layout();
                            self.dirty = true;
                            ctx.emit_action_value(
                                UiActionKind::ValueChanged,
                                UiActionValue::Text(self.tags.join(",")),
                            );
                            ctx.request_paint();
                        }
                        ctx.stop_propagation();
                    }
                    UiKey::ArrowDown if !self.options.is_empty() && !self.is_open() => {
                        self.open_menu();
                        ctx.emit_action_value(
                            UiActionKind::Opened,
                            UiActionValue::OpenSource(UiOpenSource::Trigger),
                        );
                        ctx.request_layout();
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(self.style.width, self.style.height)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let pref = self.preferred_size();
        let w = pref.x.min(if max_size.x.is_finite() {
            max_size.x.max(0.0)
        } else {
            pref.x
        });
        let h = pref.y.min(if max_size.y.is_finite() {
            max_size.y.max(0.0)
        } else {
            pref.y
        });
        let next = Rect::from_min_max(origin, origin + Vec2::new(w, h));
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
        let radii = CornerRadii::same(s.corner_radius);
        let border = if self.enabled && (self.focused || self.is_open()) {
            s.focused_border_color
        } else {
            s.border_color
        };
        renderer.draw_rounded_rect_aa(
            self.bounds,
            radii,
            Some(if self.enabled {
                s.background
            } else {
                multiply_alpha(s.background, 0.55)
            }),
            Some(StrokeStyle::new(border, 1.0)),
        );

        let cy = (self.bounds.min.y + self.bounds.max.y) * 0.5;
        let clip_right = self
            .trigger_bounds
            .map_or(self.bounds.max.x - 4.0, |tr| tr.min.x - 2.0);
        let clip = Rect::from_min_max(
            self.bounds.min,
            Vec2::new(clip_right.max(self.bounds.min.x), self.bounds.max.y),
        );
        renderer.push_clip(clip);

        let mut cursor_x = self.bounds.min.x + s.padding_x;
        let chip_radii = CornerRadii::same(4.0);
        for (idx, rect) in &self.chip_rects {
            let label = &self.tags[*idx];
            renderer.draw_rounded_rect_aa(
                *rect,
                chip_radii,
                Some(s.chip_bg),
                Some(StrokeStyle::new(s.chip_border, 1.0)),
            );
            let mut layout = renderer.layout_text(label, s.font_size - 0.5, Vec2::ZERO, None);
            let dx = rect.min.x + 6.0 - layout.bounds.min.x;
            layout.origin.x += dx;
            layout.bounds.min.x += dx;
            layout.bounds.max.x += dx;
            for g in &mut layout.glyphs {
                g.rect.min.x += dx;
                g.rect.max.x += dx;
            }
            super::text_helpers::center_text_layout_vertically(&mut layout, cy);
            let _ = renderer.draw_text_layout(&layout, s.chip_text);

            let mut x_layout = renderer.layout_text("×", s.font_size - 0.5, Vec2::ZERO, None);
            let xcx = rect.max.x - 9.0;
            let xdx = xcx - (x_layout.bounds.min.x + x_layout.bounds.max.x) * 0.5;
            x_layout.origin.x += xdx;
            x_layout.bounds.min.x += xdx;
            x_layout.bounds.max.x += xdx;
            for g in &mut x_layout.glyphs {
                g.rect.min.x += xdx;
                g.rect.max.x += xdx;
            }
            super::text_helpers::center_text_layout_vertically(&mut x_layout, cy);
            let _ = renderer.draw_text_layout(&x_layout, multiply_alpha(s.chip_text, 0.85));
            cursor_x = rect.max.x + s.chip_gap;
        }

        if let Some((hidden, rect)) = self.overflow_chip {
            let label = format!("+{hidden}");
            renderer.draw_rounded_rect_aa(
                rect,
                chip_radii,
                Some(lerp_color(s.background, s.muted_color, 0.2)),
                Some(StrokeStyle::new(s.border_color, 1.0)),
            );
            let mut layout = renderer.layout_text(&label, s.font_size - 0.5, Vec2::ZERO, None);
            let cx = (rect.min.x + rect.max.x) * 0.5;
            let dx = cx - (layout.bounds.min.x + layout.bounds.max.x) * 0.5;
            layout.origin.x += dx;
            layout.bounds.min.x += dx;
            layout.bounds.max.x += dx;
            for g in &mut layout.glyphs {
                g.rect.min.x += dx;
                g.rect.max.x += dx;
            }
            super::text_helpers::center_text_layout_vertically(&mut layout, cy);
            let _ = renderer.draw_text_layout(&layout, s.text_color);
            cursor_x = rect.max.x + s.chip_gap;
        }

        let display = if !self.draft.is_empty() {
            &self.draft
        } else if self.tags.is_empty() {
            &self.placeholder
        } else {
            ""
        };
        if !display.is_empty() {
            let fg = if !self.draft.is_empty() {
                s.text_color
            } else {
                s.placeholder_color
            };
            let mut layout = renderer.layout_text(display, s.font_size, Vec2::ZERO, None);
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
        renderer.pop_clip();

        if let Some(tr) = self.trigger_bounds {
            let cx = (tr.min.x + tr.max.x) * 0.5;
            let half = 3.0;
            let y_dir = if self.is_open() { -1.0 } else { 1.0 };
            renderer.draw_polyline(
                &[
                    Vec2::new(cx - half, cy - y_dir * half * 0.35),
                    Vec2::new(cx, cy + y_dir * half * 0.45),
                    Vec2::new(cx + half, cy - y_dir * half * 0.35),
                ],
                StrokeStyle::new(s.muted_color, 1.5),
                false,
            );
        }

        if self.enabled && self.focus_visible {
            draw_focus_ring(
                renderer,
                self.bounds,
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
        self.theme = theme.clone();
        if self.theme_managed {
            let next = TagInputStyle::from_theme(theme);
            if self.style != next {
                self.style = next;
                self.rebuild_layout();
                self.layout_dirty = true;
                self.dirty = true;
            }
        }
        if let Some(menu) = &mut self.menu {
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

impl WidgetSurface for TagInput {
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

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(menu) = &self.menu {
            visitor(menu.as_ref());
        }
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(menu) = &mut self.menu {
            visitor(menu.as_mut());
        }
    }
}

impl BoundedSemanticsWidget for TagInput {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::Group,
            value: Some(self.tags.join(",")),
            ..WidgetSemantics::default()
        }
    }

    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(WidgetSemantics {
            role: SemanticsRole::Group,
            value: Some(budget.copy_text(&self.tags.join(","))?),
            ..WidgetSemantics::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{UiRuntime, UiScene};
    use input::{UiInputCollector, UiInputKey};

    #[test]
    fn adds_tag_on_enter_and_removes_last_on_backspace() {
        let ti = TagInput::new(["Rust"]).with_options(["Rust", "Wasm", "GPU"]);
        let id = ti.id();
        let size = Vec2::new(360.0, 60.0);
        let mut rt = UiRuntime::new(UiScene::new(ti));
        rt.update(size);
        rt.focus_widget(id);
        rt.update(size);

        let mut c = UiInputCollector::default();
        c.insert_text("UI");
        c.key_input(UiInputKey::Enter, true, false);
        c.key_input(UiInputKey::Enter, false, false);
        let _ = rt.update_with_input(size, &c.next_frame_with_delta(None, 0.016));
        let tags = rt
            .scene()
            .with_widget(id, |w| {
                w.as_any().downcast_ref::<TagInput>().unwrap().tags().to_vec()
            })
            .unwrap();
        assert_eq!(tags, vec!["Rust", "UI"]);

        let mut bs = UiInputCollector::default();
        bs.key_input(UiInputKey::Backspace, true, false);
        bs.key_input(UiInputKey::Backspace, false, false);
        let _ = rt.update_with_input(size, &bs.next_frame_with_delta(None, 0.016));
        let tags = rt
            .scene()
            .with_widget(id, |w| {
                w.as_any().downcast_ref::<TagInput>().unwrap().tags().to_vec()
            })
            .unwrap();
        assert_eq!(tags, vec!["Rust"]);
    }
}
