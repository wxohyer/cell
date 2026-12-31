//! 命令面板控件（`CommandPalette`）：模糊匹配检索、分类分组、快捷键徽标与键盘上下循环选择。
//!
//! 既可作为模态浮层（`⌘K` / `⌘P`）打开，也可启用 `inline` 模式直接嵌入页面展示。

use eui::{
    BoundedSemanticsWidget, EventContext, FocusPolicy, LayoutSupport, MeasureInput, OverlayWidget,
    PointerButton, PointerEventKind, Renderer, SemanticsBudget, SemanticsRole,
    SemanticsSnapshotError, StrokeStyle, Theme, UiActionKind, UiActionValue, UiEvent, UiEventKind,
    UiEventPhase, UiFocusEventKind, UiKey, Widget, WidgetId, WidgetInvalidation,
    WidgetPolicy, WidgetSemantics, WidgetSurface,
    widgets::{
        UiOpenSource,
        overlay::{OverlayDescriptor, OverlayDismissReason, OverlayKind},
        widget::{WidgetUpdate, estimate_text_size},
    },
};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

fn mul_alpha(c: Color32, f: f32) -> Color32 {
    let [r, g, b, a] = c.to_rgba();
    Color32::from_rgba_unmultiplied(r, g, b, (f32::from(a) * f.clamp(0.0, 1.0)).round() as u8)
}

fn contains(r: Rect, p: Vec2) -> bool {
    p.x >= r.min.x && p.x <= r.max.x && p.y >= r.min.y && p.y <= r.max.y
}

fn center_vertically(layout: &mut eui::font::TextLayout, cy: f32) {
    let ink = layout.glyphs.iter().fold(None::<(f32, f32)>, |acc, g| {
        Some(match acc {
            Some((t, b)) => (t.min(g.rect.min.y), b.max(g.rect.max.y)),
            None => (g.rect.min.y, g.rect.max.y),
        })
    });
    let tc = ink.map_or((layout.bounds.min.y + layout.bounds.max.y) * 0.5, |(t, b)| {
        (t + b) * 0.5
    });
    let dy = cy - tc;
    layout.origin.y += dy;
    layout.bounds.min.y += dy;
    layout.bounds.max.y += dy;
    for g in &mut layout.glyphs {
        g.rect.min.y += dy;
        g.rect.max.y += dy;
    }
}

fn shift_x(layout: &mut eui::font::TextLayout, dx: f32) {
    layout.origin.x += dx;
    layout.bounds.min.x += dx;
    layout.bounds.max.x += dx;
    for g in &mut layout.glyphs {
        g.rect.min.x += dx;
        g.rect.max.x += dx;
    }
}

/// 命令面板条目。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandPaletteItem {
    pub id: Uuid,
    pub key: String,
    pub title: String,
    pub category: Option<String>,
    pub shortcut: Option<String>,
    pub enabled: bool,
}

impl CommandPaletteItem {
    pub fn new(key: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            key: key.into(),
            title: title.into(),
            category: None,
            shortcut: None,
            enabled: true,
        }
    }

    pub fn with_category(mut self, category: impl Into<String>) -> Self {
        self.category = Some(category.into());
        self
    }

    pub fn with_shortcut(mut self, shortcut: impl Into<String>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// `CommandPalette` 主题化视觉样式。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CommandPaletteStyle {
    pub backdrop: Color32,
    pub background: Color32,
    pub input_bg: Color32,
    pub border: Color32,
    pub row_selected_bg: Color32,
    pub row_hover_bg: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub disabled_text: Color32,
    pub badge_bg: Color32,
    pub panel_width: f32,
    pub panel_max_height: f32,
    pub input_height: f32,
    pub row_height: f32,
    pub corner_radius: f32,
    pub font_size: f32,
}

