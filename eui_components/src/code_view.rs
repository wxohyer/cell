//! 只读代码与差异对比视图控件（`CodeView`）：支持行号、语法着色、统一 Diff 高亮与滚轮滚动。

use eui::{
    BoundedSemanticsWidget, EventContext, FocusPolicy, LayoutSupport, MeasureInput, Renderer,
    SemanticsBudget, SemanticsRole, SemanticsSnapshotError, StrokeStyle, Theme, UiEvent,
    UiEventKind, UiEventPhase, Widget, WidgetId, WidgetInvalidation, WidgetPolicy, WidgetSemantics,
    WidgetSurface,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

fn mul_alpha(c: Color32, f: f32) -> Color32 {
    let [r, g, b, a] = c.to_rgba();
    Color32::from_rgba_unmultiplied(r, g, b, (f32::from(a) * f.clamp(0.0, 1.0)).round() as u8)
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

/// 代码语法着色语言。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CodeLanguage {
    #[default]
    Rust,
    Xml,
    Diff,
    Plain,
}

/// `CodeView` 主题化视觉样式。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CodeViewStyle {
    pub background: Color32,
    pub gutter_bg: Color32,
    pub border: Color32,
    pub text: Color32,
    pub comment: Color32,
    pub keyword: Color32,
    pub string_lit: Color32,
    pub number: Color32,
    pub gutter_text: Color32,
    pub active_line_bg: Color32,
    pub diff_add_bg: Color32,
    pub diff_add_fg: Color32,
    pub diff_del_bg: Color32,
    pub diff_del_fg: Color32,
    pub diff_hunk_bg: Color32,
    pub diff_hunk_fg: Color32,
    pub font_size: f32,
    pub line_height: f32,
    pub gutter_width: f32,
    pub corner_radius: f32,
}

impl CodeViewStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let p = theme.palette;
        let is_dark = p.canvas.r() < 128;
        if is_dark {
            Self {
                background: p.field,
                gutter_bg: mul_alpha(p.shell, 0.7),
                border: p.border,
                text: Color32::from_rgb(0xE6, 0xED, 0xF3),
                comment: Color32::from_rgb(0x8B, 0x94, 0x9E),
                keyword: Color32::from_rgb(0xFF, 0x7B, 0x72),
                string_lit: Color32::from_rgb(0xA5, 0xD6, 0xFF),
                number: Color32::from_rgb(0xF2, 0xCC, 0x60),
                gutter_text: Color32::from_rgb(0x5A, 0x65, 0x77),
                active_line_bg: mul_alpha(p.accent, 0.14),
                diff_add_bg: Color32::from_rgba_unmultiplied(46, 160, 67, 46),
                diff_add_fg: Color32::from_rgb(0x56, 0xD3, 0x64),
                diff_del_bg: Color32::from_rgba_unmultiplied(248, 81, 73, 46),
                diff_del_fg: Color32::from_rgb(0xFF, 0x7B, 0x72),
                diff_hunk_bg: mul_alpha(p.accent, 0.16),
                diff_hunk_fg: Color32::from_rgb(0x79, 0xC0, 0xFF),
                font_size: 12.5,
                line_height: 20.0,
                gutter_width: 44.0,
                corner_radius: theme.metrics.corner_radius,
            }
        } else {
            Self {
                background: p.field,
                gutter_bg: p.surface,
                border: p.border,
                text: Color32::from_rgb(0x1F, 0x23, 0x28),
                comment: Color32::from_rgb(0x6E, 0x77, 0x81),
                keyword: Color32::from_rgb(0xCF, 0x22, 0x2E),
                string_lit: Color32::from_rgb(0x0A, 0x30, 0x69),
                number: Color32::from_rgb(0x95, 0x38, 0x00),
                gutter_text: Color32::from_rgb(0x8C, 0x95, 0x9F),
                active_line_bg: mul_alpha(p.accent, 0.10),
                diff_add_bg: Color32::from_rgba_unmultiplied(46, 160, 67, 36),
                diff_add_fg: Color32::from_rgb(0x11, 0x63, 0x29),
                diff_del_bg: Color32::from_rgba_unmultiplied(248, 81, 73, 34),
                diff_del_fg: Color32::from_rgb(0xA4, 0x0E, 0x26),
                diff_hunk_bg: mul_alpha(p.accent, 0.12),
                diff_hunk_fg: Color32::from_rgb(0x05, 0x50, 0xAE),
                font_size: 12.5,
                line_height: 20.0,
                gutter_width: 44.0,
                corner_radius: theme.metrics.corner_radius,
            }
        }
    }
}

