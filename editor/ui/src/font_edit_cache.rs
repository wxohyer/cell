//! Bounded derived parse cache for a single-field edit; bytes remain the Project authority.
//! Immutable binary pages copy only the edited Label and its O(log N) index path.
use super::*;
#[allow(unused_imports)]
use crate::layout_document::IntoStoredSlot;
use crate::layout_document::{LayoutBudget, LayoutDocument, UiLayoutNode};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

#[derive(Clone)]
enum Page {
    Leaf(Arc<UiLayoutNode>),
    Branch {
        len: usize,
        left: Arc<Page>,
        right: Arc<Page>,
    },
}
impl Page {
    fn build(nodes: &[Arc<UiLayoutNode>]) -> Arc<Self> {
        if nodes.len() == 1 {
            return Arc::new(Self::Leaf(nodes[0].clone()));
        }
        let mid = nodes.len() / 2;
        Arc::new(Self::Branch {
            len: nodes.len(),
            left: Self::build(&nodes[..mid]),
            right: Self::build(&nodes[mid..]),
        })
    }
    fn len(&self) -> usize {
        match self {
            Self::Leaf(_) => 1,
            Self::Branch { len, .. } => *len,
        }
    }
    fn get(&self, index: usize) -> &UiLayoutNode {
        match self {
            Self::Leaf(node) => node,
            Self::Branch { left, right, .. } => {
                if index < left.len() {
                    left.get(index)
                } else {
                    right.get(index - left.len())
                }
            }
        }
    }
    fn replace(&self, index: usize, node: Arc<UiLayoutNode>) -> Arc<Self> {
        Arc::new(match self {
            Self::Leaf(_) => Self::Leaf(node),
            Self::Branch { len, left, right } => {
                if index < left.len() {
                    Self::Branch {
                        len: *len,
                        left: left.replace(index, node),
                        right: right.clone(),
                    }
                } else {
                    Self::Branch {
                        len: *len,
                        left: left.clone(),
                        right: right.replace(index - left.len(), node),
                    }
                }
            }
        })
    }
    fn visit<'a>(&'a self, out: &mut Vec<&'a UiLayoutNode>) {
        match self {
            Self::Leaf(node) => out.push(node),
            Self::Branch { left, right, .. } => {
                left.visit(out);
                right.visit(out);
            }
        }
    }
}