impl CommandPaletteStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let p = theme.palette;
        let m = theme.metrics;
        Self {
            backdrop: Color32::from_rgba_unmultiplied(0, 0, 0, 120),
            background: p.elevated,
            input_bg: p.field,
            border: p.border,
            row_selected_bg: mul_alpha(p.accent, 0.20),
            row_hover_bg: mul_alpha(p.accent, 0.10),
            text: p.text,
            muted: p.muted,
            accent: theme.accent_ink(),
            disabled_text: mul_alpha(p.muted, 0.55),
            badge_bg: mul_alpha(p.surface, 0.9),
            panel_width: 540.0,
            panel_max_height: 360.0,
            input_height: 44.0,
            row_height: 34.0,
            corner_radius: m.overlay_corner_radius,
            font_size: 13.5,
        }
    }
}

impl Default for CommandPaletteStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// 大小写不敏感子序列模糊匹配与打分。
pub fn fuzzy_match_score(query: &str, candidate: &str) -> Option<i32> {
    let q: Vec<char> = query.trim().to_lowercase().chars().collect();
    if q.is_empty() {
        return Some(0);
    }
    let c: Vec<char> = candidate.to_lowercase().chars().collect();
    let mut qi = 0;
    let mut score = 0i32;
    let mut prev_match: Option<usize> = None;
    for (ci, &ch) in c.iter().enumerate() {
        if qi < q.len() && ch == q[qi] {
            score += 10;
            if prev_match == Some(ci.saturating_sub(1)) {
                score += 12;
            }
            if ci == 0 || matches!(c[ci - 1], ' ' | '_' | '-' | '/' | '·') {
                score += 8;
            }
            prev_match = Some(ci);
            qi += 1;
        }
    }
    (qi == q.len()).then_some(score - (c.len() as i32) / 4)
}

/// 通用命令面板控件（`CommandPalette`）。
pub struct CommandPalette {
    id: WidgetId,
    items: Vec<CommandPaletteItem>,
    filtered_indices: Vec<usize>,
    query: String,
    placeholder: String,
    open: bool,
    inline: bool,
    selected_pos: usize,
    hovered_pos: Option<usize>,
    scroll_offset: usize,
    focused: bool,
    style: CommandPaletteStyle,
    theme_managed: bool,
    bounds: Rect,
    panel_rect: Rect,
    row_rects: Vec<(usize, Rect)>,
    dirty: bool,
    layout_dirty: bool,
}

impl CommandPalette {
    pub fn new(items: Vec<CommandPaletteItem>) -> Self {
        let mut cp = Self {
            id: Uuid::new_v4(),
            items,
            filtered_indices: Vec::new(),
            query: String::new(),
            placeholder: "输入命令关键词… (↑↓ 选择 · Enter 执行 · Esc 关闭)".into(),
            open: false,
            inline: false,
            selected_pos: 0,
            hovered_pos: None,
            scroll_offset: 0,
            focused: false,
            style: CommandPaletteStyle::default(),
            theme_managed: true,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            panel_rect: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            row_rects: Vec::new(),
            dirty: true,
            layout_dirty: true,
        };
        cp.refilter();
        cp
    }

    pub fn with_inline(mut self, inline: bool) -> Self {
        self.inline = inline;
        if inline {
            self.open = true;
        }
        self.layout_dirty = true;
        self.dirty = true;
        self
    }

    pub fn is_open(&self) -> bool {
        self.inline || self.open
    }

    pub fn set_open(&mut self, open: bool) {
        if self.open != open {
            self.open = open;
            if open {
                self.query.clear();
                self.selected_pos = 0;
                self.scroll_offset = 0;
                self.refilter();
                self.rebuild_layout();
            }
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn set_query(&mut self, query: impl Into<String>) {
        let next = query.into();
        if self.query != next {
            self.query = next;
            self.selected_pos = 0;
            self.scroll_offset = 0;
            self.refilter();
            self.rebuild_layout();
            self.dirty = true;
        }
    }

    pub fn matched_count(&self) -> usize {
        self.filtered_indices.len()
    }

    pub fn style(&self) -> &CommandPaletteStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut CommandPaletteStyle {
        self.theme_managed = false;
        self.layout_dirty = true;
        self.dirty = true;
        &mut self.style
    }

    fn refilter(&mut self) {
        let mut scored: Vec<(i32, usize)> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                let haystack = match &item.category {
                    Some(cat) => format!("{cat} {}", item.title),
                    None => item.title.clone(),
                };
                let s = fuzzy_match_score(&self.query, &haystack)?;
                Some((s, i))
            })
            .collect();
        if !self.query.trim().is_empty() {
            scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        }
        self.filtered_indices = scored.into_iter().map(|(_, i)| i).collect();
        if self.selected_pos >= self.filtered_indices.len() {
            self.selected_pos = self.filtered_indices.len().saturating_sub(1);
        }
    }

