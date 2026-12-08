//! UI 布局项目适配器的事务原子性、批量操作与复制重映射单元测试。

use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
fn value(v: serde_json::Value) -> SemanticValue {
    match v {
        serde_json::Value::Object(v) => SemanticValue::Object(
            v.into_iter()
                .map(|(k, v)| (name(&format!("ui.{k}")), value(v)))
                .collect(),
        ),
        serde_json::Value::Array(v) => SemanticValue::List(v.into_iter().map(value).collect()),
        v => json_semantic(v).unwrap(),
    }
}
fn request(
    asset: AssetId,
    id: NodeId,
    op: &str,
    args: Vec<(&str, SemanticValue)>,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: SequenceIdGenerator::new(900).generate(),
        target: widget_ref(asset, id),
        operation: name(op),
        arguments: args.into_iter().map(|(k, v)| (name(k), v)).collect(),
        expected_revision: Some(0),
        dry_run: false,
    }
}
fn fixture() -> (UiProjectAdapter, AssetId, LayoutDocument, NodeId) {
    let adapter = UiProjectAdapter::new();
    let asset = SequenceIdGenerator::new(70).generate();
    let mut doc = adapter
        .decode_layout(&adapter.create_layout_document(asset).unwrap())
        .unwrap();
    let node = UiLayoutNode::new("Button");
    let child = node.id;
    doc.add_node(
        doc.root,
        0,
        node,
        eui::OverlaySlot::default().into_stored(),
        &cell_ui_eui::author_registry(),
        LayoutBudget::default(),
    )
    .unwrap();
    (adapter, asset, doc, child)
}

#[test]
fn new_ui_layout_has_an_empty_main_blueprint() {
    let adapter = UiProjectAdapter::new();
    let asset = cell_id::NamespacedIdGenerator::new(cell_id::CellId::from_bytes([7; 16]).unwrap())
        .derive("ui/test/asset");
    let bytes = adapter.create_layout_document(asset).unwrap();
    assert_eq!(bytes, adapter.create_layout_document(asset).unwrap());
    let layout = adapter.decode_layout(&bytes).unwrap();
    let definition = layout.attachment.as_ref().unwrap().inline_definition().unwrap();
    assert_eq!(definition.graphs.len(), 1);
    assert!(definition.graph(definition.main_event_graph.unwrap()).unwrap().nodes.is_empty());
    assert!(definition.handlers.is_empty());
}

