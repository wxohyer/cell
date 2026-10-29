//! 独立完整模型 oracle；不使用生产局部身份派生函数构造预期值。
use super::*;
use crate::layout_document::{LayoutBudget, LayoutDocument, UiContentContainer, UiLayoutNode};
use cell_id::{CellId, IdGeneratorExt, SequenceIdGenerator, TypedCellId};

fn local_id(nonce: CellId, key: &str) -> NodeId {
    let mut input = b"cell.project.domain-full-local-id.v1\0".to_vec();
    input.extend_from_slice(nonce.as_bytes());
    input.extend_from_slice(&(key.len() as u32).to_be_bytes());
    input.extend_from_slice(key.as_bytes());
    input.extend_from_slice(&0u64.to_be_bytes());
    let digest = db::BlobId::for_bytes(&input);
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest.as_bytes()[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x80;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    NodeId::from_raw(CellId::from_bytes(bytes).unwrap())
}
fn fixture() -> (UiProjectAdapter, AssetId, LayoutDocument, CellId) {
    let adapter = UiProjectAdapter::new();
    let mut ids = SequenceIdGenerator::new(73_000_000);
    let asset = ids.generate();
    let nonce = ids.generate::<cell_project::ProjectCommandId>().into_raw();
    let doc = adapter
        .decode_layout(&adapter.create_layout_document(asset).unwrap())
        .unwrap();
    (adapter, asset, doc, nonce)
}
fn request(
    asset: AssetId,
    target: NodeId,
    revision: u64,
    operation: &str,
    args: BTreeMap<SemanticName, SemanticValue>,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: SequenceIdGenerator::new(73_100_000).generate(),
        target: widget_ref(asset, target),
        operation: name(operation),
        arguments: args,
        expected_revision: Some(revision),
        dry_run: false,
    }
}
fn compare_complete(
    adapter: &UiProjectAdapter,
    asset: AssetId,
    before: &LayoutDocument,
    expected: &LayoutDocument,
    result: &ProjectDomainApplyResult,
    revision: u64,
) {
    assert_eq!(
        result.bytes,
        adapter.encode_layout(expected).unwrap(),
        "independent complete model bytes"
    );
    let a = layout_adapter::snapshot(asset, revision, before).unwrap();
    let b = layout_adapter::snapshot(asset, revision + 1, expected).unwrap();
    assert_eq!(
        serde_json::to_vec(&result.diff).unwrap(),
        serde_json::to_vec(&cell_semantics::diff_complete_snapshots(&a, &b).unwrap()).unwrap()
    );
    assert_eq!(
        serde_json::to_vec(&result.reverse_diff).unwrap(),
        serde_json::to_vec(&cell_semantics::diff_complete_snapshots(&b, &a).unwrap()).unwrap()
    );
}
#[test]
fn full_create_matches_independent_ids_complete_tree_and_bidirectional_diff() {
    for tag in [
        "Label",
        "Frame",
        "OverlayPanel",
        "AnchorPanel",
        "VBox",
        "GridPanel",
        "DockPanel",
        "WrapBox",
    ] {
        let (adapter, asset, before, nonce) = fixture();
        let registry = eui::WidgetFactoryRegistry::default();
        let action = request(
            asset,
            before.root,
            0,
            "ui.widget_create",
            BTreeMap::from([(name("ui.widget_kind"), SemanticValue::Text(tag.into()))]),
        );
        let result = layout_adapter::apply_with_allocation(
            &adapter,
            asset,
            &adapter.encode_layout(&before).unwrap(),
            0,
            &action,
            None,
            Some(nonce),
        )
        .unwrap();
        let mut expected = before.clone();
        let mut node = UiLayoutNode::new_with_id(tag, local_id(nonce, "ui/widget/node"));
        node.name = tag.to_ascii_lowercase();
        if tag == "Label" {
            node.text = "标签".into();
        }
        let slot = expected.default_slot(expected.root, &registry).unwrap();
        if registry.descriptor(tag).unwrap().child_policy
            == eui::declarative::WidgetChildPolicy::Single
        {
            let mut content = UiLayoutNode::new_with_id(
                "AnchorPanel",
                local_id(nonce, "ui/widget/default-content"),
            );
            content.name = "content".into();
            expected
                .add_node_with_content(
                    expected.root,
                    0,
                    UiContentContainer { node, content },
                    slot,
                    &registry,
                    LayoutBudget::default(),
                )
                .unwrap();
        } else {
            expected
                .add_node(
                    expected.root,
                    0,
                    node,
                    slot,
                    &registry,
                    LayoutBudget::default(),
                )
                .unwrap();
        }
        compare_complete(&adapter, asset, &before, &expected, &result, 0);
        let repeated = layout_adapter::apply_with_allocation(
            &adapter,
            asset,
            &adapter.encode_layout(&before).unwrap(),
            0,
            &action,
            None,
            Some(nonce),
        )
        .unwrap();
        assert_eq!(result.bytes, repeated.bytes);
        assert_eq!(result.diff, repeated.diff);
        let mut collision = action.clone();
        collision.expected_revision = Some(1);
        assert!(
            layout_adapter::apply_with_allocation(
                &adapter,
                asset,
                &result.bytes,
                1,
                &collision,
                None,
                Some(nonce)
            )
            .is_err(),
            "allocated IDs cannot collide with current tree"
        );
    }
}
#[test]
fn full_text_name_visibility_match_complete_model_and_reverse_changes() {
    let (adapter, asset, mut doc, nonce) = fixture();
    let create = request(
        asset,
        doc.root,
        0,
        "ui.widget_create",
        BTreeMap::from([(name("ui.widget_kind"), SemanticValue::Text("Label".into()))]),
    );
    let created = layout_adapter::apply_with_allocation(
        &adapter,
        asset,
        &adapter.encode_layout(&doc).unwrap(),
        0,
        &create,
        None,
        Some(nonce),
    )
    .unwrap();
    doc = adapter.decode_layout(&created.bytes).unwrap();
    let node = local_id(nonce, "ui/widget/node");
    for (i, (property, value)) in [
        ("text", SemanticValue::Text("完整文本\n中文🙂".into())),
        ("name", SemanticValue::Text("authored_name".into())),
        ("visible", SemanticValue::Bool(false)),
    ]
    .into_iter()
    .enumerate()
    {
        let revision = i as u64 + 1;
        let action = request(
            asset,
            node,
            revision,
            "ui.property_set",
            BTreeMap::from([
                (
                    name("ui.property_name"),
                    SemanticValue::Text(property.into()),
                ),
                (name("ui.property_value"), value.clone()),
            ]),
        );
        let mut expected = doc.clone();
        let target = expected.nodes.get_mut(&node).unwrap();
        match value {
            SemanticValue::Text(v) if property == "text" => target.text = v,
            SemanticValue::Text(v) => target.name = v,
            SemanticValue::Bool(v) => target.visible = v,
            _ => unreachable!(),
        }
        let result = layout_adapter::apply_with_allocation(
            &adapter,
            asset,
            &adapter.encode_layout(&doc).unwrap(),
            revision,
            &action,
            None,
            None,
        )
        .unwrap();
        compare_complete(&adapter, asset, &doc, &expected, &result, revision);
        doc = expected;
    }
}

