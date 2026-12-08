//! 面向 EUI 的轻量 XML/CSS 解析、级联与作者校验形态层。
//!
//! 本 crate 隔离了 `quick-xml` 文档解析、CSS 规则/选择器级联以及预准入作者校验统计，
//! 不依赖任何具体 Widget 实现或图形/字体后端。

mod authoring_fields;
mod document;
mod style_sheet;

pub use authoring_fields::AuthoringFieldSources;
#[doc(hidden)]
pub use document::{MAX_DOCUMENT_DEPTH, MAX_DOCUMENT_NODES};
pub use document::{DeclarativeError, SourceElementKey, UiDocument, UiElement};
pub use style_sheet::{
    DefaultThemeTokens, ResolvedStyle, StyleDeclarationShape, StyleMatchWork, StyleParseShape,
    StyleResolveShape, StyleSheet, StyleSheetShape, StyleSource, ThemeTokenResolver,
};

/// 解析数字标签格式串中的小数位数（支持 `0.00`、`#.##`、`%.2f` 等）。
pub fn label_format_precision(format: &str) -> Option<usize> {
    if let Some(percent) = format.rfind('%')
        && let Some(dot) = format[percent..].find('.')
    {
        let tail = &format[percent + dot + 1..];
        let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 {
            return tail[..digits].parse().ok();
        }
    }
    let dot = format.rfind('.')?;
    let digits = format[dot + 1..]
        .chars()
        .take_while(|ch| *ch == '0' || *ch == '#')
        .count();
    (digits > 0).then_some(digits)
}