#[test]
fn new_layout_documents_use_overlay_root_and_overlay_slots() {
    let adapter = UiProjectAdapter::new();
    let asset = SequenceIdGenerator::new(69).generate();
    let document = adapter
        .decode_layout(&adapter.create_layout_document(asset).unwrap())
        .unwrap();
    assert_eq!(document.nodes[&document.root].tag, "OverlayPanel");
    assert!(document.nodes[&document.root].children.is_empty());
    assert!(matches!(
        document.default_slot(document.root, &cell_ui_eui::author_registry()),
        Ok(StoredSlot::Overlay { .. })
    ));
}
#[test]
fn removing_grid_cell_size_override_revalidates_percent_children_atomically() {
    use crate::layout_document::StoredLength;
    let (adapter, asset, mut doc, child) = fixture();
    doc.nodes.get_mut(&doc.root).unwrap().tag = "GridPanel".into();
    doc.nodes
        .get_mut(&doc.root)
        .unwrap()
        .attributes
        .insert("cell-size".into(), "120 80".into());
    doc.nodes.get_mut(&doc.root).unwrap().children[0].slot = StoredSlot::grid(0, 0);
    let remove = request(
        asset,
        doc.root,
        "ui.property_set",
        vec![
            (
                "ui.property_name",
                SemanticValue::Text("attribute.cell-size".into()),
            ),
            ("ui.property_value", SemanticValue::Null),
        ],
    );
    let bytes = adapter.encode_layout(&doc).unwrap();
    let removed = adapter.apply_action(asset, &bytes, 0, &remove).unwrap();
    assert!(
        !adapter.decode_layout(&removed.bytes).unwrap().nodes[&doc.root]
            .attributes
            .contains_key("cell-size")
    );
    assert!(!removed.diff.changes.is_empty());
    let mut slot = StoredSlot::grid(0, 0);
    if let StoredSlot::Grid { item, .. } = &mut slot {
        item.width = StoredLength::Percent(0.5);
    }
    doc.set_layout(child, slot, &Default::default(), Default::default())
        .unwrap();
    let bytes = adapter.encode_layout(&doc).unwrap();
    assert!(adapter.apply_action(asset, &bytes, 0, &remove).is_err());
    assert_eq!(adapter.encode_layout(&doc).unwrap(), bytes);
    let mut wrong_revision = remove;
    wrong_revision.expected_revision = Some(1);
    assert!(
        adapter
            .apply_action(asset, &bytes, 0, &wrong_revision)
            .is_err()
    );
}
#[test]
fn layout_transaction_projects_every_slot_and_requires_revision_and_identity() {
    let (adapter, asset, doc, child) = fixture();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let mut slot = *doc.layout(child).unwrap();
    if let StoredSlot::Overlay {
        ref mut horizontal,
        ref mut item,
        ..
    } = slot
    {
        *horizontal = crate::layout_document::StoredAlign::Center;
        item.width = crate::layout_document::StoredLength::Pixels(83.5);
    }
    let mut action = request(
        asset,
        child,
        "ui.layout_set",
        vec![("ui.slot", value(serde_json::to_value(slot).unwrap()))],
    );
    let applied = adapter.apply_action(asset, &bytes, 0, &action).unwrap();
    assert_eq!(
        adapter.decode_layout(&applied.bytes).unwrap().layout(child),
        Some(&slot)
    );
    assert!(!applied.diff.changes.is_empty());
    assert!(!applied.reverse_diff.changes.is_empty());
    assert!(adapter.validate_document(&applied.bytes).is_ok());
    assert!(adapter.validate_commit(&applied.bytes).is_ok());
    action.expected_revision = None;
    assert!(adapter.apply_action(asset, &bytes, 0, &action).is_err());
    action.expected_revision = Some(0);
    action.target.kind = name("scene.entity");
    assert!(adapter.apply_action(asset, &bytes, 0, &action).is_err());
    assert_eq!(adapter.encode_layout(&doc).unwrap(), bytes);
}
#[test]
fn current_property_bypass_and_invalid_visual_value_are_atomic() {
    let (adapter, asset, doc, child) = fixture();
    let bytes = adapter.encode_layout(&doc).unwrap();
    for (key, v) in [
        ("attribute.slot-width", "25px"),
        ("attribute.width", "25"),
        ("attribute.font-size", "broken"),
    ] {
        let action = request(
            asset,
            child,
            "ui.property_set",
            vec![
                ("ui.property_name", SemanticValue::Text(key.into())),
                ("ui.property_value", SemanticValue::Text(v.into())),
            ],
        );
        assert!(
            adapter.apply_action(asset, &bytes, 0, &action).is_err(),
            "{key}"
        );
    }
    assert_eq!(adapter.encode_layout(&doc).unwrap(), bytes);
}
#[test]
fn text_input_size_and_functional_properties_use_atomic_author_commands() {
    let (adapter, asset, mut doc, child) = fixture();
    doc.nodes.get_mut(&child).unwrap().tag = "TextInput".into();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let set = |key: &str, value: &str| {
        request(
            asset,
            child,
            "ui.property_set",
            vec![
                (
                    "ui.property_name",
                    SemanticValue::Text(format!("attribute.{key}")),
                ),
                ("ui.property_value", SemanticValue::Text(value.into())),
            ],
        )
    };
    let applied = adapter
        .apply_action(asset, &bytes, 0, &set("size", "large"))
        .unwrap();
    let reopened = adapter.decode_layout(&applied.bytes).unwrap();
    assert_eq!(
        reopened.nodes[&child]
            .attributes
            .get("size")
            .map(String::as_str),
        Some("large")
    );
    assert!(!applied.diff.changes.is_empty());
    assert!(adapter.validate_commit(&applied.bytes).is_ok());
    for (key, value) in [
        ("size", "100 20"),
        ("size", "huge"),
        ("max-length", "-1"),
        ("variant", "flat"),
        ("status", "success"),
        ("allow-clear", "yes"),
        ("width", "25"),
        ("height", "25"),
    ] {
        assert!(
            adapter
                .apply_action(asset, &bytes, 0, &set(key, value))
                .is_err(),
            "{key}={value}"
        );
    }
    assert_eq!(adapter.encode_layout(&doc).unwrap(), bytes);
    doc.nodes.get_mut(&child).unwrap().tag = "Button".into();
    let button_bytes = adapter.encode_layout(&doc).unwrap();
    assert!(
        adapter
            .apply_action(asset, &button_bytes, 0, &set("size", "large"))
            .is_err(),
        "other tags retain the established geometry-bypass policy"
    );
}