struct Root {
    plot_curves: Arc<Vec<cell_ui::plot::PlotCurveBinding>>,
    schema_version: u32,
    attachment: Option<
        Arc<
            blueprint_definition::BehaviorAttachment<
                crate::behavior::UiBehaviorResource,
                crate::behavior::UiBehaviorTarget,
            >,
        >,
    >,
    public_slots: Arc<BTreeMap<crate::UiPublicSlotId, crate::resource_instance::UiPublicSlot>>,
    title: Arc<String>,
    root: NodeId,
    stylesheet: Arc<String>,
    styles: Arc<eui::StyleSheet>,
    indices: Arc<BTreeMap<NodeId, usize>>,
    page: Arc<Page>,
    text_bytes: usize,
}
impl Root {
    fn from_document(document: LayoutDocument) -> Result<Self, ProjectCommandError> {
        let styles = Arc::new(eui::StyleSheet::parse(&document.stylesheet).map_err(adapter_error)?);
        let text_bytes = document.title.len()
            + document.stylesheet.len()
            + document
                .nodes
                .values()
                .map(|n| {
                    n.tag.len()
                        + n.name.len()
                        + n.text.len()
                        + n.attributes
                            .iter()
                            .map(|(k, v)| k.len() + v.len())
                            .sum::<usize>()
                })
                .sum::<usize>();
        let indices = Arc::new(
            document
                .nodes
                .keys()
                .enumerate()
                .map(|(i, id)| (*id, i))
                .collect(),
        );
        let nodes: Vec<_> = document.nodes.into_values().map(Arc::new).collect();
        Ok(Self {
            plot_curves: Arc::new(document.plot_curves),
            schema_version: document.schema_version,
            attachment: document.attachment.map(Arc::new),
            public_slots: Arc::new(document.public_slots),
            title: Arc::new(document.title),
            root: document.root,
            stylesheet: Arc::new(document.stylesheet),
            styles,
            indices,
            page: Page::build(&nodes),
            text_bytes,
        })
    }
    fn encode(&self) -> Result<Vec<u8>, ProjectCommandError> {
        #[derive(Serialize)]
        struct Image<'a> {
            #[serde(skip_serializing_if = "Vec::is_empty")]
            plot_curves: &'a Vec<cell_ui::plot::PlotCurveBinding>,
            schema_id: &'a str,
            schema_version: u32,
            title: &'a str,
            root: NodeId,
            nodes: Vec<crate::layout_document::composition::ResourceNode>,
            stylesheet: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            attachment: Option<
                &'a blueprint_definition::BehaviorAttachment<
                    crate::behavior::UiBehaviorResource,
                    crate::behavior::UiBehaviorTarget,
                >,
            >,
            public_slots:
                &'a BTreeMap<crate::UiPublicSlotId, crate::resource_instance::UiPublicSlot>,
        }
        let mut nodes = Vec::with_capacity(self.page.len());
        self.page.visit(&mut nodes);
        let bytes = serde_json::to_vec_pretty(&Image {
            plot_curves: &self.plot_curves,
            schema_id: crate::layout_document::UI_SCHEMA_ID,
            schema_version: self.schema_version,
            attachment: self.attachment.as_deref(),
            public_slots: &self.public_slots,
            title: &self.title,
            root: self.root,
            nodes: nodes.into_iter().map(Into::into).collect(),
            stylesheet: &self.stylesheet,
        })
        .map_err(adapter_error)?;
        if bytes.len() > LayoutBudget::default().max_bytes {
            return Err(invalid("encoded UI byte budget exceeded"));
        }
        Ok(bytes)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FontEditStats {
    pub full_decodes: usize,
    pub sparse_edits: usize,
    pub copied_nodes: usize,
    pub full_encodes: usize,
}
#[derive(Default)]
pub(super) struct FontEditCache {
    state: Mutex<Cache>,
}
#[derive(Default)]
struct Cache {
    roots: VecDeque<(db::BlobId, Arc<Root>)>,
    stats: FontEditStats,
}
impl FontEditCache {
    fn get(&self, hash: db::BlobId) -> Option<Arc<Root>> {
        self.state
            .lock()
            .ok()?
            .roots
            .iter()
            .find(|(key, _)| *key == hash)
            .map(|(_, r)| r.clone())
    }
    fn insert(&self, hash: db::BlobId, root: Arc<Root>) {
        if let Ok(mut cache) = self.state.lock() {
            cache.roots.retain(|(key, _)| *key != hash);
            cache.roots.push_back((hash, root));
            while cache.roots.len() > 2 {
                cache.roots.pop_front();
            }
        }
    }
    pub(super) fn validated(&self, bytes: &[u8]) -> bool {
        bytes.len() <= LayoutBudget::default().max_bytes
            && self.get(db::BlobId::for_bytes(bytes)).is_some()
    }
    pub(super) fn stats(&self) -> FontEditStats {
        self.state.lock().map(|s| s.stats).unwrap_or_default()
    }
}

impl UiProjectAdapter {
    pub fn font_edit_stats(&self) -> FontEditStats {
        self.font_cache.stats()
    }

