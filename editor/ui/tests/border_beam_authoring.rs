#![cfg(feature = "border-beam")]
//! 流光装饰沿现有属性发现、作者 Command 和 codec 路径接受修改；不替代磁盘会话验收。

use eui::{WidgetChildPolicy, WidgetFactoryRegistry};
use ui_editor::{layout_document::UiLayoutNode, property_discovery::allowed_properties};

#[test]
fn discovery_reports_beam_units_budgets_and_the_original_property_commands() {
    let registry = WidgetFactoryRegistry::new();
    let discovery = allowed_properties(&registry, "BorderBeam");
    assert_eq!(discovery["supported"], true);
    let fields = discovery["attributes"].as_array().unwrap();
    let field = |key: &str| {
        fields
            .iter()
            .find(|value| value["field"] == format!("attribute.{key}"))
            .unwrap()
    };
    for key in [
        "size",
        "duration",
        "count",
        "line-width",
        "outset",
        "border-radius",
        "color",
        "color-gradient",
        "enabled",
        "hover-only",
    ] {
        assert_eq!(field(key)["wire_type"], "Text");
        assert_eq!(field(key)["reset_type"], "Null");
        assert_eq!(field(key)["operation"], "ui.property_set");
        assert_eq!(field(key)["batch_operation"], "ui.properties_set");
    }
    assert_eq!(field("size")["unit"], "logical_pixels");
    assert_eq!(field("duration")["unit"], "seconds");
    assert_eq!(field("size")["maximum"], 4096);
    assert_eq!(field("line-width")["maximum"], 256);
    assert_eq!(field("outset")["minimum"], -4096);
    assert_eq!(field("count")["maximum"], eui::BORDER_BEAM_MAX_COUNT);
    assert_eq!(
        field("color-gradient")["maximum_items"],
        eui::BORDER_BEAM_MAX_GRADIENT_STOPS
    );
    let descriptor = registry.descriptor("BorderBeam").unwrap();
    assert_eq!(descriptor.child_policy, WidgetChildPolicy::Single);
    assert!(descriptor.binding_properties.is_empty());
    assert!(descriptor.default_binding.is_none());
    assert!(descriptor.actions.is_empty());
}

#[test]
fn decoration_does_not_publish_numeric_or_text_actor_values() {
    let node = UiLayoutNode::new("BorderBeam");
    for getter in [
        blueprint_definition::HostOperation::UiGetValue,
        blueprint_definition::HostOperation::UiGetText,
    ] {
        assert!(!ui_editor::behavior::widget_getter_supported(&node, getter));
    }
}

