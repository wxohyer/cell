//! 专用搜索框 / 查找条控件（`SearchBox`）：内置清空、`Aa`/正则开关、匹配计数与上/下跳转按钮。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiActionKind, UiActionValue,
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

/// `SearchBox` 视觉样式快照，默认跟随当前主题。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SearchBoxStyle {
    pub background: Color32,
    pub border_color: Color32,
    pub focused_border_color: Color32,
    pub text_color: Color32,
    pub placeholder_color: Color32,
    pub muted_color: Color32,
    pub toggle_active_bg: Color32,
    pub toggle_active_fg: Color32,
    pub hover_bg: Color32,
    pub focus_ring_color: Color32,
    pub focus_ring_width: f32,
    pub focus_ring_gap: f32,
    pub height: f32,
    pub padding_x: f32,
    pub button_size: f32,
    pub font_size: f32,
    pub corner_radius: f32,
}

impl SearchBoxStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let p = theme.palette;
        let m = theme.metrics;
        Self {
            background: p.field,
            border_color: p.border,
            focused_border_color: p.accent,
            text_color: p.text,
            placeholder_color: p.muted,
            muted_color: p.muted,
            toggle_active_bg: multiply_alpha(p.accent, 0.22),
            toggle_active_fg: theme.accent_ink(),
            hover_bg: lerp_color(p.field, p.accent, 0.12),
            focus_ring_color: p.accent,
            focus_ring_width: m.focus_ring_width,
            focus_ring_gap: m.focus_ring_gap,
            height: m.control_height.clamp(28.0, 34.0),
            padding_x: 10.0,
            button_size: 22.0,
            font_size: 13.0,
            corner_radius: m.corner_radius,
        }
    }
}

impl Default for SearchBoxStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SearchButton {
    Clear,
    CaseSensitive,
    Regex,
    Prev,
    Next,
    Close,
}

/// 专用搜索框 / 页面查找条（`FindBar`）控件。
pub struct SearchBox {
    id: WidgetId,
    query: String,
    placeholder: String,
    show_options: bool,
    show_navigation: bool,
    show_close: bool,
    case_sensitive: bool,
    regex: bool,
    match_index: usize,
    match_count: usize,
    enabled: bool,
    focused: bool,
    focus_visible: bool,
    hovered_button: Option<SearchButton>,
    buttons: Vec<(SearchButton, Rect)>,
    text_rect: Rect,
    style: SearchBoxStyle,
    theme_managed: bool,
    bounds: Rect,
    dirty: bool,
    layout_dirty: bool,
}

impl SearchBox {
    pub fn new(placeholder: impl Into<String>) -> Self {
        let mut s = Self {
            id: Uuid::new_v4(),
            query: String::new(),
            placeholder: placeholder.into(),
            show_options: false,
            show_navigation: false,
            show_close: false,
            case_sensitive: false,
            regex: false,
            match_index: 0,
            match_count: 0,
            enabled: true,
            focused: false,
            focus_visible: false,
            hovered_button: None,
            buttons: Vec::new(),
            text_rect: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            style: SearchBoxStyle::default(),
            theme_managed: true,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
            layout_dirty: true,
        };
        s.rebuild_zones();
        s
    }

    pub fn with_find_bar_controls(mut self) -> Self {
        self.show_options = true;
        self.show_navigation = true;
        self.show_close = true;
        self.layout_dirty = true;
        self.dirty = true;
        self
    }

    pub fn with_options(mut self, show: bool) -> Self {
        self.show_options = show;
        self.layout_dirty = true;
        self.dirty = true;
        self
    }