    pub(super) fn try_font_edit(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainApplyResult>, ProjectCommandError> {
        if request.operation.as_str() != "ui.property_set"
            || request.arguments.get(&name("ui.property_name"))
                != Some(&SemanticValue::Text("attribute.font-size".into()))
        {
            return Ok(None);
        }
        if request.expected_revision != Some(revision) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "font edit requires exact author revision",
            ));
        }
        if request.dry_run {
            return Err(invalid("semantic dry-run must use ProjectCommandRequest"));
        }
        revision
            .checked_add(1)
            .ok_or_else(|| invalid("UI revision exhausted"))?;
        if bytes.len() > LayoutBudget::default().max_bytes {
            return Err(invalid("UI byte budget exceeded"));
        }
        let hash = db::BlobId::for_bytes(bytes);
        let root = if let Some(root) = self.font_cache.get(hash) {
            root
        } else {
            let document = self.decode_layout(bytes)?;
            let root = Arc::new(Root::from_document(document)?);
            if let Ok(mut cache) = self.font_cache.state.lock() {
                cache.stats.full_decodes += 1;
            }
            self.font_cache.insert(hash, root.clone());
            root
        };
        let target = reference_widget(&request.target)?;
        if request.target != widget_ref(asset, target) {
            return Err(invalid("foreign font edit target"));
        }
        let index = *root
            .indices
            .get(&target)
            .ok_or_else(|| invalid("font target missing"))?;
        let before = root.page.get(index);
        if before.tag != "Label" {
            return Ok(None);
        }
        let mut node = before.clone();
        match argument(request, "ui.property_value")? {
            SemanticValue::Null => {
                node.attributes.remove("font-size");
            }
            SemanticValue::Text(v) => {
                node.attributes.insert("font-size".into(), v.clone());
            }
            _ => return Err(invalid("font-size requires text or null")),
        }
        let old_len = before
            .attributes
            .iter()
            .map(|(k, v)| k.len() + v.len())
            .sum::<usize>();
        let new_len = node
            .attributes
            .iter()
            .map(|(k, v)| k.len() + v.len())
            .sum::<usize>();
        let text_bytes = root.text_bytes - old_len + new_len;
        if node.attributes.len() > LayoutBudget::default().max_attributes_per_node
            || text_bytes > LayoutBudget::default().max_text_bytes
        {
            return Err(invalid("font edit exceeds attribute/text budget"));
        }
        // Reuse the same Label factory/style parser, including tokens and CSS fallback.
        // Topology, names, bindings and all non-font fields were fully validated in this root.
        let mut attributes = node.attributes.clone();
        attributes.insert("id".into(), node.name.clone());
        let element = eui::UiElement {
            source_key: None,
            tag: node.tag.clone(),
            attributes,
            text: node.text.clone(),
            children: Vec::new(),
        };
        let ir = eui::UiDocument { root: element };
        let built = ir
            .build(&root.styles, &eui::WidgetFactoryRegistry::default())
            .map_err(adapter_error)?;
        built
            .validate_diagnostics(&node.tag)
            .map_err(|_| invalid("invalid Label style"))?;
        let before_value = super::layout_adapter::json_semantic(
            serde_json::to_value(&before.attributes).map_err(adapter_error)?,
        )?;
        let after_value = super::layout_adapter::json_semantic(
            serde_json::to_value(&node.attributes).map_err(adapter_error)?,
        )?;
        let changes = if before_value == after_value {
            Vec::new()
        } else {
            vec![SemanticChange::PropertyChanged {
                target: request.target.clone(),
                property: name("ui.attributes"),
                before: Some(before_value.clone()),
                after: Some(after_value.clone()),
            }]
        };
        let reverse = if changes.is_empty() {
            Vec::new()
        } else {
            vec![SemanticChange::PropertyChanged {
                target: request.target.clone(),
                property: name("ui.attributes"),
                before: Some(after_value),
                after: Some(before_value),
            }]
        };
        let next = Arc::new(Root {
            plot_curves: root.plot_curves.clone(),
            schema_version: root.schema_version,
            attachment: root.attachment.clone(),
            public_slots: root.public_slots.clone(),
            title: root.title.clone(),
            root: root.root,
            stylesheet: root.stylesheet.clone(),
            styles: root.styles.clone(),
            indices: root.indices.clone(),
            page: root.page.replace(index, Arc::new(node)),
            text_bytes,
        });
        // Publication still encodes the full image. It is measured separately,
        // never represented as constant-time or as a completed sub-millisecond transaction.
        let output = next.encode()?;
        self.font_cache.insert(db::BlobId::for_bytes(&output), next);
        if let Ok(mut cache) = self.font_cache.state.lock() {
            cache.stats.sparse_edits += 1;
            cache.stats.copied_nodes += 1;
            cache.stats.full_encodes += 1;
        }
        Ok(Some(ProjectDomainApplyResult {
            bytes: output,
            diff: cell_semantics::SemanticDiff { changes },
            reverse_diff: cell_semantics::SemanticDiff { changes: reverse },
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout_document::ChildLink;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    fn fixture(count: usize) -> (UiProjectAdapter, AssetId, LayoutDocument, Vec<NodeId>) {
        let adapter = UiProjectAdapter::new();
        let asset = SequenceIdGenerator::new(550_000).generate();
        let mut doc = LayoutDocument::new("Font", UiLayoutNode::new("OverlayPanel"));
        doc.stylesheet = "Label { font-size: 18; color: token(color.text); }".into();
        let mut ids = Vec::new();
        for i in 0..count {
            let mut node = UiLayoutNode::new("Label");
            node.name = format!("label_{i}");
            node.text = "Text".into();
            ids.push(node.id);
            doc.nodes
                .get_mut(&doc.root)
                .unwrap()
                .children
                .push(ChildLink {
                    public_slot: None,
                    child: node.id,
                    slot: eui::OverlaySlot::default().into_stored(),
                });
            doc.nodes.insert(node.id, node);
        }
        (adapter, asset, doc, ids)
    }
    fn action(
        asset: AssetId,
        target: NodeId,
        revision: u64,
        value: SemanticValue,
    ) -> SemanticActionRequest {
        SemanticActionRequest {
            request_id: SequenceIdGenerator::new(551_000).generate(),
            target: widget_ref(asset, target),
            operation: name("ui.property_set"),
            arguments: BTreeMap::from([
                (
                    name("ui.property_name"),
                    SemanticValue::Text("attribute.font-size".into()),
                ),
                (name("ui.property_value"), value),
            ]),
            expected_revision: Some(revision),
            dry_run: false,
        }
    }
    #[test]
    fn sparse_font_edit_formats_compact_input_and_preserves_document_identity() {
        {
            let schema_version = crate::layout_document::LAYOUT_DOCUMENT_SCHEMA_VERSION;
            let (adapter, asset, mut doc, ids) = fixture(2);
            doc.schema_version = schema_version;
            let encoded = adapter.encode_layout(&doc).unwrap();
            let value: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
            let compact = serde_json::to_vec(&value).unwrap();
            let request = action(asset, ids[0], 0, SemanticValue::Text("28.5".into()));
            let expected =
                super::super::layout_adapter::apply(&adapter, asset, &compact, 0, &request)
                    .unwrap();
            let actual = adapter.apply_action(asset, &compact, 0, &request).unwrap();
            assert_eq!(actual, expected);
            let text = std::str::from_utf8(&actual.bytes).unwrap();
            assert!(text.starts_with("{\n  \"schema_id\": \"cell.ui\","));
            assert!(!text.ends_with('\n'));
            let reopened = adapter.decode_layout(&actual.bytes).unwrap();
            assert_eq!(reopened.root, doc.root);
            assert_eq!(reopened.schema_version, schema_version);
            assert_eq!(
                reopened.nodes.keys().collect::<Vec<_>>(),
                doc.nodes.keys().collect::<Vec<_>>()
            );
            assert_eq!(reopened.nodes[&ids[0]].attributes["font-size"], "28.5");
            assert_eq!(reopened.nodes[&ids[1]], doc.nodes[&ids[1]]);
            assert_eq!(adapter.encode_layout(&reopened).unwrap(), actual.bytes);
            let stats = adapter.font_edit_stats();
            assert_eq!(stats.sparse_edits, 1);
        }
    }

    #[test]
    fn sparse_font_edit_matches_full_adapter_and_rejects_bad_inputs() {
        let (adapter, asset, doc, ids) = fixture(12);
        let mut bytes = adapter.encode_layout(&doc).unwrap();
        for (revision, value) in [
            SemanticValue::Text("27.5".into()),
            SemanticValue::Text("token(typography.title-3-size)".into()),
            SemanticValue::Null,
            SemanticValue::Text("1".into()),
        ]
        .into_iter()
        .enumerate()
        {
            let request = action(asset, ids[revision], revision as u64, value);
            let expected = super::super::layout_adapter::apply(
                &adapter,
                asset,
                &bytes,
                revision as u64,
                &request,
            )
            .unwrap();
            let actual = adapter
                .apply_action(asset, &bytes, revision as u64, &request)
                .unwrap();
            assert_eq!(actual, expected);
            // Validate without using the cache as an oracle.
            adapter.decode_layout(&actual.bytes).unwrap();
            bytes = actual.bytes;
        }
        let stats = adapter.font_edit_stats();
        assert_eq!(stats.full_decodes, 1);
        assert_eq!(stats.sparse_edits, 4);
        assert_eq!(stats.copied_nodes, 4);
        let hash = db::BlobId::for_bytes(&bytes);
        let cached_before_rejection = adapter.font_cache.get(hash).unwrap();
        for value in [
            "0",
            "-1",
            "garbage",
            "NaN",
            "inf",
            "token(not-a-real-token)",
        ] {
            let request = action(asset, ids[0], 4, SemanticValue::Text(value.into()));
            let expected =
                super::super::layout_adapter::apply(&adapter, asset, &bytes, 4, &request);
            let actual = adapter.apply_action(asset, &bytes, 4, &request);
            assert!(
                expected.is_err(),
                "full adapter accepted invalid font-size {value}"
            );
            assert!(
                actual.is_err(),
                "sparse adapter accepted invalid font-size {value}"
            );
            let cached_after_rejection = adapter.font_cache.get(hash).unwrap();
            assert!(
                Arc::ptr_eq(&cached_before_rejection, &cached_after_rejection),
                "rejected font-size {value} replaced the valid cached root"
            );
            assert_eq!(
                cached_after_rejection.encode().unwrap(),
                bytes,
                "rejected font-size {value} changed the cached document"
            );
        }
        let after_rejection = adapter.font_edit_stats();
        assert_eq!(after_rejection.full_decodes, stats.full_decodes);
        assert_eq!(after_rejection.sparse_edits, stats.sparse_edits);
        assert_eq!(after_rejection.copied_nodes, stats.copied_nodes);
        assert_eq!(after_rejection.full_encodes, stats.full_encodes);
        // A rejected candidate must not poison the next edit on the same frozen bytes/revision.
        let valid = action(asset, ids[0], 4, SemanticValue::Text("32".into()));
        let expected =
            super::super::layout_adapter::apply(&adapter, asset, &bytes, 4, &valid).unwrap();
        let actual = adapter.apply_action(asset, &bytes, 4, &valid).unwrap();
        assert_eq!(actual, expected);
        adapter.decode_layout(&actual.bytes).unwrap();
        let mut foreign = action(asset, ids[0], 4, SemanticValue::Text("32".into()));
        foreign.target = widget_ref(SequenceIdGenerator::new(552_000).generate(), ids[0]);
        assert!(adapter.apply_action(asset, &bytes, 4, &foreign).is_err());
    }

    #[test]
    fn font_receipt_rejects_foreign_stale_and_multi_change_diffs() {
        let (adapter, asset, doc, ids) = fixture(2);
        let bytes = adapter.encode_layout(&doc).unwrap();
        let edit = adapter
            .apply_action(
                asset,
                &bytes,
                0,
                &action(asset, ids[0], 0, SemanticValue::Text("28".into())),
            )
            .unwrap();
        let diff = edit.diff;
        let patch = LabelFontPatch::prepare(asset, &doc, &diff).unwrap();
        let foreign = SequenceIdGenerator::new(554_000).generate();
        assert!(LabelFontPatch::prepare(foreign, &doc, &diff).is_err());
        let mut stale = doc.clone();
        stale
            .nodes
            .get_mut(&ids[0])
            .unwrap()
            .attributes
            .insert("font-size".into(), "22".into());
        assert!(patch.apply(&mut stale).is_err());
        assert_eq!(stale.nodes[&ids[0]].attributes["font-size"], "22");
        let mut multi = diff.clone();
        multi.changes.extend(diff.changes.clone());
        assert!(LabelFontPatch::prepare(asset, &doc, &multi).is_err());
    }

    #[test]
    fn thousand_node_warm_edits_copy_one_node_even_when_target_changes() {
        let (adapter, asset, doc, ids) = fixture(1000);
        let mut bytes = adapter.encode_layout(&doc).unwrap();
        for (revision, index) in [0, 999, 500, 1, 998].into_iter().enumerate() {
            let request = action(
                asset,
                ids[index],
                revision as u64,
                SemanticValue::Text("23".into()),
            );
            bytes = adapter
                .apply_action(asset, &bytes, revision as u64, &request)
                .unwrap()
                .bytes;
            adapter.validate_document(&bytes).unwrap();
        }
        let stats = adapter.font_edit_stats();
        assert_eq!(stats.full_decodes, 1);
        assert_eq!(stats.copied_nodes, 5);
        assert_eq!(stats.full_encodes, 5); // full publication cost is not hidden
        let final_doc = adapter.decode_layout(&bytes).unwrap();
        for index in [0, 999, 500, 1, 998] {
            assert_eq!(final_doc.nodes[&ids[index]].attributes["font-size"], "23");
        }
        assert!(
            !final_doc.nodes[&ids[2]]
                .attributes
                .contains_key("font-size")
        );
    }
}