#[test]
fn beam_property_batch_preserves_identity_complete_diff_atomic_rejection_and_codec_reopen() {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_project::ProjectDomainAdapter;
    use cell_semantics::{SemanticActionRequest, SemanticValue, diff_complete_snapshots};
    use ui_editor::{
        UiProjectAdapter,
        author_commands::{UiAuthorCommandPlan, UiPropertyEdit},
        layout_document::{ChildLink, StoredSlot},
        widget_ref,
    };
    let mut ids = SequenceIdGenerator::new(9_820_000);
    let asset: db::AssetId = ids.generate();
    let project: db::ProjectId = ids.generate();
    let adapter = UiProjectAdapter::new();
    let mut document = adapter
        .decode_layout(&adapter.create_layout_document(asset).unwrap())
        .unwrap();
    let node = document.root;
    let content = UiLayoutNode::new("Label");
    let content_id = content.id;
    let root = document.nodes.get_mut(&node).unwrap();
    root.tag = "BorderBeam".into();
    root.children.push(ChildLink {
        public_slot: None,
        child: content_id,
        slot: StoredSlot::Content {},
    });
    document.nodes.insert(content_id, content);
    let bytes = adapter.encode_layout(&document).unwrap();
    let edit = |property: &str, value: &str| UiPropertyEdit {
        node,
        property: format!("attribute.{property}"),
        value: SemanticValue::Text(value.into()),
    };
    let make_request = |plan: UiAuthorCommandPlan, request_id, revision| SemanticActionRequest {
        request_id,
        target: widget_ref(asset, plan.target),
        operation: plan.operation.parse().unwrap(),
        arguments: plan.arguments,
        expected_revision: Some(revision),
        dry_run: false,
    };
    let request = make_request(
        UiAuthorCommandPlan::properties_set(
            Some(asset),
            vec![
                edit("count", "2"),
                edit("duration", "3"),
                edit("size", "120px"),
            ],
        )
        .unwrap(),
        ids.generate(),
        5,
    );
    assert_eq!(request.operation.as_str(), "ui.properties_set");
    let before = adapter
        .query_snapshot_with_project(project, asset, &bytes, 5)
        .unwrap();
    let applied = adapter.apply_action(asset, &bytes, 5, &request).unwrap();
    let accepted = adapter.decode_layout(&applied.bytes).unwrap();
    assert_eq!(accepted.root, node);
    assert_eq!(accepted.nodes.len(), document.nodes.len());
    assert_eq!(
        accepted.nodes[&node].children,
        document.nodes[&node].children
    );
    assert_eq!(accepted.nodes[&content_id], document.nodes[&content_id]);
    for (key, value) in [("count", "2"), ("duration", "3"), ("size", "120px")] {
        assert_eq!(accepted.nodes[&node].attributes[key], value);
    }
    let after = adapter
        .query_snapshot_with_project(project, asset, &applied.bytes, 6)
        .unwrap();
    assert_eq!(before.revision, 5);
    assert_eq!(after.revision, 6);
    assert_eq!(
        applied.diff,
        diff_complete_snapshots(&before, &after).unwrap()
    );
    assert_eq!(
        applied.reverse_diff,
        diff_complete_snapshots(&after, &before).unwrap()
    );
    assert!(!applied.diff.changes.is_empty());
    assert!(
        adapter
            .apply_action(asset, &applied.bytes, 6, &request)
            .is_err(),
        "stale revision must reject"
    );
    let invalid = make_request(
        UiAuthorCommandPlan::properties_set(
            Some(asset),
            vec![edit("duration", "12"), edit("count", "17")],
        )
        .unwrap(),
        ids.generate(),
        6,
    );
    assert!(
        adapter
            .apply_action(asset, &applied.bytes, 6, &invalid)
            .is_err()
    );
    assert_eq!(
        adapter
            .query_snapshot_with_project(project, asset, &applied.bytes, 6)
            .unwrap(),
        after,
        "invalid batch cannot accept only duration"
    );
    assert_eq!(adapter.encode_layout(&accepted).unwrap(), applied.bytes);
    let reopened = adapter
        .decode_layout(&adapter.encode_layout(&accepted).unwrap())
        .unwrap();
    assert_eq!(reopened, accepted);
    assert_eq!(adapter.decode_layout(&bytes).unwrap(), document);
    adapter.validate_commit(&applied.bytes).unwrap();
}

#[test]
fn widget_create_border_beam_assigns_non_zero_default_size() {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_project::ProjectDomainAdapter;
    use cell_semantics::{SemanticActionRequest, SemanticValue};
    use std::collections::BTreeMap;
    use ui_editor::{
        UiProjectAdapter,
        layout_document::{StoredLength, StoredSlot},
        widget_ref,
    };
    let mut ids = SequenceIdGenerator::new(9_830_000);
    let asset: db::AssetId = ids.generate();
    let adapter = UiProjectAdapter::new();
    let bytes = adapter.create_layout_document(asset).unwrap();
    let document = adapter.decode_layout(&bytes).unwrap();
    let request = SemanticActionRequest {
        request_id: ids.generate(),
        target: widget_ref(asset, document.root),
        operation: "ui.widget_create".parse().unwrap(),
        arguments: BTreeMap::from([(
            "ui.widget_kind".parse().unwrap(),
            SemanticValue::Text("BorderBeam".into()),
        )]),
        expected_revision: Some(0),
        dry_run: false,
    };
    let applied = adapter.apply_action(asset, &bytes, 0, &request).unwrap();
    let created_doc = adapter.decode_layout(&applied.bytes).unwrap();
    let beam = created_doc
        .nodes
        .values()
        .find(|node| node.tag == "BorderBeam")
        .expect("BorderBeam created");
    let slot = created_doc.layout(beam.id).expect("BorderBeam slot");
    match slot {
        StoredSlot::Canvas { width, height, .. } => {
            assert_eq!(*width, StoredLength::Pixels(200.0));
            assert_eq!(*height, StoredLength::Pixels(120.0));
        }
        other => {
            let item = other.item().expect("item layout");
            assert_eq!(item.width, StoredLength::Pixels(200.0));
            assert_eq!(item.height, StoredLength::Pixels(120.0));
        }
    }
}