impl Default for CodeViewStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

fn is_rust_keyword(w: &str) -> bool {
    matches!(
        w,
        "let" | "mut"
            | "fn"
            | "pub"
            | "if"
            | "else"
            | "match"
            | "for"
            | "in"
            | "while"
            | "return"
            | "use"
            | "struct"
            | "enum"
            | "impl"
            | "true"
            | "false"
            | "Some"
            | "None"
            | "Ok"
            | "Err"
    )
}

fn tokenize_line(line: &str, lang: CodeLanguage, s: &CodeViewStyle) -> Vec<(String, Color32)> {
    match lang {
        CodeLanguage::Plain => vec![(line.to_owned(), s.text)],
        CodeLanguage::Diff => {
            let color = if line.starts_with("@@") {
                s.diff_hunk_fg
            } else if line.starts_with('+') && !line.starts_with("+++") {
                s.diff_add_fg
            } else if line.starts_with('-') && !line.starts_with("---") {
                s.diff_del_fg
            } else {
                s.text
            };
            vec![(line.to_owned(), color)]
        }
        CodeLanguage::Xml => {
            let trimmed = line.trim_start();
            if trimmed.starts_with("<!--") {
                return vec![(line.to_owned(), s.comment)];
            }
            let mut out = Vec::new();
            let mut in_str = false;
            let mut buf = String::new();
            let mut cur = s.text;
            for ch in line.chars() {
                if ch == '"' {
                    if !in_str {
                        if !buf.is_empty() {
                            out.push((std::mem::take(&mut buf), cur));
                        }
                        in_str = true;
                        cur = s.string_lit;
                        buf.push(ch);
                    } else {
                        buf.push(ch);
                        out.push((std::mem::take(&mut buf), cur));
                        in_str = false;
                        cur = s.text;
                    }
                } else if !in_str && (ch == '<' || ch == '>' || ch == '/') {
                    if !buf.is_empty() {
                        out.push((std::mem::take(&mut buf), cur));
                    }
                    out.push((ch.to_string(), s.keyword));
                    cur = s.text;
                } else {
                    buf.push(ch);
                }
            }
            if !buf.is_empty() {
                out.push((buf, cur));
            }
            out
        }
        CodeLanguage::Rust => {
            let trimmed = line.trim_start();
            if trimmed.starts_with("//") {
                return vec![(line.to_owned(), s.comment)];
            }
            let mut out = Vec::new();
            let chars: Vec<char> = line.chars().collect();
            let mut i = 0;
            while i < chars.len() {
                let ch = chars[i];
                if ch == '"' {
                    let start = i;
                    i += 1;
                    while i < chars.len() && chars[i] != '"' {
                        if chars[i] == '\\' {
                            i += 1;
                        }
                        i += 1;
                    }
                    if i < chars.len() {
                        i += 1;
                    }
                    out.push((chars[start..i].iter().collect(), s.string_lit));
                } else if ch.is_ascii_digit() {
                    let start = i;
                    while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '.') {
                        i += 1;
                    }
                    out.push((chars[start..i].iter().collect(), s.number));
                } else if ch.is_ascii_alphabetic() || ch == '_' {
                    let start = i;
                    while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                        i += 1;
                    }
                    let word: String = chars[start..i].iter().collect();
                    let color = if is_rust_keyword(&word) {
                        s.keyword
                    } else {
                        s.text
                    };
                    out.push((word, color));
                } else {
                    out.push((ch.to_string(), s.text));
                    i += 1;
                }
            }
            out
        }
    }
}

