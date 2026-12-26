//! The canonical UI author writer, shared by complete and immutable working roots.
//!
//! Encoding is an explicit O(body bytes) boundary. It borrows author data and does
//! not validate a tree, lower EUI, or copy a Blueprint attachment. Callers must
//! validate at their cold-open/save/export boundary or hold a validated root.
//!
//! Owning roots compose two independent current inputs at materialization: the
//! node iterator resolves accepted UI field overlays, while the optional Inline
//! definition resolves accepted embedded Blueprint overlays. Frozen document
//! metadata and the complete Slot remain borrowed. Neither input may come from
//! a stale owner root. The iterator must retain canonical persistent node order.
//! Hot field reads use typed roots directly; scalar byte accounting uses only
//! `replace_json_string_len`, never the complete writer or counting traversal.
use crate::{
    UiNodeId, UiPublicSlotId,
    behavior::{UiBehaviorResource, UiBehaviorTarget},
    layout_document::{ChildLink, LayoutDocument, UiLayoutNode},
    resource_instance::{UiConstructorProperty, UiPublicSlot},
};
use blueprint_definition::{BehaviorAttachment, BehaviorSource, BlueprintDefinition};
use eui::layout::LayoutError;
use serde::{Serialize, Serializer, ser::SerializeSeq};
use std::{collections::BTreeMap, io};

type Attachment = BehaviorAttachment<UiBehaviorResource, UiBehaviorTarget>;

// Keep this order equal to the strict decoder's ResourceDocument. These borrowed
// views are the only complete-document serialization rule; overlays supply nodes
// through the same sequence rather than producing an alternate JSON image.
#[derive(Serialize)]
#[serde(bound(serialize = "Nodes<I>: Serialize"))]
struct DocumentView<'a, I> {
    #[serde(skip_serializing_if = "slice_empty")]
    plot_curves: &'a [cell_ui::plot::PlotCurveBinding],
    #[serde(skip_serializing_if = "slice_empty")]
    property_bindings: &'a [cell_ui::binding::UiPropertyBinding],
    schema_id: &'a str,
    schema_version: u32,
    title: &'a str,
    root: UiNodeId,
    nodes: Nodes<I>,
    stylesheet: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    attachment: Option<AttachmentView<'a>>,
    public_slots: &'a BTreeMap<UiPublicSlotId, UiPublicSlot>,
}

fn slice_empty<T>(value: &&[T]) -> bool {
    value.is_empty()
}

struct Nodes<I>(I);
impl<'a, I> Serialize for Nodes<I>
where
    I: Iterator<Item = &'a UiLayoutNode> + Clone,
{
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let (min, max) = self.0.size_hint();
        let mut sequence = serializer.serialize_seq(max.filter(|max| *max == min))?;
        for node in self.0.clone() {
            sequence.serialize_element(&NodeView::from(node))?;
        }
        sequence.end()
    }
}

#[derive(Serialize)]
struct NodeView<'a> {
    id: UiNodeId,
    name: &'a str,
    visible: bool,
    children: &'a [ChildLink],
    content: ContentView<'a>,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum ContentView<'a> {
    Builtin {
        tag: &'a str,
        text: &'a str,
        attributes: &'a BTreeMap<String, String>,
    },
    ResourceInstance {
        instance: crate::UiInstanceId,
        resource: &'a UiBehaviorResource,
        properties: &'a BTreeMap<blueprint_definition::ExportId, UiConstructorProperty>,
    },
}

impl<'a> From<&'a UiLayoutNode> for NodeView<'a> {
    fn from(node: &'a UiLayoutNode) -> Self {
        Self {
            id: node.id,
            name: &node.name,
            visible: node.visible,
            children: &node.children,
            content: match &node.resource_instance {
                Some(instance) => ContentView::ResourceInstance {
                    instance: instance.instance,
                    resource: &instance.resource,
                    properties: &instance.properties,
                },
                None => ContentView::Builtin {
                    tag: &node.tag,
                    text: &node.text,
                    attributes: &node.attributes,
                },
            },
        }
    }
}

