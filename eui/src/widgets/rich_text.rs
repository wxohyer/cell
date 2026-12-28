//! 富文本与 Markdown 子集渲染控件（`RichText`），支持标题、列表、引用、代码块、行内样式与公式块/行内公式。
//!
//! 启用 `math-formula` feature 时，块级 `$$...$$` 与行内 `$...$` 通过真实 `MathFormula` 排版渲染；
//! 未启用时以等宽着色样式安全降级。解析带硬预算，绝不 panic 或无界分配。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    visual::multiply_alpha,
    widget::{
        BoundedSemanticsWidget, SemanticsRole, Widget, WidgetId, WidgetInvalidation, WidgetPolicy,
        WidgetSemantics, WidgetSurface,
    },
};
use crate::{
    layout::{LayoutSupport, MeasureInput},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 单份 `RichText` 文档的最大输入字节数。
pub const MAX_RICH_TEXT_BYTES: usize = 128 * 1024;
/// 单份 `RichText` 文档的最大块数量。
pub const MAX_RICH_TEXT_BLOCKS: usize = 512;

/// 行内富文本片段。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RichInline {
    Text(String),
    Bold(String),
    Code(String),
    Link { label: String, url: String },
    InlineMath(String),
}

/// 块级富文本节点。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RichBlock {
    Heading { level: u8, inlines: Vec<RichInline> },
    Paragraph(Vec<RichInline>),
    BulletItem(Vec<RichInline>),
    OrderedItem { number: usize, inlines: Vec<RichInline> },
    Blockquote(Vec<RichInline>),
    CodeBlock { language: String, code: String },
    DisplayMath(String),
    Rule,
}

/// `RichText` 样式快照，默认跟随当前主题。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RichTextStyle {
    pub text_color: Color32,
    pub heading_color: Color32,
    pub muted_color: Color32,
    pub accent_color: Color32,
    pub code_background: Color32,
    pub code_text_color: Color32,
    pub quote_background: Color32,
    pub rule_color: Color32,
    pub body_font_size: f32,
    pub code_font_size: f32,
    pub block_gap: f32,
    pub padding: Vec2,
}

impl RichTextStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let p = theme.palette;
        let accent_ink = theme.accent_ink();
        Self {
            text_color: p.text,
            heading_color: p.text,
            muted_color: p.muted,
            accent_color: accent_ink,
            code_background: multiply_alpha(p.elevated, 0.9),
            code_text_color: accent_ink,
            quote_background: multiply_alpha(p.accent, 0.08),
            rule_color: p.border,
            body_font_size: 13.5,
            code_font_size: 12.0,
            block_gap: 8.0,
            padding: Vec2::new(4.0, 4.0),
        }
    }
}

impl Default for RichTextStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// 解析行内片段（支持 `**bold**`、`` `code` ``、`$math$`、`[label](url)`）。
pub fn parse_rich_inlines(input: &str) -> Vec<RichInline> {
    let mut out = Vec::new();
    let mut plain = String::new();
    let bytes = input.as_bytes();
    let mut i = 0usize;

    let flush_plain = |plain: &mut String, out: &mut Vec<RichInline>| {
        if !plain.is_empty() {
            out.push(RichInline::Text(std::mem::take(plain)));
        }
    };

    while i < bytes.len() {
        let rest = &input[i..];
        if rest.starts_with("**")
            && let Some(end) = rest[2..].find("**")
            && end > 0
        {
            flush_plain(&mut plain, &mut out);
            out.push(RichInline::Bold(rest[2..2 + end].to_owned()));
            i += 2 + end + 2;
            continue;
        }
        if rest.starts_with('`')
            && let Some(end) = rest[1..].find('`')
            && end > 0
        {
            flush_plain(&mut plain, &mut out);
            out.push(RichInline::Code(rest[1..1 + end].to_owned()));
            i += 1 + end + 1;
            continue;
        }
        if rest.starts_with('$')
            && !rest.starts_with("$$")
            && let Some(end) = rest[1..].find('$')
            && end > 0
            && !rest[1..1 + end].contains('\n')
        {
            flush_plain(&mut plain, &mut out);
            out.push(RichInline::InlineMath(rest[1..1 + end].to_owned()));
            i += 1 + end + 1;
            continue;
        }
        if rest.starts_with('[')
            && let Some(mid) = rest.find("](")
            && mid > 1
            && let Some(end_rel) = rest[mid + 2..].find(')')
        {
            let label = &rest[1..mid];
            let url = &rest[mid + 2..mid + 2 + end_rel];
            flush_plain(&mut plain, &mut out);
            out.push(RichInline::Link {
                label: label.to_owned(),
                url: url.to_owned(),
            });
            i += mid + 2 + end_rel + 1;
            continue;
        }
        let ch = rest.chars().next().expect("i < bytes.len()");
        plain.push(ch);
        i += ch.len_utf8();
    }
    flush_plain(&mut plain, &mut out);
    out
}