#[test]
fn full_parent_slot_signed_zero_and_explicit_fields_have_complete_diff_witness() {
    use crate::layout_document::{StoredAnchorAxis, StoredItemLayout, StoredSlot};
    let (adapter, asset, mut doc, nonce) = fixture();
    let registry = eui::WidgetFactoryRegistry::default();
    let mut parent = UiLayoutNode::new_with_id("AnchorPanel", local_id(nonce, "ui/widget/node"));
    parent.name = "anchor".into();
    let parent_id = parent.id;
    let slot = doc.default_slot(doc.root, &registry).unwrap();
    doc.add_node(
        doc.root,
        0,
        parent,
        slot,
        &registry,
        LayoutBudget::default(),
    )
    .unwrap();
    let child_id = local_id(nonce, "ui/widget/default-content");
    let mut child = UiLayoutNode::new_with_id("Label", child_id);
    child.name = "signed_zero_label".into();
    let original = StoredSlot::Anchor {
        item: StoredItemLayout::default(),
        x: StoredAnchorAxis::Point {
            at: 0.0,
            offset: 0.0,
        },
        y: StoredAnchorAxis::Point {
            at: 0.0,
            offset: 0.0,
        },
        pivot: [0.0, 0.0],
    };
    doc.add_node(
        parent_id,
        0,
        child,
        original,
        &registry,
        LayoutBudget::default(),
    )
    .unwrap();
    let edited = StoredSlot::Anchor {
        item: StoredItemLayout::default(),
        x: StoredAnchorAxis::Point {
            at: -0.0,
            offset: -0.0,
        },
        y: StoredAnchorAxis::Point {
            at: 0.0,
            offset: 0.0,
        },
        pivot: [-0.0, 0.0],
    };
    let action = request(
        asset,
        child_id,
        4,
        "ui.layout_set",
        BTreeMap::from([(
            name("ui.slot"),
            UiProjectAdapter::slot_value(&edited).unwrap(),
        )]),
    );
    let mut expected = doc.clone();
    expected.nodes.get_mut(&parent_id).unwrap().children[0].slot = edited;
    let before = adapter.encode_layout(&doc).unwrap();
    let expected_bytes = adapter.encode_layout(&expected).unwrap();
    assert_ne!(
        before, expected_bytes,
        "canonical representation retains signed zero"
    );
    let result =
        layout_adapter::apply_with_allocation(&adapter, asset, &before, 4, &action, None, None)
            .unwrap();
    compare_complete(&adapter, asset, &doc, &expected, &result, 4);
    assert!(!result.diff.changes.is_empty());
    assert!(!result.reverse_diff.changes.is_empty());
    let encoded = serde_json::to_string(&result.diff).unwrap();
    assert!(
        encoded.contains("ui.child_links_canonical"),
        "exact typed parent edge witness must survive numeric PartialEq"
    );
    let invalid = request(
        asset,
        child_id,
        4,
        "ui.layout_set",
        BTreeMap::from([(
            name("ui.slot"),
            UiProjectAdapter::slot_value(&StoredSlot::Content {}).unwrap(),
        )]),
    );
    assert!(
        layout_adapter::apply_with_allocation(&adapter, asset, &before, 4, &invalid, None, None)
            .is_err()
    );
    assert_eq!(adapter.encode_layout(&doc).unwrap(), before);
}

