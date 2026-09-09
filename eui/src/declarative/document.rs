//! XML 文档解析层：把独立保存的 UI 文件转换为与具体控件无关的节点树。

use std::{collections::BTreeMap, fs, path::Path};

use quick_xml::{Reader, XmlVersion, events::Event};
use thiserror::Error;

pub(super) const MAX_DOCUMENT_NODES: usize = 10_000;
pub(super) const MAX_DOCUMENT_DEPTH: usize = 128;

/// 声明式 UI 在读取、解析或构建阶段产生的错误。
#[derive(Debug, Error)]
pub enum DeclarativeError {
    #[error("failed to read declarative UI file: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid UI XML: {0}")]
    Xml(String),
    #[error("invalid UI CSS: {0}")]
    Css(String),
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

/// Opaque element identity within a source document and its builds.
///
/// XML parsing assigns traversal-order keys; authoring adapters may assign their
/// own values. A key is not an XML id or a persistent domain object identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SourceElementKey(u64);

impl SourceElementKey {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn value(self) -> u64 {
        self.0
    }
}

/// 与具体 Widget 实现无关的 XML 元素节点。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiElement {
    /// Build provenance, kept separate from author names and XML attributes.
    pub source_key: Option<SourceElementKey>,
    pub tag: String,
    pub attributes: BTreeMap<String, String>,
    pub children: Vec<UiElement>,
    pub text: String,
}

impl UiElement {
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.get(name).map(String::as_str)
    }

    pub fn id(&self) -> Option<&str> {
        self.attribute("id")
    }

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
        let mut reader = Reader::from_str(source);
        reader.config_mut().trim_text(false);
        let mut stack = Vec::<UiElement>::new();
        let mut root = None;
        let mut element_count = 0usize;

        loop {
            match reader.read_event() {
                Ok(Event::Start(event)) => {
                    check_parse_budget(element_count, stack.len())?;
                    element_count += 1;
                    stack.push(parse_element(&reader, &event)?);
                }
                Ok(Event::Empty(event)) => {
                    check_parse_budget(element_count, stack.len())?;
                    element_count += 1;
                    let element = parse_element(&reader, &event)?;
                    append_element(&mut stack, &mut root, element)?;
                }
                Ok(Event::Text(event)) => {
                    let decoded = event
                        .decode()
                        .map_err(|error| DeclarativeError::Xml(error.to_string()))?;
                    let unescaped = quick_xml::escape::unescape(&decoded)
                        .map_err(|error| DeclarativeError::Xml(error.to_string()))?;
                    append_text(&mut stack, &unescaped)?;
                }
                Ok(Event::GeneralRef(event)) => {
                    let reference = event
                        .decode()
                        .map_err(|error| DeclarativeError::Xml(error.to_string()))?;
                    let resolved = resolve_reference(&reference)?;
                    append_text(&mut stack, &resolved)?;
                }
                Ok(Event::End(event)) => {
                    let Some(mut element) = stack.pop() else {
                        return Err(DeclarativeError::Xml("unexpected closing tag".into()));
                    };
                    element.text = element.text.trim().to_string();
                    let closing = String::from_utf8_lossy(event.name().as_ref()).into_owned();
                    if element.tag != closing {
                        return Err(DeclarativeError::Xml(format!(
                            "closing tag </{closing}> does not match <{}>",
                            element.tag
                        )));
                    }
                    append_element(&mut stack, &mut root, element)?;
                }
                Ok(Event::Eof) => break,
                Ok(Event::Decl(_) | Event::Comment(_) | Event::CData(_) | Event::DocType(_)) => {}
                Ok(_) => {}
                Err(error) => return Err(DeclarativeError::Xml(error.to_string())),
            }
        }

        if !stack.is_empty() {
            return Err(DeclarativeError::Xml("unclosed element".into()));
        }
        let mut root =
            root.ok_or_else(|| DeclarativeError::Xml("document has no root element".into()))?;
        let mut next_key = 0u64;
        let mut pending = vec![&mut root];
        while let Some(element) = pending.pop() {
            element.source_key = Some(SourceElementKey::new(next_key));
            next_key = next_key.checked_add(1).ok_or_else(|| {
                DeclarativeError::Xml("source element key space exhausted".into())
            })?;
            pending.extend(element.children.iter_mut().rev());
        }
        Ok(Self { root })
    }

    pub fn load(path: impl AsRef<Path>) -> Result<Self, DeclarativeError> {
        Self::parse(&fs::read_to_string(path)?)
    }
}

fn check_parse_budget(count: usize, depth: usize) -> Result<(), DeclarativeError> {
    if count >= MAX_DOCUMENT_NODES || depth > MAX_DOCUMENT_DEPTH {
        return Err(DeclarativeError::Xml(
            "document node/depth budget exceeded".into(),
        ));
    }
    Ok(())
}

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
}