/// 解析有界 Markdown + 公式子集为块级 AST。
pub fn parse_rich_blocks(source: &str) -> Vec<RichBlock> {
    let capped = if source.len() > MAX_RICH_TEXT_BYTES {
        let mut end = MAX_RICH_TEXT_BYTES;
        while !source.is_char_boundary(end) {
            end -= 1;
        }
        &source[..end]
    } else {
        source
    };

    let mut blocks = Vec::new();
    let mut lines = capped.lines().peekable();
    let mut para_buf = Vec::<&str>::new();

    let flush_para = |buf: &mut Vec<&str>, blocks: &mut Vec<RichBlock>| {
        if !buf.is_empty() && blocks.len() < MAX_RICH_TEXT_BLOCKS {
            let joined = buf.join(" ");
            blocks.push(RichBlock::Paragraph(parse_rich_inlines(&joined)));
        }
        buf.clear();
    };

    while let Some(line) = lines.next() {
        if blocks.len() >= MAX_RICH_TEXT_BLOCKS {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            flush_para(&mut para_buf, &mut blocks);
            continue;
        }
        // Fenced code block ```lang ... ```
        if let Some(lang) = trimmed.strip_prefix("```") {
            flush_para(&mut para_buf, &mut blocks);
            let mut code_lines = Vec::new();
            for next in lines.by_ref() {
                if next.trim().starts_with("```") {
                    break;
                }
                code_lines.push(next);
            }
            blocks.push(RichBlock::CodeBlock {
                language: lang.trim().to_owned(),
                code: code_lines.join("\n"),
            });
            continue;
        }
        // Display math block $$...$$
        if let Some(rest) = trimmed.strip_prefix("$$") {
            flush_para(&mut para_buf, &mut blocks);
            if let Some(single) = rest.strip_suffix("$$")
                && !single.is_empty()
            {
                blocks.push(RichBlock::DisplayMath(single.trim().to_owned()));
                continue;
            }
            let mut expr_lines = Vec::new();
            if !rest.trim().is_empty() {
                expr_lines.push(rest.trim());
            }
            for next in lines.by_ref() {
                let nt = next.trim();
                if let Some(before) = nt.strip_suffix("$$") {
                    if !before.trim().is_empty() {
                        expr_lines.push(before.trim());
                    }
                    break;
                }
                expr_lines.push(nt);
            }
            blocks.push(RichBlock::DisplayMath(expr_lines.join(" ")));
            continue;
        }
        // Horizontal rule
        if matches!(trimmed, "---" | "***" | "___") {
            flush_para(&mut para_buf, &mut blocks);
            blocks.push(RichBlock::Rule);
            continue;
        }
        // Headings (#, ##, ###)
        if let Some(rest) = trimmed.strip_prefix("### ") {
            flush_para(&mut para_buf, &mut blocks);
            blocks.push(RichBlock::Heading {
                level: 3,
                inlines: parse_rich_inlines(rest.trim()),
            });
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("## ") {
            flush_para(&mut para_buf, &mut blocks);
            blocks.push(RichBlock::Heading {
                level: 2,
                inlines: parse_rich_inlines(rest.trim()),
            });
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("# ") {
            flush_para(&mut para_buf, &mut blocks);
            blocks.push(RichBlock::Heading {
                level: 1,
                inlines: parse_rich_inlines(rest.trim()),
            });
            continue;
        }
        // Blockquote
        if let Some(rest) = trimmed.strip_prefix("> ") {
            flush_para(&mut para_buf, &mut blocks);
            blocks.push(RichBlock::Blockquote(parse_rich_inlines(rest.trim())));
            continue;
        }
        // Unordered list item
        if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            flush_para(&mut para_buf, &mut blocks);
            blocks.push(RichBlock::BulletItem(parse_rich_inlines(rest.trim())));
            continue;
        }
        // Ordered list item (e.g. "1. text")
        if let Some((num_str, rest)) = trimmed.split_once(". ")
            && !num_str.is_empty()
            && num_str.bytes().all(|b| b.is_ascii_digit())
            && let Ok(number) = num_str.parse::<usize>()
        {
            flush_para(&mut para_buf, &mut blocks);
            blocks.push(RichBlock::OrderedItem {
                number,
                inlines: parse_rich_inlines(rest.trim()),
            });
            continue;
        }
        para_buf.push(trimmed);
    }
    flush_para(&mut para_buf, &mut blocks);
    blocks
}

fn estimate_text_width(text: &str, font_size: f32) -> f32 {
    text.chars()
        .map(|ch| if ch.is_ascii() { 0.60 } else { 1.04 })
        .sum::<f32>()
        * font_size
}

fn inlines_plain_text(inlines: &[RichInline]) -> String {
    let mut out = String::new();
    for item in inlines {
        match item {
            RichInline::Text(s) | RichInline::Bold(s) | RichInline::Code(s) => out.push_str(s),
            RichInline::Link { label, .. } => out.push_str(label),
            RichInline::InlineMath(tex) => {
                out.push('$');
                out.push_str(tex);
                out.push('$');
            }
        }
    }
    out
}

/// 富文本 / Markdown + 公式展示控件（支持 `LayoutSupport::Slot` 与主题自适应）。
pub struct RichText {
    id: WidgetId,
    bounds: Rect,
    source: String,
    blocks: Vec<RichBlock>,
    style: RichTextStyle,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl RichText {
    pub fn new(source: impl Into<String>) -> Self {
        let source = source.into();
        let blocks = parse_rich_blocks(&source);
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            source,
            blocks,
            style: RichTextStyle::default(),
            theme_managed: true,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn set_source(&mut self, source: impl Into<String>) {
        let next = source.into();
        if self.source != next {
            self.blocks = parse_rich_blocks(&next);
            self.source = next;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn blocks(&self) -> &[RichBlock] {
        &self.blocks
    }

    pub fn style(&self) -> &RichTextStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut RichTextStyle {
        self.theme_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    fn heading_font_size(&self, level: u8) -> f32 {
        match level {
            1 => self.style.body_font_size * 1.65,
            2 => self.style.body_font_size * 1.38,
            _ => self.style.body_font_size * 1.15,
        }
    }

    fn block_height(&self, block: &RichBlock) -> f32 {
        match block {
            RichBlock::Heading { level, .. } => (self.heading_font_size(*level) * 1.38).ceil(),
            RichBlock::Paragraph(_) | RichBlock::BulletItem(_) | RichBlock::OrderedItem { .. } => {
                (self.style.body_font_size * 1.48).ceil()
            }
            RichBlock::Blockquote(_) => (self.style.body_font_size * 1.48 + 12.0).ceil(),
            RichBlock::CodeBlock { code, .. } => {
                let lines = code.lines().count().max(1) as f32;
                (lines * self.style.code_font_size * 1.45 + 16.0).ceil()
            }
            RichBlock::DisplayMath(_) => (self.style.body_font_size * 2.4 + 14.0).ceil(),
            RichBlock::Rule => 11.0,
        }
    }

    fn measure_content(&self, max_width: Option<f32>) -> Vec2 {
        let mut content_w = 120.0f32;
        let mut height = self.style.padding.y * 2.0;
        for (idx, block) in self.blocks.iter().enumerate() {
            if idx > 0 {
                height += self.style.block_gap;
            }
            height += self.block_height(block);
            let w = match block {
                RichBlock::Heading { level, inlines } => {
                    estimate_text_width(&inlines_plain_text(inlines), self.heading_font_size(*level))
                }
                RichBlock::Paragraph(inlines)
                | RichBlock::BulletItem(inlines)
                | RichBlock::OrderedItem { inlines, .. }
                | RichBlock::Blockquote(inlines) => {
                    estimate_text_width(&inlines_plain_text(inlines), self.style.body_font_size)
                        + 24.0
                }
                RichBlock::CodeBlock { code, .. } => {
                    let max_line = code
                        .lines()
                        .map(|line| estimate_text_width(line, self.style.code_font_size))
                        .fold(0.0f32, f32::max);
                    max_line + 24.0
                }
                RichBlock::DisplayMath(tex) => {
                    estimate_text_width(tex, self.style.body_font_size * 1.15) + 28.0
                }
                RichBlock::Rule => 80.0,
            };
            content_w = content_w.max(w);
        }
        let width = max_width
            .unwrap_or(content_w + self.style.padding.x * 2.0)
            .max(0.0);
        Vec2::new(width.ceil(), height.ceil())
    }

    fn draw_inlines(
        &self,
        renderer: &mut Renderer,
        inlines: &[RichInline],
        mut x: f32,
        y: f32,
        font_size: f32,
        base_color: Color32,
        max_x: f32,
    ) {
        for inline in inlines {
            if x >= max_x {
                break;
            }
            match inline {
                RichInline::Text(text) => {
                    renderer.draw_text(Vec2::new(x, y), text, base_color, font_size, None);
                    x += estimate_text_width(text, font_size);
                }
                RichInline::Bold(text) => {
                    renderer.draw_text(
                        Vec2::new(x, y),
                        text,
                        self.style.heading_color,
                        font_size,
                        None,
                    );
                    renderer.draw_text(
                        Vec2::new(x + 0.45, y),
                        text,
                        self.style.heading_color,
                        font_size,
                        None,
                    );
                    x += estimate_text_width(text, font_size);
                }
                RichInline::Code(code) => {
                    let w = estimate_text_width(code, self.style.code_font_size) + 8.0;
                    let pill = Rect::from_min_max(
                        Vec2::new(x, y - 1.0),
                        Vec2::new((x + w).min(max_x), y + font_size * 1.32),
                    );
                    renderer.draw_rounded_rect_aa(
                        pill,
                        CornerRadii::same(4.0),
                        Some(self.style.code_background),
                        None,
                    );
                    renderer.draw_text(
                        Vec2::new(x + 4.0, y + 1.0),
                        code,
                        self.style.code_text_color,
                        self.style.code_font_size,
                        None,
                    );
                    x += w + 2.0;
                }
                RichInline::Link { label, .. } => {
                    let w = estimate_text_width(label, font_size);
                    renderer.draw_text(
                        Vec2::new(x, y),
                        label,
                        self.style.accent_color,
                        font_size,
                        None,
                    );
                    renderer.draw_rect(
                        Rect::from_min_max(
                            Vec2::new(x, y + font_size * 1.24),
                            Vec2::new((x + w).min(max_x), y + font_size * 1.31),
                        ),
                        Some(multiply_alpha(self.style.accent_color, 0.7)),
                        None,
                    );
                    x += w;
                }
                RichInline::InlineMath(tex) => {
                    #[cfg(feature = "math-formula")]
                    {
                        let mut formula = crate::MathFormula::new(tex);
                        formula.set_math_style(crate::MathStyle::Text);
                        let mut fstyle = formula.style().clone();
                        fstyle.color = self.style.heading_color;
                        fstyle.font_size = font_size;
                        let _ = formula.set_style(fstyle);
                        let pref = formula.preferred_size();
                        let line_h = font_size * 1.25;
                        let my = y + (line_h - pref.y) * 0.5;
                        formula.layout(Vec2::new(x, my), pref);
                        formula.render(renderer);
                        x += pref.x + 4.0;
                    }
                    #[cfg(not(feature = "math-formula"))]
                    {
                        let display = format!("${tex}$");
                        let w = estimate_text_width(&display, self.style.code_font_size) + 8.0;
                        let pill = Rect::from_min_max(
                            Vec2::new(x, y - 1.0),
                            Vec2::new((x + w).min(max_x), y + font_size * 1.32),
                        );
                        renderer.draw_rounded_rect_aa(
                            pill,
                            CornerRadii::same(4.0),
                            Some(self.style.quote_background),
                            None,
                        );
                        renderer.draw_text(
                            Vec2::new(x + 4.0, y + 1.0),
                            &display,
                            self.style.accent_color,
                            self.style.code_font_size,
                            None,
                        );
                        x += w + 2.0;
                    }
                }
            }
        }
    }
}

impl Widget for RichText {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.measure_content(None)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let max_w = max_width_opt(max_size.x);
        let measured = self.measure_content(max_w);
        let size = Vec2::new(
            measured.x.min(max_size.x.max(0.0)),
            measured.y.min(max_size.y.max(0.0)),
        );
        let next = Rect::from_min_max(origin, origin + size);
        if self.bounds != next {
            self.bounds = next;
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
        let left = self.bounds.min.x + self.style.padding.x;
        let max_x = (self.bounds.max.x - self.style.padding.x).max(left);
        let content_w = max_x - left;
        let mut y = self.bounds.min.y + self.style.padding.y;

        for (idx, block) in self.blocks.iter().enumerate() {
            if idx > 0 {
                y += self.style.block_gap;
            }
            let h = self.block_height(block);
            let block_rect = Rect::from_min_max(Vec2::new(left, y), Vec2::new(max_x, y + h));
            if renderer.is_rect_visible(block_rect) {
                match block {
                    RichBlock::Heading { level, inlines } => {
                        let fs = self.heading_font_size(*level);
                        self.draw_inlines(
                            renderer,
                            inlines,
                            left,
                            y,
                            fs,
                            self.style.heading_color,
                            max_x,
                        );
                    }
                    RichBlock::Paragraph(inlines) => {
                        self.draw_inlines(
                            renderer,
                            inlines,
                            left,
                            y,
                            self.style.body_font_size,
                            self.style.text_color,
                            max_x,
                        );
                    }
                    RichBlock::BulletItem(inlines) => {
                        let dot = Rect::from_center_size(
                            Vec2::new(left + 6.0, y + self.style.body_font_size * 0.72),
                            Vec2::splat(4.5),
                        );
                        renderer.draw_rounded_rect_aa(
                            dot,
                            CornerRadii::same(2.25),
                            Some(self.style.accent_color),
                            None,
                        );
                        self.draw_inlines(
                            renderer,
                            inlines,
                            left + 16.0,
                            y,
                            self.style.body_font_size,
                            self.style.text_color,
                            max_x,
                        );
                    }
                    RichBlock::OrderedItem { number, inlines } => {
                        let prefix = format!("{number}.");
                        renderer.draw_text(
                            Vec2::new(left, y),
                            &prefix,
                            self.style.muted_color,
                            self.style.body_font_size,
                            None,
                        );
                        self.draw_inlines(
                            renderer,
                            inlines,
                            left + 20.0,
                            y,
                            self.style.body_font_size,
                            self.style.text_color,
                            max_x,
                        );
                    }
                    RichBlock::Blockquote(inlines) => {
                        renderer.draw_rounded_rect_aa(
                            block_rect,
                            CornerRadii::same(4.0),
                            Some(self.style.quote_background),
                            None,
                        );
                        renderer.draw_rect(
                            Rect::from_min_max(
                                Vec2::new(left, y + 2.0),
                                Vec2::new(left + 3.0, y + h - 2.0),
                            ),
                            Some(self.style.accent_color),
                            None,
                        );
                        self.draw_inlines(
                            renderer,
                            inlines,
                            left + 12.0,
                            y + 6.0,
                            self.style.body_font_size,
                            self.style.muted_color,
                            max_x - 8.0,
                        );
                    }
                    RichBlock::CodeBlock { code, .. } => {
                        renderer.draw_rounded_rect_aa(
                            block_rect,
                            CornerRadii::same(6.0),
                            Some(self.style.code_background),
                            Some(StrokeStyle::new(self.style.rule_color, 1.0)),
                        );
                        let mut cy = y + 8.0;
                        for line in code.lines() {
                            renderer.draw_text(
                                Vec2::new(left + 10.0, cy),
                                line,
                                self.style.text_color,
                                self.style.code_font_size,
                                None,
                            );
                            cy += self.style.code_font_size * 1.45;
                        }
                    }
                    RichBlock::DisplayMath(tex) => {
                        renderer.draw_rounded_rect_aa(
                            block_rect,
                            CornerRadii::same(6.0),
                            Some(self.style.quote_background),
                            None,
                        );
                        #[cfg(feature = "math-formula")]
                        {
                            let mut formula = crate::MathFormula::new(tex);
                            formula.set_math_style(crate::MathStyle::Display);
                            let mut fstyle = formula.style().clone();
                            fstyle.color = self.style.heading_color;
                            fstyle.font_size = self.style.body_font_size * 1.15;
                            let _ = formula.set_style(fstyle);
                            let pref = formula.preferred_size();
                            let fx = left + ((content_w - pref.x) * 0.5).max(8.0);
                            let fy = y + ((h - pref.y) * 0.5).max(4.0);
                            formula.layout(Vec2::new(fx, fy), pref);
                            formula.render(renderer);
                        }
                        #[cfg(not(feature = "math-formula"))]
                        {
                            let display = format!("$$ {tex} $$");
                            let w = estimate_text_width(&display, self.style.body_font_size * 1.05);
                            let fx = left + ((content_w - w) * 0.5).max(8.0);
                            renderer.draw_text(
                                Vec2::new(fx, y + (h - self.style.body_font_size * 1.3) * 0.5),
                                &display,
                                self.style.accent_color,
                                self.style.body_font_size * 1.05,
                                None,
                            );
                        }
                    }
                    RichBlock::Rule => {
                        renderer.draw_rect(
                            Rect::from_min_max(
                                Vec2::new(left, y + 5.0),
                                Vec2::new(max_x, y + 6.0),
                            ),
                            Some(self.style.rule_color),
                            None,
                        );
                    }
                }
            }
            y += h;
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
        self.layout_dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            let next = RichTextStyle::from_theme(theme);
            if self.style != next {
                self.style = next;
                self.dirty = true;
            }
        }
    }

    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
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

fn max_width_opt(x: f32) -> Option<f32> {
    x.is_finite().then_some(x)
}

impl WidgetSurface for RichText {
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        let size = self.measure_content(max_width_opt(input.constraints.max.x));
        Vec2::new(
            if input.constraints.max.x.is_finite() {
                size.x.min(input.constraints.max.x.max(0.0))
            } else {
                size.x
            },
            if input.constraints.max.y.is_finite() {
                size.y.min(input.constraints.max.y.max(0.0))
            } else {
                size.y
            },
        )
    }

    fn arrange(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
    }
}

impl BoundedSemanticsWidget for RichText {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Text).with_label(&self.source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{UiInput, UiScene};

    #[test]
    fn parses_markdown_headings_inlines_lists_code_and_math() {
        let md = "\
# 牛顿第二定律

质点加速度满足 **F = ma**，行内公式 $a = F / m$，详见 [教材](https://example.com) 与 `physics.rs`。

- 惯性系
1. 合外力

> 矢量等式

$$E = mc^2$$

```rust
let f = m * a;
```

---";
        let blocks = parse_rich_blocks(md);
        assert!(matches!(&blocks[0], RichBlock::Heading { level: 1, .. }));
        if let RichBlock::Paragraph(inlines) = &blocks[1] {
            assert!(inlines.iter().any(|i| matches!(i, RichInline::Bold(s) if s == "F = ma")));
            assert!(
                inlines
                    .iter()
                    .any(|i| matches!(i, RichInline::InlineMath(s) if s == "a = F / m"))
            );
            assert!(inlines.iter().any(|i| matches!(i, RichInline::Link { label, .. } if label == "教材")));
            assert!(inlines.iter().any(|i| matches!(i, RichInline::Code(s) if s == "physics.rs")));
        } else {
            panic!("expected paragraph block at index 1");
        }
        assert!(matches!(&blocks[2], RichBlock::BulletItem(_)));
        assert!(matches!(&blocks[3], RichBlock::OrderedItem { number: 1, .. }));
        assert!(matches!(&blocks[4], RichBlock::Blockquote(_)));
        assert!(matches!(&blocks[5], RichBlock::DisplayMath(tex) if tex == "E = mc^2"));
        assert!(matches!(&blocks[6], RichBlock::CodeBlock { language, .. } if language == "rust"));
        assert!(matches!(&blocks[7], RichBlock::Rule));

        let rich = RichText::new(md);
        let mut scene = UiScene::new(rich);
        let frame = scene.update(Vec2::new(640.0, 480.0), UiInput::default());
        assert!(!frame.mesh.vertices.is_empty());
        assert!(!frame.mesh.glyphs.is_empty());
    }
}