#[test]
fn full_layout_uses_real_parent_edges_for_all_container_families_and_conflicts() {
    use crate::layout_document::{
        StoredAlign, StoredAnchorAxis, StoredDockRegion, StoredItemLayout, StoredLength, StoredSlot,
    };
    let mut item = StoredItemLayout::default();
    item.width = StoredLength::Pixels(123.0);
    item.margin = [1.0, 2.0, 3.0, 4.0];
    let cases = vec![
        (
            "OverlayPanel",
            StoredSlot::Overlay {
                item,
                horizontal: StoredAlign::Center,
                vertical: StoredAlign::End,
            },
        ),
        (
            "AnchorPanel",
            StoredSlot::Anchor {
                item,
                x: StoredAnchorAxis::Point {
                    at: 0.5,
                    offset: 12.0,
                },
                y: StoredAnchorAxis::Stretch {
                    min: 0.0,
                    max: 1.0,
                    start_inset: 2.0,
                    end_inset: 4.0,
                },
                pivot: [0.5, 0.5],
            },
        ),
        (
            "VBox",
            StoredSlot::Linear {
                item,
                grow: 2.0,
                cross_align: StoredAlign::Center,
            },
        ),
        ("GridPanel", StoredSlot::grid(2, 0)),
        ("DockPanel", StoredSlot::dock(StoredDockRegion::Left)),
        ("WrapBox", StoredSlot::Wrap { item }),
    ];
    for (tag, edited) in cases {
        let (adapter, asset, mut doc, nonce) = fixture();
        let registry = eui::WidgetFactoryRegistry::default();
        doc.nodes.get_mut(&doc.root).unwrap().tag = tag.into();
        let child = UiLayoutNode::new_with_id("Label", local_id(nonce, "ui/widget/node"));
        let child_id = child.id;
        let default = doc.default_slot(doc.root, &registry).unwrap();
        doc.add_node(
            doc.root,
            0,
            child,
            default,
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
        let before = adapter.encode_layout(&doc).unwrap();
        let a = request(
            asset,
            child_id,
            2,
            "ui.layout_set",
            BTreeMap::from([(
                name("ui.slot"),
                UiProjectAdapter::slot_value(&edited).unwrap(),
            )]),
        );
        let result =
            layout_adapter::apply_with_allocation(&adapter, asset, &before, 2, &a, None, None)
                .unwrap();
        let mut expected = doc.clone();
        expected.nodes.get_mut(&doc.root).unwrap().children[0].slot = edited;
        compare_complete(&adapter, asset, &doc, &expected, &result, 2);
        assert_eq!(adapter.encode_layout(&doc).unwrap(), before);
        if matches!(edited, StoredSlot::Grid { .. } | StoredSlot::Dock { .. }) {
            let other =
                UiLayoutNode::new_with_id("Label", local_id(nonce, "ui/widget/default-content"));
            let other_id = other.id;
            let free = expected.default_slot(expected.root, &registry).unwrap();
            expected
                .add_node(
                    expected.root,
                    1,
                    other,
                    free,
                    &registry,
                    LayoutBudget::default(),
                )
                .unwrap();
            let b = adapter.encode_layout(&expected).unwrap();
            let collision = request(
                asset,
                other_id,
                3,
                "ui.layout_set",
                BTreeMap::from([(
                    name("ui.slot"),
                    UiProjectAdapter::slot_value(&edited).unwrap(),
                )]),
            );
            assert!(
                layout_adapter::apply_with_allocation(
                    &adapter, asset, &b, 3, &collision, None, None
                )
                .is_err(),
                "occupied real {tag} slot must reject atomically"
            );
            assert_eq!(adapter.encode_layout(&expected).unwrap(), b);
        }
    }
}

#[test]
fn builtin_static_metadata_rows_with_all_unfiltered_affordances_fit_reviewed_upper() {
    let (adapter, asset, base, nonce) = fixture();
    let registry = cell_ui_eui::author_registry();
    let all = crate::discovery::schema()
        .operations
        .into_iter()
        .map(|op| op.action)
        .collect::<Vec<_>>();
    assert!(!all.is_empty());
    let tags = crate::layout_document::author_widget_tags(&registry);
    assert!(!tags.is_empty());
    let mut maximum = 0usize;
    let mut maximum_tag = String::new();
    let mut maximum_row = String::new();
    let mut rows = 0usize;
    let mut saw_behavior = false;
    let mut saw_root = false;
    let cases = tags
        .iter()
        .map(|tag| (tag.as_str(), None))
        .chain([("TextInput", Some("false")), ("TextInput", Some("true"))]);
    for (tag, password) in cases {
        let mut doc = base.clone();
        let mut node = UiLayoutNode::new_with_id(tag, local_id(nonce, "ui/widget/node"));
        node.name = "n".into();
        node.text = layout_adapter::default_widget_text(tag).into();
        if let Some(password) = password {
            node.attributes.insert("password".into(), password.into());
        }
        let child = node.id;
        // snapshot only: every compiled Builtin is represented, including Single's fixed metadata.
        let slot = doc.default_slot(doc.root, &registry).unwrap();
        doc.nodes
            .get_mut(&doc.root)
            .unwrap()
            .children
            .push(cell_ui::ChildLink {
                public_slot: None,
                child,
                slot,
            });
        doc.nodes.insert(child, node);
        let mut root_doc = base.clone();
        let root_node = root_doc.nodes.get_mut(&root_doc.root).unwrap();
        root_node.tag = tag.to_owned();
        root_node.name = "n".into();
        root_node.text = layout_adapter::default_widget_text(tag).into();
        if let Some(password) = password {
            root_node
                .attributes
                .insert("password".into(), password.into());
        }
        let snapshots = [
            layout_adapter::snapshot(asset, 0, &doc).unwrap(),
            layout_adapter::snapshot(asset, 0, &root_doc).unwrap(),
        ];
        for mut row in snapshots.into_iter().flat_map(|snapshot| snapshot.nodes) {
            if row.reference == widget_ref(asset, doc.root) {
                saw_root = true;
            }
            if row.reference.kind.as_str() == "behavior.owner" {
                saw_behavior = true;
            }
            row.affordances = all.clone();
            let bytes = serde_json::to_vec(&row).unwrap();
            rows += 1;
            if bytes.len() > maximum {
                maximum = bytes.len();
                maximum_tag = tag.to_owned();
                maximum_row = format!("{:?}", row.reference);
            }
            assert!(
                bytes.len() <= domain_full::MAX_BUILTIN_METADATA_BYTES as usize,
                "Builtin fixed metadata tag={tag} row={:?} actual={} bound={}",
                row.reference,
                bytes.len(),
                domain_full::MAX_BUILTIN_METADATA_BYTES
            );
        }
    }
    assert!(saw_behavior, "behavior.owner fixed row must be included");
    assert!(saw_root);
    assert!(rows >= tags.len() + 2);
    println!(
        "builtin_static_metadata max_bytes={maximum} tag={maximum_tag} row={maximum_row} compiled_tags={} checked_rows={} all_affordances={} math_formula={} inspector={} retainer={}",
        tags.len(),
        rows,
        all.len(),
        cfg!(feature = "math-formula"),
        cfg!(feature = "inspector"),
        cfg!(feature = "retainer")
    );
    let _ = adapter;
}

#[test]
fn full_same_value_at_max_revision_is_exact_noop_but_actual_change_rejects() {
    let (adapter, asset, doc, _) = fixture();
    let bytes = adapter.encode_layout(&doc).unwrap();
    for (property, value, changed) in [
        (
            "name",
            SemanticValue::Text(doc.nodes[&doc.root].name.clone()),
            SemanticValue::Text("actual changed root".into()),
        ),
        (
            "visible",
            SemanticValue::Bool(doc.nodes[&doc.root].visible),
            SemanticValue::Bool(!doc.nodes[&doc.root].visible),
        ),
    ] {
        let a = request(
            asset,
            doc.root,
            u64::MAX,
            "ui.property_set",
            BTreeMap::from([
                (
                    name("ui.property_name"),
                    SemanticValue::Text(property.into()),
                ),
                (name("ui.property_value"), value),
            ]),
        );
        let result = layout_adapter::apply_with_allocation(
            &adapter,
            asset,
            &bytes,
            u64::MAX,
            &a,
            None,
            None,
        )
        .unwrap();
        assert_eq!(result.bytes, bytes);
        assert!(result.diff.changes.is_empty());
        assert!(result.reverse_diff.changes.is_empty());
        let mut change = a;
        change.arguments.insert(name("ui.property_value"), changed);
        assert!(
            layout_adapter::apply_with_allocation(
                &adapter,
                asset,
                &bytes,
                u64::MAX,
                &change,
                None,
                None
            )
            .is_err()
        );
        assert_eq!(adapter.encode_layout(&doc).unwrap(), bytes);
    }
}

#[test]
fn full_reparent_reorder_and_subtree_delete_match_explicit_childlink_tree() {
    use crate::layout_document::{StoredAnchorAxis, StoredItemLayout, StoredSlot};
    let (adapter, asset, mut doc, _) = fixture();
    let registry = cell_ui_eui::author_registry();
    let mut ids = SequenceIdGenerator::new(73_200_000);
    let a = UiLayoutNode::new_with_id("AnchorPanel", ids.generate());
    let a_id = a.id;
    let b = UiLayoutNode::new_with_id("AnchorPanel", ids.generate());
    let b_id = b.id;
    for parent in [a, b] {
        let slot = doc.default_slot(doc.root, &registry).unwrap();
        let index = doc.nodes[&doc.root].children.len();
        doc.add_node(
            doc.root,
            index,
            parent,
            slot,
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
    }
    let label = UiLayoutNode::new_with_id("Label", ids.generate());
    let child = label.id;
    let slot = doc.default_slot(a_id, &registry).unwrap();
    doc.add_node(a_id, 0, label, slot, &registry, LayoutBudget::default())
        .unwrap();
    let mut revision = 3;
    for (destination, policy, explicit) in [
        (b_id, "preserve", None),
        (doc.root, "reset", None),
        (
            a_id,
            "explicit",
            Some(StoredSlot::Anchor {
                item: StoredItemLayout::default(),
                x: StoredAnchorAxis::Point {
                    at: 0.25,
                    offset: 8.0,
                },
                y: StoredAnchorAxis::default(),
                pivot: [0.0, 0.0],
            }),
        ),
    ] {
        let mut args = BTreeMap::from([
            (
                name("ui.parent"),
                SemanticValue::Reference(Box::new(widget_ref(asset, destination))),
            ),
            (name("ui.index"), SemanticValue::Integer(0)),
            (name("ui.layout_policy"), SemanticValue::Text(policy.into())),
        ]);
        if let Some(slot) = explicit {
            args.insert(
                name("ui.slot"),
                UiProjectAdapter::slot_value(&slot).unwrap(),
            );
        }
        let action = request(asset, child, revision, "ui.widget_reparent", args);
        let mut expected = doc.clone();
        let old_parent = expected
            .nodes
            .values()
            .find(|n| n.children.iter().any(|l| l.child == child))
            .unwrap()
            .id;
        let old_index = expected.nodes[&old_parent]
            .children
            .iter()
            .position(|l| l.child == child)
            .unwrap();
        let mut edge = expected
            .nodes
            .get_mut(&old_parent)
            .unwrap()
            .children
            .remove(old_index);
        edge.slot = explicit.unwrap_or_else(|| {
            if policy == "reset" {
                expected.default_slot(destination, &registry).unwrap()
            } else {
                edge.slot
            }
        });
        expected
            .nodes
            .get_mut(&destination)
            .unwrap()
            .children
            .insert(0, edge);
        let result = layout_adapter::apply_with_allocation(
            &adapter,
            asset,
            &adapter.encode_layout(&doc).unwrap(),
            revision,
            &action,
            None,
            None,
        )
        .unwrap();
        compare_complete(&adapter, asset, &doc, &expected, &result, revision);
        doc = expected;
        revision += 1;
    }
    let reorder = request(
        asset,
        a_id,
        revision,
        "ui.widget_reorder",
        BTreeMap::from([(name("ui.index"), SemanticValue::Integer(1))]),
    );
    let mut expected = doc.clone();
    let edge = expected
        .nodes
        .get_mut(&doc.root)
        .unwrap()
        .children
        .remove(0);
    expected
        .nodes
        .get_mut(&doc.root)
        .unwrap()
        .children
        .insert(1, edge);
    let result = layout_adapter::apply_with_allocation(
        &adapter,
        asset,
        &adapter.encode_layout(&doc).unwrap(),
        revision,
        &reorder,
        None,
        None,
    )
    .unwrap();
    compare_complete(&adapter, asset, &doc, &expected, &result, revision);
    doc = expected;
    revision += 1;
    let remove = request(
        asset,
        a_id,
        revision,
        "ui.widget_delete",
        BTreeMap::from([(
            name("ui.nodes"),
            SemanticValue::List(vec![SemanticValue::Reference(Box::new(widget_ref(
                asset, a_id,
            )))]),
        )]),
    );
    let mut expected = doc.clone();
    expected
        .nodes
        .get_mut(&doc.root)
        .unwrap()
        .children
        .retain(|edge| edge.child != a_id);
    expected.nodes.remove(&a_id);
    expected.nodes.remove(&child);
    let result = layout_adapter::apply_with_allocation(
        &adapter,
        asset,
        &adapter.encode_layout(&doc).unwrap(),
        revision,
        &remove,
        None,
        None,
    )
    .unwrap();
    compare_complete(&adapter, asset, &doc, &expected, &result, revision);
    assert!(!expected.nodes.contains_key(&child));
    assert!(expected.nodes.contains_key(&b_id));
}

#[derive(Default)]
struct RecordingBudget {
    calls: Vec<(u64, u64, u64)>,
    deny: bool,
}
impl cell_project::ProjectDomainPreparationBudget for RecordingBudget {
    fn reserve(&mut self, w: u64, s: u64, r: u64) -> Result<(), ProjectCommandError> {
        self.calls.push((w, s, r));
        if self.deny {
            Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "independent sink denied before scan",
            ))
        } else {
            Ok(())
        }
    }
}
#[test]
fn root_open_admission_charges_before_scan_and_large_text_does_not_become_node_count() {
    let (adapter, asset, mut doc, nonce) = fixture();
    let registry = cell_ui_eui::author_registry();
    let mut label = UiLayoutNode::new_with_id("Label", local_id(nonce, "ui/widget/node"));
    label.text = "长文本x".repeat(40_000);
    let slot = doc.default_slot(doc.root, &registry).unwrap();
    doc.add_node(doc.root, 0, label, slot, &registry, LayoutBudget::default())
        .unwrap();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let body = bytes.len() as u64;
    assert!(body > 100_000);
    let mut budget = RecordingBudget::default();
    let upper = adapter
        .working_state_open_upper_bound(asset, &bytes, &mut budget)
        .unwrap()
        .unwrap();
    assert_eq!(
        budget.calls,
        vec![(8 * body + 256, 4 * body + 256, 4 * body + 256)]
    );
    let shape = domain_full::count_source_shape(&bytes).unwrap();
    assert_eq!(shape.nodes, 2);
    assert_eq!(shape.style.retained, 0);
    let k = (2 + 2) * (64u64 * 1024 + 128 * 1024);
    let h = 16 * 64u64 * 1024;
    assert_eq!(
        (upper.work_units, upper.staged_bytes, upper.resident_bytes),
        (
            64 * body + 32 * k + h,
            32 * body + 12 * k + h,
            24 * body + 8 * k + h
        )
    );
    let malformed = b"{ malformed before source decoding";
    let mut denied = RecordingBudget {
        deny: true,
        ..Default::default()
    };
    let error = adapter
        .working_state_open_upper_bound(asset, malformed, &mut denied)
        .unwrap_err();
    assert_eq!(error.code, ProjectErrorCode::BudgetExceeded);
    assert_eq!(
        denied.calls.len(),
        1,
        "no parse can precede failed shared-budget reservation"
    );
    println!(
        "root_open_large_text body_bytes={body} exact_nodes=2 work={} stage={} resident={}",
        upper.work_units, upper.staged_bytes, upper.resident_bytes
    );
}
#[test]
fn root_open_scanner_rejects_escaped_duplicates_unknown_fields_depth_and_wrong_node_shape() {
    let (adapter, asset, doc, _) = fixture();
    let valid = adapter.encode_layout(&doc).unwrap();
    let original = String::from_utf8(valid.clone()).unwrap();
    let parsed: serde_json::Value = serde_json::from_slice(&valid).unwrap();
    let mut malformed = Vec::new();
    for kind in ["missing", "zero", "not_sequence", "unknown"] {
        let mut v = parsed.clone();
        match kind {
            "missing" => {
                v.as_object_mut().unwrap().remove("nodes");
            }
            "zero" => v["nodes"] = serde_json::json!([]),
            "not_sequence" => v["nodes"] = serde_json::json!({}),
            _ => {
                v.as_object_mut()
                    .unwrap()
                    .insert("unknown_current_field".into(), serde_json::Value::Null);
            }
        }
        malformed.push(serde_json::to_vec(&v).unwrap());
    }
    malformed.push(
        format!(
            "{{\"n\\u006fdes\":{},{}",
            serde_json::to_string(&parsed["nodes"]).unwrap(),
            &original[1..]
        )
        .into_bytes(),
    );
    malformed.push(format!("{{\"t\\u0069tle\":\"duplicate\",{}", &original[1..]).into_bytes());
    malformed.push(format!("{original} {{}}").into_bytes());
    malformed.push(b"{".to_vec());
    // Build over-depth raw JSON directly: serde's own recursion limit must not define this oracle.
    malformed.push(
        format!(
            "{{\"nodes\":[{{}}],\"attachment\":{}0{}}}",
            "[".repeat(130),
            "]".repeat(130)
        )
        .into_bytes(),
    );
    for (case, bytes) in malformed.into_iter().enumerate() {
        let mut budget = RecordingBudget::default();
        assert!(
            adapter
                .working_state_open_upper_bound(asset, &bytes, &mut budget)
                .is_err(),
            "invalid structural source {case}"
        );
        assert_eq!(
            budget.calls,
            vec![(
                8 * bytes.len() as u64 + 256,
                4 * bytes.len() as u64 + 256,
                4 * bytes.len() as u64 + 256
            )]
        );
    }
}
#[test]
fn css_projection_counts_selector_declaration_expansion_comments_and_class_bytes_separately() {
    let plain = "Label,Button{font-size:14px;color:#fff;}";
    let (selectors, body) = plain.split_once('{').unwrap();
    let declarations = body.strip_suffix('}').unwrap();
    let select_count = selectors.split(',').count() as u64;
    let declaration_items = declarations.bytes().filter(|b| *b == b';').count() as u64 + 1;
    let expected = (select_count * declarations.len() as u64 + selectors.len() as u64) * 128
        + select_count * (declaration_items + 1) * 512;
    assert_eq!(
        domain_full::stylesheet_projection(plain).unwrap().retained,
        expected
    );
    let commented = "Label,/* ,,,,;;;;{ } */Button{font-size:14px;/*,,;;*/color:#fff;}";
    assert_eq!(
        domain_full::stylesheet_projection(commented)
            .unwrap()
            .retained,
        expected
    );
    assert!(domain_full::stylesheet_projection("Label{/* never ends").is_err());
    assert!(domain_full::stylesheet_projection("Label{color:red").is_err());
    let (adapter, asset, mut doc, nonce) = fixture();
    doc.stylesheet = plain.into();
    let registry = cell_ui_eui::author_registry();
    let mut label = UiLayoutNode::new_with_id("Label", local_id(nonce, "ui/widget/node"));
    label.attributes.insert("class".into(), "α α".into());
    let slot = doc.default_slot(doc.root, &registry).unwrap();
    doc.add_node(doc.root, 0, label, slot, &registry, LayoutBudget::default())
        .unwrap();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let shape = domain_full::count_source_shape(&bytes).unwrap();
    assert_eq!(
        (shape.nodes, shape.class_bytes, shape.class_items),
        (2, 5, 2)
    );
    assert_eq!(shape.style.retained, expected);
    let mut budget = RecordingBudget::default();
    let upper = adapter
        .working_state_open_upper_bound(asset, &bytes, &mut budget)
        .unwrap()
        .unwrap();
    let b = bytes.len() as u64;
    let k = 4 * (64u64 * 1024 + 128 * 1024);
    let h = 16 * 64u64 * 1024;
    let work = expected * (2 + 3 + 5);
    assert_eq!(
        (upper.work_units, upper.staged_bytes, upper.resident_bytes),
        (
            64 * b + 32 * k + h + 64 * work,
            32 * b + 12 * k + h + 32 * work,
            24 * b + 8 * k + h + 8 * expected + 32 * 2
        )
    );
    println!("css_projection retained={expected} class_bytes=5 class_items=2 work={work}");
}
