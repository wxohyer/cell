//! 面向 EUI 的轻量 CSS 解析和级联实现。

use std::{collections::BTreeMap, fs, path::Path};

use crate::{DeclarativeError, UiElement};

mod authoring_shape;
use authoring_shape::{CssSpan, SelectorPart, visit_blocks, visit_declarations, visit_selector};
pub use authoring_shape::{
    StyleDeclarationShape, StyleMatchWork, StyleParseShape, StyleResolveShape, StyleSheetShape,
};

/// 主题语义令牌解析接口；由 `eui::style::Theme` 实现，使 `eui_declarative` 不依赖具体主题类型。
pub trait ThemeTokenResolver {
    fn resolve_token(&self, name: &str) -> Result<String, DeclarativeError>;
}

/// 默认深色主题令牌表，供 `StyleSheet::resolve` 在未显式传入 `Theme` 时使用。
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultThemeTokens;

impl ThemeTokenResolver for DefaultThemeTokens {
    fn resolve_token(&self, name: &str) -> Result<String, DeclarativeError> {
        let value = match name {
            "color.shell" => "#272F3E",
            "color.canvas" => "#15181E",
            "color.surface" => "#21252C",
            "color.elevated" => "#2D333D",
            "color.field" => "#191C23",
            "color.border" => "#393F4A",
            "color.text" => "#E8EDF5",
            "color.muted" => "#A7B2C2",
            "color.accent" => "#85B6FF",
            "color.on-accent" => "#101B2F",
            "color.success" => "#6DD4A6",
            "color.warning" => "#F2BF72",
            "color.danger" => "#FF858E",
            "metric.control-height-compact" => "28",
            "metric.control-height" => "32",
            "metric.control-height-emphasized" => "40",
            "metric.corner-radius" => "6",
            "metric.overlay-corner-radius" => "10",
            "metric.focus-ring-width" => "2",
            "metric.focus-ring-gap" => "2",
            "metric.spacing" => "8",
            "typography.text-size" => "14",
            "typography.text-line-height" => "1.5714285",
            "typography.paragraph-size" => "14",
            "typography.paragraph-line-height" => "1.5714285",
            "typography.title-1-size" => "38",
            "typography.title-2-size" => "30",
            "typography.title-3-size" => "24",
            "typography.title-4-size" => "20",
            "typography.title-5-size" => "16",
            "shadow.card-color" => "#00000038",
            "shadow.card-blur" => "16",
            "shadow.card-offset" => "0 4",
            "shadow.tooltip-color" => "#00000040",
            "shadow.tooltip-blur" => "12",
            "shadow.tooltip-offset" => "0 3",
            "shadow.popup-color" => "#00000054",
            "shadow.popup-blur" => "24",
            "shadow.popup-offset" => "0 6",
            "shadow.window-color" => "#00000060",
            "shadow.window-blur" => "32",
            "shadow.window-offset" => "0 12",
            _ => {
                return Err(DeclarativeError::Css(format!(
                    "unknown theme token '{name}'"
                )));
            }
        };
        Ok(value.to_owned())
    }
}

/// CSS 级联后字段的作者来源，用于区分继承、字面值和主题令牌。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum StyleSource {
    #[default]
    Inherited,
    Literal(String),
    ThemeToken(String),
}

impl StyleSource {
    /// 识别 token(...) 来源，其他输入作为去除首尾空白的字面值；此时不验证令牌名称。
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

    /// 按主题解析来源；继承返回 None，未知令牌报错，字面值原样返回。
    pub fn resolve(
        &self,
        theme: &impl ThemeTokenResolver,
    ) -> Result<Option<String>, DeclarativeError> {
        match self {
            Self::Inherited => Ok(None),
            Self::Literal(value) => Ok(Some(value.clone())),
            Self::ThemeToken(name) => theme.resolve_token(name).map(Some),
        }
    }
}

/// 级联后的样式值及各字段作者来源，供构建和主题重绑定复用。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResolvedStyle {
    properties: BTreeMap<String, String>,
    sources: BTreeMap<String, StyleSource>,
}

