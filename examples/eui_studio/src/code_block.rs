//! 带行号与主题自适应语法高亮的代码展示控件（支持 XML / Rust）。

use std::any::Any;

use eui::{
    Renderer, StrokeStyle, Theme, Widget, WidgetId, WidgetInvalidation,
    widgets::widget::estimate_text_size,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeLang {
    Xml,
    Rust,
}

impl CodeLang {
    pub fn from_attr(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "rust" | "rs" => Self::Rust,
            _ => Self::Xml,
        }
    }

    pub fn infer(code: &str) -> Self {
        let trimmed = code.trim_start();
        if trimmed.starts_with('<') {
            Self::Xml
        } else {
            Self::Rust
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TokenKind {
    Plain,
    Comment,
    TagOrKeyword,
    AttrOrType,
    StringLit,
    Number,
    Punct,
}

struct SyntaxPalette {
    plain: Color32,
    comment: Color32,
    tag_or_keyword: Color32,
    attr_or_type: Color32,
    string_lit: Color32,
    number: Color32,
    punct: Color32,
    gutter_text: Color32,
    bg: Color32,
    border: Color32,
}

impl SyntaxPalette {
    fn from_theme(theme: &Theme) -> Self {
        let is_dark = theme.palette.canvas.r() < 128;
        if is_dark {
            Self {
                plain: Color32::from_rgb(0xE6, 0xED, 0xF3),
                comment: Color32::from_rgb(0x8B, 0x94, 0x9E),
                tag_or_keyword: Color32::from_rgb(0xFF, 0x7B, 0x72),
                attr_or_type: Color32::from_rgb(0x79, 0xC0, 0xFF),
                string_lit: Color32::from_rgb(0xA5, 0xD6, 0xFF),
                number: Color32::from_rgb(0xF2, 0xCC, 0x60),
                punct: Color32::from_rgb(0x8B, 0x94, 0x9E),
                gutter_text: Color32::from_rgb(0x5A, 0x65, 0x77),
                bg: theme.palette.field,
                border: theme.palette.border,
            }
        } else {
            Self {
                plain: Color32::from_rgb(0x1F, 0x23, 0x28),
                comment: Color32::from_rgb(0x6E, 0x77, 0x81),
                tag_or_keyword: Color32::from_rgb(0xCF, 0x22, 0x2E),
                attr_or_type: Color32::from_rgb(0x05, 0x50, 0xAE),
                string_lit: Color32::from_rgb(0x0A, 0x30, 0x69),
                number: Color32::from_rgb(0x95, 0x38, 0x00),
                punct: Color32::from_rgb(0x57, 0x60, 0x6A),
                gutter_text: Color32::from_rgb(0x8C, 0x95, 0x9F),
                bg: theme.palette.field,
                border: theme.palette.border,
            }
        }
    }

    fn color_for(&self, kind: TokenKind) -> Color32 {
        match kind {
            TokenKind::Plain => self.plain,
            TokenKind::Comment => self.comment,
            TokenKind::TagOrKeyword => self.tag_or_keyword,
            TokenKind::AttrOrType => self.attr_or_type,
            TokenKind::StringLit => self.string_lit,
            TokenKind::Number => self.number,
            TokenKind::Punct => self.punct,
        }
    }
}

fn is_rust_keyword(word: &str) -> bool {
    matches!(
        word,
        "let"
            | "mut"
            | "fn"
            | "pub"
            | "if"
            | "else"
            | "match"
            | "for"
            | "in"
            | "while"
            | "loop"
            | "return"
            | "use"
            | "struct"
            | "enum"
            | "impl"
            | "true"
            | "false"
            | "as"
            | "ref"
            | "const"
            | "static"
            | "move"
            | "where"
            | "mod"
            | "type"
            | "trait"
            | "self"
            | "Self"
            | "crate"
            | "super"
    )
}

fn tokenize_xml_line(line: &str) -> Vec<(TokenKind, String)> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    let mut in_tag = false;
    let mut after_open_bracket = false;

    while i < chars.len() {
        let ch = chars[i];
        if ch == '<' {
            if i + 3 < chars.len()
                && chars[i + 1] == '!'
                && chars[i + 2] == '-'
                && chars[i + 3] == '-'
            {
                let rest: String = chars[i..].iter().collect();
                tokens.push((TokenKind::Comment, rest));
                break;
            }
            in_tag = true;
            if i + 1 < chars.len() && chars[i + 1] == '/' {
                tokens.push((TokenKind::Punct, "</".into()));
                i += 2;
            } else {
                tokens.push((TokenKind::Punct, "<".into()));
                i += 1;
            }
            after_open_bracket = true;
            continue;
        }
        if ch == '>' {
            tokens.push((TokenKind::Punct, ">".into()));
            in_tag = false;
            after_open_bracket = false;
            i += 1;
            continue;
        }
        if in_tag && ch == '/' && i + 1 < chars.len() && chars[i + 1] == '>' {
            tokens.push((TokenKind::Punct, "/>".into()));
            in_tag = false;
            after_open_bracket = false;
            i += 2;
            continue;
        }
        if in_tag && ch == '"' {
            let start = i;
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                i += 1;
            }
            if i < chars.len() {
                i += 1;
            }
            let s: String = chars[start..i].iter().collect();
            tokens.push((TokenKind::StringLit, s));
            continue;
        }
        if in_tag && ch == '=' {
            tokens.push((TokenKind::Punct, "=".into()));
            i += 1;
            continue;
        }
        if in_tag && ch.is_whitespace() {
            let start = i;
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            let s: String = chars[start..i].iter().collect();
            tokens.push((TokenKind::Plain, s));
            continue;
        }
        if in_tag && (ch.is_ascii_alphabetic() || ch == '_') {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || matches!(chars[i], '_' | '-' | ':'))
            {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            let kind = if after_open_bracket {
                after_open_bracket = false;
                TokenKind::TagOrKeyword
            } else {
                TokenKind::AttrOrType
            };
            tokens.push((kind, word));
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i] != '<' {
            i += 1;
        }
        let text: String = chars[start..i].iter().collect();
        tokens.push((TokenKind::Plain, text));
    }
    tokens
}

fn tokenize_rust_line(line: &str) -> Vec<(TokenKind, String)> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            let rest: String = chars[i..].iter().collect();
            tokens.push((TokenKind::Comment, rest));
            break;
        }
        if ch == '"' {
            let start = i;
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    i += 2;
                    continue;
                }
                if chars[i] == '"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            let s: String = chars[start..i].iter().collect();
            tokens.push((TokenKind::StringLit, s));
            continue;
        }
        if ch.is_ascii_digit() {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || matches!(chars[i], '.' | '_'))
            {
                i += 1;
            }
            let s: String = chars[start..i].iter().collect();
            tokens.push((TokenKind::Number, s));
            continue;
        }
        if ch.is_ascii_alphabetic() || ch == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            let kind = if is_rust_keyword(&word) {
                TokenKind::TagOrKeyword
            } else if word.starts_with(|c: char| c.is_ascii_uppercase()) {
                TokenKind::AttrOrType
            } else {
                TokenKind::Plain
            };
            tokens.push((kind, word));
            continue;
        }
        if matches!(
            ch,
            '(' | ')' | '{' | '}' | '[' | ']' | '<' | '>' | ':' | ';' | ',' | '.' | '=' | '&' | '|' | '!' | '?' | '+' | '-' | '*'
        ) {
            tokens.push((TokenKind::Punct, ch.to_string()));
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i == start {
            tokens.push((TokenKind::Plain, ch.to_string()));
            i += 1;
        } else {
            let s: String = chars[start..i].iter().collect();
            tokens.push((TokenKind::Plain, s));
        }
    }
    tokens
}