#[cfg(feature = "time-picker")]
#[test]
fn time_picker_properties_are_atomic_and_survive_encode_reopen() {
    let (adapter, asset, mut doc, child) = fixture();
    doc.nodes.get_mut(&child).unwrap().tag = "TimePicker".into();
    let mut bytes = adapter.encode_layout(&doc).unwrap();
    let set = |key: &str, value: &str| {
        request(
            asset,
            child,
            "ui.property_set",
            vec![
                (
                    "ui.property_name",
                    SemanticValue::Text(format!("attribute.{key}")),
                ),
                ("ui.property_value", SemanticValue::Text(value.into())),
            ],
        )
    };
    for (key, value) in [
        ("size", "large"),
        ("variant", "filled"),
        ("status", "warning"),
        ("value", "13:30:56"),
        ("format", "HH:mm"),
        ("minute-step", "15"),
        ("disabled-hours", "0,1,2"),
        ("need-confirm", "true"),
        ("input-read-only", "true"),
        ("placement", "top-right"),
    ] {
        let applied = adapter
            .apply_action(asset, &bytes, 0, &set(key, value))
            .unwrap();
        assert!(!applied.diff.changes.is_empty());
        bytes = applied.bytes;
        adapter.validate_commit(&bytes).unwrap();
        let reopened = adapter.decode_layout(&bytes).unwrap();
        assert_eq!(reopened.nodes[&child].attributes[key], value);
    }
    let saved = bytes.clone();
    for (key, value) in [
        ("size", "100 20"),
        ("variant", "flat"),
        ("status", "success"),
        ("value", "1::2"),
        ("value", "13:30:56:99"),
        ("format", "garbage"),
        ("need-confirm", "yes"),
        ("hour-step", "25"),
        ("minute-step", "0"),
        ("second-step", "1.5"),
        ("disabled-hours", "24"),
        ("disabled-minutes", "-1"),
        ("disabled-seconds", "60"),
        ("placement", "middle"),
        ("width", "25"),
        ("height", "25"),
    ] {
        assert!(
            adapter
                .apply_action(asset, &saved, 0, &set(key, value))
                .is_err(),
            "{key}={value}"
        );
        assert_eq!(
            adapter
                .encode_layout(&adapter.decode_layout(&saved).unwrap())
                .unwrap(),
            saved
        );
    }
    let reopened = adapter.decode_layout(&saved).unwrap();
    assert_eq!(reopened.nodes[&child].attributes["value"], "13:30:56");
    assert_eq!(reopened.nodes[&child].attributes["format"], "HH:mm");
}