impl ResolvedStyle {
    /// 借用已经解析的样式字面值；缺失时返回 None，不在读取时重新解析令牌。
    pub fn get(&self, name: &str) -> Option<&str> {
        self.properties.get(name).map(String::as_str)
    }

    /// 读取当前主题下解析后的字段值集合。
    pub fn properties(&self) -> &BTreeMap<String, String> {
        &self.properties
    }

    /// 读取字段作者来源；未声明字段返回 Inherited。
    pub fn source(&self, name: &str) -> StyleSource {
        self.sources.get(name).cloned().unwrap_or_default()
    }

    /// 读取保留的字段来源集合，用于后续主题重算而非保存派生值。
    pub fn sources(&self) -> &BTreeMap<String, StyleSource> {
        &self.sources
    }

    /// 按指定主题解析全部字段来源，完整成功后返回值与来源；未知令牌不生成部分样式。
    pub fn from_sources(
        sources: BTreeMap<String, StyleSource>,
        theme: &impl ThemeTokenResolver,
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

    /// XML 样式属性按控件属性的相同规则覆盖 CSS，并保留表达式供后续主题重算。
    #[doc(hidden)]
    pub fn override_attribute(
        &mut self,
        name: &str,
        value: &str,
        theme: &impl ThemeTokenResolver,
    ) -> Result<(), DeclarativeError> {
        let source = StyleSource::parse(value);
        if let Some(value) = source.resolve(theme)? {
            self.properties.insert(name.to_owned(), value);
        }
        self.sources.insert(name.to_owned(), source);
        Ok(())
    }

    /// 显示文本属于作者字面数据，保留空白及形似 token 的内容。
    #[doc(hidden)]
    pub fn override_literal_attribute(&mut self, name: &str, value: &str) {
        self.properties.insert(name.to_owned(), value.to_owned());
        self.sources
            .insert(name.to_owned(), StyleSource::Literal(value.to_owned()));
    }
}

/// 支持类型、id 与 class 的已解析选择器，计算匹配与特异度。
#[derive(Clone, Debug)]
struct Selector {
    tag: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
}

impl Selector {
    /// 解析当前支持的类型、id 与 class 组合，拒绝未支持的选择器语法。
    fn parse(source: CssSpan<'_>) -> Result<Self, DeclarativeError> {
        let mut tag = None;
        let mut id = None;
        let mut classes = Vec::new();
        visit_selector(source, |part, value| {
            let value = value.to_text();
            match part {
                SelectorPart::Tag => tag = Some(value),
                SelectorPart::Id => id = Some(value),
                SelectorPart::Class => classes.push(value),
            }
            Ok(())
        })?;

        Ok(Self { tag, id, classes })
    }

    /// 返回 id、class、类型的特异度元组，供同一规则集稳定级联。
    fn specificity(&self) -> (usize, usize, usize) {
        (
            usize::from(self.id.is_some()),
            self.classes.len(),
            usize::from(self.tag.is_some()),
        )
    }

    /// 匹配当前元素的类型、id 和全部 class；不遍历祖先或后代节点。
    fn matches(&self, element: &UiElement) -> bool {
        self.matches_observing(element, |_| {})
    }

    /// The authoring counter and real resolver use this same borrowed matcher.
    /// Re-scanning borrowed class tokens avoids the former per-rule pointer Vec.
    fn matches_observing(
        &self,
        element: &UiElement,
        observe: impl FnMut(authoring_shape::MatchEvent),
    ) -> bool {
        self.matches_fields_observing(
            &element.tag,
            element.id(),
            element.attribute("class").unwrap_or(""),
            observe,
        )
    }

