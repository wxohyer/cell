//! XML 文档解析层：把独立保存的 UI 文件转换为与具体控件无关的节点树。

use std::{collections::BTreeMap, fs, path::Path};

use quick_xml::{Reader, XmlVersion, events::Event};
use thiserror::Error;

#[doc(hidden)]
pub const MAX_DOCUMENT_NODES: usize = 10_000;
#[doc(hidden)]
pub const MAX_DOCUMENT_DEPTH: usize = 128;

/// 声明式 UI 在读取、解析或构建阶段产生的错误。
#[derive(Debug, Error)]
pub enum DeclarativeError {
    #[error("failed to read declarative UI file: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid UI XML: {0}")]
    Xml(String),
    #[error("invalid UI CSS: {0}")]
    Css(String),
    /// A pre-admission numeric visitor does not allocate a copy of bad input.
    #[error("invalid UI CSS: {0}")]
    CssQuote(&'static str),
    #[error("cannot build <{tag}>: {message}")]
    Build { tag: String, message: String },
    #[error("duplicate widget id '{0}'")]
    DuplicateId(String),
    #[error("duplicate source element key {0:?}")]
    DuplicateSourceKey(SourceElementKey),
    #[error("unknown widget type <{0}>")]
    UnknownWidget(String),
    #[error("widget descriptor <{0}> is already registered")]
    DuplicateWidgetDescriptor(String),
    #[error("invalid widget descriptor <{tag}>: {message}")]
    InvalidWidgetDescriptor { tag: String, message: String },
}

/// 源文档及其构建结果内的元素身份。
/// XML 解析按遍历顺序分配，也允许作者适配器提供；它不是 XML id 或持久领域对象 ID。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SourceElementKey(u64);

impl SourceElementKey {
    /// 创建新的源元素身份值；此值与运行 WidgetId 的命名空间独立。
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// 返回源元素身份的整数表示，不转换为运行 WidgetId。
    pub const fn value(self) -> u64 {
        self.0
    }
}

/// 与具体 Widget 实现无关的 XML 元素节点。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiElement {
    /// 构建来源身份，与作者名称及 XML 属性独立。
    pub source_key: Option<SourceElementKey>,
    pub tag: String,
    pub attributes: BTreeMap<String, String>,
    pub children: Vec<UiElement>,
    pub text: String,
}

impl UiElement {
    /// 借用指定 XML 属性；缺少字段返回 None，不应用样式或默认值。
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.get(name).map(String::as_str)
    }

    /// 读取原始 id 属性，尚未建立运行控件身份。
    pub fn id(&self) -> Option<&str> {
        self.attribute("id")
    }

    /// 按空白分隔 class 属性；不解析后代选择器或创建样式规则。
    pub fn classes(&self) -> impl Iterator<Item = &str> {
        self.attribute("class")
            .into_iter()
            .flat_map(|classes| classes.split_ascii_whitespace())
    }
}

/// 恰好包含一个根元素的 XML UI 文档。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiDocument {
    pub root: UiElement,
}

impl UiDocument {
    /// 解析内存中的 XML；一个文档必须恰好包含一个根元素。
    pub fn parse(source: &str) -> Result<Self, DeclarativeError> {
        let mut count = 0usize;
        let mut root = parse_root_element(source, &mut count, 0)?;
        assign_source_keys(&mut root)?;
        Ok(Self { root })
    }

    /// 解析内存中的 XML 并展开 `<Include src="..."/>` 片段，统一执行节点数、深度与循环引用预算。
    pub fn parse_with_includes<F>(source: &str, mut resolver: F) -> Result<Self, DeclarativeError>
    where
        F: FnMut(&str) -> Result<String, String>,
    {
        let mut count = 0usize;
        let mut root = parse_root_element(source, &mut count, 0)?;
        let mut active_stack = Vec::<String>::new();
        expand_includes(&mut root, &mut resolver, &mut active_stack, &mut count, 0)?;
        assign_source_keys(&mut root)?;
        Ok(Self { root })
    }

