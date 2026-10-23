//! 面向 EUI 的轻量 CSS 解析和级联实现。

use std::{collections::BTreeMap, fs, path::Path};

use crate::style::Theme;

use super::{DeclarativeError, UiElement};

/// Origin of one effective declarative field after CSS cascading.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum StyleSource {
    #[default]
    Inherited,
    Literal(String),
    ThemeToken(String),
}

impl StyleSource {
    pub fn parse(value: &str) -> Self {
        let value = value.trim();
        match value
            .strip_prefix("token(")
            .and_then(|value| value.strip_suffix(')'))
        {
            Some(name) => Self::ThemeToken(name.trim().to_owned()),
            None => Self::Literal(value.to_owned()),
        }
    }

    pub fn resolve(&self, theme: &Theme) -> Result<Option<String>, DeclarativeError> {
        match self {
            Self::Inherited => Ok(None),
            Self::Literal(value) => Ok(Some(value.clone())),
            Self::ThemeToken(name) => {
                resolve_theme_token(&format!("token({name})"), theme).map(Some)
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResolvedStyle {
    properties: BTreeMap<String, String>,
    sources: BTreeMap<String, StyleSource>,
}

impl ResolvedStyle {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.properties.get(name).map(String::as_str)
    }

    pub fn properties(&self) -> &BTreeMap<String, String> {
        &self.properties
    }

    pub fn source(&self, name: &str) -> StyleSource {
        self.sources.get(name).cloned().unwrap_or_default()
    }

    pub fn sources(&self) -> &BTreeMap<String, StyleSource> {
        &self.sources
    }

    pub fn from_sources(
        sources: BTreeMap<String, StyleSource>,
        theme: &Theme,
    ) -> Result<Self, DeclarativeError> {
        let mut properties = BTreeMap::new();
        for (name, source) in &sources {
            if let Some(value) = source.resolve(theme)? {
                properties.insert(name.clone(), value);
            }
        }
        Ok(Self {
            properties,
            sources,
        })
    }

    /// XML style attributes have the same precedence over CSS as factory
    /// property lookups. Resolving preserves their expression for later themes.
    pub(crate) fn override_attribute(
        &mut self,
        name: &str,
        value: &str,
        theme: &Theme,
    ) -> Result<(), DeclarativeError> {
        let source = StyleSource::parse(value);
        if let Some(value) = source.resolve(theme)? {
            self.properties.insert(name.to_owned(), value);
        }
        self.sources.insert(name.to_owned(), source);
        Ok(())
    }

    /// Display text is literal author data: preserve whitespace and token-like text.
    pub(crate) fn override_literal_attribute(&mut self, name: &str, value: &str) {
        self.properties.insert(name.to_owned(), value.to_owned());
        self.sources
            .insert(name.to_owned(), StyleSource::Literal(value.to_owned()));
    }
}

#[derive(Clone, Debug)]
struct Selector {
    tag: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
}

impl Selector {
    fn parse(source: &str) -> Result<Self, DeclarativeError> {
        let source = source.trim();
        if source.is_empty() {
            return Err(DeclarativeError::Css("empty selector".into()));
        }
        if source.chars().any(char::is_whitespace) {
            return Err(DeclarativeError::Css(format!(
                "MVP selectors cannot contain descendants: '{source}'"
            )));
        }

        let mut tag = None;
        let mut id = None;
        let mut classes = Vec::new();
        let bytes = source.as_bytes();
        let mut cursor = 0;
        while cursor < bytes.len() && bytes[cursor] != b'.' && bytes[cursor] != b'#' {
            cursor += 1;
        }
        if cursor > 0 && &source[..cursor] != "*" {
            tag = Some(source[..cursor].to_string());
        }

        while cursor < bytes.len() {
            let marker = bytes[cursor];
            cursor += 1;
            let start = cursor;
            while cursor < bytes.len() && bytes[cursor] != b'.' && bytes[cursor] != b'#' {
                cursor += 1;
            }
            if start == cursor {
                return Err(DeclarativeError::Css(format!(
                    "invalid selector '{source}'"
                )));
            }
            let value = source[start..cursor].to_string();
            if marker == b'#' {
                if id.replace(value).is_some() {
                    return Err(DeclarativeError::Css(format!(
                        "selector '{source}' contains more than one id"
                    )));
                }
            } else {
                classes.push(value);
            }
        }

        Ok(Self { tag, id, classes })
    }

    fn specificity(&self) -> (usize, usize, usize) {
        (
            usize::from(self.id.is_some()),
            self.classes.len(),
            usize::from(self.tag.is_some()),
        )
    }

    fn matches(&self, element: &UiElement) -> bool {
        if let Some(tag) = &self.tag
            && !tag.eq_ignore_ascii_case(&element.tag)
        {
            return false;
        }
        if let Some(id) = &self.id
            && element.id() != Some(id.as_str())
        {
            return false;
        }
        let element_classes = element.classes().collect::<Vec<_>>();
        self.classes
            .iter()
            .all(|class| element_classes.iter().any(|candidate| *candidate == class))
    }
}

#[derive(Clone, Debug)]
struct StyleRule {
    selector: Selector,
    declarations: BTreeMap<String, String>,
    order: usize,
}

/// EUI 使用的最小 CSS：支持类型、`.class`、`#id` 和组合选择器。
/// 属性按选择器特异度和出现顺序级联，行内 `style` 的优先级最高。
#[derive(Clone, Debug, Default)]
pub struct StyleSheet {
    rules: Vec<StyleRule>,
}

impl StyleSheet {
    pub fn parse(source: &str) -> Result<Self, DeclarativeError> {
        let source = strip_comments(source)?;
        let mut rules = Vec::new();
        let mut rest = source.as_str();
        let mut order = 0usize;

        while !rest.trim().is_empty() {
            let Some(open) = rest.find('{') else {
                return Err(DeclarativeError::Css("missing '{'".into()));
            };
            let Some(close_relative) = rest[open + 1..].find('}') else {
                return Err(DeclarativeError::Css("missing '}'".into()));
            };
            let close = open + 1 + close_relative;
            let selectors = rest[..open].trim();
            let declarations = parse_declarations(&rest[open + 1..close])?;
            for selector in selectors.split(',') {
                rules.push(StyleRule {
                    selector: Selector::parse(selector)?,
                    declarations: declarations.clone(),
                    order,
                });
                order += 1;
            }
            rest = &rest[close + 1..];
        }

        Ok(Self { rules })
    }

    pub fn load(path: impl AsRef<Path>) -> Result<Self, DeclarativeError> {
        Self::parse(&fs::read_to_string(path)?)
    }

    pub fn resolve(&self, element: &UiElement) -> Result<ResolvedStyle, DeclarativeError> {
        self.resolve_with_theme(element, &Theme::default())
    }

    pub fn resolve_with_theme(
        &self,
        element: &UiElement,
        theme: &Theme,
    ) -> Result<ResolvedStyle, DeclarativeError> {
        let mut matches = self
            .rules
            .iter()
            .filter(|rule| rule.selector.matches(element))
            .collect::<Vec<_>>();
        matches.sort_by_key(|rule| (rule.selector.specificity(), rule.order));

        let mut properties = BTreeMap::new();
        for rule in matches {
            properties.extend(rule.declarations.clone());
        }
        if let Some(inline) = element.attribute("style") {
            properties.extend(parse_declarations(inline)?);
        }
        ResolvedStyle::from_sources(
            properties
                .into_iter()
                .map(|(name, value)| (name, StyleSource::parse(&value)))
                .collect(),
            theme,
        )
    }
}

fn resolve_theme_token(value: &str, theme: &Theme) -> Result<String, DeclarativeError> {
    let value = value.trim();
    let Some(name) = value
        .strip_prefix("token(")
        .and_then(|value| value.strip_suffix(')'))
        .map(str::trim)
    else {
        return Ok(value.to_owned());
    };
    let palette = theme.palette;
    let color = match name {
        "color.canvas" => Some(palette.canvas),
        "color.surface" => Some(palette.surface),
        "color.elevated" => Some(palette.elevated),
        "color.field" => Some(palette.field),
        "color.border" => Some(palette.border),
        "color.text" => Some(palette.text),
        "color.muted" => Some(palette.muted),
        "color.accent" => Some(palette.accent),
        "color.on-accent" => Some(palette.on_accent),
        "color.success" => Some(palette.success),
        "color.warning" => Some(palette.warning),
        "color.danger" => Some(palette.danger),
        _ => None,
    };
    if let Some(color) = color {
        let [red, green, blue, alpha] = color.to_rgba();
        return Ok(if alpha == u8::MAX {
            format!("#{red:02X}{green:02X}{blue:02X}")
        } else {
            format!("#{red:02X}{green:02X}{blue:02X}{alpha:02X}")
        });
    }
    let number = match name {
        "metric.control-height-compact" => Some(theme.metrics.control_height_compact),
        "metric.control-height" => Some(theme.metrics.control_height),
        "metric.control-height-emphasized" => Some(theme.metrics.control_height_emphasized),
        "metric.corner-radius" => Some(theme.metrics.corner_radius),
        "metric.overlay-corner-radius" => Some(theme.metrics.overlay_corner_radius),
        "metric.focus-ring-width" => Some(theme.metrics.focus_ring_width),
        "metric.focus-ring-gap" => Some(theme.metrics.focus_ring_gap),
        "metric.spacing" => Some(theme.metrics.spacing),
        "typography.text-size" => Some(theme.typography.text.font_size),
        "typography.text-line-height" => Some(theme.typography.text.line_height),
        "typography.paragraph-size" => Some(theme.typography.paragraph.font_size),
        "typography.paragraph-line-height" => Some(theme.typography.paragraph.line_height),
        "typography.title-1-size" => Some(theme.typography.title(1).font_size),
        "typography.title-2-size" => Some(theme.typography.title(2).font_size),
        "typography.title-3-size" => Some(theme.typography.title(3).font_size),
        "typography.title-4-size" => Some(theme.typography.title(4).font_size),
        "typography.title-5-size" => Some(theme.typography.title(5).font_size),
        _ => None,
    };
    number
        .map(|value| value.to_string())
        .ok_or_else(|| DeclarativeError::Css(format!("unknown theme token '{name}'")))
}

fn strip_comments(source: &str) -> Result<String, DeclarativeError> {
    let mut result = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(start) = rest.find("/*") {
        result.push_str(&rest[..start]);
        let after_start = &rest[start + 2..];
        let Some(end) = after_start.find("*/") else {
            return Err(DeclarativeError::Css("unterminated comment".into()));
        };
        rest = &after_start[end + 2..];
    }
    result.push_str(rest);
    Ok(result)
}

fn parse_declarations(source: &str) -> Result<BTreeMap<String, String>, DeclarativeError> {
    let mut declarations = BTreeMap::new();
    for declaration in source.split(';') {
        let declaration = declaration.trim();
        if declaration.is_empty() {
            continue;
        }
        let Some((name, value)) = declaration.split_once(':') else {
            return Err(DeclarativeError::Css(format!(
                "invalid declaration '{declaration}'"
            )));
        };
        let name = name.trim().to_ascii_lowercase();
        let value = value.trim();
        if name.is_empty() || value.is_empty() {
            return Err(DeclarativeError::Css(format!(
                "invalid declaration '{declaration}'"
            )));
        }
        declarations.insert(name, value.to_string());
    }
    Ok(declarations)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::declarative::UiDocument;

    #[test]
    fn resolves_cascade_by_specificity_then_order() {
        let sheet = StyleSheet::parse(
            r#"
                Label { color: #111111; padding: 1; }
                .title { color: #222222; }
                Label.title { padding: 4; }
                #heading { color: #333333; }
            "#,
        )
        .unwrap();
        let document =
            UiDocument::parse(r#"<Label id="heading" class="title" style="padding: 8"/>"#).unwrap();
        let style = sheet.resolve(&document.root).unwrap();
        assert_eq!(style.get("color"), Some("#333333"));
        assert_eq!(style.get("padding"), Some("8"));
    }

    #[test]
    fn resolves_semantic_color_and_metric_tokens_for_the_selected_theme() {
        let sheet = StyleSheet::parse(
            "Label { color: token(color.on-accent); font-size: token(typography.title-3-size); }",
        )
        .unwrap();
        let document = UiDocument::parse("<Label/>").unwrap();
        let style = sheet
            .resolve_with_theme(&document.root, &Theme::light())
            .unwrap();
        assert_eq!(style.get("color"), Some("#FFFFFF"));
        assert_eq!(style.get("font-size"), Some("24"));
    }
}