#[derive(Serialize)]
struct AttachmentView<'a> {
    slot_id: blueprint_definition::BehaviorSlotId,
    source: SourceView<'a>,
    slot: &'a blueprint_definition::BehaviorSlot<UiBehaviorResource, UiBehaviorTarget>,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum SourceView<'a> {
    Inline {
        definition: &'a BlueprintDefinition,
    },
    Shared {
        resource: &'a UiBehaviorResource,
        definition: blueprint_definition::DefinitionId,
    },
}

fn document_view<'a, I>(
    document: &'a LayoutDocument,
    nodes: I,
    attachment: Option<&'a Attachment>,
    definition: Option<&'a BlueprintDefinition>,
) -> Result<DocumentView<'a, I>, LayoutError> {
    let attachment = match attachment {
        Some(attachment) => {
            let source = match (&attachment.source, definition) {
                (BehaviorSource::Inline { definition: base }, replacement) => {
                    let definition = replacement.unwrap_or(base);
                    if definition.id != base.id {
                        return Err(codec_error("inline definition identity differs"));
                    }
                    SourceView::Inline { definition }
                }
                (
                    BehaviorSource::Shared {
                        resource,
                        definition,
                    },
                    None,
                ) => SourceView::Shared {
                    resource,
                    definition: *definition,
                },
                (BehaviorSource::Shared { .. }, Some(_)) => {
                    return Err(codec_error("cannot replace a shared definition inline"));
                }
            };
            Some(AttachmentView {
                slot_id: attachment.slot_id,
                source,
                slot: &attachment.slot,
            })
        }
        None if definition.is_some() => return Err(codec_error("inline attachment missing")),
        None => None,
    };
    Ok(DocumentView {
        plot_curves: &document.plot_curves,
        property_bindings: &document.property_bindings,
        schema_id: &document.schema_id,
        schema_version: document.schema_version,
        title: &document.title,
        root: document.root,
        nodes: Nodes(nodes),
        stylesheet: &document.stylesheet,
        attachment,
        public_slots: &document.public_slots,
    })
}

/// Contribution of one member of the non-empty canonical nodes array. Each
/// row includes its separator, including for the first row (which cancels out
/// in a size delta since every valid UI retains its root).
pub(crate) fn node_member_bytes(node: &UiLayoutNode) -> Result<usize, LayoutError> {
    node_view_bytes(NodeView::from(node))
}

pub(crate) fn node_fields_bytes(node: &UiLayoutNode) -> Result<usize, LayoutError> {
    let mut view = NodeView::from(node);
    view.children = &[];
    node_view_bytes(view)
}
fn node_view_bytes(view: NodeView<'_>) -> Result<usize, LayoutError> {
    struct Count {
        bytes: usize,
        lines: usize,
    }
    impl io::Write for Count {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.bytes += data.len();
            self.lines += data.iter().filter(|&&byte| byte == b'\n').count();
            Ok(data.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count { bytes: 0, lines: 0 };
    serde_json::to_writer_pretty(&mut count, &view).map_err(|e| codec_error(e.to_string()))?;
    Ok(count.bytes + 4 * count.lines + 6)
}

/// Includes the complete key, indentation and following comma of the optional
/// attachment field. The value is measured at its depth under the document.
pub(crate) fn empty_slot_bytes() -> Result<u64, cell_project::ProjectCommandError> {
    let slot =
        blueprint_definition::BehaviorSlot::<UiBehaviorResource, UiBehaviorTarget>::default();
    let bytes = serde_json::to_vec_pretty(&slot).map_err(crate::property_effect::invalid)?;
    Ok((bytes.len() + 4 * bytes.iter().filter(|&&b| b == b'\n').count()) as u64)
}
pub(crate) fn attachment_member_bytes(a: &Attachment) -> Result<usize, LayoutError> {
    let bytes = serde_json::to_vec_pretty(a).map_err(|e| codec_error(e.to_string()))?;
    Ok(b"\n  \"attachment\": ".len()
        + bytes.len()
        + 2 * bytes.iter().filter(|&&b| b == b'\n').count()
        + 1)
}
pub(crate) fn node_value(node: &UiLayoutNode) -> Result<serde_json::Value, LayoutError> {
    serde_json::to_value(NodeView::from(node)).map_err(|e| codec_error(e.to_string()))
}
fn codec_error(reason: impl Into<String>) -> LayoutError {
    LayoutError {
        field: "codec".into(),
        reason: reason.into(),
    }
}

/// Encode borrowed nodes in their canonical persistent order, with an explicit
/// current attachment. This performs no authoring validation. Arbitrary builtin
/// attribute keys and values are preserved; strict author-schema unknown-field
/// rejection remains the decoder's responsibility.
pub fn encode_nodes<'a, I>(
    document: &'a LayoutDocument,
    nodes: I,
    attachment: Option<&'a Attachment>,
    max_bytes: usize,
) -> Result<Vec<u8>, LayoutError>
where
    I: Iterator<Item = &'a UiLayoutNode> + Clone,
{
    encode_nodes_with_definition(document, nodes, attachment, None, max_bytes)
}

/// The embedded shell supplies its current definition without cloning the
/// frozen Slot, UI tree, or attachment. The outer owning root supplies UI nodes.
pub fn encode_nodes_with_definition<'a, I>(
    document: &'a LayoutDocument,
    nodes: I,
    attachment: Option<&'a Attachment>,
    definition: Option<&'a BlueprintDefinition>,
    max_bytes: usize,
) -> Result<Vec<u8>, LayoutError>
where
    I: Iterator<Item = &'a UiLayoutNode> + Clone,
{
    encode_nodes_with_definition_capacity(document, nodes, attachment, definition, max_bytes, None)
        .map(|(bytes, _)| bytes)
}

