//! 原生公式控件使用的有界 LaTeX 数学表达式。
//!
//! 验证独立于字体、平台服务与渲染。公式树属于派生数据，
//! 只保留在 EUI 内部。

use std::{fmt, ops::Range};

pub(crate) mod layout;
mod parser;
mod symbols;

/// 选择根数学表达式的排版样式，不启用段落行内布局。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MathStyle {
    #[default]
    Display,
    Text,
}

/// 约束不可信公式源码解析的各项工作预算。
///
/// 调用方可以收紧限额；更大的值会夹紧至默认硬上限，
/// 避免验证意外允许无界工作。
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
    /// 将调用方限额逐项收紧至默认硬上限，不扩大任何预算。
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

/// 解析、准备与控件共享的稳定诊断分类。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FormulaDiagnosticCode {
    Syntax,
    Unsupported,
    Budget,
    MissingGlyph,
    Layout,
}

/// 有界诊断，span 使用源码内的 UTF-8 字节偏移。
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

/// 验证受支持的数学表达式，不访问字体或 GPU。
///
/// 输入为不含外层 `$` 或文档包装的数学内容；空源码合法。
/// 不支持的命令与预算耗尽均显式返回错误。
pub fn validate_formula_source(
    source: &str,
    limits: FormulaLimits,
) -> Result<(), FormulaDiagnostic> {
    parse_formula_source(source, limits).map(|_| ())
}

/// 先夹紧工作预算，再解析内部公式树；不访问字体或平台服务。
pub(crate) fn parse_formula_source(
    source: &str,
    limits: FormulaLimits,
) -> Result<Node, FormulaDiagnostic> {
    parser::parse(source, limits.bounded())
}

/// 按数学语义对原子分类，供相邻原子的间距规则使用。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AtomClass {
    Ordinary,
    Binary,
    Relation,
    Open,
    Close,
    Punctuation,
}

/// 区分两列对齐与分段函数环境的排版规则。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LineKind {
    Aligned,
    Cases,
}

/// 保存受支持公式的内部派生语法树，不作为作者文档格式。
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Node {
    Row(Vec<Node>),
    Atom {
        character: char,
        class: AtomClass,
    },
    Text(String),
    /// 以 em 表示的显式间距，包含有界的负间距 `\!`。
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