// The TimePicker Project command / persistence lifecycle now runs with a
// real Reference provider and independent author/Saved assertions in
// reference_current_recovery_tests.
#[test]
fn copies_remap_identity_and_preserve_internal_slots() {
    let (adapter, asset, doc, _) = fixture();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let destination = SequenceIdGenerator::new(99).generate();
    let copied = adapter
        .duplicate_document_with_identities(
            asset,
            destination,
            &bytes,
            &cell_project::ProjectDocumentIdentityMap {
                assets: std::clone::Clone::clone(&BTreeMap::new()),
                ..Default::default()
            },
        )
        .unwrap();
    let copy = adapter.decode_layout(&copied).unwrap();
    assert!(copy.nodes.keys().all(|id| !doc.nodes.contains_key(id)));
    assert_eq!(
        copy.nodes[&copy.root].children[0].slot,
        doc.nodes[&doc.root].children[0].slot
    );
    assert_eq!(
        copied,
        adapter
            .duplicate_document_with_identities(
                asset,
                destination,
                &bytes,
                &cell_project::ProjectDocumentIdentityMap {
                    assets: std::clone::Clone::clone(&BTreeMap::new()),
                    ..Default::default()
                }
            )
            .unwrap()
    );
}
#[test]
fn default_names_and_text_are_readable_unique_and_separate_from_identity() {
    let (adapter, asset, mut doc, _) = fixture();
    let mut identities = BTreeSet::new();
    for (revision, (kind, expected_name, expected_text, explicit)) in [
        ("Button", "button", "按钮", None),
        ("Button", "button_2", "按钮", None),
        ("Label", "label", "标签", None),
        ("Typography", "typography", "段落文本", None),
        ("TextInput", "textinput", "", None),
        ("Frame", "content", "", Some("content")),
        ("Frame", "frame", "", None),
    ]
    .into_iter()
    .enumerate()
    {
        let revision = revision as u64;
        let mut arguments = vec![("ui.widget_kind", SemanticValue::Text(kind.into()))];
        if let Some(explicit) = explicit {
            arguments.push(("ui.name", SemanticValue::Text(explicit.into())));
        }
        let mut action = request(asset, doc.root, "ui.widget_create", arguments);
        // 每次是新的已确认作者操作，不复用同一个 nonce 与旧作者 revision。
        action.request_id = SequenceIdGenerator::new(910 + u128::from(revision)).generate();
        action.expected_revision = Some(revision);
        let applied = adapter
            .apply_action(
                asset,
                &adapter.encode_layout(&doc).unwrap(),
                revision,
                &action,
            )
            .unwrap();
        let next = adapter.decode_layout(&applied.bytes).unwrap();
        let id = next.nodes[&next.root].children.last().unwrap().child;
        assert!(identities.insert(id));
        assert!(!doc.nodes.contains_key(&id));
        assert_eq!(next.nodes[&id].name, expected_name);
        assert_eq!(next.nodes[&id].text, expected_text);
        assert!(!expected_name.contains(&id.to_string()));
        if kind == "Frame" {
            let child = next.nodes[&id].children[0].child;
            assert_eq!(
                next.nodes[&child].name,
                if explicit.is_some() {
                    "content_2"
                } else {
                    "content_3"
                }
            );
        }
        doc = next;
    }
    let all_names: BTreeSet<_> = doc.nodes.values().map(|node| &node.name).collect();
    assert_eq!(all_names.len(), doc.nodes.len());
    let target = doc.nodes[&doc.root].children[1].child;
    let rename = request(
        asset,
        target,
        "ui.property_set",
        vec![
            ("ui.property_name", SemanticValue::Text("name".into())),
            ("ui.property_value", SemanticValue::Text("renamed".into())),
        ],
    );
    let renamed = adapter
        .apply_action(asset, &adapter.encode_layout(&doc).unwrap(), 0, &rename)
        .unwrap();
    let renamed = adapter.decode_layout(&renamed.bytes).unwrap();
    assert_eq!(renamed.nodes[&target].id, target);
    assert_eq!(renamed.nodes[&target].name, "renamed");
}