    fn matches_fields_observing(
        &self,
        candidate_tag: &str,
        candidate_id: Option<&str>,
        classes: &str,
        mut observe: impl FnMut(authoring_shape::MatchEvent),
    ) -> bool {
        if let Some(tag) = &self.tag {
            observe(authoring_shape::MatchEvent::Compare(
                tag.len(),
                candidate_tag.len(),
            ));
            if !tag.eq_ignore_ascii_case(candidate_tag) {
                return false;
            }
        }
        if let Some(id) = &self.id {
            let candidate = candidate_id;
            observe(authoring_shape::MatchEvent::Compare(
                id.len(),
                candidate.map_or(0, str::len),
            ));
            if candidate != Some(id.as_str()) {
                return false;
            }
        }
        self.classes.iter().all(|class| {
            observe(authoring_shape::MatchEvent::ClassScan(classes.len()));
            classes.split_ascii_whitespace().any(|candidate| {
                observe(authoring_shape::MatchEvent::Compare(
                    class.len(),
                    candidate.len(),
                ));
                candidate == class
            })
        })
    }
}

/// 单条 CSS 规则及源顺序，决定同特异度字段的覆盖次序。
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
    /// 解析轻量 CSS 规则、选择器与声明；任一语法错误不返回部分样式表，不执行控件工厂。
    pub fn parse(source: &str) -> Result<Self, DeclarativeError> {
        let source = strip_comments(source)?;
        let mut rules = Vec::new();
        let mut order = 0usize;
        visit_blocks(
            CssSpan::literal(&source),
            |selectors, declaration_source| {
                let declarations = parse_declaration_span(declaration_source)?;
                for selector in selectors.split(',') {
                    rules.push(StyleRule {
                        selector: Selector::parse(selector)?,
                        declarations: declarations.clone(),
                        order,
                    });
                    order += 1;
                }
                Ok(())
            },
        )?;

        Ok(Self { rules })
    }

    /// 读取 UTF-8 CSS 文件后走统一解析流程；读取与语法错误直接返回。
    pub fn load(path: impl AsRef<Path>) -> Result<Self, DeclarativeError> {
        Self::parse(&fs::read_to_string(path)?)
    }

    /// 使用默认主题执行同一规则级联；需要首帧自定义主题时调用 resolve_with_theme。
    pub fn resolve(&self, element: &UiElement) -> Result<ResolvedStyle, DeclarativeError> {
        self.resolve_with_theme(element, &DefaultThemeTokens)
    }

    /// 按特异度和出现顺序级联规则，再叠加行内 style 并解析主题令牌。
    /// 仅返回候选样式，不修改源元素或运行控件。
    pub fn resolve_with_theme(
        &self,
        element: &UiElement,
        theme: &impl ThemeTokenResolver,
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

/// 解析分号分隔的字段声明，同名字段以后者覆盖；非法声明返回语法错误。
fn parse_declarations(source: &str) -> Result<BTreeMap<String, String>, DeclarativeError> {
    parse_declaration_span(CssSpan::literal(source))
}

fn parse_declaration_span(
    source: CssSpan<'_>,
) -> Result<BTreeMap<String, String>, DeclarativeError> {
    let mut declarations = BTreeMap::new();
    visit_declarations(source, |name, value| {
        declarations.insert(name.to_ascii_lowercase_text(), value.to_text());
        Ok(())
    })?;
    Ok(declarations)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::UiDocument;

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
    fn resolves_semantic_color_and_metric_tokens_for_custom_theme_resolver() {
        struct LightStub;
        impl ThemeTokenResolver for LightStub {
            fn resolve_token(&self, name: &str) -> Result<String, DeclarativeError> {
                match name {
                    "color.on-accent" => Ok("#FFFFFF".into()),
                    "typography.title-3-size" => Ok("24".into()),
                    _ => Err(DeclarativeError::Css(format!(
                        "unknown theme token '{name}'"
                    ))),
                }
            }
        }
        let sheet = StyleSheet::parse(
            "Label { color: token(color.on-accent); font-size: token(typography.title-3-size); }",
        )
        .unwrap();
        let document = UiDocument::parse("<Label/>").unwrap();
        let style = sheet
            .resolve_with_theme(&document.root, &LightStub)
            .unwrap();
        assert_eq!(style.get("color"), Some("#FFFFFF"));
        assert_eq!(style.get("font-size"), Some("24"));
    }
}