/// retained验证的私有容量hint；所有字段/serializer/上限与普通writer相同。
/// 返回真实初始capacity供append-only费用证明；hint不是正文身份或结果长度。
pub(crate) fn encode_nodes_with_definition_capacity<'a, I>(
    document: &'a LayoutDocument,
    nodes: I,
    attachment: Option<&'a Attachment>,
    definition: Option<&'a BlueprintDefinition>,
    max_bytes: usize,
    capacity: Option<usize>,
) -> Result<(Vec<u8>, usize), LayoutError>
where
    I: Iterator<Item = &'a UiLayoutNode> + Clone,
{
    let view = document_view(document, nodes, attachment, definition)?;
    encode_view(view, max_bytes, capacity)
}

pub(crate) fn encode_current_shell<'a, I>(
    document: &'a LayoutDocument,
    nodes: I,
    attachment: Option<&'a Attachment>,
    definition: Option<&'a BlueprintDefinition>,
    stylesheet: &'a str,
    plot_curves: &'a [cell_ui::plot::PlotCurveBinding],
    property_bindings: &'a [cell_ui::binding::UiPropertyBinding],
    max_bytes: usize,
    capacity: Option<usize>,
) -> Result<(Vec<u8>, usize), LayoutError>
where
    I: Iterator<Item = &'a UiLayoutNode> + Clone,
{
    let mut view = document_view(document, nodes, attachment, definition)?;
    view.stylesheet = stylesheet;
    view.plot_curves = plot_curves;
    view.property_bindings = property_bindings;
    encode_view(view, max_bytes, capacity)
}

fn encode_view<'a, I>(
    view: DocumentView<'a, I>,
    max_bytes: usize,
    capacity: Option<usize>,
) -> Result<(Vec<u8>, usize), LayoutError>
where
    I: Iterator<Item = &'a UiLayoutNode> + Clone,
{
    crate::owning_working::record_work(|s| s.full_encodes += 1);
    if capacity.is_some_and(|capacity| capacity > max_bytes) {
        return Err(codec_error(
            "canonical capacity hint exceeds encoded byte budget",
        ));
    }
    let mut inner = Vec::new();
    if let Some(capacity) = capacity {
        inner
            .try_reserve_exact(capacity)
            .map_err(|_| codec_error("canonical capacity allocation failed"))?;
    }
    let initial_capacity = inner.capacity();
    let mut output = BoundedWriter {
        inner,
        written: 0,
        max_bytes,
    };
    serde_json::to_writer_pretty(&mut output, &view).map_err(|e| codec_error(e.to_string()))?;
    Ok((output.inner, initial_capacity))
}

pub(crate) fn encode_document_with_capacity(
    document: &LayoutDocument,
    max_bytes: usize,
    capacity: usize,
) -> Result<(Vec<u8>, usize), LayoutError> {
    encode_nodes_with_definition_capacity(
        document,
        document.nodes.values(),
        document.attachment.as_ref(),
        None,
        max_bytes,
        Some(capacity),
    )
}