    fn max_visible_rows(&self) -> usize {
        let list_h = (self.panel_rect.height() - self.style.input_height - 12.0).max(0.0);
        (list_h / self.style.row_height).floor().max(1.0) as usize
    }

    fn ensure_selection_visible(&mut self) {
        let cap = self.max_visible_rows();
        if self.selected_pos < self.scroll_offset {
            self.scroll_offset = self.selected_pos;
        } else if self.selected_pos >= self.scroll_offset + cap {
            self.scroll_offset = self.selected_pos + 1 - cap;
        }
    }

    fn rebuild_layout(&mut self) {
        self.row_rects.clear();
        let s = &self.style;
        let panel_w = s.panel_width.min(self.bounds.width().max(0.0));
        let desired_h =
            s.input_height + 12.0 + (self.filtered_indices.len().max(1) as f32) * s.row_height;
        let panel_h = desired_h.min(s.panel_max_height).min(self.bounds.height().max(0.0));
        let x = self.bounds.min.x + ((self.bounds.width() - panel_w) * 0.5).max(0.0);
        let y = if self.inline {
            self.bounds.min.y
        } else {
            self.bounds.min.y + ((self.bounds.height() - panel_h) * 0.22).max(0.0)
        };
        self.panel_rect = Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + panel_w, y + panel_h));

        let cap = self.max_visible_rows();
        let mut ry = self.panel_rect.min.y + s.input_height + 6.0;
        for pos in self.scroll_offset..self.filtered_indices.len().min(self.scroll_offset + cap) {
            let rect = Rect::from_min_max(
                Vec2::new(self.panel_rect.min.x + 6.0, ry),
                Vec2::new(self.panel_rect.max.x - 6.0, ry + s.row_height),
            );
            self.row_rects.push((pos, rect));
            ry += s.row_height;
        }
    }

    fn activate_pos(&mut self, pos: usize, ctx: &mut EventContext<'_>) {
        let Some(&index) = self.filtered_indices.get(pos) else {
            return;
        };
        let item = &self.items[index];
        if !item.enabled {
            return;
        }
        let id = item.id;
        let key = (!item.key.is_empty()).then(|| item.key.clone());
        if !self.inline {
            self.open = false;
            ctx.emit_action_value(
                UiActionKind::Closed,
                UiActionValue::OpenSource(UiOpenSource::Content),
            );
        }
        ctx.emit_action_value(UiActionKind::Activated, UiActionValue::Item { index, id, key });
        self.dirty = true;
        ctx.request_layout();
        ctx.request_paint();
    }
}