pub struct StudioCodeBlock {
    id: WidgetId,
    bounds: Rect,
    theme: Theme,
    lang: CodeLang,
    lines: Vec<Vec<(TokenKind, String)>>,
    dirty: bool,
    layout_dirty: bool,
}

impl StudioCodeBlock {
    const FONT_SIZE: f32 = 12.0;
    const LINE_HEIGHT: f32 = 19.0;
    const PAD_X: f32 = 12.0;
    const PAD_Y: f32 = 10.0;
    const GUTTER_W: f32 = 28.0;

    pub fn new(code: &str, lang: CodeLang) -> Self {
        let lines = code
            .replace("\r\n", "\n")
            .split('\n')
            .map(|line| match lang {
                CodeLang::Xml => tokenize_xml_line(line),
                CodeLang::Rust => tokenize_rust_line(line),
            })
            .collect();
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            theme: Theme::default(),
            lang,
            lines,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn set_code(&mut self, code: &str) {
        let next_lines: Vec<Vec<(TokenKind, String)>> = code
            .replace("\r\n", "\n")
            .split('\n')
            .map(|line| match self.lang {
                CodeLang::Xml => tokenize_xml_line(line),
                CodeLang::Rust => tokenize_rust_line(line),
            })
            .collect();
        if self.lines != next_lines {
            let height_changed = self.lines.len() != next_lines.len();
            self.lines = next_lines;
            self.dirty = true;
            if height_changed {
                self.layout_dirty = true;
            }
        }
    }

    fn content_height(&self) -> f32 {
        (self.lines.len().max(1) as f32) * Self::LINE_HEIGHT + Self::PAD_Y * 2.0
    }
}

impl Widget for StudioCodeBlock {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(420.0, self.content_height())
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let width = max_size.x.max(120.0);
        let height = self.content_height();
        let rect = Rect::from_min_max(origin, origin + Vec2::new(width, height));
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
        self.layout_dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let pal = SyntaxPalette::from_theme(&self.theme);
        renderer.draw_rounded_rect(
            self.bounds,
            CornerRadii::same(8.0),
            Some(pal.bg),
            Some(StrokeStyle::new(pal.border, 1.0)),
        );