pub fn encode_document(
    document: &LayoutDocument,
    max_bytes: usize,
) -> Result<Vec<u8>, LayoutError> {
    encode_nodes(
        document,
        document.nodes.values(),
        document.attachment.as_ref(),
        max_bytes,
    )
}

/// Exact canonical size at an explicit cold boundary. It allocates no output
/// body, but traverses the body; never call this to budget a warm scalar effect.
pub fn measured_len_nodes<'a, I>(
    document: &'a LayoutDocument,
    nodes: I,
    attachment: Option<&'a Attachment>,
    definition: Option<&'a BlueprintDefinition>,
    max_bytes: usize,
) -> Result<usize, LayoutError>
where
    I: Iterator<Item = &'a UiLayoutNode> + Clone,
{
    crate::owning_working::record_work(|s| s.full_encode_measurements += 1);
    let view = document_view(document, nodes, attachment, definition)?;
    let mut output = BoundedWriter {
        inner: io::sink(),
        written: 0,
        max_bytes,
    };
    serde_json::to_writer_pretty(&mut output, &view).map_err(|e| codec_error(e.to_string()))?;
    Ok(output.written)
}

/// 专用完整opener复用原canonical测量遍历：同view/serializer，只把原sink
/// 换成完整raw比较。非canonical只返回false，不改变原成功/失败规则。
pub(crate) fn measured_len_nodes_compare<'a, I>(
    document: &'a LayoutDocument,
    nodes: I,
    attachment: Option<&'a Attachment>,
    definition: Option<&'a BlueprintDefinition>,
    max_bytes: usize,
    raw: &[u8],
) -> Result<(usize, bool), LayoutError>
where
    I: Iterator<Item = &'a UiLayoutNode> + Clone,
{
    crate::owning_working::record_work(|s| s.full_encode_measurements += 1);
    struct Compare<'a> {
        raw: &'a [u8],
        cursor: usize,
        equal: bool,
    }
    impl io::Write for Compare<'_> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let next = self
                .cursor
                .checked_add(bytes.len())
                .ok_or_else(|| io::Error::other("canonical comparison length overflow"))?;
            self.equal &= self.raw.get(self.cursor..next) == Some(bytes);
            self.cursor = next;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let view = document_view(document, nodes, attachment, definition)?;
    let mut output = BoundedWriter {
        inner: Compare {
            raw,
            cursor: 0,
            equal: true,
        },
        written: 0,
        max_bytes,
    };
    serde_json::to_writer_pretty(&mut output, &view).map_err(|e| codec_error(e.to_string()))?;
    Ok((
        output.written,
        output.inner.equal && output.inner.cursor == raw.len(),
    ))
}

struct BoundedWriter<W> {
    inner: W,
    written: usize,
    max_bytes: usize,
}
impl<W: io::Write> io::Write for BoundedWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let next = self
            .written
            .checked_add(bytes.len())
            .filter(|next| *next <= self.max_bytes)
            .ok_or_else(|| io::Error::other("encoded byte budget exceeded"))?;
        self.inner.write_all(bytes)?;
        self.written = next;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// Exact serde_json string token length, including quotes. UTF-8 bytes are kept
/// as-is; quotes, backslashes and ASCII controls use JSON's canonical escaping.
pub fn json_string_len(value: &str) -> Result<usize, LayoutError> {
    value.as_bytes().iter().try_fold(2usize, |total, byte| {
        let bytes = match byte {
            b'"' | b'\\' | b'\x08' | b'\t' | b'\n' | b'\x0c' | b'\r' => 2,
            0..=0x1f => 6,
            _ => 1,
        };
        total
            .checked_add(bytes)
            .ok_or_else(|| codec_error("string byte count overflow"))
    })
}

/// Update the maintained exact canonical body length for one existing string.
/// Work is bounded by the changed strings, and shrink/Undo cannot drift.
pub fn replace_json_string_len(
    body_bytes: usize,
    before: &str,
    after: &str,
) -> Result<usize, LayoutError> {
    let before = json_string_len(before)?;
    let after = json_string_len(after)?;
    body_bytes
        .checked_sub(before)
        .and_then(|remaining| remaining.checked_add(after))
        .ok_or_else(|| codec_error("body byte count overflow or invalid baseline"))
}
