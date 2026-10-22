//! Recursive descent with one shared budget for the complete expression.

use super::{
    FormulaDiagnostic, FormulaDiagnosticCode, FormulaLimits, LineKind, MathStyle, Node, symbols,
};
use std::ops::Range;

fn short_name(name: &str) -> String {
    let mut preview: String = name.chars().take(48).collect();
    if name.chars().count() > 48 {
        preview.push('…');
    }
    preview
}

pub(super) fn parse(source: &str, limits: FormulaLimits) -> Result<Node, FormulaDiagnostic> {
    if source.len() > limits.max_source_bytes {
        return Err(FormulaDiagnostic {
            code: FormulaDiagnosticCode::Budget,
            span: 0..source.len(),
            message: format!(
                "Formula source exceeds the {} byte limit ({} bytes)",
                limits.max_source_bytes,
                source.len()
            ),
        });
    }
    let mut parser = Parser {
        source,
        position: 0,
        limits,
        nodes: 0,
        tokens: 0,
        rows: 0,
        glyphs: 0,
    };
    parser.row(0, Stop::End)
}

#[derive(Clone, Copy)]
enum Stop {
    End,
    Group,
    Right,
    Cell,
}

struct Parser<'a> {
    source: &'a str,
    position: usize,
    limits: FormulaLimits,
    nodes: usize,
    tokens: usize,
    rows: usize,
    glyphs: usize,
}

impl<'a> Parser<'a> {
    fn diagnostic(
        &self,
        code: FormulaDiagnosticCode,
        span: Range<usize>,
        message: impl Into<String>,
    ) -> FormulaDiagnostic {
        FormulaDiagnostic {
            code,
            span,
            message: message.into(),
        }
    }

    fn here(&self) -> Range<usize> {
        self.position..self.position + self.peek().map_or(0, char::len_utf8)
    }

    fn budget(&self, kind: &str) -> FormulaDiagnostic {
        self.diagnostic(
            FormulaDiagnosticCode::Budget,
            self.here(),
            format!("Formula {kind} budget exceeded"),
        )
    }

    fn check_depth(&self, depth: usize) -> Result<(), FormulaDiagnostic> {
        if depth > self.limits.max_depth {
            Err(self.budget("nesting depth"))
        } else {
            Ok(())
        }
    }

    /// Reserve a node before constructing child boxes or growing node vectors.
    fn node(&mut self) -> Result<(), FormulaDiagnostic> {
        if self.nodes >= self.limits.max_nodes {
            return Err(self.budget("node"));
        }
        self.nodes += 1;
        Ok(())
    }

    fn glyph(&mut self) -> Result<(), FormulaDiagnostic> {
        if self.glyphs >= self.limits.max_glyphs {
            return Err(self.budget("glyph"));
        }
        self.glyphs += 1;
        Ok(())
    }

    fn token(&mut self) -> Result<(), FormulaDiagnostic> {
        if self.tokens >= self.limits.max_tokens {
            return Err(self.budget("token"));
        }
        self.tokens += 1;
        Ok(())
    }

    fn peek(&self) -> Option<char> {
        self.source[self.position..].chars().next()
    }

    fn bump(&mut self) -> Result<Option<char>, FormulaDiagnostic> {
        let character = self.peek();
        if let Some(character) = character {
            self.token()?;
            self.position += character.len_utf8();
        }
        Ok(character)
    }

    fn whitespace(&mut self) -> Result<(), FormulaDiagnostic> {
        while self
            .peek()
            .is_some_and(|character| character.is_whitespace())
        {
            if self.peek().is_some_and(|character| {
                character.is_control() && !matches!(character, '\n' | '\r' | '\t')
            }) {
                return Err(self.diagnostic(
                    FormulaDiagnosticCode::Syntax,
                    self.here(),
                    "Control characters are not allowed in a formula",
                ));
            }
            self.bump()?;
        }
        Ok(())
    }

