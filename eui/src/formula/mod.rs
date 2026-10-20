//! Bounded LaTeX mathematics for the native formula widget.
//!
//! Validation is independent of fonts, platform services and rendering. The
//! formula tree is derived data and deliberately remains internal to EUI.

use std::{fmt, ops::Range};

pub(crate) mod layout;
mod parser;
mod symbols;

/// The root mathematics style. This does not enable paragraph inline layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MathStyle {
    #[default]
    Display,
    Text,
}

/// Work budgets for parsing untrusted formula source.
///
/// Callers may tighten these limits. Larger values are clamped to the default
/// hard ceilings so that validation cannot accidentally enable unbounded work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FormulaLimits {
    pub max_source_bytes: usize,
    pub max_depth: usize,
    pub max_nodes: usize,
    pub max_tokens: usize,
    pub max_rows: usize,
    pub max_glyphs: usize,
}

impl Default for FormulaLimits {
    fn default() -> Self {
        Self {
            max_source_bytes: 8192,
            max_depth: 32,
            max_nodes: 2048,
            max_tokens: 2048,
            max_rows: 32,
            max_glyphs: 2048,
        }
    }
}

impl FormulaLimits {
    fn bounded(self) -> Self {
        let hard = Self::default();
        Self {
            max_source_bytes: self.max_source_bytes.min(hard.max_source_bytes),
            max_depth: self.max_depth.min(hard.max_depth),
            max_nodes: self.max_nodes.min(hard.max_nodes),
            max_tokens: self.max_tokens.min(hard.max_tokens),
            max_rows: self.max_rows.min(hard.max_rows),
            max_glyphs: self.max_glyphs.min(hard.max_glyphs),
        }
    }
}

/// Stable diagnostic categories shared by parsing, preparation and the widget.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FormulaDiagnosticCode {
    Syntax,
    Unsupported,
    Budget,
    MissingGlyph,
    Layout,
}

/// A bounded diagnostic whose span uses UTF-8 byte offsets into the source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormulaDiagnostic {
    pub code: FormulaDiagnosticCode,
    pub span: Range<usize>,
    pub message: String,
}

impl fmt::Display for FormulaDiagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} (bytes {}..{})",
            self.message, self.span.start, self.span.end
        )
    }
}

impl std::error::Error for FormulaDiagnostic {}

/// Validate a supported mathematics expression without consulting fonts or GPU.
///
/// Accepts mathematical contents without outer `$` or document wrappers. Empty
/// source is valid. Unsupported commands and exhausted budgets fail explicitly.
pub fn validate_formula_source(
    source: &str,
    limits: FormulaLimits,
) -> Result<(), FormulaDiagnostic> {
    parse_formula_source(source, limits).map(|_| ())
}

pub(crate) fn parse_formula_source(
    source: &str,
    limits: FormulaLimits,
) -> Result<Node, FormulaDiagnostic> {
    parser::parse(source, limits.bounded())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AtomClass {
    Ordinary,
    Binary,
    Relation,
    Open,
    Close,
    Punctuation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LineKind {
    Aligned,
    Cases,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Node {
    Row(Vec<Node>),
    Atom {
        character: char,
        class: AtomClass,
    },
    Text(String),
    /// Explicit spacing expressed in em, including the bounded negative `\!`.
    Space(f32),
    Upright(Box<Node>),
    Fraction {
        numerator: Box<Node>,
        denominator: Box<Node>,
        style: Option<MathStyle>,
    },
    Scripts {
        base: Box<Node>,
        superscript: Option<Box<Node>>,
        subscript: Option<Box<Node>>,
    },
    Sqrt(Box<Node>),
    Delimited {
        left: Option<char>,
        body: Box<Node>,
        right: Option<char>,
    },
    Lines {
        kind: LineKind,
        rows: Vec<[Node; 2]>,
    },
}