#[test]
fn every_palette_tag_is_discoverable_and_creates_a_valid_document() {
    let (adapter, asset, doc, _) = fixture();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let registry = cell_ui_eui::author_registry();
    let tags = crate::layout_document::author_widget_tags(&registry);
    assert!(!tags.iter().any(|tag| tag == "ApplicationLayerHost"));
    for expected in [
        "Frame",
        "Visibility",
        "SizeBox",
        "ScrollView",
        "Typography",
        "GridPanel",
        "UniformGridPanel",
        "WrapBox",
        "DockPanel",
    ] {
        assert!(tags.iter().any(|tag| tag == expected), "missing {expected}");
    }
    let schema = crate::discovery::schema();
    let allowed = &schema
        .operations
        .iter()
        .find(|op| op.action.operation.as_str() == "ui.widget_create")
        .unwrap()
        .action
        .parameters
        .iter()
        .find(|p| p.name.as_str() == "ui.widget_kind")
        .unwrap()
        .schema
        .allowed;
    for tag in tags {
        assert!(
            allowed.contains(&SemanticValue::Text(tag.clone())),
            "undiscoverable {tag}"
        );
        let action = request(
            asset,
            doc.root,
            "ui.widget_create",
            vec![("ui.widget_kind", SemanticValue::Text(tag.clone()))],
        );
        let result = adapter
            .apply_action(asset, &bytes, 0, &action)
            .unwrap_or_else(|error| panic!("{tag}: {error:?}"));
        let created = adapter.decode_layout(&result.bytes).unwrap();
        let id = created.nodes[&doc.root].children.last().unwrap().child;
        assert_eq!(created.nodes[&id].tag, tag);
        if registry.descriptor(&tag).unwrap().child_policy
            == eui::declarative::WidgetChildPolicy::Single
        {
            assert_eq!(created.nodes[&id].children.len(), 1);
            let link = &created.nodes[&id].children[0];
            assert_eq!(link.slot, StoredSlot::Content {});
            assert_eq!(created.nodes[&link.child].tag, "AnchorPanel");
        }
    }
    for alias in [
        "text_input",
        "hbox",
        "vbox",
        "anchor_panel",
        "overlay_panel",
        "panel",
    ] {
        assert!(allowed.contains(&SemanticValue::Text(alias.into())));
        assert!(crate::layout_document::author_widget_tag(&registry, alias).is_some());
    }
}
#[test]
fn single_container_create_includes_content_and_failed_parent_keeps_bytes() {
    let (adapter, asset, doc, leaf) = fixture();
    let bytes = adapter.encode_layout(&doc).unwrap();
    for kind in ["frame", "visibility"] {
        let action = request(
            asset,
            doc.root,
            "ui.widget_create",
            vec![("ui.widget_kind", SemanticValue::Text(kind.into()))],
        );
        let applied = adapter.apply_action(asset, &bytes, 0, &action).unwrap();
        let result = adapter.decode_layout(&applied.bytes).unwrap();
        assert_eq!(result.nodes.len(), doc.nodes.len() + 2);
        let container = result.nodes[&doc.root].children.last().unwrap().child;
        let link = &result.nodes[&container].children[0];
        assert_eq!(link.slot, StoredSlot::Content {});
        assert_eq!(result.nodes[&link.child].tag, "AnchorPanel");
        assert!(!applied.diff.changes.is_empty());
        let mut invalid = action;
        invalid.target = widget_ref(asset, leaf);
        assert!(adapter.apply_action(asset, &bytes, 0, &invalid).is_err());
    }
    assert_eq!(adapter.encode_layout(&doc).unwrap(), bytes);
}