    /// Check a complete control word, without accepting prefixes like `\rightx`.
    fn at_command(&self, command: &str) -> bool {
        let remainder = &self.source[self.position..];
        let Some(remainder) = remainder.strip_prefix('\\') else {
            return false;
        };
        let Some(after) = remainder.strip_prefix(command) else {
            return false;
        };
        !after
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
    }

    fn stopped(&self, stop: Stop) -> bool {
        match stop {
            Stop::End => false,
            Stop::Group => self.peek() == Some('}'),
            Stop::Right => self.at_command("right"),
            Stop::Cell => {
                self.peek() == Some('&')
                    || self.source[self.position..].starts_with("\\\\")
                    || self.at_command("end")
            }
        }
    }

    fn row(&mut self, depth: usize, stop: Stop) -> Result<Node, FormulaDiagnostic> {
        self.check_depth(depth)?;
        self.node()?;
        let mut contents = Vec::new();
        loop {
            self.whitespace()?;
            if self.peek().is_none() || self.stopped(stop) {
                break;
            }
            // atom() reserves all nodes before this vector can grow.
            let base = self.atom(depth)?;
            let base = self.scripts(base, depth)?;
            contents.push(base);
        }
        Ok(Node::Row(contents))
    }

    fn scripts(&mut self, base: Node, depth: usize) -> Result<Node, FormulaDiagnostic> {
        self.whitespace()?;
        if !matches!(self.peek(), Some('^' | '_')) {
            return Ok(base);
        }
        self.check_depth(depth + 1)?;
        self.node()?;
        let mut superscript = None;
        let mut subscript = None;
        while matches!(self.peek(), Some('^' | '_')) {
            let span = self.here();
            let is_super = self.bump()? == Some('^');
            let destination = if is_super {
                &mut superscript
            } else {
                &mut subscript
            };
            if destination.is_some() {
                return Err(self.diagnostic(
                    FormulaDiagnosticCode::Syntax,
                    span,
                    if is_super {
                        "A base cannot have two superscripts"
                    } else {
                        "A base cannot have two subscripts"
                    },
                ));
            }
            let argument = self.argument(depth + 1)?;
            *destination = Some(Box::new(argument));
            self.whitespace()?;
        }
        Ok(Node::Scripts {
            base: Box::new(base),
            superscript,
            subscript,
        })
    }

    fn argument(&mut self, depth: usize) -> Result<Node, FormulaDiagnostic> {
        self.check_depth(depth)?;
        self.whitespace()?;
        if self.peek().is_none()
            || matches!(self.peek(), Some('}' | '^' | '_' | '&'))
            || self.at_command("right")
            || self.at_command("end")
            || self.source[self.position..].starts_with("\\\\")
        {
            return Err(self.diagnostic(
                FormulaDiagnosticCode::Syntax,
                self.here(),
                "Expected a grouped expression or a single formula atom",
            ));
        }
        // A bare argument is exactly one atom: \frac12 means 1 over 2.
        let argument = self.atom(depth)?;
        if matches!(argument, Node::Space(_)) {
            return Err(self.diagnostic(
                FormulaDiagnosticCode::Syntax,
                self.here(),
                "A spacing command cannot be used as a formula argument",
            ));
        }
        Ok(argument)
    }

