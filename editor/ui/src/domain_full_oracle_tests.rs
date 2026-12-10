//! 独立完整模型 oracle；不使用生产局部身份派生函数构造预期值。
use super::*;
#[path = "test_allocation_meter.rs"]
pub(crate) mod allocation_meter;
use crate::layout_document::{LayoutBudget, LayoutDocument, UiContentContainer, UiLayoutNode};
use cell_id::{CellId, IdGeneratorExt, SequenceIdGenerator, TypedCellId};

#[test]
fn empty_import_blob_begin_is_allocation_free() {
    let adapter = UiProjectAdapter::new();
    let mut ids = SequenceIdGenerator::new(73_000_100);
    let asset = ids.generate();
    let document = adapter.create_layout_document(asset).unwrap();
    let kind = AssetKind::Document;
    let bindings = BTreeMap::new();
    let context = cell_project::ImportDocumentContext {
        destination_project: Some(ids.generate()),
        identity: cell_project::ImportAssetIdentity {
            asset,
            revision: Some(ids.generate()),
        },
        kind: &kind,
        blobs: &[],
        bindings: &bindings,
    };

    let ((supported, validator, still_supported), sample) = allocation_meter::measure(|| {
        let supported = adapter.supports_allocation_free_empty_import_blob_validation();
        let validator = adapter.begin_import_blob_validation(&kind, &document, &context);
        let still_supported = adapter.supports_allocation_free_empty_import_blob_validation();
        (supported, validator, still_supported)
    });
    assert!(supported && still_supported);
    assert!(validator.unwrap().is_none());
    assert_eq!(sample.allocated, 0, "{sample:?}");
}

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
struct EnvironmentBudget([u64; 3]);
impl cell_project::ProjectDomainPreparationBudget for EnvironmentBudget {
    fn reserve(&mut self, w: u64, s: u64, r: u64) -> Result<(), ProjectCommandError> {
        let mut next = self.0;
        for (i, n) in [w, s, r].into_iter().enumerate() {
            next[i] = next[i].checked_sub(n).ok_or_else(|| {
                ProjectCommandError::new(
                    ProjectErrorCode::BudgetExceeded,
                    "fixture immutable environment exceeds original Hot budget",
                )
            })?;
        }
        self.0 = next;
        Ok(())
    }
}
fn assert_open_allocation(
    adapter: &UiProjectAdapter,
    asset: AssetId,
    bytes: &[u8],
    upper: cell_project::ProjectDomainWorkingStateOpenUpperBound,
) {
    let (root, actual) =
        allocation_meter::measure(|| adapter.open_working_state(asset, bytes).unwrap().unwrap());
    assert!(
        upper.staged_bytes >= actual.allocated,
        "opening Stage must cover actual allocator cumulative bytes: upper={upper:?}, actual={actual:?}"
    );
    assert!(
        upper.resident_bytes >= actual.live,
        "opening Resident must cover real retained root: upper={upper:?}, actual={actual:?}"
    );
    assert_eq!(root.encode(), bytes);
}
fn fixture() -> (UiProjectAdapter, AssetId, LayoutDocument, CellId) {
    let adapter = UiProjectAdapter::new();
    let mut environment = EnvironmentBudget([256 << 20, 64 << 20, 64 << 20]);
    adapter.prepare_environment(&mut environment).unwrap();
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
    let is_record = |diff: &cell_semantics::SemanticDiff| {
        !diff.changes.is_empty() && diff.changes.iter().all(|change|matches!(change,cell_semantics::SemanticChange::PropertyChanged {property,..} if property.as_str()=="ui.authoring_record"))
    };
    if is_record(&result.diff) {
        assert!(
            is_record(&result.reverse_diff),
            "same complete record family in both directions"
        );
        let before_json: serde_json::Value =
            serde_json::from_slice(&adapter.encode_layout(before).unwrap()).unwrap();
        let expected_json: serde_json::Value = serde_json::from_slice(&result.bytes).unwrap();
        let mirror = crate::owning_working::authoring_effect::record_test_mirror::replay;
        assert_eq!(
            serde_json::to_vec(&mirror(before_json.clone(), &result.diff)).unwrap(),
            serde_json::to_vec(&expected_json).unwrap()
        );
        assert_eq!(
            serde_json::to_vec(&mirror(expected_json, &result.reverse_diff)).unwrap(),
            serde_json::to_vec(&before_json).unwrap()
        );
        return;
    }
    // Full-only routes retain their original complete snapshot-Diff contract.
    let a = layout_adapter::snapshot(asset, revision, before).unwrap();
    let b = layout_adapter::snapshot(asset, revision + 1, expected).unwrap();
    let mut forward = cell_semantics::diff_complete_snapshots(&a, &b).unwrap();
    let mut reverse = cell_semantics::diff_complete_snapshots(&b, &a).unwrap();
    let structural = before.nodes.keys().ne(expected.nodes.keys())
        || before.nodes.iter().any(|(id, node)| {
            expected.nodes.get(id).is_some_and(|after| {
                serde_json::to_vec(&node.children).unwrap()
                    != serde_json::to_vec(&after.children).unwrap()
            })
        });
    if structural {
        // main 的 typed 结构合同还公开完整前后正文见证；独立模型显式重建它，
        // 同时保留逐父 canonical ChildLink 见证，不能删掉任一实际持久变化。
        let old =
            SemanticValue::Text(String::from_utf8(adapter.encode_layout(before).unwrap()).unwrap());
        let new = SemanticValue::Text(
            String::from_utf8(adapter.encode_layout(expected).unwrap()).unwrap(),
        );
        let change = |old, new| cell_semantics::SemanticChange::PropertyChanged {
            target: widget_ref(asset, expected.root),
            property: name("ui.structure_record"),
            before: Some(old),
            after: Some(new),
        };
        forward.changes.insert(0, change(old.clone(), new.clone()));
        reverse.changes.insert(0, change(new, old));
    }
    assert_eq!(
        serde_json::to_vec(&result.diff).unwrap(),
        serde_json::to_vec(&forward).unwrap()
    );
    assert_eq!(
        serde_json::to_vec(&result.reverse_diff).unwrap(),
        serde_json::to_vec(&reverse).unwrap()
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
    // 覆盖完整 codec 可表示的可信注册表，而不只取额外过滤 Flow 的 Palette。
    // 某些合法 Floating root 不能由 Palette创建，但其完整元数据仍受此分项约束。
    let tags = registry
        .descriptors()
        .into_iter()
        .filter(|descriptor| {
            registry.supports_authoring(&descriptor.tag)
                && registry
                    .layout_descriptor(&descriptor.tag)
                    .is_some_and(|layout| {
                        layout.capability == eui::WidgetLayoutCapability::Slot
                            && (layout.child_topology == eui::LayoutChildTopology::Widgets
                                || layout.child_slot == eui::declarative::SlotParentKind::Dock)
                    })
        })
        .map(|descriptor| descriptor.tag)
        .collect::<Vec<_>>();
    assert!(!tags.is_empty());
    assert!(
        crate::layout_document::author_widget_tags(&registry)
            .iter()
            .all(|tag| tags.contains(tag)),
        "probe cannot lose any original Palette tag"
    );
    let mut maximum = 0usize;
    let mut maximum_tag = String::new();
    let mut maximum_row = String::new();
    let mut rows = 0usize;
    let mut violations = Vec::new();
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
            // Widget 原项是 discovery 的子集；behavior.owner 还带非 UI 原项。
            // 使用真正并集，不能为测试闭集而覆盖/删除其现有 affordances。
            for action in &all {
                if !row.affordances.contains(action) {
                    row.affordances.push(action.clone());
                }
            }
            let bytes = serde_json::to_vec(&row).unwrap();
            rows += 1;
            if bytes.len() > maximum {
                maximum = bytes.len();
                maximum_tag = tag.to_owned();
                maximum_row = format!("{:?}", row.reference);
            }
            if bytes.len() > domain_full::MAX_BUILTIN_METADATA_BYTES as usize {
                println!(
                    "builtin_static_metadata_violation tag={tag} row={:?} actual={} bound={}",
                    row.reference,
                    bytes.len(),
                    domain_full::MAX_BUILTIN_METADATA_BYTES
                );
                violations.push((tag.to_owned(), format!("{:?}", row.reference), bytes.len()));
            }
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
    // 枚举完整闭集后仍严格执行原生产上界；延后断言只为取得全部反例，不能
    // 把早期失败当作最大值，也不能过滤任何注册表/affordance 来让本门变绿。
    assert!(
        maximum <= domain_full::MAX_BUILTIN_METADATA_BYTES as usize,
        "complete Builtin metadata max={maximum} bound={} violations={violations:?}",
        domain_full::MAX_BUILTIN_METADATA_BYTES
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
    assert_eq!(budget.calls[0].0, 8 * body + 256);
    assert!(
        budget.calls[0].1 > 0 && budget.calls[0].2 > 0,
        "bounded diagnostic storage precedes the scanner"
    );
    let shape = domain_full::count_source_shape(&bytes).unwrap();
    assert_eq!(shape.nodes, 2);
    assert_eq!(shape.style.retained, 0);
    assert_open_allocation(&adapter, asset, &bytes, upper);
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
        assert_eq!(budget.calls[0].0, 8 * bytes.len() as u64 + 256);
        assert!(
            budget
                .calls
                .iter()
                .all(|(_, stage, resident)| *stage > 0 && stage == resident)
        );
        assert!(
            budget.calls.len() <= 2,
            "lexical rejection may precede native reservation; semantic rejection follows both"
        );
    }
}
#[test]
fn css_projection_counts_selector_declaration_expansion_comments_and_class_bytes_separately() {
    let plain = "Label,Button{font-size:14;color:#ffffff;}";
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
    let commented = "Label,/* ,,,,;;;;{ } */Button{font-size:14;/*,,;;*/color:#ffffff;}";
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
    assert!(upper.work_units >= bytes.len() as u64);
    assert_open_allocation(&adapter, asset, &bytes, upper);
    let work = expected * (2 + 3 + 5);
    println!("css_projection retained={expected} class_bytes=5 class_items=2 work={work}");
}

#[test]
fn typed_batch_and_attribute_keep_their_original_scope_and_metadata() {
    use crate::author_commands::{UiAuthorCommandPlan, UiPropertyEdit};
    let (adapter, asset, mut doc, nonce) = fixture();
    let registry = cell_ui_eui::author_registry();
    let mut label = UiLayoutNode::new_with_id("Label", local_id(nonce, "ui/widget/node"));
    label.name = "typed_label".into();
    let id = label.id;
    let slot = doc.default_slot(doc.root, &registry).unwrap();
    doc.add_node(doc.root, 0, label, slot, &registry, LayoutBudget::default())
        .unwrap();
    let before = adapter.encode_layout(&doc).unwrap();
    let source = adapter.open_working_state(asset, &before).unwrap().unwrap();
    let plan = UiAuthorCommandPlan::properties_set(
        Some(asset),
        vec![
            UiPropertyEdit {
                node: id,
                property: "text".into(),
                value: SemanticValue::Text("保持批量属性 λ 🛠".into()),
            },
            UiPropertyEdit {
                node: id,
                property: "attribute.font-size".into(),
                value: SemanticValue::Text("22".into()),
            },
        ],
    )
    .unwrap();
    let batch = request(asset, plan.target, 0, plan.operation, plan.arguments);
    let descriptor = adapter.persistence_descriptor().unwrap();
    assert!(descriptor.operations.contains(&"ui.properties_set"));
    assert!(descriptor.operations.contains(&"ui.widget_replace_content"));
    assert_eq!(
        descriptor.max_delta_bytes,
        crate::owning_working::MAX_STRUCTURE_EFFECT_BYTES as u64
    );
    assert_eq!(
        descriptor.max_paired_diff_bytes,
        crate::owning_working::MAX_STRUCTURE_DIFF_BYTES as u64
    );
    adapter
        .validate_persistent_action(asset, source.as_ref(), 0, &batch)
        .unwrap();
    assert!(!adapter.supports_full_action(&batch));
    assert_eq!(
        adapter
            .validate_full_action(asset, source.as_ref(), 0, &batch)
            .unwrap_err()
            .code,
        ProjectErrorCode::Unsupported
    );
    let prepared = source.prepare_action(asset, 0, &batch).unwrap().unwrap();
    let edited = source.transition(&prepared.delta, false).unwrap();
    let output = edited.encode();
    let actual = adapter.decode_layout(&output).unwrap();
    assert_eq!(actual.nodes[&id].text, "保持批量属性 λ 🛠");
    assert_eq!(actual.nodes[&id].attributes["font-size"], "22");
    let cold = adapter.open_working_state(asset, &output).unwrap().unwrap();
    assert_eq!(
        edited.preparation_metrics(),
        cold.preparation_metrics(),
        "property overlays must update the same exact metadata as a cold root"
    );
    let attribute = request(
        asset,
        id,
        1,
        "ui.property_set",
        BTreeMap::from([
            (
                name("ui.property_name"),
                SemanticValue::Text("attribute.font-size".into()),
            ),
            (name("ui.property_value"), SemanticValue::Text("24".into())),
        ]),
    );
    adapter
        .validate_persistent_action(asset, edited.as_ref(), 1, &attribute)
        .unwrap();
    assert_eq!(
        adapter
            .validate_full_action(asset, edited.as_ref(), 1, &attribute)
            .unwrap_err()
            .code,
        ProjectErrorCode::Unsupported
    );
    assert!(
        edited
            .prepare_action(asset, 1, &attribute)
            .unwrap()
            .is_some(),
        "Full-only restrictions cannot disable existing typed attributes"
    );
    assert_eq!(source.encode(), before);
}

#[test]
fn real_large_text_outside_local_dto_cannot_fallback_to_retired_full_history() {
    let (adapter, asset, mut doc, nonce) = fixture();
    let registry = cell_ui_eui::author_registry();
    let mut label = UiLayoutNode::new_with_id("Label", local_id(nonce, "ui/widget/node"));
    label.name = "full_text".into();
    let id = label.id;
    let slot = doc.default_slot(doc.root, &registry).unwrap();
    doc.add_node(doc.root, 0, label, slot, &registry, LayoutBudget::default())
        .unwrap();
    let before = adapter.encode_layout(&doc).unwrap();
    let source = adapter.open_working_state(asset, &before).unwrap().unwrap();
    let text = "原\"\\\n😀".repeat(7_000);
    let action = request(
        asset,
        id,
        0,
        "ui.property_set",
        BTreeMap::from([
            (name("ui.property_name"), SemanticValue::Text("text".into())),
            (name("ui.property_value"), SemanticValue::Text(text.clone())),
        ]),
    );
    let request_bytes = serde_json::to_vec(&action).unwrap().len() as u64;
    assert!(request_bytes > crate::owning_working::MAX_PROPERTY_EFFECT_BYTES as u64);
    assert!(
        source.prepare_action(asset, 0, &action).unwrap().is_none(),
        "actual property reducer, not a test adapter, must return the legal None fallback"
    );
    assert!(
        request_bytes <= 256 * 1024,
        "test stays inside the outer request profile but outside the local property DTO"
    );
    assert!(!adapter.supports_full_action(&action));
    assert_eq!(
        adapter
            .validate_full_action(asset, source.as_ref(), 0, &action)
            .err()
            .unwrap()
            .code,
        ProjectErrorCode::Unsupported
    );
    assert!(
        adapter
            .full_action_upper_bound(asset, source.as_ref(), 0, &action, request_bytes)
            .unwrap()
            .is_none()
    );
    let applied =
        layout_adapter::apply_with_allocation(&adapter, asset, &before, 0, &action, None, None)
            .unwrap();
    let mut expected = doc.clone();
    expected.nodes.get_mut(&id).unwrap().text = text;
    compare_complete(&adapter, asset, &doc, &expected, &applied, 0);
    assert!(
        applied.bytes.len() <= crate::layout_document::LayoutBudget::default().max_bytes,
        "full author Image codec remains supported independently"
    );
    assert_eq!(
        source.encode(),
        before,
        "unsupported history preparation cannot mutate the author root"
    );
    println!(
        "large_property request={request_bytes} full_image_bytes={} typed=None retired_full=Unsupported",
        applied.bytes.len()
    );
}

#[test]
fn wide_typed_inline_and_public_slots_do_not_receive_builtin_root_credit() {
    use crate::resource_instance::{UiPublicSlot, UiSlotCardinality, UiSlotLayout};
    let (adapter, asset, mut base, nonce) = fixture();
    let registry = cell_ui_eui::author_registry();
    let mut label = UiLayoutNode::new_with_id("Label", local_id(nonce, "ui/widget/node"));
    label.name = "wide_typed_label".into();
    let target = label.id;
    let slot = base.default_slot(base.root, &registry).unwrap();
    base.add_node(
        base.root,
        0,
        label,
        slot,
        &registry,
        LayoutBudget::default(),
    )
    .unwrap();
    let mut ids = SequenceIdGenerator::new(73_800_000);
    let mut inline = base.clone();
    let mut behavior = blueprint_editor::behavior::deterministic_initial_behavior::<
        crate::behavior::UiBehaviorResource,
        crate::behavior::UiBehaviorTarget,
    >(asset.into_raw());
    let mut graph = blueprint_editor::BlueprintEditor::new();
    for index in 0..128 {
        graph.add_node(
            blueprint_definition::NodeTemplate::Float,
            math::Vec2::new(index as f32 * 10.0, 0.0),
        );
    }
    behavior.definition.graphs[0].data = graph.to_graph_data().unwrap();
    inline.attachment = Some(blueprint_definition::BehaviorAttachment::from_inline(
        ids.generate(),
        behavior,
    ));
    let mut slots = base.clone();
    let public = ids.generate();
    slots.public_slots.insert(
        public,
        UiPublicSlot {
            id: public,
            name: "wide-public-slot".into(),
            target: slots.root,
            layout: UiSlotLayout::Overlay,
            cardinality: UiSlotCardinality::Multiple,
        },
    );
    let mut style = base.clone();
    style.stylesheet = "/* url(no-runtime-fetch) */ .safe { color: #ffffff; }".into();
    let mut attribute = base.clone();
    attribute
        .nodes
        .get_mut(&target)
        .unwrap()
        .attributes
        .insert("source-note".into(), "ordinary author metadata".into());
    for (label, document) in [
        ("large-inline-128", inline),
        ("public-slot", slots),
        ("css-policy", style),
        ("host-sensitive-key", attribute),
    ] {
        let bytes = adapter.encode_layout(&document).unwrap();
        assert_eq!(
            adapter.canonical_image_bytes(asset, &bytes).unwrap(),
            bytes,
            "wide canonical author capability must remain for {label}"
        );
        let shape = domain_full::count_source_shape(&bytes).unwrap();
        assert_eq!(shape.nodes, 2);
        assert!(
            !shape.builtin_profile,
            "wide source cannot claim the small Builtin row upper: {label}"
        );
        let mut budget = RecordingBudget::default();
        let opening = adapter
            .working_state_open_upper_bound(asset, &bytes, &mut budget)
            .unwrap()
            .expect("conservative current opener must quote every accepted source");
        assert!(opening.work_units > 0 && opening.staged_bytes > 0 && opening.resident_bytes > 0);
        assert_eq!(
            budget.calls[0].0,
            8 * bytes.len() as u64 + 256,
            "source scan remains prepaid before any wide fallback"
        );
        let (root, actual) = allocation_meter::measure(|| {
            adapter.open_working_state(asset, &bytes).unwrap().unwrap()
        });
        assert!(
            opening.staged_bytes + budget.calls.iter().map(|c| c.1).sum::<u64>()
                >= actual.allocated,
            "UI and separately paid Definition opening must cover actual cumulative allocation for {label}: {actual:?}"
        );
        assert!(
            opening.resident_bytes + budget.calls.iter().map(|c| c.2).sum::<u64>() >= actual.live,
            "combined original opening must cover retained root for {label}: {actual:?}"
        );
        assert!(
            root.preparation_metrics().is_none(),
            "unproved wide root cannot obtain cold settlement credit for {label}"
        );
        let action = request(
            asset,
            target,
            0,
            "ui.property_set",
            BTreeMap::from([
                (name("ui.property_name"), SemanticValue::Text("text".into())),
                (
                    name("ui.property_value"),
                    SemanticValue::Text("typed stays available λ".into()),
                ),
            ]),
        );
        let quote = adapter
            .typed_action_upper_bound(
                asset,
                root.as_ref(),
                0,
                &action,
                serde_json::to_vec(&action).unwrap().len() as u64,
            )
            .unwrap();
        assert_eq!(
            quote.is_some(),
            label != "host-sensitive-key",
            "local A eligibility stays separate from raw Full and unknown host-sensitive fields: {label}"
        );
        if let Some(quote) = quote {
            assert!(quote.work_units > 0 && quote.staged_bytes > 0 && quote.resident_bytes > 0);
        }
        assert!(
            root.prepare_action(asset, 0, &action).unwrap().is_some(),
            "existing typed edit must remain available for {label}"
        );
        assert_eq!(
            adapter
                .validate_full_action(asset, root.as_ref(), 0, &action)
                .unwrap_err()
                .code,
            ProjectErrorCode::Unsupported
        );
        assert_eq!(root.encode(), bytes);
    }
}

#[test]
fn streaming_builtin_qualification_matches_metadata_for_current_wire_and_rejects_wide_edges() {
    let (adapter, asset, mut base, nonce) = fixture();
    base.attachment = None;
    let registry = cell_ui_eui::author_registry();
    let mut child = UiLayoutNode::new_with_id("Label", local_id(nonce, "ui/widget/node"));
    child.name = "eligibility_label".into();
    child.attributes.insert("class".into(), "a b".into());
    let target = child.id;
    let slot = base.default_slot(base.root, &registry).unwrap();
    base.add_node(
        base.root,
        0,
        child,
        slot,
        &registry,
        LayoutBudget::default(),
    )
    .unwrap();
    for field in [
        "",
        "bind",
        "on-click",
        "command-run",
        "source",
        "src",
        "resource",
        "asset",
        "url",
        "file",
        "path",
    ] {
        let mut document = base.clone();
        if !field.is_empty() {
            document
                .nodes
                .get_mut(&target)
                .unwrap()
                .attributes
                .insert(field.into(), "candidate".into());
        }
        // Attribute/profile classification is deliberately independent of whether the full
        // author validator later accepts a particular binding's arguments.
        let bytes = crate::author_codec::encode_document(&document, 8 << 20).unwrap();
        let shape = domain_full::count_source_shape(&bytes).unwrap();
        assert_eq!(
            shape.builtin_profile,
            field.is_empty(),
            "same attribute predicate for preflight and root metadata: {field}"
        );
        let snapshot = layout_adapter::snapshot(asset, 0, &document).unwrap();
        let metadata = domain_full::UiFullMetadata::new(
            &document,
            &resource_relations::references(&document),
            &snapshot,
        )
        .unwrap();
        assert_eq!(
            metadata.preparation_metrics(bytes.len() as u64).is_some(),
            shape.builtin_profile
        );
    }
    let ordinary = adapter.encode_layout(&base).unwrap();
    let mut source: serde_json::Value = serde_json::from_slice(&ordinary).unwrap();
    let root_key = serde_json::to_value(base.root).unwrap();
    let root_wire = source["nodes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|node| node["id"] == root_key)
        .unwrap();
    root_wire["children"][0]["public_slot"] = serde_json::to_value(
        SequenceIdGenerator::new(73_900_000).generate::<crate::UiPublicSlotId>(),
    )
    .unwrap();
    let bad_edge = serde_json::to_vec(&source).unwrap();
    assert!(
        !domain_full::count_source_shape(&bad_edge)
            .unwrap()
            .builtin_profile
    );
    assert!(
        adapter.decode_layout(&bad_edge).is_err(),
        "a malformed Builtin caller edge is not evidence of a legal wide document"
    );
    let mut source: serde_json::Value = serde_json::from_slice(&ordinary).unwrap();
    let target_key = serde_json::to_value(target).unwrap();
    let target_wire = source["nodes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|node| node["id"] == target_key)
        .unwrap();
    target_wire["content"]["kind"] = "resource_instance".into();
    let bad_resource = serde_json::to_vec(&source).unwrap();
    assert!(
        !domain_full::count_source_shape(&bad_resource)
            .unwrap()
            .builtin_profile
    );
    assert!(
        adapter.decode_layout(&bad_resource).is_err(),
        "a malformed resource instance is not promoted to the Builtin proof"
    );
}

#[test]
fn typed_a_covers_post_class_batch_and_new_container_css_projection() {
    use crate::author_commands::{UiAuthorCommandPlan, UiPropertyEdit};
    let (adapter, asset, mut document, nonce) = fixture();
    document.attachment = None;
    let registry = cell_ui_eui::author_registry();
    document.stylesheet = ".hot { color: #ffffff; }".into();
    let mut frame = UiLayoutNode::new_with_id("Frame", local_id(nonce, "ui/widget/node"));
    frame.name = "css_frame".into();
    let frame_id = frame.id;
    let mut content =
        UiLayoutNode::new_with_id("AnchorPanel", local_id(nonce, "ui/widget/default-content"));
    content.name = "css_content".into();
    let content_id = content.id;
    let mut label = UiLayoutNode::new_with_id("Label", local_id(nonce, "oracle/css/label"));
    label.name = "css_label".into();
    label.attributes.insert("class".into(), "hot".into());
    let target = label.id;
    let slot = document.default_slot(document.root, &registry).unwrap();
    document
        .add_node_with_content(
            document.root,
            0,
            UiContentContainer {
                node: frame,
                content,
            },
            slot,
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
    let label_slot = document.default_slot(content_id, &registry).unwrap();
    document
        .add_node(
            content_id,
            0,
            label,
            label_slot,
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
    let before = adapter.encode_layout(&document).unwrap();
    let source = adapter.open_working_state(asset, &before).unwrap().unwrap();
    let source_metrics = source.preparation_metrics().unwrap();
    let new_classes = format!("hot {}", "other ".repeat(12));
    let class_action = request(
        asset,
        target,
        0,
        "ui.property_set",
        BTreeMap::from([
            (
                name("ui.property_name"),
                SemanticValue::Text("attribute.class".into()),
            ),
            (
                name("ui.property_value"),
                SemanticValue::Text(new_classes.clone()),
            ),
        ]),
    );
    let plan = UiAuthorCommandPlan::properties_set(
        Some(asset),
        vec![
            UiPropertyEdit {
                node: target,
                property: "attribute.class".into(),
                value: SemanticValue::Text(new_classes.clone()),
            },
            UiPropertyEdit {
                node: target,
                property: "text".into(),
                value: SemanticValue::Text("typed CSS batch λ".into()),
            },
        ],
    )
    .unwrap();
    let batch_action = request(asset, plan.target, 0, plan.operation, plan.arguments);
    let create = request(
        asset,
        document.root,
        0,
        "ui.widget_create",
        BTreeMap::from([(name("ui.widget_kind"), SemanticValue::Text("Frame".into()))]),
    );
    let replace = request(
        asset,
        frame_id,
        0,
        "ui.widget_replace_content",
        BTreeMap::from([(name("ui.widget_kind"), SemanticValue::Text("Frame".into()))]),
    );
    for action in [class_action, batch_action, create, replace] {
        let request_bytes = serde_json::to_vec(&action).unwrap().len() as u64;
        let a = adapter
            .typed_action_upper_bound(asset, source.as_ref(), 0, &action, request_bytes)
            .unwrap()
            .unwrap();
        assert!(
            a.work_units <= 256 << 20 && a.staged_bytes <= 64 << 20 && a.resident_bytes <= 64 << 20,
            "positive CSS recipe must fit unchanged Hot profile: {:?} {a:?}",
            action.operation
        );
        let mut confirmed_ids = SequenceIdGenerator::new(74_500_000);
        let context = cell_project::ProjectDomainPrepareContext::new(
            confirmed_ids.generate(),
            asset,
            confirmed_ids.generate(),
            cell_project::ProjectEditCursor {
                session: confirmed_ids.generate(),
                seq: 0,
            },
        );
        let (prepared, prepare_alloc) = allocation_meter::measure(|| {
            source
                .prepare_action_with_context(asset, 0, &action, Some(&context))
                .unwrap()
                .unwrap()
        });
        assert!(
            a.work_units >= request_bytes,
            "actual request scan must be paid"
        );
        assert!(
            a.staged_bytes >= prepare_alloc.allocated,
            "op={} quote={a:?} actual producer allocations={prepare_alloc:?}",
            action.operation
        );
        assert!(
            a.resident_bytes >= prepare_alloc.live,
            "returned Delta/paired Diff ownership must be prepaid"
        );
        let transition = source
            .transition_budget_upper_bound(
                &prepared.delta,
                false,
                serde_json::to_vec(&prepared.delta).unwrap().len() as u64,
            )
            .unwrap()
            .unwrap();
        let (next, transition_alloc) =
            allocation_meter::measure(|| source.transition(&prepared.delta, false).unwrap());
        assert!(
            transition.peak.staged_bytes >= transition_alloc.allocated,
            "op={} transition upper={transition:?} actual={transition_alloc:?}",
            action.operation
        );
        assert!(transition.peak.resident_bytes >= transition_alloc.live);
        assert_eq!(
            next.transition(&prepared.delta, true).unwrap().encode(),
            before,
            "CSS candidate inverse restores all canonical fields"
        );
        let actual = next.preparation_metrics().unwrap();
        let after = adapter.decode_layout(&next.encode()).unwrap();
        // 固定 CSS 字面量的独立投影：selector 5 bytes、declarations 17 bytes、
        // 三项 declaration overhead，22*128 + 3*512 = 4352，不调用生产上界函数。
        const CSS_RETAINED: u64 = 4352;
        let rows = after.nodes.len() as u64 + 1; // 本语料仅 Builtin + behavior.owner。
        let class_bytes = after
            .nodes
            .values()
            .filter_map(|node| node.attributes.get("class"))
            .map(|classes| classes.len() as u64)
            .sum::<u64>();
        let projected_style = CSS_RETAINED * (rows + class_bytes + 1);
        assert_eq!(actual.snapshot_rows, rows);
        assert_eq!(actual.style_projection_bytes, CSS_RETAINED);
        assert_eq!(actual.style_work_units, projected_style);
        assert_eq!(actual.style_staged_bytes, projected_style);
        let css = eui::StyleSheet::parse(&after.stylesheet).unwrap();
        for node in after.nodes.values() {
            let mut attributes = node.attributes.clone();
            attributes.insert("id".into(), node.name.clone());
            let element = eui::UiElement {
                source_key: None,
                tag: node.tag.clone(),
                attributes,
                text: node.text.clone(),
                children: Vec::new(),
            };
            let resolved = css.resolve(&element).unwrap();
            let hot = node.attributes.get("class").is_some_and(|classes| {
                classes.split_ascii_whitespace().any(|class| class == "hot")
            });
            assert_eq!(
                resolved.get("color"),
                hot.then_some("#ffffff"),
                "actual StyleSheet selector matches must agree with the source/candidate classes"
            );
        }
        if matches!(
            action.operation.as_str(),
            "ui.property_set" | "ui.properties_set"
        ) {
            assert_eq!(after.nodes[&target].attributes["class"], new_classes);
            assert!(
                actual.style_work_units > source_metrics.style_work_units,
                "source-only CSS numbers cannot prove class growth"
            );
        } else if action.operation.as_str() == "ui.widget_create" {
            assert_eq!(actual.snapshot_rows, source_metrics.snapshot_rows + 2);
        }
        assert_eq!(source.encode(), before);
        println!(
            "typed_css_a op={} request={request_bytes} actual_style_work={} actual_style_stage={} A={a:?}",
            action.operation, actual.style_work_units, actual.style_staged_bytes
        );
    }
    let mut large = request(
        asset,
        target,
        0,
        "ui.property_set",
        BTreeMap::from([
            (
                name("ui.property_name"),
                SemanticValue::Text("attribute.class".into()),
            ),
            (
                name("ui.property_value"),
                SemanticValue::Text("hot ".repeat(2_000)),
            ),
        ]),
    );
    let request_bytes = serde_json::to_vec(&large).unwrap().len() as u64;
    assert!(request_bytes <= crate::owning_working::MAX_PROPERTY_EFFECT_BYTES as u64);
    let expanded = adapter
        .typed_action_upper_bound(asset, source.as_ref(), 0, &large, request_bytes)
        .unwrap()
        .unwrap();
    let (prepared, allocation) =
        allocation_meter::measure(|| source.prepare_action(asset, 0, &large).unwrap().unwrap());
    assert!(
        expanded.staged_bytes >= allocation.allocated,
        "class quote must pay the actual producer allocation: {expanded:?}, {allocation:?}"
    );
    assert!(
        expanded.resident_bytes >= allocation.live,
        "class quote must pay actual returned Delta and paired Diff ownership"
    );
    let transition = source
        .transition_budget_upper_bound(
            &prepared.delta,
            false,
            serde_json::to_vec(&prepared.delta).unwrap().len() as u64,
        )
        .unwrap()
        .unwrap();
    let (changed, allocation) =
        allocation_meter::measure(|| source.transition(&prepared.delta, false).unwrap());
    assert!(
        transition.peak.staged_bytes >= allocation.allocated,
        "class transition pays actual copy paths and validation"
    );
    assert!(transition.peak.resident_bytes >= allocation.live);
    assert_eq!(
        changed.transition(&prepared.delta, true).unwrap().encode(),
        before
    );
    large
        .arguments
        .insert(name("ui.property_name"), SemanticValue::Text("text".into()));
    let text_bytes = serde_json::to_vec(&large).unwrap().len() as u64;
    let text_a = adapter
        .typed_action_upper_bound(asset, source.as_ref(), 0, &large, text_bytes)
        .unwrap()
        .unwrap();
    let (text_prepared, text_alloc) =
        allocation_meter::measure(|| source.prepare_action(asset, 0, &large).unwrap().unwrap());
    assert!(text_a.work_units >= text_bytes);
    assert!(text_a.staged_bytes >= text_alloc.allocated);
    assert!(text_a.resident_bytes >= text_alloc.live);
    let text_transition = source
        .transition_budget_upper_bound(
            &text_prepared.delta,
            false,
            serde_json::to_vec(&text_prepared.delta).unwrap().len() as u64,
        )
        .unwrap()
        .unwrap();
    let (text_root, text_alloc) =
        allocation_meter::measure(|| source.transition(&text_prepared.delta, false).unwrap());
    assert!(text_transition.peak.staged_bytes >= text_alloc.allocated);
    assert!(text_transition.peak.resident_bytes >= text_alloc.live);
    assert_eq!(
        text_root
            .transition(&text_prepared.delta, true)
            .unwrap()
            .encode(),
        before
    );
    // Class matching semantics were independently checked above. Total text
    // factory work and class matching are different closures, so no order is assumed.

    large.arguments.insert(
        name("ui.property_value"),
        SemanticValue::Text("\n".repeat(40_000)),
    );
    assert!(
        source.prepare_action(asset, 0, &large).unwrap().is_none(),
        "real 64KiB property DTO admission declines the oversized candidate"
    );
    assert!(!adapter.supports_full_action(&large));
    assert_eq!(
        adapter
            .validate_full_action(asset, source.as_ref(), 0, &large)
            .err()
            .unwrap()
            .code,
        ProjectErrorCode::Unsupported
    );
    assert_eq!(source.encode(), before);
}