    /// 从路径读取 UTF-8 XML 后执行同一解析；文件读取和解析错误均向调用方返回。
    pub fn load(path: impl AsRef<Path>) -> Result<Self, DeclarativeError> {
        Self::parse(&fs::read_to_string(path)?)
    }
}

fn xml_position(source: &str, byte_offset: usize) -> (usize, usize) {
    let clamped = byte_offset.min(source.len());
    let mut line = 1usize;
    let mut col = 1usize;
    for ch in source[..clamped].chars() {
        if ch == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

fn xml_error_at(source: &str, reader: &Reader<&[u8]>, message: impl std::fmt::Display) -> DeclarativeError {
    let pos = reader.buffer_position() as usize;
    let (line, col) = xml_position(source, pos);
    DeclarativeError::Xml(format!("line {line}, col {col}: {message}"))
}

fn parse_root_element(
    source: &str,
    element_count: &mut usize,
    base_depth: usize,
) -> Result<UiElement, DeclarativeError> {
    let mut reader = Reader::from_str(source);
    reader.config_mut().trim_text(false);
    let mut stack = Vec::<UiElement>::new();
    let mut root = None;

    loop {
        match reader.read_event() {
            Ok(Event::Start(event)) => {
                check_parse_budget(*element_count, base_depth + stack.len())?;
                *element_count += 1;
                stack.push(
                    parse_element(&reader, &event)
                        .map_err(|err| xml_error_at(source, &reader, err))?,
                );
            }
            Ok(Event::Empty(event)) => {
                check_parse_budget(*element_count, base_depth + stack.len())?;
                *element_count += 1;
                let element = parse_element(&reader, &event)
                    .map_err(|err| xml_error_at(source, &reader, err))?;
                append_element(&mut stack, &mut root, element)
                    .map_err(|err| xml_error_at(source, &reader, err))?;
            }
            Ok(Event::Text(event)) => {
                let decoded = event
                    .decode()
                    .map_err(|error| xml_error_at(source, &reader, error))?;
                let unescaped = quick_xml::escape::unescape(&decoded)
                    .map_err(|error| xml_error_at(source, &reader, error))?;
                append_text(&mut stack, &unescaped)
                    .map_err(|err| xml_error_at(source, &reader, err))?;
            }
            Ok(Event::GeneralRef(event)) => {
                let reference = event
                    .decode()
                    .map_err(|error| xml_error_at(source, &reader, error))?;
                let resolved = resolve_reference(&reference)
                    .map_err(|err| xml_error_at(source, &reader, err))?;
                append_text(&mut stack, &resolved)
                    .map_err(|err| xml_error_at(source, &reader, err))?;
            }
            Ok(Event::End(event)) => {
                let Some(mut element) = stack.pop() else {
                    return Err(xml_error_at(source, &reader, "unexpected closing tag"));
                };
                element.text = element.text.trim().to_string();
                let closing = String::from_utf8_lossy(event.name().as_ref()).into_owned();
                if element.tag != closing {
                    return Err(xml_error_at(
                        source,
                        &reader,
                        format!(
                            "closing tag </{closing}> does not match <{}>",
                            element.tag
                        ),
                    ));
                }
                append_element(&mut stack, &mut root, element)
                    .map_err(|err| xml_error_at(source, &reader, err))?;
            }
            Ok(Event::Eof) => break,
            Ok(Event::Decl(_) | Event::Comment(_) | Event::CData(_) | Event::DocType(_)) => {}
            Ok(_) => {}
            Err(error) => return Err(xml_error_at(source, &reader, error)),
        }
    }

    if !stack.is_empty() {
        return Err(xml_error_at(source, &reader, "unclosed element"));
    }
    root.ok_or_else(|| DeclarativeError::Xml("document has no root element".into()))
}

fn expand_includes<F>(
    element: &mut UiElement,
    resolver: &mut F,
    active_stack: &mut Vec<String>,
    element_count: &mut usize,
    depth: usize,
) -> Result<(), DeclarativeError>
where
    F: FnMut(&str) -> Result<String, String>,
{
    if depth > MAX_DOCUMENT_DEPTH {
        return Err(DeclarativeError::Xml(
            "document node/depth budget exceeded".into(),
        ));
    }
    if element.tag == "Include" {
        if !element.children.is_empty() || !element.text.trim().is_empty() {
            return Err(DeclarativeError::Xml(
                "<Include> must be an empty element without children or text".into(),
            ));
        }
        let src = element
            .attribute("src")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| DeclarativeError::Xml("<Include> requires a non-empty 'src' attribute".into()))?
            .to_owned();
        if active_stack.iter().any(|existing| existing == &src) {
            return Err(DeclarativeError::Xml(format!(
                "cyclic <Include> detected for '{src}'"
            )));
        }
        let fragment = resolver(&src).map_err(|message| {
            DeclarativeError::Xml(format!("failed to resolve <Include src=\"{src}\">: {message}"))
        })?;
        // 占位 <Include> 节点将被展开后的真实根节点替换，回收其 1 个节点计数。
        *element_count = element_count.saturating_sub(1);
        let mut included = parse_root_element(&fragment, element_count, depth)?;
        active_stack.push(src);
        let result = expand_includes(&mut included, resolver, active_stack, element_count, depth);
        active_stack.pop();
        result?;
        *element = included;
        return Ok(());
    }
    for child in &mut element.children {
        expand_includes(child, resolver, active_stack, element_count, depth + 1)?;
    }
    Ok(())
}

fn assign_source_keys(root: &mut UiElement) -> Result<(), DeclarativeError> {
    let mut next_key = 0u64;
    let mut pending = vec![root];
    while let Some(element) = pending.pop() {
        element.source_key = Some(SourceElementKey::new(next_key));
        next_key = next_key
            .checked_add(1)
            .ok_or_else(|| DeclarativeError::Xml("source element key space exhausted".into()))?;
        pending.extend(element.children.iter_mut().rev());
    }
    Ok(())
}

/// 在接受新节点前检查节点数和栈深度，防止外部 XML 无界展开。
fn check_parse_budget(count: usize, depth: usize) -> Result<(), DeclarativeError> {
    if count >= MAX_DOCUMENT_NODES || depth > MAX_DOCUMENT_DEPTH {
        return Err(DeclarativeError::Xml(
            "document node/depth budget exceeded".into(),
        ));
    }
    Ok(())
}

/// 把起始标签转换为源元素，解码属性并拒绝重复属性；不分配运行 WidgetId。
fn parse_element(
    reader: &Reader<&[u8]>,
    event: &quick_xml::events::BytesStart<'_>,
) -> Result<UiElement, DeclarativeError> {
    let tag = String::from_utf8_lossy(event.name().as_ref()).into_owned();
    let mut attributes = BTreeMap::new();
    for attribute in event.attributes() {
        let attribute = attribute.map_err(|error| DeclarativeError::Xml(error.to_string()))?;
        let key = String::from_utf8_lossy(attribute.key.as_ref()).into_owned();
        let value = attribute
            .decoded_and_normalized_value(XmlVersion::Implicit1_0, reader.decoder())
            .map_err(|error| DeclarativeError::Xml(error.to_string()))?
            .into_owned();
        attributes.insert(key, value);
    }
    Ok(UiElement {
        source_key: None,
        tag,
        attributes,
        children: Vec::new(),
        text: String::new(),
    })
}

/// 把已解码文字追加到当前元素；根外非空白文字视为错误。
fn append_text(stack: &mut [UiElement], text: &str) -> Result<(), DeclarativeError> {
    if let Some(element) = stack.last_mut() {
        element.text.push_str(text);
    } else if !text.trim().is_empty() {
        return Err(DeclarativeError::Xml(
            "text is not allowed outside the root element".into(),
        ));
    }
    Ok(())
}

/// 仅解析 XML 预定义实体和合法 Unicode 数值引用；未知实体报错，不展开外部资源。
fn resolve_reference(reference: &str) -> Result<String, DeclarativeError> {
    if let Some(value) = quick_xml::escape::resolve_predefined_entity(reference) {
        return Ok(value.to_string());
    }
    let codepoint = if let Some(hex) = reference.strip_prefix("#x") {
        u32::from_str_radix(hex, 16).ok()
    } else if let Some(decimal) = reference.strip_prefix('#') {
        decimal.parse::<u32>().ok()
    } else {
        None
    };
    codepoint
        .and_then(char::from_u32)
        .map(|character| character.to_string())
        .ok_or_else(|| DeclarativeError::Xml(format!("unknown entity reference '&{reference};'")))
}

/// 将已闭合元素挂到父节点或设置唯一文档根；拒绝第二个根。
fn append_element(
    stack: &mut [UiElement],
    root: &mut Option<UiElement>,
    element: UiElement,
) -> Result<(), DeclarativeError> {
    if let Some(parent) = stack.last_mut() {
        parent.children.push(element);
    } else if root.replace(element).is_some() {
        return Err(DeclarativeError::Xml(
            "document must contain exactly one root element".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_attributes_children_and_escaped_text() {
        let document =
            UiDocument::parse(r#"<Panel id="root"><Label class="title">A &amp; B</Label></Panel>"#)
                .unwrap();
        assert_eq!(document.root.tag, "Panel");
        assert_eq!(document.root.id(), Some("root"));
        assert_eq!(document.root.children[0].text, "A & B");
        assert_eq!(
            document.root.children[0].classes().collect::<Vec<_>>(),
            ["title"]
        );

        let compact = UiDocument::parse("<Label>A&amp;B</Label>").unwrap();
        assert_eq!(compact.root.text, "A&B");
    }

    #[test]
    fn rejects_multiple_roots() {
        assert!(UiDocument::parse("<Panel/><Panel/>").is_err());
    }

    #[test]
    fn parse_with_includes_expands_nested_fragments() {
        let doc = UiDocument::parse_with_includes(
            r#"<Panel id="root"><Include src="part/a.xml"/></Panel>"#,
            |src| match src {
                "part/a.xml" => Ok(r#"<VBox><Include src="part/b.xml"/></VBox>"#.into()),
                "part/b.xml" => Ok(r#"<Label id="leaf">Hello</Label>"#.into()),
                other => Err(format!("missing {other}")),
            },
        )
        .unwrap();
        assert_eq!(doc.root.tag, "Panel");
        assert_eq!(doc.root.children.len(), 1);
        assert_eq!(doc.root.children[0].tag, "VBox");
        assert_eq!(doc.root.children[0].children[0].id(), Some("leaf"));
        assert_eq!(doc.root.children[0].children[0].text, "Hello");
    }

    #[test]
    fn parse_with_includes_rejects_cycles() {
        let err = UiDocument::parse_with_includes(
            r#"<Panel><Include src="a.xml"/></Panel>"#,
            |src| match src {
                "a.xml" => Ok(r#"<VBox><Include src="b.xml"/></VBox>"#.into()),
                "b.xml" => Ok(r#"<HBox><Include src="a.xml"/></HBox>"#.into()),
                other => Err(format!("missing {other}")),
            },
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("cyclic <Include>"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn xml_errors_report_line_and_column_span() {
        let xml = "<Panel>\n  <Button>\n  </Label>\n</Panel>";
        let err = UiDocument::parse(xml).unwrap_err();
        let message = err.to_string();
        assert!(
            message.contains("line 3"),
            "expected line 3 in XML error, got: {message}"
        );
        assert!(
            message.contains("col "),
            "expected column info in XML error, got: {message}"
        );
    }
}
