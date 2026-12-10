//! Projection cache is an explicit read cost, never a hidden author preflight side effect.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectDomainAdapter, ProjectDomainPrepareContext, ProjectEditCursor};

#[test]
fn wide_parent_quote_and_prepare_do_not_install_projected_author_rows() {
    let mut ids = SequenceIdGenerator::new(0x3dc90a);
    let asset: AssetId = ids.generate();
    let adapter = crate::project_adapter::prepared_test_adapter();
    let mut doc = adapter
        .decode_layout(&adapter.create_document(asset).unwrap())
        .unwrap();
    let parent = doc.root;
    let slot = cell_ui::StoredSlot::Overlay {
        item: Default::default(),
        horizontal: crate::layout_document::StoredAlign::Stretch,
        vertical: crate::layout_document::StoredAlign::Stretch,
    };
    for i in 0..600 {
        let id = ids.generate();
        let mut node = UiLayoutNode::new_with_id("Label", id);
        node.name = format!("Projection child {i}");
        doc.nodes.insert(id, node);
        doc.nodes
            .get_mut(&parent)
            .unwrap()
            .children
            .push(cell_ui::ChildLink {
                public_slot: None,
                child: id,
                slot,
            });
    }
    let source = adapter.encode_layout(&doc).unwrap();
    let baseline = adapter.open_working_state(asset, &source).unwrap().unwrap();
    let context = |seq| {
        ProjectDomainPrepareContext::new(
            ids_for_context(seq, 0),
            asset,
            ids_for_context(seq, 1),
            ProjectEditCursor {
                session: ids_for_context(0, 2),
                seq,
            },
        )
    };
    let request =
        |revision, operation: &str, arguments: Vec<(&str, SemanticValue)>| SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target: crate::widget_ref(asset, parent),
            operation: operation.parse().unwrap(),
            arguments: arguments
                .into_iter()
                .map(|(k, v)| (k.parse().unwrap(), v))
                .collect(),
            expected_revision: Some(revision),
            dry_run: false,
        };
    let create = request(
        0,
        "ui.widget_create",
        vec![
            ("ui.widget_kind", SemanticValue::Text("Label".into())),
            ("ui.name", SemanticValue::Text("New child".into())),
        ],
    );
    let change = baseline
        .prepare_action_with_context(asset, 0, &create, Some(&context(0)))
        .unwrap()
        .unwrap();
    let current = baseline.transition(&change.delta, false).unwrap();
    let root = current
        .as_any()
        .unwrap()
        .downcast_ref::<UiOwningWorking>()
        .unwrap();
    assert_eq!(
        root.projected_rows_for_test(),
        0,
        "new child membership has no retained parent projection"
    );
    let property = request(
        1,
        "ui.property_set",
        vec![
            ("ui.property_name", SemanticValue::Text("name".into())),
            (
                "ui.property_value",
                SemanticValue::Text("Renamed wide parent".into()),
            ),
        ],
    );
    let create_next = request(
        1,
        "ui.widget_create",
        vec![
            ("ui.widget_kind", SemanticValue::Text("Label".into())),
            ("ui.name", SemanticValue::Text("Another child".into())),
        ],
    );
    for action in [&property, &create_next] {
        let quote = adapter
            .typed_action_upper_bound(
                asset,
                current.as_ref(),
                1,
                action,
                serde_json::to_vec(action).unwrap().len() as u64,
            )
            .unwrap();
        assert!(quote.is_some());
        assert_eq!(
            root.projected_rows_for_test(),
            0,
            "quote must not retain full child row"
        );
        let prepared = current
            .prepare_action_with_context(asset, 1, action, Some(&context(1)))
            .unwrap()
            .unwrap();
        assert!(!prepared.diff.changes.is_empty());
        assert_eq!(
            root.projected_rows_for_test(),
            0,
            "producer/context must not retain full child row"
        );
    }
    let projected = root.node(parent).unwrap();
    assert_eq!(projected.children.len(), 601);
    assert_eq!(
        root.projected_rows_for_test(),
        1,
        "only explicit authorized row read fills cache"
    );
    assert_eq!(root.node(parent).unwrap().children.len(), 601);
    assert_eq!(root.projected_rows_for_test(), 1);
}
fn ids_for_context<T: cell_id::TypedCellId>(seq: u64, field: u128) -> T {
    SequenceIdGenerator::new(0x3dc90b + u128::from(seq) * 8 + field).generate()
}