    pub fn with_navigation(mut self, show: bool) -> Self {
        self.show_navigation = show;
        self.layout_dirty = true;
        self.dirty = true;
        self
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    /// 静默设置查询词（不发出用户动作）。
    pub fn set_query(&mut self, query: impl Into<String>) {
        let next = query.into();
        if self.query != next {
            self.query = next;
            self.rebuild_zones();
            self.dirty = true;
        }
    }

    pub fn is_case_sensitive(&self) -> bool {
        self.case_sensitive
    }

    pub fn is_regex(&self) -> bool {
        self.regex
    }

    pub fn set_match_status(&mut self, index: usize, count: usize) {
        if self.match_index != index || self.match_count != count {
            self.match_index = index;
            self.match_count = count;
            self.rebuild_zones();
            self.dirty = true;
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            if !enabled {
                self.focused = false;
                self.focus_visible = false;
                self.hovered_button = None;
            }
            self.dirty = true;
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn style(&self) -> &SearchBoxStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut SearchBoxStyle {
        self.theme_managed = false;
        self.layout_dirty = true;
        self.dirty = true;
        &mut self.style
    }

    fn match_label(&self) -> Option<String> {
        if self.show_navigation && !self.query.is_empty() {
            Some(if self.match_count == 0 {
                "0/0".into()
            } else {
                format!("{}/{}", self.match_index.min(self.match_count), self.match_count)
            })
        } else {
            None
        }
    }

    fn rebuild_zones(&mut self) {
        self.buttons.clear();
        let s = &self.style;
        let cy = (self.bounds.min.y + self.bounds.max.y) * 0.5;
        let bs = s.button_size.min((self.bounds.height() - 4.0).max(0.0));
        let y0 = cy - bs * 0.5;
        let y1 = cy + bs * 0.5;

        let mut rx = self.bounds.max.x - 5.0;
        let mut push_btn = |btn: SearchButton| {
            let x0 = (rx - bs).max(self.bounds.min.x);
            self.buttons
                .push((btn, Rect::from_min_max(Vec2::new(x0, y0), Vec2::new(rx, y1))));
            rx = x0 - 2.0;
        };
        if self.show_close {
            push_btn(SearchButton::Close);
        }
        if self.show_navigation {
            push_btn(SearchButton::Next);
            push_btn(SearchButton::Prev);
        }
        if self.show_options {
            push_btn(SearchButton::Regex);
            push_btn(SearchButton::CaseSensitive);
        }
        if !self.query.is_empty() {
            push_btn(SearchButton::Clear);
        }
        if let Some(label) = self.match_label() {
            rx -= estimate_text_size(&label, 11.5).x + 8.0;
        }
        let lx = self.bounds.min.x + s.padding_x + 18.0;
        self.text_rect = Rect::from_min_max(
            Vec2::new(lx.min(rx), self.bounds.min.y),
            Vec2::new(rx.max(lx), self.bounds.max.y),
        );
    }

    fn handle_button(&mut self, btn: SearchButton, ctx: &mut EventContext<'_>) {
        let key_name = match btn {
            SearchButton::Clear => {
                if !self.query.is_empty() {
                    self.query.clear();
                    self.match_index = 0;
                    self.match_count = 0;
                    self.rebuild_zones();
                    ctx.emit_action(UiActionKind::Cleared);
                    ctx.emit_action_value(
                        UiActionKind::ValueChanged,
                        UiActionValue::Text(String::new()),
                    );
                }
                self.dirty = true;
                ctx.request_paint();
                return;
            }
            SearchButton::CaseSensitive => {
                self.case_sensitive = !self.case_sensitive;
                "case"
            }
            SearchButton::Regex => {
                self.regex = !self.regex;
                "regex"
            }
            SearchButton::Prev => "prev",
            SearchButton::Next => "next",
            SearchButton::Close => "close",
        };
        self.dirty = true;
        ctx.emit_action_value(
            UiActionKind::Activated,
            UiActionValue::Item {
                index: 0,
                id: self.id,
                key: Some(key_name.into()),
            },
        );
        ctx.request_paint();
    }
}

impl Widget for SearchBox {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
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
                let hit = self
                    .buttons
                    .iter()
                    .find(|(_, r)| rect_contains(*r, pointer.position))
                    .map(|(b, _)| *b);
                match pointer.kind {
                    PointerEventKind::Leave | PointerEventKind::Cancel => {
                        if self.hovered_button.take().is_some() {
                            self.dirty = true;
                            ctx.request_paint();
                        }
                    }
                    PointerEventKind::Enter | PointerEventKind::Move => {
                        if self.hovered_button != hit {
                            self.hovered_button = hit;
                            self.dirty = true;
                            ctx.request_paint();
                        }
                        ctx.set_cursor_icon(if hit.is_some() {
                            crate::CursorIcon::Pointer
                        } else if rect_contains(self.bounds, pointer.position) {
                            crate::CursorIcon::Text
                        } else {
                            crate::CursorIcon::Default
                        });
                    }
                    PointerEventKind::Down if pointer.button == PointerButton::Primary => {
                        ctx.request_focus();
                        if let Some(btn) = hit {
                            self.handle_button(btn, ctx);
                            ctx.stop_propagation();
                        }
                    }
                    _ => {}
                }
            }
            UiEventKind::Text(text) if ctx.is_focused() => {
                let filtered: String = text
                    .text
                    .chars()
                    .filter(|c| *c != '\r' && *c != '\n')
                    .collect();
                if !filtered.is_empty() {
                    self.query.push_str(&filtered);
                    self.rebuild_zones();
                    self.dirty = true;
                    ctx.emit_action_value(
                        UiActionKind::ValueChanged,
                        UiActionValue::Text(self.query.clone()),
                    );
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
            }
            UiEventKind::Key(key) if ctx.is_focused() => {
                if key.modifiers.control || key.modifiers.command || key.modifiers.alt {
                    return;
                }
                match key.key {
                    UiKey::Backspace => {
                        if self.query.pop().is_some() {
                            self.rebuild_zones();
                            self.dirty = true;
                            ctx.emit_action_value(
                                UiActionKind::ValueChanged,
                                UiActionValue::Text(self.query.clone()),
                            );
                            ctx.request_paint();
                        }
                        ctx.stop_propagation();
                    }
                    UiKey::Enter => {
                        ctx.emit_action_value(
                            UiActionKind::Submitted,
                            UiActionValue::Text(self.query.clone()),
                        );
                        ctx.stop_propagation();
                    }
                    UiKey::Escape => {
                        if !self.query.is_empty() {
                            self.handle_button(SearchButton::Clear, ctx);
                            ctx.stop_propagation();
                        } else if self.show_close {
                            self.handle_button(SearchButton::Close, ctx);
                            ctx.stop_propagation();
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn preferred_size(&self) -> Vec2 {
        let extras = (if self.show_options { 48.0 } else { 0.0 })
            + (if self.show_navigation { 88.0 } else { 0.0 })
            + (if self.show_close { 26.0 } else { 0.0 });
        Vec2::new(220.0 + extras, self.style.height)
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
            self.rebuild_zones();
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
        let border = if self.enabled && self.focused {
            s.focused_border_color
        } else {
            s.border_color
        };
        renderer.draw_rounded_rect_aa(
            self.bounds,
            radii,
            Some(s.background),
            Some(StrokeStyle::new(border, 1.0)),
        );

        let cy = (self.bounds.min.y + self.bounds.max.y) * 0.5;
        // 放大镜图标（纯矢量绘制，无外部图标依赖）
        let lens = Vec2::new(self.bounds.min.x + s.padding_x + 4.0, cy - 1.0);
        renderer.draw_circle(lens, 4.5, None, Some(StrokeStyle::new(s.muted_color, 1.4)));
        renderer.draw_polyline_aa(
            &[
                Vec2::new(lens.x + 3.2, lens.y + 3.2),
                Vec2::new(lens.x + 6.4, lens.y + 6.4),
            ],
            StrokeStyle::new(s.muted_color, 1.4),
        );

        // 查询文本 / 占位符
        let clip = super::text_helpers::snap_text_clip_x(
            self.text_rect,
            self.bounds,
            renderer.paint_device_scale(),
        );
        renderer.push_clip(clip);
        let display = if self.query.is_empty() {
            &self.placeholder
        } else {
            &self.query
        };
        let fg = if self.query.is_empty() {
            s.placeholder_color
        } else if self.enabled {
            s.text_color
        } else {
            multiply_alpha(s.muted_color, 0.6)
        };
        let mut layout = renderer.layout_text(display, s.font_size, Vec2::ZERO, None);
        let dx = self.text_rect.min.x - layout.bounds.min.x;
        layout.origin.x += dx;
        layout.bounds.min.x += dx;
        layout.bounds.max.x += dx;
        for g in &mut layout.glyphs {
            g.rect.min.x += dx;
            g.rect.max.x += dx;
        }
        super::text_helpers::center_text_layout_vertically(&mut layout, cy);
        let _ = renderer.draw_text_layout(&layout, fg);
        if self.enabled && self.focused {
            let caret_x = if self.query.is_empty() {
                self.text_rect.min.x
            } else {
                layout.bounds.max.x + 1.0
            };
            renderer.draw_polyline_aa(
                &[
                    Vec2::new(caret_x, cy - s.font_size * 0.55),
                    Vec2::new(caret_x, cy + s.font_size * 0.55),
                ],
                StrokeStyle::new(s.focused_border_color, 1.3),
            );
        }
        renderer.pop_clip();

        // 匹配计数
        if let Some(label) = self.match_label() {
            let mut mlayout = renderer.layout_text(&label, 11.5, Vec2::ZERO, None);
            let rx = self.text_rect.max.x + 4.0;
            let dx = rx - mlayout.bounds.min.x;
            mlayout.origin.x += dx;
            mlayout.bounds.min.x += dx;
            mlayout.bounds.max.x += dx;
            for g in &mut mlayout.glyphs {
                g.rect.min.x += dx;
                g.rect.max.x += dx;
            }
            super::text_helpers::center_text_layout_vertically(&mut mlayout, cy);
            let _ = renderer.draw_text_layout(&mlayout, s.muted_color);
        }

        // 右侧工具按钮
        for (btn, rect) in &self.buttons {
            let active = matches!(
                (*btn, self.case_sensitive, self.regex),
                (SearchButton::CaseSensitive, true, _) | (SearchButton::Regex, _, true)
            );
            let hovered = self.enabled && self.hovered_button == Some(*btn);
            let bg = if active {
                Some(s.toggle_active_bg)
            } else if hovered {
                Some(s.hover_bg)
            } else {
                None
            };
            if let Some(fill) = bg {
                renderer.draw_rounded_rect_aa(*rect, CornerRadii::same(4.0), Some(fill), None);
            }
            let text = match btn {
                SearchButton::Clear | SearchButton::Close => "×",
                SearchButton::CaseSensitive => "Aa",
                SearchButton::Regex => ".*",
                SearchButton::Prev => "↑",
                SearchButton::Next => "↓",
            };
            let color = if active {
                s.toggle_active_fg
            } else if hovered {
                s.text_color
            } else {
                s.muted_color
            };
            let mut bl = renderer.layout_text(text, 11.5, Vec2::ZERO, None);
            let cx = (rect.min.x + rect.max.x) * 0.5;
            let dx = cx - (bl.bounds.min.x + bl.bounds.max.x) * 0.5;
            bl.origin.x += dx;
            bl.bounds.min.x += dx;
            bl.bounds.max.x += dx;
            for g in &mut bl.glyphs {
                g.rect.min.x += dx;
                g.rect.max.x += dx;
            }
            super::text_helpers::center_text_layout_vertically(&mut bl, cy);
            let _ = renderer.draw_text_layout(&bl, color);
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
        if self.theme_managed {
            let next = SearchBoxStyle::from_theme(theme);
            if self.style != next {
                self.style = next;
                self.layout_dirty = true;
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

impl WidgetSurface for SearchBox {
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
            self.rebuild_zones();
            self.layout_dirty = false;
            self.dirty = true;
        }
    }
}

impl BoundedSemanticsWidget for SearchBox {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::TextInput,
            label: (!self.placeholder.is_empty()).then(|| self.placeholder.clone()),
            value: Some(self.query.clone()),
            ..WidgetSemantics::default()
        }
    }

    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(WidgetSemantics {
            role: SemanticsRole::TextInput,
            label: if self.placeholder.is_empty() {
                None
            } else {
                Some(budget.copy_text(&self.placeholder)?)
            },
            value: Some(budget.copy_text(&self.query)?),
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
    fn search_box_typing_and_escape_clear() {
        let s = SearchBox::new("搜索…").with_find_bar_controls();
        let id = s.id();
        let size = Vec2::new(360.0, 50.0);
        let mut rt = UiRuntime::new(UiScene::new(s));
        rt.update(size);
        rt.focus_widget(id);
        rt.update(size);

        let mut c = UiInputCollector::default();
        c.insert_text("hello");
        let f = rt.update_with_input(size, &c.next_frame_with_delta(None, 0.016));
        assert!(f.actions.iter().any(|a| a.source == id
            && a.kind == UiActionKind::ValueChanged
            && a.value == UiActionValue::Text("hello".into())));

        let mut esc = UiInputCollector::default();
        esc.key_input(UiInputKey::Escape, true, false);
        esc.key_input(UiInputKey::Escape, false, false);
        let f2 = rt.update_with_input(size, &esc.next_frame_with_delta(None, 0.016));
        assert!(f2
            .actions
            .iter()
            .any(|a| a.source == id && a.kind == UiActionKind::Cleared));
    }
}
