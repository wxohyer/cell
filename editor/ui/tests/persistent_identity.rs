use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainAdapter;
use ui_editor::{
    UiProjectAdapter,
    layout_document::{LayoutBudget, LayoutDocument, UiLayoutNode},
};

fn fixture() -> (UiProjectAdapter, LayoutDocument, ui_editor::UiNodeId) {
    let adapter = UiProjectAdapter::new();
    let registry = eui::WidgetFactoryRegistry::default();
    let mut document = LayoutDocument::new("中文界面", UiLayoutNode::new("OverlayPanel"));
    let mut node = UiLayoutNode::new("Button");
    node.text = "保存".into();
    let child = document
        .add_node(
            document.root,
            0,
            node,
            eui::OverlaySlot::default().into(),
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
    (adapter, document, child)
}
#[test]
fn current_compact_and_pretty_roundtrip_keep_identity_and_reject_all_old_generations() {
    let (adapter, document, child) = fixture();
    let bytes = adapter.encode_layout(&document).unwrap();
    let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(value["format_generation"], "cell-baseline-1");
    assert_eq!(value["schema_id"], "cell.ui");
    assert_eq!(value["schema_version"], 1);
    let compact = serde_json::to_vec(&value).unwrap();
    let reopened = adapter.decode_layout(&compact).unwrap();
    assert_eq!(reopened, document);
    assert_eq!(adapter.encode_layout(&reopened).unwrap(), bytes);
    assert_eq!(reopened.nodes[&child].text, "保存");
    for version in 1..=5 {
        let mut old = value.clone();
        old.as_object_mut().unwrap().remove("format_generation");
        old.as_object_mut().unwrap().remove("schema_id");
        old["schema_version"] = version.into();
        assert!(
            adapter
                .decode_layout(&serde_json::to_vec(&old).unwrap())
                .is_err()
        );
    }
    for (field, wrong) in [
        ("format_generation", "cell-baseline-0"),
        ("schema_id", "cell.scene"),
    ] {
        let mut invalid = value.clone();
        invalid[field] = wrong.into();
        assert!(
            adapter
                .decode_layout(&serde_json::to_vec(&invalid).unwrap())
                .is_err()
        );
    }
    let mut old = value;
    old["behavior"] = serde_json::json!({});
    assert!(
        adapter
            .decode_layout(&serde_json::to_vec(&old).unwrap())
            .is_err()
    );
}
#[test]
fn deletion_branch_reopen_and_copy_never_reuse_persistent_identity() {
    let (adapter, mut document, first) = fixture();
    let registry = eui::WidgetFactoryRegistry::default();
    let bytes = adapter.encode_layout(&document).unwrap();
    let mut branch = document.clone();
    document
        .delete_subtree(first, &registry, Default::default())
        .unwrap();
    let next = document
        .add_node(
            document.root,
            0,
            UiLayoutNode::new("Button"),
            eui::OverlaySlot::default().into(),
            &registry,
            Default::default(),
        )
        .unwrap();
    assert_ne!(next, first);
    branch
        .delete_subtree(first, &registry, Default::default())
        .unwrap();
    let mut reopened = adapter.decode_layout(&bytes).unwrap();
    reopened
        .delete_subtree(first, &registry, Default::default())
        .unwrap();
    let mut ids = SequenceIdGenerator::new(800_000);
    let source = ids.generate();
    let destination = ids.generate();
    let copied = adapter
        .duplicate_document_with_identities(
            source,
            destination,
            &bytes,
            &cell_project::ProjectDocumentIdentityMap {
                assets: std::clone::Clone::clone(&Default::default()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        copied,
        adapter
            .duplicate_document_with_identities(
                source,
                destination,
                &bytes,
                &cell_project::ProjectDocumentIdentityMap {
                    assets: std::clone::Clone::clone(&Default::default()),
                    ..Default::default()
                }
            )
            .unwrap()
    );
    let copied = adapter.decode_layout(&copied).unwrap();
    assert!(
        copied
            .nodes
            .keys()
            .all(|id| !document.nodes.contains_key(id) && *id != first)
    );
}
#[test]
fn current_clipboard_generation_and_typed_node_payload_are_mandatory() {
    let (_, doc, child) = fixture();
    let registry = eui::WidgetFactoryRegistry::default();
    let budget = LayoutBudget::default();
    let text = doc
        .copy_fragment(&[child], &registry, budget)
        .unwrap()
        .encode(&registry, budget)
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["schema_id"], "cell.ui.fragment");
    assert_eq!(v["schema_version"], 1);
    for field in ["format_generation", "schema_id"] {
        let mut old = v.clone();
        old.as_object_mut().unwrap().remove(field);
        assert!(
            ui_editor::layout_document::LayoutFragment::decode(&old.to_string(), &registry, budget)
                .is_err()
        );
    }
}