impl Widget for CommandPalette {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target || !self.is_open() {
            return;
        }
        match &event.kind {
            UiEventKind::Focus(focus) => {
                self.focused = focus.kind == UiFocusEventKind::In;
                self.dirty = true;
                ctx.request_paint();
            }
            UiEventKind::Pointer(pointer) => {
                let hit = self
                    .row_rects
                    .iter()
                    .find(|(_, r)| contains(*r, pointer.position))
                    .map(|(pos, _)| *pos);
                match pointer.kind {
                    PointerEventKind::Move | PointerEventKind::Enter => {
                        if self.hovered_pos != hit {
                            self.hovered_pos = hit;
                            if let Some(pos) = hit {
                                self.selected_pos = pos;
                            }
                            self.dirty = true;
                            ctx.request_paint();
                        }
                    }
                    PointerEventKind::Down if pointer.button == PointerButton::Primary => {
                        ctx.request_focus();
                        if let Some(pos) = hit {
                            self.activate_pos(pos, ctx);
                            ctx.stop_propagation();
                        } else if !self.inline && !contains(self.panel_rect, pointer.position) {
                            self.open = false;
                            ctx.emit_action_value(
                                UiActionKind::Closed,
                                UiActionValue::OpenSource(UiOpenSource::Outside),
                            );
                            ctx.request_layout();
                            ctx.request_paint();
                            ctx.stop_propagation();
                        }
                    }
                    _ => {}
                }
            }
            UiEventKind::Wheel(wheel) => {
                let max_off = self
                    .filtered_indices
                    .len()
                    .saturating_sub(self.max_visible_rows());
                if wheel.delta.y < 0.0 && self.scroll_offset < max_off {
                    self.scroll_offset = (self.scroll_offset + 1).min(max_off);
                    self.rebuild_layout();
                    self.dirty = true;
                    ctx.request_paint();
                    ctx.stop_propagation();
                } else if wheel.delta.y > 0.0 && self.scroll_offset > 0 {
                    self.scroll_offset = self.scroll_offset.saturating_sub(1);
                    self.rebuild_layout();
                    self.dirty = true;
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
            }
            UiEventKind::Text(text) => {
                let filtered: String = text
                    .text
                    .chars()
                    .filter(|c| *c != '\r' && *c != '\n')
                    .collect();
                if !filtered.is_empty() {
                    self.query.push_str(&filtered);
                    self.selected_pos = 0;
                    self.scroll_offset = 0;
                    self.refilter();
                    self.rebuild_layout();
                    self.dirty = true;
                    ctx.emit_action_value(
                        UiActionKind::ValueChanged,
                        UiActionValue::Text(self.query.clone()),
                    );
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
            }
            UiEventKind::Key(key) => {
                if key.modifiers.control || key.modifiers.command || key.modifiers.alt {
                    return;
                }
                let len = self.filtered_indices.len();
                match key.key {
                    UiKey::Escape if !self.inline => {
                        self.open = false;
                        self.dirty = true;
                        ctx.emit_action_value(
                            UiActionKind::Closed,
                            UiActionValue::OpenSource(UiOpenSource::Escape),
                        );
                        ctx.request_layout();
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    UiKey::Backspace => {
                        if self.query.pop().is_some() {
                            self.selected_pos = 0;
                            self.scroll_offset = 0;
                            self.refilter();
                            self.rebuild_layout();
                            self.dirty = true;
                            ctx.emit_action_value(
                                UiActionKind::ValueChanged,
                                UiActionValue::Text(self.query.clone()),
                            );
                            ctx.request_paint();
                        }
                        ctx.stop_propagation();
                    }
                    UiKey::ArrowDown if len > 0 => {
                        self.selected_pos = (self.selected_pos + 1) % len;
                        self.ensure_selection_visible();
                        self.rebuild_layout();
                        self.dirty = true;
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    UiKey::ArrowUp if len > 0 => {
                        self.selected_pos = (self.selected_pos + len - 1) % len;
                        self.ensure_selection_visible();
                        self.rebuild_layout();
                        self.dirty = true;
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    UiKey::Home if len > 0 => {
                        self.selected_pos = 0;
                        self.ensure_selection_visible();
                        self.rebuild_layout();
                        self.dirty = true;
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    UiKey::End if len > 0 => {
                        self.selected_pos = len - 1;
                        self.ensure_selection_visible();
                        self.rebuild_layout();
                        self.dirty = true;
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    UiKey::Enter if len > 0 => {
                        self.activate_pos(self.selected_pos, ctx);
                        ctx.stop_propagation();
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn preferred_size(&self) -> Vec2 {
        let h = (self.style.input_height
            + 12.0
            + (self.filtered_indices.len().max(1) as f32) * self.style.row_height)
            .min(self.style.panel_max_height);
        Vec2::new(self.style.panel_width, h)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let pref = self.preferred_size();
        let w = if self.inline {
            pref.x.min(if max_size.x.is_finite() {
                max_size.x.max(0.0)
            } else {
                pref.x
            })
        } else if max_size.x.is_finite() {
            max_size.x.max(0.0)
        } else {
            pref.x
        };
        let h = if self.inline {
            pref.y.min(if max_size.y.is_finite() {
                max_size.y.max(0.0)
            } else {
                pref.y
            })
        } else if max_size.y.is_finite() {
            max_size.y.max(0.0)
        } else {
            pref.y
        };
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
        if !self.is_open() || self.panel_rect.width() <= 0.0 || self.panel_rect.height() <= 0.0 {
            return;
        }
        let s = &self.style;
        if !self.inline {
            renderer.draw_rect(self.bounds, Some(s.backdrop), None);
        }
        let radii = CornerRadii::same(s.corner_radius);
        renderer.draw_rounded_rect_aa(
            self.panel_rect,
            radii,
            Some(s.background),
            Some(StrokeStyle::new(s.border, 1.0)),
        );

        // 搜索输入区
        let input_rect = Rect::from_min_max(
            self.panel_rect.min,
            Vec2::new(self.panel_rect.max.x, self.panel_rect.min.y + s.input_height),
        );
        renderer.draw_rounded_rect_aa(
            input_rect,
            CornerRadii {
                top_left: s.corner_radius,
                top_right: s.corner_radius,
                bottom_left: 0.0,
                bottom_right: 0.0,
            },
            Some(s.input_bg),
            None,
        );
        renderer.draw_polyline_aa(
            &[
                Vec2::new(input_rect.min.x, input_rect.max.y),
                Vec2::new(input_rect.max.x, input_rect.max.y),
            ],
            StrokeStyle::new(s.border, 1.0),
        );
        let icy = (input_rect.min.y + input_rect.max.y) * 0.5;
        let query_str = if self.query.is_empty() {
            &self.placeholder
        } else {
            &self.query
        };
        let qcolor = if self.query.is_empty() { s.muted } else { s.text };
        let mut ql = renderer.layout_text(query_str, s.font_size, Vec2::ZERO, None);
        let qdx = input_rect.min.x + 16.0 - ql.bounds.min.x;
        shift_x(&mut ql, qdx);
        center_vertically(&mut ql, icy);
        let _ = renderer.draw_text_layout(&ql, qcolor);

        // 结果行
        if self.filtered_indices.is_empty() {
            let mut empty = renderer.layout_text("没有匹配的命令", 12.5, Vec2::ZERO, None);
            let cx = (self.panel_rect.min.x + self.panel_rect.max.x) * 0.5;
            let edx = cx - (empty.bounds.min.x + empty.bounds.max.x) * 0.5;
            shift_x(&mut empty, edx);
            center_vertically(&mut empty, input_rect.max.y + s.row_height * 0.6);
            let _ = renderer.draw_text_layout(&empty, s.muted);
            return;
        }
        let row_radii = CornerRadii::same(6.0);
        for &(pos, rect) in &self.row_rects {
            let item = &self.items[self.filtered_indices[pos]];
            let selected = pos == self.selected_pos;
            let hovered = self.hovered_pos == Some(pos);
            if selected {
                renderer.draw_rounded_rect_aa(rect, row_radii, Some(s.row_selected_bg), None);
            } else if hovered {
                renderer.draw_rounded_rect_aa(rect, row_radii, Some(s.row_hover_bg), None);
            }
            let rcy = (rect.min.y + rect.max.y) * 0.5;
            let mut lx = rect.min.x + 10.0;
            if let Some(cat) = &item.category {
                let mut cl = renderer.layout_text(&format!("{cat} /"), 12.0, Vec2::ZERO, None);
                let cdx = lx - cl.bounds.min.x;
                shift_x(&mut cl, cdx);
                center_vertically(&mut cl, rcy);
                lx = cl.bounds.max.x + 6.0;
                let _ = renderer.draw_text_layout(&cl, s.muted);
            }
            let title_color = if !item.enabled {
                s.disabled_text
            } else if selected {
                s.accent
            } else {
                s.text
            };
            let mut tl = renderer.layout_text(&item.title, 13.0, Vec2::ZERO, None);
            let tdx = lx - tl.bounds.min.x;
            shift_x(&mut tl, tdx);
            center_vertically(&mut tl, rcy);
            let _ = renderer.draw_text_layout(&tl, title_color);

            if let Some(sc) = &item.shortcut {
                let sw = estimate_text_size(sc, 11.0).x + 10.0;
                let badge = Rect::from_min_max(
                    Vec2::new(rect.max.x - 10.0 - sw, rcy - 10.0),
                    Vec2::new(rect.max.x - 10.0, rcy + 10.0),
                );
                renderer.draw_rounded_rect_aa(
                    badge,
                    CornerRadii::same(4.0),
                    Some(s.badge_bg),
                    Some(StrokeStyle::new(s.border, 1.0)),
                );
                let mut sl = renderer.layout_text(sc, 11.0, Vec2::ZERO, None);
                let bcx = (badge.min.x + badge.max.x) * 0.5;
                let sdx = bcx - (sl.bounds.min.x + sl.bounds.max.x) * 0.5;
                shift_x(&mut sl, sdx);
                center_vertically(&mut sl, rcy);
                let _ = renderer.draw_text_layout(&sl, s.muted);
            }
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
            let next = CommandPaletteStyle::from_theme(theme);
            if self.style != next {
                self.style = next;
                self.layout_dirty = true;
                self.dirty = true;
            }
        }
    }

    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
            focus_policy: if self.is_open() {
                FocusPolicy::Strong
            } else {
                FocusPolicy::None
            },
            enabled: self.is_open(),
            layout_support: LayoutSupport::Slot,
            ..WidgetPolicy::DEFAULT
        }
    }

    fn as_overlay(&self) -> Option<&dyn OverlayWidget> {
        (!self.inline).then_some(self as &dyn OverlayWidget)
    }

    fn as_overlay_mut(&mut self) -> Option<&mut dyn OverlayWidget> {
        (!self.inline).then_some(self as &mut dyn OverlayWidget)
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

impl OverlayWidget for CommandPalette {
    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        (!self.inline && self.open).then(|| {
            let mut d = OverlayDescriptor::popup(OverlayKind::Modal, self.panel_rect);
            d.focus_scope = true;
            d
        })
    }

    fn dismiss_overlay(&mut self, _reason: OverlayDismissReason) -> Option<WidgetUpdate> {
        if !self.open {
            return None;
        }
        self.open = false;
        self.dirty = true;
        Some(WidgetUpdate::default())
    }
}

impl WidgetSurface for CommandPalette {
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
}

impl BoundedSemanticsWidget for CommandPalette {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: if self.inline {
                SemanticsRole::Group
            } else {
                SemanticsRole::Dialog
            },
            value: Some(self.query.clone()),
            ..WidgetSemantics::default()
        }
    }

    fn bounded_semantics(
        &self,
        budget: &mut SemanticsBudget,
    ) -> Result<WidgetSemantics, SemanticsSnapshotError> {
        Ok(WidgetSemantics {
            role: if self.inline {
                SemanticsRole::Group
            } else {
                SemanticsRole::Dialog
            },
            value: Some(budget.copy_text(&self.query)?),
            ..WidgetSemantics::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{UiRuntime, UiScene};
    use input::{UiInputCollector, UiInputKey};

    #[test]
    fn fuzzy_filter_and_enter_activation() {
        assert!(fuzzy_match_score("save", "保存文件 Save File").is_some());
        assert!(fuzzy_match_score("xyz", "保存文件").is_none());

        let cp = CommandPalette::new(vec![
            CommandPaletteItem::new("open", "Open File").with_category("文件"),
            CommandPaletteItem::new("save", "Save Snapshot").with_category("文件"),
        ])
        .with_inline(true);
        let id = cp.id();
        let size = Vec2::new(560.0, 220.0);
        let mut rt = UiRuntime::new(UiScene::new(cp));
        rt.update(size);
        rt.focus_widget(id);
        rt.update(size);

        let mut c = UiInputCollector::default();
        c.insert_text("snap");
        c.key_input(UiInputKey::Enter, true, false);
        c.key_input(UiInputKey::Enter, false, false);
        let f = rt.update_with_input(size, &c.next_frame_with_delta(None, 0.016));
        assert!(f.actions.iter().any(|a| a.source == id
            && a.kind == UiActionKind::Activated
            && matches!(&a.value, UiActionValue::Item { key: Some(k), .. } if k == "save")));
    }
}