    fn atom(&mut self, depth: usize) -> Result<Node, FormulaDiagnostic> {
        self.check_depth(depth)?;
        let span = self.here();
        let Some(character) = self.peek() else {
            return Err(self.diagnostic(
                FormulaDiagnosticCode::Syntax,
                span,
                "Expected a formula atom",
            ));
        };
        match character {
            '{' => {
                self.bump()?;
                let result = self.row(depth + 1, Stop::Group)?;
                if self.peek() != Some('}') {
                    return Err(self.diagnostic(
                        FormulaDiagnosticCode::Syntax,
                        span,
                        "Unclosed formula group",
                    ));
                }
                self.bump()?;
                Ok(result)
            }
            '\\' => self.command(depth),
            '}' => Err(self.diagnostic(
                FormulaDiagnosticCode::Syntax,
                span,
                "Unexpected closing group",
            )),
            '^' | '_' => Err(self.diagnostic(
                FormulaDiagnosticCode::Syntax,
                span,
                "A script requires a preceding base",
            )),
            '&' => Err(self.diagnostic(
                FormulaDiagnosticCode::Syntax,
                span,
                "Alignment separators are only allowed in aligned or cases",
            )),
            '$' | '%' | '#' | '~' => Err(self.diagnostic(
                FormulaDiagnosticCode::Unsupported,
                span,
                "This unescaped character is not supported in mathematics contents",
            )),
            c if c.is_control() => Err(self.diagnostic(
                FormulaDiagnosticCode::Syntax,
                span,
                "Control characters are not allowed in a formula",
            )),
            _ => {
                self.node()?;
                self.glyph()?;
                self.bump()?;
                Ok(Node::Atom {
                    character,
                    class: symbols::classify(character),
                })
            }
        }
    }

