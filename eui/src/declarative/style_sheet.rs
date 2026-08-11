//! 面向 EUI 的轻量 CSS 解析和级联实现。

use std::{collections::BTreeMap, fs, path::Path};

use super::{DeclarativeError, UiElement};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResolvedStyle {
    properties: BTreeMap<String, String>,
}

impl ResolvedStyle {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.properties.get(name).map(String::as_str)
    }

    pub fn properties(&self) -> &BTreeMap<String, String> {
        &self.properties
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
        Ok(ResolvedStyle { properties })
    }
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
}