        let sep_x = self.bounds.min.x + Self::GUTTER_W + 8.0;
        renderer.draw_polyline(
            &[
                Vec2::new(sep_x, self.bounds.min.y + 6.0),
                Vec2::new(sep_x, self.bounds.max.y - 6.0),
            ],
            StrokeStyle::new(pal.border, 1.0),
            false,
        );

        // 语言徽标（右上角）
        let badge = match self.lang {
            CodeLang::Xml => "XML",
            CodeLang::Rust => "RUST",
        };
        let badge_w = estimate_text_size(badge, 10.0).x;
        renderer.draw_text(
            Vec2::new(self.bounds.max.x - badge_w - 10.0, self.bounds.min.y + 8.0),
            badge,
            pal.comment,
            10.0,
            None,
        );

        renderer.push_clip(self.bounds);
        let code_start_x = sep_x + Self::PAD_X;
        for (idx, line_tokens) in self.lines.iter().enumerate() {
            let y = self.bounds.min.y + Self::PAD_Y + idx as f32 * Self::LINE_HEIGHT;
            let num = (idx + 1).to_string();
            let num_w = estimate_text_size(&num, 11.0).x;
            renderer.draw_text(
                Vec2::new(sep_x - 8.0 - num_w, y + 1.0),
                &num,
                pal.gutter_text,
                11.0,
                None,
            );

            let mut x = code_start_x;
            for (kind, text) in line_tokens {
                if text.is_empty() {
                    continue;
                }
                let advance = estimate_text_size(text, Self::FONT_SIZE).x;
                if !text.trim().is_empty() {
                    renderer.draw_text(
                        Vec2::new(x, y),
                        text,
                        pal.color_for(*kind),
                        Self::FONT_SIZE,
                        None,
                    );
                }
                x += advance;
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
        self.layout_dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        self.theme = *theme;
        self.dirty = true;
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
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

impl eui::WidgetSurface for StudioCodeBlock {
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