    /// Consume a command without allocating an intermediate command string.
    fn command_name(&mut self) -> Result<(&'a str, Range<usize>), FormulaDiagnostic> {
        let start = self.position;
        self.bump()?; // backslash
        let name_start = self.position;
        let Some(character) = self.peek() else {
            return Err(self.diagnostic(
                FormulaDiagnosticCode::Syntax,
                start..self.position,
                "Incomplete command after backslash",
            ));
        };
        if character.is_control() {
            return Err(self.diagnostic(
                FormulaDiagnosticCode::Syntax,
                self.here(),
                "Control characters are not allowed in a formula command",
            ));
        }
        if character.is_ascii_alphabetic() {
            while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
                self.bump()?;
            }
        } else {
            self.bump()?;
        }
        Ok((
            &self.source[name_start..self.position],
            start..self.position,
        ))
    }

    fn command(&mut self, depth: usize) -> Result<Node, FormulaDiagnostic> {
        let (name, span) = self.command_name()?;
        if let Some(character) = symbols::command_symbol(name) {
            self.node()?;
            self.glyph()?;
            return Ok(Node::Atom {
                character,
                class: symbols::classify(character),
            });
        }
        if let Some(space) = symbols::command_space(name) {
            self.node()?;
            return Ok(Node::Space(space));
        }
        if name.chars().count() == 1 && name != "\\" {
            if let Some(character) = name.chars().next().and_then(symbols::escaped_character) {
                self.node()?;
                self.glyph()?;
                return Ok(Node::Atom {
                    character,
                    class: symbols::classify(character),
                });
            }
        }
        match name {
            "frac" | "dfrac" | "tfrac" => {
                self.node()?;
                let numerator = self.argument(depth + 1)?;
                let denominator = self.argument(depth + 1)?;
                Ok(Node::Fraction {
                    numerator: Box::new(numerator),
                    denominator: Box::new(denominator),
                    style: match name {
                        "dfrac" => Some(MathStyle::Display),
                        "tfrac" => Some(MathStyle::Text),
                        _ => None,
                    },
                })
            }
            "sqrt" => {
                self.whitespace()?;
                if self.peek() == Some('[') {
                    return Err(self.diagnostic(
                        FormulaDiagnosticCode::Unsupported,
                        self.here(),
                        "Indexed roots are not supported; use a square root",
                    ));
                }
                self.node()?;
                Ok(Node::Sqrt(Box::new(self.argument(depth + 1)?)))
            }
            "mathrm" => {
                self.whitespace()?;
                if self.peek() != Some('{') {
                    return Err(self.diagnostic(
                        FormulaDiagnosticCode::Syntax,
                        self.here(),
                        "\\mathrm requires a braced mathematics expression",
                    ));
                }
                self.node()?;
                Ok(Node::Upright(Box::new(self.argument(depth + 1)?)))
            }
            "text" => self.text(depth + 1),
            "left" => {
                self.node()?;
                let left = self.delimiter(true)?;
                let body = self.row(depth + 1, Stop::Right)?;
                if !self.at_command("right") {
                    return Err(self.diagnostic(
                        FormulaDiagnosticCode::Syntax,
                        span,
                        "\\left requires a matching \\right",
                    ));
                }
                self.command_name()?;
                let right = self.delimiter(false)?;
                Ok(Node::Delimited {
                    left,
                    body: Box::new(body),
                    right,
                })
            }
            "begin" => self.environment(depth + 1, span),
            "right" | "end" => Err(self.diagnostic(
                FormulaDiagnosticCode::Syntax,
                span,
                "Unexpected closing delimiter or environment",
            )),
            "\\" => Err(self.diagnostic(
                FormulaDiagnosticCode::Syntax,
                span,
                "A row break is only allowed in aligned or cases",
            )),
            _ => Err(self.diagnostic(
                FormulaDiagnosticCode::Unsupported,
                span,
                format!("Unsupported mathematics command \\{}", short_name(name)),
            )),
        }
    }

    fn delimiter(&mut self, opening: bool) -> Result<Option<char>, FormulaDiagnostic> {
        self.whitespace()?;
        let span = self.here();
        let escaped = self.peek() == Some('\\');
        let character = if escaped {
            let (name, span) = self.command_name()?;
            match name {
                "{" => '{',
                "}" => '}',
                "vert" | "lvert" | "rvert" => '|',
                _ => {
                    return Err(self.diagnostic(
                        FormulaDiagnosticCode::Unsupported,
                        span,
                        "Unsupported stretchable delimiter",
                    ));
                }
            }
        } else {
            match self.bump()? {
                Some(character) => character,
                None => {
                    return Err(self.diagnostic(
                        FormulaDiagnosticCode::Syntax,
                        span,
                        "Expected a delimiter after \\left or \\right",
                    ));
                }
            }
        };
        if character == '.' {
            return Ok(None);
        }
        let valid = if matches!(character, '{' | '}') && !escaped {
            false
        } else if opening {
            matches!(character, '(' | '[' | '{' | '|')
        } else {
            matches!(character, ')' | ']' | '}' | '|')
        };
        if !valid {
            return Err(self.diagnostic(
                FormulaDiagnosticCode::Syntax,
                span,
                "Invalid opening or closing stretchable delimiter",
            ));
        }
        Ok(Some(character))
    }

    fn text(&mut self, depth: usize) -> Result<Node, FormulaDiagnostic> {
        self.check_depth(depth)?;
        self.whitespace()?;
        let opening_span = self.here();
        if self.peek() != Some('{') {
            return Err(self.diagnostic(
                FormulaDiagnosticCode::Syntax,
                opening_span,
                "\\text requires a braced plain text argument",
            ));
        }
        self.node()?;
        self.bump()?;
        let mut contents = String::new();
        loop {
            let span = self.here();
            let character = match self.peek() {
                None => {
                    return Err(self.diagnostic(
                        FormulaDiagnosticCode::Syntax,
                        opening_span,
                        "Unclosed \\text argument",
                    ));
                }
                Some('}') => {
                    self.bump()?;
                    break;
                }
                Some('{') => {
                    return Err(self.diagnostic(
                        FormulaDiagnosticCode::Syntax,
                        span,
                        "Use escaped braces in plain \\text content",
                    ));
                }
                Some('\\') => {
                    let (name, command_span) = self.command_name()?;
                    if name.chars().count() != 1 {
                        return Err(self.diagnostic(
                            FormulaDiagnosticCode::Unsupported,
                            command_span,
                            "Only character escapes are allowed inside \\text",
                        ));
                    }
                    match name.chars().next().and_then(symbols::escaped_character) {
                        Some(character) => character,
                        None => {
                            return Err(self.diagnostic(
                                FormulaDiagnosticCode::Unsupported,
                                command_span,
                                "Unsupported character escape inside \\text",
                            ));
                        }
                    }
                }
                Some(character) if character.is_control() => {
                    return Err(self.diagnostic(
                        FormulaDiagnosticCode::Syntax,
                        span,
                        "Control characters are not allowed inside \\text",
                    ));
                }
                Some(character) => {
                    self.bump()?;
                    character
                }
            };
            self.glyph()?;
            contents.push(character);
        }
        Ok(Node::Text(contents))
    }

    fn environment_name(&mut self) -> Result<&'a str, FormulaDiagnostic> {
        self.whitespace()?;
        let opening_span = self.here();
        if self.peek() != Some('{') {
            return Err(self.diagnostic(
                FormulaDiagnosticCode::Syntax,
                opening_span,
                "An environment name must be enclosed in braces",
            ));
        }
        self.bump()?;
        let start = self.position;
        while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            self.bump()?;
        }
        let end = self.position;
        if start == end || self.peek() != Some('}') {
            return Err(self.diagnostic(
                FormulaDiagnosticCode::Syntax,
                start..end,
                "Invalid or unclosed environment name",
            ));
        }
        self.bump()?;
        Ok(&self.source[start..end])
    }

    fn environment(
        &mut self,
        depth: usize,
        opening_span: Range<usize>,
    ) -> Result<Node, FormulaDiagnostic> {
        self.check_depth(depth)?;
        let name = self.environment_name()?;
        let kind = match name {
            "aligned" => LineKind::Aligned,
            "cases" => LineKind::Cases,
            _ => {
                return Err(self.diagnostic(
                    FormulaDiagnosticCode::Unsupported,
                    opening_span,
                    format!("Unsupported mathematics environment {}", short_name(name)),
                ));
            }
        };
        self.node()?;
        let mut rows = Vec::new();
        loop {
            self.whitespace()?;
            if self.at_command("end") {
                if rows.is_empty() {
                    return Err(self.diagnostic(
                        FormulaDiagnosticCode::Syntax,
                        self.here(),
                        "A mathematics environment requires at least one row",
                    ));
                }
                self.close_environment(name)?;
                break;
            }
            if self.peek().is_none() {
                return Err(self.diagnostic(
                    FormulaDiagnosticCode::Syntax,
                    opening_span,
                    "Unclosed mathematics environment",
                ));
            }
            if self.rows >= self.limits.max_rows {
                return Err(self.budget("row"));
            }
            self.rows += 1;
            let first = self.row(depth, Stop::Cell)?;
            if self.peek() != Some('&') {
                return Err(self.diagnostic(
                    FormulaDiagnosticCode::Syntax,
                    self.here(),
                    "Each aligned or cases row requires exactly two columns separated by &",
                ));
            }
            self.bump()?;
            let second = self.row(depth, Stop::Cell)?;
            // The row and node budgets have been checked before growing rows.
            rows.push([first, second]);
            self.whitespace()?;
            if self.source[self.position..].starts_with("\\\\") {
                self.command_name()?;
                continue;
            }
            if self.at_command("end") {
                self.close_environment(name)?;
                break;
            }
            return Err(self.diagnostic(
                FormulaDiagnosticCode::Syntax,
                self.here(),
                "Expected a row break or matching environment end; only two columns are supported",
            ));
        }
        Ok(Node::Lines { kind, rows })
    }

    fn close_environment(&mut self, expected: &str) -> Result<(), FormulaDiagnostic> {
        let (_, span) = self.command_name()?;
        let actual = self.environment_name()?;
        if actual != expected {
            return Err(self.diagnostic(
                FormulaDiagnosticCode::Syntax,
                span,
                format!(
                    "Environment end {} does not match {}",
                    short_name(actual),
                    short_name(expected)
                ),
            ));
        }
        Ok(())
    }
}