#[test]
fn batch_layout_validates_every_reference_and_rejects_partial_edits() {
    let (adapter, asset, mut doc, first) = fixture();
    let second_node = UiLayoutNode::new("Button");
    let second = second_node.id;
    doc.add_node(
        doc.root,
        1,
        second_node,
        eui::OverlaySlot::default().into_stored(),
        &cell_ui_eui::author_registry(),
        LayoutBudget::default(),
    )
    .unwrap();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let mut first_slot = *doc.layout(first).unwrap();
    let mut second_slot = *doc.layout(second).unwrap();
    if let StoredSlot::Anchor { item, .. } = &mut first_slot {
        item.width = crate::layout_document::StoredLength::Pixels(80.);
    }
    if let StoredSlot::Anchor { item, .. } = &mut second_slot {
        item.width = crate::layout_document::StoredLength::Pixels(120.);
    }
    let edit = |id, slot| {
        SemanticValue::Object(BTreeMap::from([
            (
                name("ui.node"),
                SemanticValue::Reference(Box::new(widget_ref(asset, id))),
            ),
            (
                name("ui.slot"),
                UiProjectAdapter::slot_value(&slot).unwrap(),
            ),
        ]))
    };
    let edits = vec![edit(first, first_slot), edit(second, second_slot)];
    let mut action = request(
        asset,
        first,
        "ui.layout_set",
        vec![("ui.edits", SemanticValue::List(edits.clone()))],
    );
    let applied = adapter.apply_action(asset, &bytes, 0, &action).unwrap();
    let after = adapter.decode_layout(&applied.bytes).unwrap();
    assert_eq!(after.layout(first), Some(&first_slot));
    assert_eq!(after.layout(second), Some(&second_slot));
    assert!(adapter.validate_commit(&applied.bytes).is_ok());
    action.arguments.insert(
        name("ui.slot"),
        UiProjectAdapter::slot_value(&first_slot).unwrap(),
    );
    assert!(adapter.apply_action(asset, &bytes, 0, &action).is_err());
    action.arguments.remove(&name("ui.slot"));
    action.arguments.insert(
        name("ui.edits"),
        SemanticValue::List(vec![edits[0].clone(), edits[0].clone()]),
    );
    assert!(adapter.apply_action(asset, &bytes, 0, &action).is_err());
    let mut foreign = edits[1].clone();
    if let SemanticValue::Object(fields) = &mut foreign {
        let SemanticValue::Reference(reference) = fields.get_mut(&name("ui.node")).unwrap()
        else {
            panic!()
        };
        reference.kind = name("scene.entity");
    }
    action.arguments.insert(
        name("ui.edits"),
        SemanticValue::List(vec![edits[0].clone(), foreign]),
    );
    assert!(adapter.apply_action(asset, &bytes, 0, &action).is_err());
    let mut invalid = second_slot;
    if let StoredSlot::Overlay { item, .. } = &mut invalid {
        item.min[0] = -1.;
    }
    assert!(
        doc.set_layouts(
            vec![(first, first_slot), (second, invalid)],
            &cell_ui_eui::author_registry(),
            LayoutBudget::default()
        )
        .is_err()
    );
    assert_eq!(adapter.encode_layout(&doc).unwrap(), bytes);
    let delete = request(
        asset,
        first,
        "ui.widget_delete",
        vec![(
            "ui.nodes",
            SemanticValue::List(vec![
                SemanticValue::Reference(Box::new(widget_ref(asset, first))),
                SemanticValue::Reference(Box::new(widget_ref(asset, second))),
            ]),
        )],
    );
    let removed = adapter.apply_action(asset, &bytes, 0, &delete).unwrap();
    assert_eq!(
        adapter.decode_layout(&removed.bytes).unwrap().nodes.len(),
        1
    );
}
#[test]
fn overlapping_batch_delete_removes_each_subtree_once_and_root_rejection_is_atomic() {
    let (adapter, asset, mut doc, child) = fixture();
    let node = UiLayoutNode::new("AnchorPanel");
    let parent = node.id;
    let registry = WidgetFactoryRegistry::new();
    doc.add_node(
        doc.root,
        1,
        node,
        eui::OverlaySlot::default().into_stored(),
        &registry,
        LayoutBudget::default(),
    )
    .unwrap();
    doc.reparent(
        child,
        parent,
        0,
        ReparentLayout::Reset,
        &registry,
        LayoutBudget::default(),
    )
    .unwrap();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let nodes = |ids: &[NodeId]| {
        SemanticValue::List(
            ids.iter()
                .map(|id| SemanticValue::Reference(Box::new(widget_ref(asset, *id))))
                .collect(),
        )
    };
    let action = request(
        asset,
        child,
        "ui.widget_delete",
        vec![("ui.nodes", nodes(&[parent, child]))],
    );
    let applied = adapter.apply_action(asset, &bytes, 0, &action).unwrap();
    assert_eq!(
        adapter.decode_layout(&applied.bytes).unwrap().nodes.len(),
        1
    );
    let action = request(
        asset,
        child,
        "ui.widget_delete",
        vec![("ui.nodes", nodes(&[child, doc.root]))],
    );
    assert!(adapter.apply_action(asset, &bytes, 0, &action).is_err());
    assert_eq!(adapter.encode_layout(&doc).unwrap(), bytes);
}
