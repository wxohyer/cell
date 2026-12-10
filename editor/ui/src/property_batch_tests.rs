use super::*;
use crate::author_commands::{MAX_PROPERTY_EDITS, UiAuthorCommandPlan, UiPropertyEdit};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

fn edit(node: NodeId, property: &str, value: SemanticValue) -> UiPropertyEdit {
    UiPropertyEdit {
        node,
        property: property.into(),
        value,
    }
}
fn text_value(value: &str) -> SemanticValue {
    SemanticValue::Text(value.into())
}
fn fixture() -> (UiProjectAdapter, AssetId, LayoutDocument, Vec<NodeId>) {
    let adapter = crate::project_adapter::prepared_test_adapter();
    let asset = SequenceIdGenerator::new(810_000).generate();
    let mut doc = adapter
        .decode_layout(&adapter.create_layout_document(asset).unwrap())
        .unwrap();
    let registry = WidgetFactoryRegistry::default();
    let mut nodes = vec![];
    for name in ["first", "second"] {
        let mut node = UiLayoutNode::new("Label");
        node.name = name.into();
        node.attributes.insert("font-size".into(), "14".into());
        let id = doc
            .add_node(
                doc.root,
                doc.nodes[&doc.root].children.len(),
                node,
                doc.default_slot(doc.root, &registry).unwrap(),
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        nodes.push(id);
    }
    (adapter, asset, doc, nodes)
}
fn request(asset: AssetId, edits: Vec<UiPropertyEdit>) -> SemanticActionRequest {
    let plan = UiAuthorCommandPlan::properties_set(Some(asset), edits).unwrap();
    SemanticActionRequest {
        request_id: SequenceIdGenerator::new(810_100).generate(),
        target: widget_ref(asset, plan.target),
        operation: name(plan.operation),
        arguments: plan.arguments,
        expected_revision: Some(5),
        dry_run: false,
    }
}
fn entries(request: &mut SemanticActionRequest) -> &mut Vec<SemanticValue> {
    let SemanticValue::List(edits) = request.arguments.get_mut(&name("ui.edits")).unwrap() else {
        panic!("edits list")
    };
    edits
}
fn fields(value: &mut SemanticValue) -> &mut BTreeMap<SemanticName, SemanticValue> {
    let SemanticValue::Object(fields) = value else {
        panic!("edit object")
    };
    fields
}

#[test]
fn control_enum_size_batch_is_tag_checked_and_geometric_or_behavior_keys_stay_rejected() {
    for tag in ["Switch", "TextInput"]
        .into_iter()
        .chain(cfg!(feature = "time-picker").then_some("TimePicker"))
    {
        let (adapter, asset, mut doc, nodes) = fixture();
        doc.nodes.get_mut(&nodes[0]).unwrap().tag = tag.into();
        let bytes = adapter.encode_layout(&doc).unwrap();
        let action = request(
            asset,
            vec![edit(nodes[0], "attribute.size", text_value("small"))],
        );
        let result = adapter.apply_action(asset, &bytes, 5, &action).unwrap();
        let after = adapter.decode_layout(&result.bytes).unwrap();
        assert_eq!(after.nodes[&nodes[0]].attributes["size"], "small");
        let mut clear = request(
            asset,
            vec![edit(nodes[0], "attribute.size", SemanticValue::Null)],
        );
        clear.expected_revision = Some(6);
        assert!(
            !adapter
                .decode_layout(
                    &adapter
                        .apply_action(asset, &result.bytes, 6, &clear)
                        .unwrap()
                        .bytes
                )
                .unwrap()
                .nodes[&nodes[0]]
                .attributes
                .contains_key("size")
        );
        for (target, value) in [(nodes[0], "44 22"), (nodes[1], "small")] {
            let action = request(
                asset,
                vec![edit(target, "attribute.size", text_value(value))],
            );
            assert!(
                adapter.apply_action(asset, &bytes, 5, &action).is_err(),
                "{tag} {target} {value}"
            );
        }
    }
    let (_, asset, _, nodes) = fixture();
    for key in [
        "attribute.on-click",
        "attribute.onClick",
        "attribute.on-change",
        "attribute.command",
    ] {
        assert!(
            UiAuthorCommandPlan::properties_set(
                Some(asset),
                vec![edit(nodes[0], key, text_value("handler"))]
            )
            .is_err()
        );
    }
}

#[test]
fn property_batch_swaps_names_and_clears_overrides_with_complete_bidirectional_diff() {
    let (adapter, asset, doc, nodes) = fixture();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let action = request(
        asset,
        vec![
            edit(nodes[0], "name", text_value("second")),
            edit(nodes[1], "name", text_value("first")),
            edit(nodes[0], "text", text_value("updated")),
            edit(nodes[0], "attribute.font-size", SemanticValue::Null),
            edit(nodes[1], "attribute.font-size", text_value("24")),
            edit(nodes[1], "visible", SemanticValue::Bool(false)),
        ],
    );
    let result = adapter.apply_action(asset, &bytes, 5, &action).unwrap();
    let after = adapter.decode_layout(&result.bytes).unwrap();
    assert_eq!(after.nodes[&nodes[0]].name, "second");
    assert_eq!(after.nodes[&nodes[1]].name, "first");
    assert!(!after.nodes[&nodes[0]].attributes.contains_key("font-size"));
    assert_eq!(after.nodes[&nodes[1]].attributes["font-size"], "24");
    assert!(!after.nodes[&nodes[1]].visible);
    assert_eq!(after.nodes[&nodes[0]].text, "updated");
    let before_json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let after_json: serde_json::Value = serde_json::from_slice(&result.bytes).unwrap();
    let state = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
    let prepared = state.prepare_action(asset, 5, &action).unwrap().unwrap();
    assert_eq!(
        state.transition(&prepared.delta, false).unwrap().encode(),
        result.bytes,
        "formal typed candidate equals complete raw Full oracle"
    );
    let before_snapshot = snapshot(asset, 5, &doc).unwrap();
    let after_snapshot = snapshot(asset, 6, &after).unwrap();
    assert_eq!(
        result.diff,
        cell_semantics::diff_complete_snapshots(&before_snapshot, &after_snapshot).unwrap(),
        "raw Full query-Diff contract remains complete"
    );
    assert_eq!(
        result.reverse_diff,
        cell_semantics::diff_complete_snapshots(&after_snapshot, &before_snapshot).unwrap()
    );
    let mirror = crate::owning_working::authoring_effect::record_test_mirror::replay;
    assert_eq!(
        serde_json::to_vec(&mirror(before_json.clone(), &prepared.diff)).unwrap(),
        serde_json::to_vec(&after_json).unwrap()
    );
    assert_eq!(
        serde_json::to_vec(&mirror(after_json, &prepared.reverse_diff)).unwrap(),
        serde_json::to_vec(&before_json).unwrap()
    );
    // Rich queries remain complete independently of the mutation witness format.
    let queried = snapshot(asset, 6, &after).unwrap();
    for id in &nodes {
        assert!(
            queried
                .nodes
                .iter()
                .any(|row| row.reference == widget_ref(asset, *id))
        );
    }
    assert_eq!(doc, adapter.decode_layout(&bytes).unwrap());
}

#[test]
fn property_batch_checks_original_revision_and_every_full_reference_before_mutation() {
    let (adapter, asset, doc, nodes) = fixture();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let original = request(
        asset,
        vec![
            edit(nodes[0], "text", text_value("first change")),
            edit(nodes[1], "text", text_value("second change")),
        ],
    );
    for mode in 0..6 {
        let mut action = original.clone();
        match mode {
            0 => action.expected_revision = None,
            1 => action.expected_revision = Some(4),
            2 => action.dry_run = true,
            _ => {
                let mut reference = widget_ref(asset, nodes[1]);
                match mode {
                    3 => {
                        reference =
                            widget_ref(SequenceIdGenerator::new(819_000).generate(), nodes[1])
                    }
                    4 => reference.kind = name("scene.entity"),
                    _ => {
                        reference = widget_ref(asset, SequenceIdGenerator::new(819_000).generate())
                    }
                }
                fields(&mut entries(&mut action)[1]).insert(
                    name("ui.node"),
                    SemanticValue::Reference(Box::new(reference)),
                );
            }
        }
        assert!(
            adapter.apply_action(asset, &bytes, 5, &action).is_err(),
            "mode={mode}"
        );
    }
}

#[test]
fn property_batch_rejects_duplicates_behavior_structural_and_invalid_late_values() {
    let (adapter, asset, doc, nodes) = fixture();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let original = request(
        asset,
        vec![
            edit(nodes[0], "text", text_value("first change")),
            edit(doc.root, "name", text_value("new_root")),
        ],
    );
    for (key, value) in [
        ("attribute.bind", text_value("x")),
        ("attribute.bind-property", text_value("text")),
        ("attribute.on-click", text_value("action")),
        ("attribute.command", text_value("action")),
        ("attribute.onClick", text_value("action")),
        ("attribute.width", text_value("500")),
        ("attribute.slot-width", text_value("500")),
        ("attribute.id", text_value("root2")),
        ("parent", text_value("x")),
        ("children", SemanticValue::Null),
        ("visible", text_value("true")),
        ("text", SemanticValue::Null),
        ("attribute.font-size", text_value("broken")),
    ] {
        let mut action = original.clone();
        let fields = fields(&mut entries(&mut action)[1]);
        if key == "attribute.font-size" {
            fields.insert(
                name("ui.node"),
                SemanticValue::Reference(Box::new(widget_ref(asset, nodes[1]))),
            );
        }
        fields.insert(name("ui.property_name"), text_value(key));
        fields.insert(name("ui.property_value"), value);
        assert!(
            adapter.apply_action(asset, &bytes, 5, &action).is_err(),
            "key={key}"
        );
    }
    let mut duplicate = original.clone();
    let first = entries(&mut duplicate)[0].clone();
    entries(&mut duplicate).push(first);
    assert!(adapter.apply_action(asset, &bytes, 5, &duplicate).is_err());
    let mut unknown = original.clone();
    fields(&mut entries(&mut unknown)[1]).insert(name("ui.extra"), SemanticValue::Null);
    assert!(adapter.apply_action(asset, &bytes, 5, &unknown).is_err());
    let mut mixed = original;
    mixed
        .arguments
        .insert(name("ui.property_name"), text_value("text"));
    assert!(adapter.apply_action(asset, &bytes, 5, &mixed).is_err());
}

#[test]
fn property_batch_has_count_and_encoded_byte_budgets_in_both_entry_points() {
    let (adapter, asset, doc, nodes) = fixture();
    let bytes = adapter.encode_layout(&doc).unwrap();
    assert!(UiAuthorCommandPlan::properties_set(Some(asset), vec![]).is_err());
    assert!(
        UiAuthorCommandPlan::properties_set(
            Some(asset),
            vec![edit(nodes[0], "text", text_value("x")); MAX_PROPERTY_EDITS + 1]
        )
        .is_err()
    );
    assert!(
        UiAuthorCommandPlan::properties_set(
            Some(asset),
            vec![edit(
                nodes[0],
                "text",
                SemanticValue::Text("\n".repeat(40_000))
            )]
        )
        .is_err()
    );
    let original = request(asset, vec![edit(nodes[0], "text", text_value("x"))]);
    for mode in 0..3 {
        let mut action = original.clone();
        match mode {
            0 => entries(&mut action).clear(),
            1 => {
                let first = entries(&mut action)[0].clone();
                *entries(&mut action) = vec![first; MAX_PROPERTY_EDITS + 1];
            }
            _ => {
                fields(&mut entries(&mut action)[0]).insert(
                    name("ui.property_value"),
                    SemanticValue::Text("\n".repeat(40_000)),
                );
            }
        }
        assert_eq!(
            adapter
                .apply_action(asset, &bytes, 5, &action)
                .unwrap_err()
                .code,
            ProjectErrorCode::BudgetExceeded
        );
    }
}

#[test]
fn property_batch_discovery_is_current_only_and_exposes_widget_affordance() {
    let (adapter, asset, doc, _) = fixture();
    let schema = adapter.operation_schema().unwrap();
    let operation = schema
        .operations
        .iter()
        .find(|op| op.action.operation.as_str() == "ui.properties_set")
        .unwrap();
    assert_eq!(operation.target_kinds, [name("ui.widget")].into());
    assert_eq!(operation.action.parameters.len(), 1);
    assert!(operation.action.parameters[0].schema.required);
    let snapshot = snapshot(asset, 5, &doc).unwrap();
    assert!(
        snapshot
            .nodes
            .iter()
            .filter(|node| node.reference.kind.as_str() == "ui.widget")
            .all(|node| {
                node.affordances
                    .iter()
                    .any(|action| action.operation.as_str() == "ui.properties_set")
            })
    );
    assert!(
        UiProjectAdapter::new()
            .operation_schema()
            .unwrap()
            .operations
            .iter()
            .any(|op| op.action.operation.as_str() == "ui.properties_set")
    );
}

#[test]
fn current_property_header_is_strict_and_formal_retired_ui_histories_are_rejected() {
    struct Environment([u64; 3]);
    impl cell_project::ProjectDomainPreparationBudget for Environment {
        fn reserve(&mut self, w: u64, s: u64, r: u64) -> Result<(), ProjectCommandError> {
            let mut next = self.0;
            for (i, v) in [w, s, r].into_iter().enumerate() {
                next[i] = next[i].checked_sub(v).ok_or_else(|| {
                    ProjectCommandError::new(
                        ProjectErrorCode::BudgetExceeded,
                        "current-history fixture environment",
                    )
                })?;
            }
            self.0 = next;
            Ok(())
        }
    }
    let (adapter, asset, doc, nodes) = fixture();
    adapter
        .prepare_environment(&mut Environment([256 << 20, 64 << 20, 64 << 20]))
        .unwrap();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let root = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
    let action = request(
        asset,
        vec![edit(nodes[0], "text", text_value("current history"))],
    );
    let prepared = root.prepare_action(asset, 5, &action).unwrap().unwrap();
    assert_eq!(prepared.delta["schema_id"], "cell.ui.property_records");
    assert_eq!(prepared.delta["schema_version"], 1);
    adapter
        .validate_persisted_delta(asset, root.schema(), &prepared.delta)
        .unwrap();
    for field in ["schema_id", "schema_version", "asset", "edits"] {
        let mut missing = prepared.delta.clone();
        missing.as_object_mut().unwrap().remove(field);
        assert!(
            adapter
                .validate_persisted_delta(asset, root.schema(), &missing)
                .is_err(),
            "missing {field}"
        );
        assert!(root.transition(&missing, false).is_err());
    }
    for version in [
        serde_json::json!(0),
        serde_json::json!(2),
        serde_json::json!(true),
        serde_json::json!(1.0),
        serde_json::json!("1"),
    ] {
        let mut altered = prepared.delta.clone();
        altered["schema_version"] = version;
        assert!(
            adapter
                .validate_persisted_delta(asset, root.schema(), &altered)
                .is_err()
        );
        assert!(root.transition(&altered, false).is_err());
    }
    let mut extra = prepared.delta.clone();
    extra["unknown"] = serde_json::json!(true);
    assert!(
        adapter
            .validate_persisted_delta(asset, root.schema(), &extra)
            .is_err()
    );
    assert!(root.transition(&extra, false).is_err());
    let mut old_property = prepared.delta.clone();
    old_property["schema_id"] = serde_json::json!("cell.ui.property-effect.v1");
    old_property
        .as_object_mut()
        .unwrap()
        .remove("schema_version");
    let delete = SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: widget_ref(asset, nodes[0]),
        operation: name("ui.widget_delete"),
        arguments: BTreeMap::new(),
        expected_revision: Some(5),
        dry_run: false,
    };
    let removed = adapter.apply_action(asset, &bytes, 5, &delete).unwrap();
    let old_structure = serde_json::json!({"schema_id":"cell.ui.structure_effect","schema_version":1,"asset":asset,"request":delete,"before":String::from_utf8(bytes.clone()).unwrap(),"after":String::from_utf8(removed.bytes).unwrap()});
    for retired in [old_property, old_structure] {
        assert!(
            adapter
                .validate_persisted_delta(asset, root.schema(), &retired)
                .is_err(),
            "published old UI histories are intentionally retired, not alpha compatibility inputs"
        );
        assert!(root.transition(&retired, false).is_err());
        assert!(root.transition(&retired, true).is_err());
        assert_eq!(root.encode(), bytes);
    }
    // Full Image/read capability is retained independently of retired Full history.
    assert_eq!(adapter.canonical_image_bytes(asset, &bytes).unwrap(), bytes);
    assert!(!adapter.supports_full_action(&action));
    assert_eq!(
        adapter
            .validate_full_action(asset, root.as_ref(), 5, &action)
            .err()
            .unwrap()
            .code,
        ProjectErrorCode::Unsupported
    );
}
