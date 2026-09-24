use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainAdapter;
use ui_editor::{EditorDocument, UiProjectAdapter, WidgetKind};

#[test]
fn deletion_branch_reopen_and_copy_do_not_reuse_widget_identity() {
    let adapter = UiProjectAdapter::new();
    let mut document = EditorDocument::empty("identity");
    let before = document.clone();
    let first = document
        .add_node(document.root, WidgetKind::Button)
        .unwrap();
    let bytes = adapter.encode(&document).unwrap();
    assert!(document.remove_node(first));
    assert_ne!(
        document
            .add_node(document.root, WidgetKind::Button)
            .unwrap(),
        first
    );
    let mut branch = before;
    assert_ne!(
        branch.add_node(branch.root, WidgetKind::Button).unwrap(),
        first
    );
    let mut reopened = adapter.decode(&bytes).unwrap();
    assert!(reopened.remove_node(first));
    assert_ne!(
        reopened
            .add_node(reopened.root, WidgetKind::Button)
            .unwrap(),
        first
    );
    let mut ids = SequenceIdGenerator::default();
    let source = ids.generate();
    let destination = ids.generate();
    let copied = adapter
        .duplicate_document(source, destination, &bytes, &Default::default())
        .unwrap();
    let copied_again = adapter
        .duplicate_document(source, destination, &bytes, &Default::default())
        .unwrap();
    assert_eq!(copied, copied_again);
    let copied = adapter.decode(&copied).unwrap();
    assert!(
        copied
            .nodes
            .keys()
            .all(|id| !document.nodes.contains_key(id) && *id != first)
    );
}

#[test]
fn legacy_mapping_is_asset_scoped_stable_and_rejects_duplicate_ids() {
    let adapter = UiProjectAdapter::new();
    let mut ids = SequenceIdGenerator::default();
    let asset = ids.generate();
    let document = EditorDocument::empty("legacy");
    let mut old: serde_json::Value =
        serde_json::from_slice(&adapter.encode(&document).unwrap()).unwrap();
    old["schema_version"] = 1.into();
    old["root"] = 1.into();
    old["nodes"][0]["id"] = 1.into();
    let bytes = serde_json::to_vec(&old).unwrap();
    assert!(adapter.decode(&bytes).is_err());
    let migrated = adapter.migrate_document(asset, &bytes).unwrap().unwrap();
    assert_eq!(
        migrated.bytes,
        adapter
            .migrate_document(asset, &bytes)
            .unwrap()
            .unwrap()
            .bytes
    );
    assert_ne!(
        migrated.bytes,
        adapter
            .migrate_document(ids.generate(), &bytes)
            .unwrap()
            .unwrap()
            .bytes
    );
    assert!(
        adapter
            .migrate_document(asset, &migrated.bytes)
            .unwrap()
            .is_none()
    );
    assert_eq!(migrated.identity_map.len(), 1);
    let duplicate = old["nodes"][0].clone();
    old["nodes"].as_array_mut().unwrap().push(duplicate);
    assert!(
        adapter
            .migrate_document(asset, &serde_json::to_vec(&old).unwrap())
            .is_err()
    );
}
