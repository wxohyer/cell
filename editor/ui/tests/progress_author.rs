use eui::WidgetFactoryRegistry;
use ui_editor::{layout_document::UiLayoutNode, property_discovery::allowed_properties};

#[test]
fn progress_discovery_keeps_existing_author_wire_types_and_publishes_exact_budgets() {
    let discovery = allowed_properties(&WidgetFactoryRegistry::new(), "ProgressBar");
    assert_eq!(discovery["supported"], true);
    let fields = discovery["attributes"].as_array().unwrap();
    let field = |key: &str| {
        fields
            .iter()
            .find(|f| f["field"] == format!("attribute.{key}"))
            .unwrap()
    };
    for key in [
        "type",
        "status",
        "size",
        "steps",
        "stroke-colors",
        "stroke-gradient",
        "info-text",
    ] {
        assert_eq!(field(key)["wire_type"], "Text");
        assert_eq!(field(key)["reset_type"], "Null");
        assert_eq!(field(key)["operation"], "ui.property_set");
    }
    assert_eq!(
        field("type")["allowed"],
        serde_json::json!(["line", "circle", "dashboard"])
    );
    assert_eq!(
        field("status")["allowed"],
        serde_json::json!(["auto", "normal", "active", "exception", "success"])
    );
    assert_eq!(
        field("size")["allowed"],
        serde_json::json!(["default", "medium", "small"])
    );
    assert_eq!(field("steps")["maximum"], eui::PROGRESS_MAX_STEPS);
    assert_eq!(
        field("stroke-colors")["maximum_items"],
        eui::PROGRESS_MAX_COLORS
    );
    assert_eq!(
        field("stroke-gradient")["maximum_items"],
        eui::PROGRESS_MAX_GRADIENT_STOPS
    );
    assert_eq!(
        field("info-text")["max_utf8_bytes"],
        eui::PROGRESS_MAX_TEXT_BYTES
    );
    assert_eq!(field("stroke-width")["maximum"], 4096);
    assert_eq!(field("step-gap")["maximum"], 4096);
    assert_eq!(
        field("stroke-width")["unit"],
        "line: logical_pixels; circle/dashboard: diameter_percent"
    );
    assert_eq!(
        field("step-gap")["unit"],
        "line: logical_pixels; circle/dashboard: 100x100_viewbox_units"
    );
}

#[test]
fn progress_value_remains_supported_by_existing_numeric_actor_getter_contract() {
    let mut node = UiLayoutNode::new("ProgressBar");
    node.attributes.insert("type".into(), "circle".into());
    node.attributes.insert("size".into(), "small".into());
    assert!(ui_editor::behavior::widget_getter_supported(
        &node,
        blueprint_definition::HostOperation::UiGetValue
    ));
    assert!(!ui_editor::behavior::widget_getter_supported(
        &node,
        blueprint_definition::HostOperation::UiGetText
    ));
}

#[test]
fn progress_property_batch_uses_the_domain_command_with_complete_diff_atomic_rejection_and_codec_reopen()
 {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_project::ProjectDomainAdapter;
    use cell_semantics::{SemanticActionRequest, SemanticValue, diff_complete_snapshots};
    use ui_editor::{
        UiProjectAdapter,
        author_commands::{UiAuthorCommandPlan, UiPropertyEdit},
        widget_ref,
    };
    let mut ids = SequenceIdGenerator::new(9_810_000);
    let asset: db::AssetId = ids.generate();
    let project: db::ProjectId = ids.generate();
    let adapter = UiProjectAdapter::new();
    let mut document = adapter
        .decode_layout(&adapter.create_layout_document(asset).unwrap())
        .unwrap();
    let node = document.root;
    document.nodes.get_mut(&node).unwrap().tag = "ProgressBar".into();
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
    let plan = UiAuthorCommandPlan::properties_set(
        Some(asset),
        vec![
            edit("type", "circle"),
            edit("size", "small"),
            edit("value", "62"),
            edit("stroke-gradient", "90|0:#1677ff,1:#52c41a"),
        ],
    )
    .unwrap();
    let request = make_request(plan, ids.generate(), 5);
    assert_eq!(request.operation.as_str(), "ui.properties_set");
    let before = adapter
        .query_snapshot_with_project(project, asset, &bytes, 5)
        .unwrap();
    let applied = adapter.apply_action(asset, &bytes, 5, &request).unwrap();
    let after_document = adapter.decode_layout(&applied.bytes).unwrap();
    for (key, value) in [
        ("type", "circle"),
        ("size", "small"),
        ("value", "62"),
        ("stroke-gradient", "90|0:#1677ff,1:#52c41a"),
    ] {
        assert_eq!(after_document.nodes[&node].attributes[key], value);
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
        "stale revision must not silently refresh"
    );
    let invalid = make_request(
        UiAuthorCommandPlan::properties_set(
            Some(asset),
            vec![edit("value", "10"), edit("steps", "257")],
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
        "invalid batch cannot leave a partial accepted value"
    );
    assert_eq!(
        adapter.encode_layout(&after_document).unwrap(),
        applied.bytes
    );
    let reopened = adapter
        .decode_layout(&adapter.encode_layout(&after_document).unwrap())
        .unwrap();
    assert_eq!(reopened, after_document);
    assert_eq!(
        adapter.decode_layout(&bytes).unwrap(),
        document,
        "the original accepted baseline remains intact"
    );
    adapter.validate_commit(&applied.bytes).unwrap();
}