/// 只读语法高亮代码 / 统一 Diff 查看器控件。
pub struct CodeView {
    id: WidgetId,
    lines: Vec<String>,
    language: CodeLanguage,
    active_line: Option<usize>,
    show_line_numbers: bool,
    scroll_y: f32,
    style: CodeViewStyle,
    theme_managed: bool,
    bounds: Rect,
    dirty: bool,
    layout_dirty: bool,
}

impl CodeView {
    pub fn new(source: &str, language: CodeLanguage) -> Self {
        Self {
            id: Uuid::new_v4(),
            lines: source.lines().map(str::to_owned).collect(),
            language,
            active_line: None,
            show_line_numbers: true,
            scroll_y: 0.0,
            style: CodeViewStyle::default(),
            theme_managed: true,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn set_content(&mut self, source: &str, language: CodeLanguage) {
        self.lines = source.lines().map(str::to_owned).collect();
        self.language = language;
        self.scroll_y = 0.0;
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn set_active_line(&mut self, line: Option<usize>) {
        if self.active_line != line {
            self.active_line = line;
            self.dirty = true;
        }
    }

    pub fn language(&self) -> CodeLanguage {
        self.language
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    pub fn style(&self) -> &CodeViewStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut CodeViewStyle {
        self.theme_managed = false;
        self.layout_dirty = true;
        self.dirty = true;
        &mut self.style
    }

    fn max_scroll_y(&self) -> f32 {
        let content_h = self.lines.len() as f32 * self.style.line_height + 16.0;
        (content_h - self.bounds.height()).max(0.0)
    }
}

impl Widget for CodeView {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if let UiEventKind::Wheel(wheel) = &event.kind {
            let max_s = self.max_scroll_y();
            let next = (self.scroll_y - wheel.delta.y * 24.0).clamp(0.0, max_s);
            if (next - self.scroll_y).abs() > 0.1 {
                self.scroll_y = next;
                self.dirty = true;
                ctx.request_paint();
                ctx.stop_propagation();
            }
        }
    }

    fn preferred_size(&self) -> Vec2 {
        let h = (self.lines.len().max(1) as f32 * self.style.line_height + 16.0).min(360.0);
        Vec2::new(560.0, h)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let pref = self.preferred_size();
        let w = if max_size.x.is_finite() {
            max_size.x.max(0.0)
        } else {
            pref.x
        };
        let h = pref.y.min(if max_size.y.is_finite() {
            max_size.y.max(0.0)
        } else {
            pref.y
        });
        let next = Rect::from_min_max(origin, origin + Vec2::new(w, h));
        if self.bounds != next || self.layout_dirty {
            self.bounds = next;
            self.scroll_y = self.scroll_y.clamp(0.0, self.max_scroll_y());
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
        renderer.draw_rounded_rect_aa(
            self.bounds,
            radii,
            Some(s.background),
            Some(StrokeStyle::new(s.border, 1.0)),
        );
        renderer.push_clip(self.bounds);

        let gutter_w = if self.show_line_numbers {
            s.gutter_width.min(self.bounds.width() * 0.25)
        } else {
            0.0
        };
        if gutter_w > 0.0 {
            renderer.draw_rect(
                Rect::from_min_max(
                    self.bounds.min,
                    Vec2::new(self.bounds.min.x + gutter_w, self.bounds.max.y),
                ),
                Some(s.gutter_bg),
                None,
            );
            renderer.draw_polyline_aa(
                &[
                    Vec2::new(self.bounds.min.x + gutter_w, self.bounds.min.y),
                    Vec2::new(self.bounds.min.x + gutter_w, self.bounds.max.y),
                ],
                StrokeStyle::new(mul_alpha(s.border, 0.7), 1.0),
            );
        }

        let start_y = self.bounds.min.y + 8.0 - self.scroll_y;
        let first = ((self.scroll_y - 8.0).max(0.0) / s.line_height).floor() as usize;
        let last = (((self.scroll_y + self.bounds.height()) / s.line_height).ceil() as usize + 1)
            .min(self.lines.len());

        for idx in first..last {
            let line = &self.lines[idx];
            let y0 = start_y + idx as f32 * s.line_height;
            let row_rect = Rect::from_min_max(
                Vec2::new(self.bounds.min.x + gutter_w, y0),
                Vec2::new(self.bounds.max.x, y0 + s.line_height),
            );
            let bg = if self.language == CodeLanguage::Diff {
                if line.starts_with("@@") {
                    Some(s.diff_hunk_bg)
                } else if line.starts_with('+') && !line.starts_with("+++") {
                    Some(s.diff_add_bg)
                } else if line.starts_with('-') && !line.starts_with("---") {
                    Some(s.diff_del_bg)
                } else {
                    None
                }
            } else if self.active_line == Some(idx + 1) {
                Some(s.active_line_bg)
            } else {
                None
            };
            if let Some(fill) = bg {
                renderer.draw_rect(row_rect, Some(fill), None);
            }

            let cy = y0 + s.line_height * 0.5;
            if gutter_w > 0.0 {
                let mut nl = renderer.layout_text(&(idx + 1).to_string(), s.font_size - 1.0, Vec2::ZERO, None);
                let rx = self.bounds.min.x + gutter_w - 8.0;
                let ndx = rx - nl.bounds.max.x;
                shift_x(&mut nl, ndx);
                center_vertically(&mut nl, cy);
                let _ = renderer.draw_text_layout(&nl, s.gutter_text);
            }

            let mut x = self.bounds.min.x + gutter_w + 10.0;
            for (tok, color) in tokenize_line(line, self.language, s) {
                if tok.is_empty() {
                    continue;
                }
                let mut tl = renderer.layout_text(&tok, s.font_size, Vec2::ZERO, None);
                let adv = if tok.trim().is_empty() {
                    tok.chars().count() as f32 * (s.font_size * 0.55)
                } else {
                    tl.bounds.width().max(s.font_size * 0.35)
                };
                let tdx = x - tl.bounds.min.x;
                shift_x(&mut tl, tdx);
                center_vertically(&mut tl, cy);
                let _ = renderer.draw_text_layout(&tl, color);
                x += adv;
            }
        }
        renderer.pop_clip();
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
            let next = CodeViewStyle::from_theme(theme);
            if self.style != next {
                self.style = next;
                self.dirty = true;
            }
        }
    }

    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
            focus_policy: FocusPolicy::Click,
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

impl WidgetSurface for CodeView {
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        let pref = self.preferred_size();
        Vec2::new(
            if input.constraints.max.x.is_finite() {
                input.constraints.max.x.max(0.0)
            } else {
                pref.x
            },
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
            self.scroll_y = self.scroll_y.clamp(0.0, self.max_scroll_y());
            self.layout_dirty = false;
            self.dirty = true;
        }
    }
}

impl BoundedSemanticsWidget for CodeView {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::Text,
            value: Some(format!("{} lines", self.lines.len())),
            read_only: true,
            ..WidgetSemantics::default()
        }
    }

    fn bounded_semantics(
        &self,
        budget: &mut SemanticsBudget,
    ) -> Result<WidgetSemantics, SemanticsSnapshotError> {
        Ok(WidgetSemantics {
            role: SemanticsRole::Text,
            value: Some(budget.copy_text(&format!("{} lines", self.lines.len()))?),
            read_only: true,
            ..WidgetSemantics::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::UiScene;

    #[test]
    fn code_view_renders_rust_and_diff_modes() {
        let mut cv = CodeView::new("fn main() {\n    let x = 42;\n}", CodeLanguage::Rust);
        cv.set_active_line(Some(2));
        let mut scene = UiScene::new(cv);
        assert!(!scene.render(Vec2::new(400.0, 120.0)).vertices.is_empty());

        let diff = CodeView::new("@@ -1,2 +1,2 @@\n-old\n+new", CodeLanguage::Diff);
        let mut scene2 = UiScene::new(diff);
        assert!(!scene2.render(Vec2::new(400.0, 120.0)).vertices.is_empty());
    }
}
