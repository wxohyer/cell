//! 当前Builtin opener的独立规则/完整作者字节门，不冒称Core CAS或GUI验收。
use super::*;
use crate::layout_document::composition::RetainedDecoded;
use crate::layout_document::{LayoutBudget, LayoutDocument, UiLayoutNode};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainWorkingState;

fn fixture() -> (UiProjectAdapter, AssetId, LayoutDocument) {
    let adapter = crate::project_adapter::prepared_test_adapter();
    let mut ids = SequenceIdGenerator::new(0x7b4100);
    let asset = ids.generate();
    let mut doc = adapter
        .decode_layout(&adapter.create_layout_document(asset).unwrap())
        .unwrap();
    doc.attachment = None;
    let registry = cell_ui_eui::author_registry();
    let mut label = UiLayoutNode::new_with_id("Label", ids.generate());
    label.name = "retained_label".into();
    let slot = doc.default_slot(doc.root, &registry).unwrap();
    doc.add_node(doc.root, 0, label, slot, &registry, LayoutBudget::default())
        .unwrap();
    (adapter, asset, doc)
}
struct StopObservation;
impl Drop for StopObservation {
    fn drop(&mut self) {
        crate::owning_working::stop_author_work_stats();
    }
}

#[test]
fn retained_builtin_open_rechecks_current_decode_canonical_and_all_ids_without_new_owning_roots() {
    let (adapter, asset, mut doc) = fixture();
    let ids = doc.nodes.keys().copied().collect::<Vec<_>>();
    let label = doc
        .nodes
        .values()
        .find(|node| node.tag == "Label")
        .unwrap()
        .id;
    let mut cases = Vec::new();
    for text in [String::new(), "x".repeat(65 * 1024)] {
        doc.nodes.get_mut(&label).unwrap().text = text;
        let bytes = adapter.encode_layout(&doc).unwrap();
        let root = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
        assert!(root.preparation_metrics().is_some());
        cases.push((bytes, root));
    }
    crate::owning_working::reset_author_work_stats();
    let _stop = StopObservation;
    for _ in 0..2 {
        for (bytes, root) in &cases {
            let report = adapter
                .validate_retained_working_state_open(asset, bytes, root.as_ref())
                .unwrap()
                .unwrap();
            assert_eq!(report, (db::BlobId::for_bytes(bytes), bytes.len() as u64));
            assert_eq!(root.encode(), *bytes);
        }
    }
    let stats = crate::owning_working::author_work_stats();
    assert_eq!(
        stats.cold_opens, 0,
        "retained validation cannot construct a new UiOwningWorking"
    );
    assert!(
        stats.full_decodes >= 4 && stats.full_encodes >= 4,
        "each hit still validates current bytes/canonical rules: {stats:?}"
    );
    for (bytes, root) in &cases {
        let actual = adapter.decode_layout(&root.encode()).unwrap();
        assert_eq!(actual.nodes.keys().copied().collect::<Vec<_>>(), ids);
        assert_eq!(adapter.encode_layout(&actual).unwrap(), *bytes);
    }
}

#[test]
fn retained_builtin_open_rejects_same_bytes_foreign_owner_and_changed_complete_author_body() {
    let (adapter, asset, mut doc) = fixture();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let root = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
    let other = SequenceIdGenerator::new(0x7b4199).generate();
    let foreign = adapter.open_working_state(other, &bytes).unwrap().unwrap();
    assert_eq!(
        foreign.encode(),
        root.encode(),
        "owner is not encoded into the UI author body"
    );
    assert!(
        adapter
            .validate_retained_working_state_open(asset, &bytes, foreign.as_ref())
            .is_err()
    );
    assert!(
        adapter
            .validate_retained_working_state_open(other, &bytes, root.as_ref())
            .is_err()
    );
    let label = doc
        .nodes
        .values_mut()
        .find(|node| node.tag == "Label")
        .unwrap();
    label.text = "a valid different author body".into();
    let changed = adapter.encode_layout(&doc).unwrap();
    assert!(
        adapter
            .validate_retained_working_state_open(asset, &changed, root.as_ref())
            .is_err()
    );
    assert_eq!(root.encode(), bytes);
}

#[test]
fn retained_builtin_open_does_not_hide_current_strict_schema_or_css_rejections() {
    let (adapter, asset, doc) = fixture();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let root = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
    let mut malformed: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    malformed["unknown_author_field"] = true.into();
    let unknown = serde_json::to_vec(&malformed).unwrap();
    let mut bad_version = doc.clone();
    bad_version.schema_version += 1;
    let bad_version = crate::author_codec::encode_document(&bad_version, 8 << 20).unwrap();
    let mut bad_css = doc.clone();
    bad_css.stylesheet = "Label { color: #fff;".into();
    let bad_css = crate::author_codec::encode_document(&bad_css, 8 << 20).unwrap();
    for bad in [unknown, bad_version, bad_css] {
        assert!(
            adapter.open_working_state(asset, &bad).is_err(),
            "independent original opener must reject"
        );
        assert!(
            adapter
                .validate_retained_working_state_open(asset, &bad, root.as_ref())
                .is_err()
        );
        assert_eq!(root.encode(), bytes);
    }
}

#[test]
fn retained_open_does_not_promote_wide_ui_into_the_builtin_opening_credit() {
    let (adapter, asset, mut doc) = fixture();
    doc.stylesheet = "/* url(no-runtime-fetch) */ .safe { color: #ffffff; }".into();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let root = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
    assert!(root.preparation_metrics().is_none());
    assert!(
        adapter
            .validate_retained_working_state_open(asset, &bytes, root.as_ref())
            .unwrap()
            .is_none()
    );
    assert_eq!(root.encode(), bytes);
}

#[test]
fn retained_usage_keeps_canonical_author_ids_and_actual_native_simple_builds() {
    for include_sibling in [false, true] {
        let (adapter, asset, mut doc) = fixture();
        let label = doc.nodes.values().find(|n| n.tag == "Label").unwrap().id;
        if include_sibling {
            let registry = cell_ui_eui::author_registry();
            let mut ids = SequenceIdGenerator::new(0x7b41f0);
            let mut sibling = UiLayoutNode::new_with_id("Label", ids.generate());
            sibling.text = "independent sibling".into();
            let slot = doc.default_slot(doc.root, &registry).unwrap();
            let position = doc.nodes[&doc.root].children.len();
            doc.add_node(
                doc.root,
                position,
                sibling,
                slot,
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        }
        let ids = doc.nodes.keys().copied().collect::<Vec<_>>();
        // r30真分项证实小输入保守投影可高于原成功费，正确沿None守卫。
        // 大文本必须取得真实信用，不能把全部合法simple文档都误当必有退款。
        for (text, require_stage_credit) in [
            ("arbitrary Unicode 中文".to_owned(), false),
            ("q".repeat(65 * 1024), true),
            ("1e308".to_owned(), false),
            ("\n".repeat(65 * 1024), true),
        ] {
            doc.nodes.get_mut(&label).unwrap().text = text;
            let bytes = adapter.encode_layout(&doc).unwrap();
            let root = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
            let original = adapter
                .validate_retained_working_state_open(asset, &bytes, root.as_ref())
                .unwrap()
                .unwrap();
            let actual = adapter
                .validate_retained_working_state_open_with_usage(asset, &bytes, root.as_ref())
                .unwrap()
                .unwrap();
            assert_eq!((actual.canonical_digest, actual.canonical_bytes), original);
            let metrics = root.preparation_metrics().unwrap();
            let old_stage = bytes.len() as u64 * 16
                + metrics.snapshot_bytes * 4
                + metrics.static_schema_bytes * 4
                + metrics.style_staged_bytes * 8;
            if let Some(usage) = actual.usage {
                assert!(
                    usage.staged_bytes > 0 && usage.staged_bytes <= old_stage,
                    "new receipt cannot increase the original successful Stage fee"
                );
            }
            if require_stage_credit && actual.usage.is_none() {
                // 仅cfg诊断：额外重算IR/build不是正式费用证据，不改变原assert或fixture。
                let registry = cell_ui_eui::author_registry();
                let decoded =
                    RetainedDecoded::decode(&bytes, &registry, LayoutBudget::default()).unwrap();
                let fresh = decoded.document();
                let ir = layout_adapter::validate_build_with_stage(&decoded).unwrap();
                let (fresh_canonical, fresh_initial) =
                    crate::author_codec::encode_document_with_capacity(
                        &fresh,
                        LayoutBudget::default().max_bytes,
                        bytes.len(),
                    )
                    .unwrap();
                let owning = root
                    .as_any()
                    .unwrap()
                    .downcast_ref::<crate::owning_working::UiOwningWorking>()
                    .unwrap();
                let (previous, previous_initial) =
                    owning.encode_retained_validation(bytes.len()).unwrap();
                let stage = ir.and_then(|ir| {
                    retained_open_usage::stage(
                        &bytes,
                        &fresh,
                        &registry,
                        &fresh_canonical,
                        &previous,
                        ir,
                        (fresh_initial, previous_initial),
                    )
                });
                eprintln!(
                    "UI_USAGE_DIAG text_len={} bytes_len={} registry={:?} ir={ir:?} stage={stage:?} old_stage={old_stage} canonical_initial={fresh_initial} canonical_capacity={} retained_initial={previous_initial} retained_capacity={} canonical_eq={} metrics_some={} native={} plain={} no_refs={}",
                    fresh.nodes[&label].text.len(),
                    bytes.len(),
                    registry.registration_allocation_usage(),
                    fresh_canonical.capacity(),
                    previous.capacity(),
                    bytes == fresh_canonical && fresh_canonical == previous,
                    root.preparation_metrics().is_some(),
                    fresh.nodes.values().all(|n| registry.is_builtin(&n.tag)),
                    fresh.stylesheet.is_empty()
                        && fresh.nodes.values().all(|n| n.attributes.is_empty()),
                    root.referenced_assets().is_empty()
                );
            }
            assert!(
                !require_stage_credit || actual.usage.is_some(),
                "large native text must have a closed Stage receipt"
            );
            assert_eq!(root.encode(), bytes);
            assert_eq!(
                adapter
                    .decode_layout(&bytes)
                    .unwrap()
                    .nodes
                    .keys()
                    .copied()
                    .collect::<Vec<_>>(),
                ids
            );
        }
    }
}

#[test]
fn retained_usage_unknown_style_and_tag_keep_the_original_legal_path_without_credit() {
    for style in [true, false] {
        let (adapter, asset, mut doc) = fixture();
        let label = doc.nodes.values_mut().find(|n| n.tag == "Label").unwrap();
        if style {
            label.attributes.insert("font-size".into(), "24".into());
        } else {
            label.tag = "Button".into();
        }
        let bytes = adapter.encode_layout(&doc).unwrap();
        let root = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
        let report = adapter
            .validate_retained_working_state_open_with_usage(asset, &bytes, root.as_ref())
            .unwrap()
            .unwrap();
        assert!(report.usage.is_none());
        assert_eq!(report.canonical_digest, db::BlobId::for_bytes(&bytes));
        assert_eq!(root.encode(), bytes);
    }
    let (adapter, asset, doc) = fixture();
    let canonical = adapter.encode_layout(&doc).unwrap();
    let compact =
        serde_json::to_vec(&serde_json::from_slice::<serde_json::Value>(&canonical).unwrap())
            .unwrap();
    assert_ne!(compact, canonical);
    let root = adapter
        .open_working_state(asset, &compact)
        .unwrap()
        .unwrap();
    let report = adapter
        .validate_retained_working_state_open_with_usage(asset, &compact, root.as_ref())
        .unwrap()
        .unwrap();
    assert!(
        report.usage.is_none(),
        "legal noncanonical raw input cannot claim the writer's short numeric proof"
    );
    assert_eq!(report.canonical_digest, db::BlobId::for_bytes(&canonical));
    assert_eq!(root.encode(), canonical);
}

#[test]
fn retained_usage_preserves_current_rejections_and_complete_root_comparison() {
    let (adapter, asset, mut doc) = fixture();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let root = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
    doc.nodes
        .values_mut()
        .find(|n| n.tag == "Label")
        .unwrap()
        .text = "changed".into();
    let changed = adapter.encode_layout(&doc).unwrap();
    assert!(
        adapter
            .validate_retained_working_state_open_with_usage(asset, &changed, root.as_ref())
            .is_err()
    );
    assert!(
        adapter
            .validate_retained_working_state_open_with_usage(asset, b"{not-json", root.as_ref())
            .is_err()
    );
    assert_eq!(root.encode(), bytes);
}

#[test]
fn retained_hint_growth_keeps_canonical_bytes_but_cannot_claim_single_allocation_credit() {
    let (adapter, asset, mut doc) = fixture();
    doc.nodes
        .values_mut()
        .find(|node| node.tag == "Label")
        .unwrap()
        .text = "q".repeat(65 * 1024);
    let bytes = adapter.encode_layout(&doc).unwrap();
    let root = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
    let owning = root
        .as_any()
        .unwrap()
        .downcast_ref::<crate::owning_working::UiOwningWorking>()
        .unwrap();
    let registry = cell_ui_eui::author_registry();
    let decoded = RetainedDecoded::decode(&bytes, &registry, LayoutBudget::default()).unwrap();
    let fresh = decoded.document();
    let ir = layout_adapter::validate_build_with_stage(&decoded)
        .unwrap()
        .unwrap();
    let (canonical, initial) = crate::author_codec::encode_document_with_capacity(
        &fresh,
        LayoutBudget::default().max_bytes,
        0,
    )
    .unwrap();
    let (previous, previous_initial) = owning.encode_retained_validation(1).unwrap();
    assert_eq!(canonical, bytes);
    assert_eq!(previous, bytes);
    assert!(canonical.capacity() > initial && previous.capacity() > previous_initial);
    assert!(
        retained_open_usage::stage(
            &bytes,
            &fresh,
            &registry,
            &canonical,
            &previous,
            ir,
            (initial, previous_initial)
        )
        .is_none()
    );
    assert_eq!(root.encode(), bytes);
}

#[test]
fn retained_owning_hint_reuses_original_overlay_and_inline_current_encoding() {
    for inline in [false, true] {
        let (adapter, asset, mut doc) = fixture();
        if inline {
            let definition = blueprint_editor::behavior::deterministic_initial_behavior::<
                crate::behavior::UiBehaviorResource,
                crate::behavior::UiBehaviorTarget,
            >(*asset.as_raw());
            let mut ids = SequenceIdGenerator::new(0x7b41a1);
            doc.attachment = Some(blueprint_definition::BehaviorAttachment::from_inline(
                ids.generate(),
                definition,
            ));
        }
        let bytes = adapter.encode_layout(&doc).unwrap();
        let root = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
        let original = root.encode();
        let owning = root
            .as_any()
            .unwrap()
            .downcast_ref::<crate::owning_working::UiOwningWorking>()
            .unwrap();
        let (hinted, initial) = owning.encode_retained_validation(original.len()).unwrap();
        assert_eq!(hinted, original);
        assert_eq!(hinted, bytes);
        assert_eq!(hinted.capacity(), initial);
        assert!(
            owning
                .encode_retained_validation(LayoutBudget::default().max_bytes + 1)
                .is_err()
        );
        assert_eq!(root.encode(), original);
    }
}

#[test]
fn retained_decoded_proof_binds_registry_budget_and_preserves_original_parts_and_slots() {
    let (adapter, _, doc) = fixture();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let registry = cell_ui_eui::author_registry();
    let other_registry = cell_ui_eui::author_registry();
    let budget = LayoutBudget::default();
    let decoded = RetainedDecoded::decode(&bytes, &registry, budget).unwrap();
    assert!(std::ptr::eq(decoded.registry(), &registry));
    assert!(!std::ptr::eq(decoded.registry(), &other_registry));
    assert_eq!(decoded.budget(), budget);
    let original = decoded
        .document()
        .builtin_ir_parts(&registry, budget)
        .unwrap();
    let reused = decoded.builtin_parts();
    assert_eq!(
        reused, original,
        "same immutable Doc/registry/Budget must preserve all IR source IDs and parent Slots"
    );
    assert_eq!(reused.len(), 1);
    assert_eq!(reused[0].document.root.children.len(), 1);
    assert!(
        reused[0].document.root.children[0]
            .attributes
            .keys()
            .any(|key| key.starts_with("slot-"))
    );
    assert!(
        layout_adapter::validate_build_with_stage(&decoded)
            .unwrap()
            .is_some()
    );
    assert_eq!(adapter.encode_layout(decoded.document()).unwrap(), bytes);
}

#[test]
fn retained_decoded_proof_keeps_original_schema_css_slot_depth_and_widget_rejections() {
    let (adapter, _, doc) = fixture();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let registry = cell_ui_eui::author_registry();
    let budget = LayoutBudget::default();
    let mut schema = doc.clone();
    schema.schema_version += 1;
    let mut css = doc.clone();
    css.stylesheet = "Label { color: #fff;".into();
    let mut slot = doc.clone();
    slot.nodes.get_mut(&slot.root).unwrap().children[0].slot =
        crate::layout_document::StoredSlot::Content {};
    let mut tag = doc.clone();
    tag.nodes.get_mut(&tag.root).unwrap().tag = "MissingProofFactory".into();
    let mut bads = vec![b"{not-json".to_vec()];
    bads.extend(
        [schema, css, slot, tag]
            .iter()
            .map(|doc| crate::author_codec::encode_document(doc, budget.max_bytes).unwrap()),
    );
    for bad in bads {
        assert!(LayoutDocument::decode(&bad, &registry, budget).is_err());
        assert!(RetainedDecoded::decode(&bad, &registry, budget).is_err());
    }
    for limited in [
        LayoutBudget {
            max_depth: 0,
            ..budget
        },
        LayoutBudget {
            max_nodes: 1,
            ..budget
        },
        LayoutBudget {
            max_bytes: bytes.len() - 1,
            ..budget
        },
    ] {
        assert!(LayoutDocument::decode(&bytes, &registry, limited).is_err());
        assert!(RetainedDecoded::decode(&bytes, &registry, limited).is_err());
    }
    // pure tree成功不代表Widget属性成功：真正的原factory/style build仍须运行。
    let mut widget = doc.clone();
    widget.stylesheet = "Label { color: definitely-invalid; }".into();
    let widget = crate::author_codec::encode_document(&widget, budget.max_bytes).unwrap();
    assert!(adapter.decode_layout(&widget).is_err());
    let decoded = RetainedDecoded::decode(&widget, &registry, budget).unwrap();
    assert!(layout_adapter::validate_build_with_stage(&decoded).is_err());
}

#[test]
fn complete_open_rule_proof_reuses_current_bytes_without_decode_build_or_materialize() {
    let (adapter, asset, doc) = fixture();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let root = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
    let owning = root
        .as_any()
        .unwrap()
        .downcast_ref::<crate::owning_working::UiOwningWorking>()
        .unwrap();
    assert!(owning.has_opening_rule_success());
    let same_root = root.clone();
    assert!(
        same_root
            .as_any()
            .unwrap()
            .downcast_ref::<crate::owning_working::UiOwningWorking>()
            .unwrap()
            .has_opening_rule_success()
    );
    crate::owning_working::reset_author_work_stats();
    let _stop = StopObservation;
    layout_adapter::reset_author_build_passes();
    for _ in 0..3 {
        let report = adapter
            .validate_retained_working_state_open_with_usage(asset, &bytes, root.as_ref())
            .unwrap()
            .unwrap();
        assert_eq!(report.canonical_digest, db::BlobId::for_bytes(&bytes));
        assert_eq!(report.canonical_bytes, bytes.len() as u64);
        assert!(report.usage.unwrap().staged_bytes > 0);
    }
    let stats = crate::owning_working::author_work_stats();
    assert_eq!(stats.full_decodes, 0);
    assert_eq!(stats.full_encodes, 0);
    assert_eq!(stats.full_encode_measurements, 0);
    assert_eq!(stats.cold_opens, 0);
    assert_eq!(layout_adapter::author_build_passes(), 0);
    assert_eq!(root.encode(), bytes);
}

#[test]
fn root_value_clone_projection_low_open_and_a_fallback_never_issue_rule_proof() {
    let (adapter, asset, doc) = fixture();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let root = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
    let owning = root
        .as_any()
        .unwrap()
        .downcast_ref::<crate::owning_working::UiOwningWorking>()
        .unwrap();
    let cloned = owning.clone();
    assert!(!cloned.has_opening_rule_success());
    let projection =
        crate::owning_working::UiWorkingLayout::from_component(root.as_any().unwrap()).unwrap();
    assert!(!projection.has_opening_rule_success_for_test());
    let low = crate::owning_working::UiOwningWorking::open(asset, &bytes, doc.clone(), Vec::new())
        .unwrap();
    assert!(
        !low.as_any()
            .unwrap()
            .downcast_ref::<crate::owning_working::UiOwningWorking>()
            .unwrap()
            .has_opening_rule_success()
    );
    layout_adapter::reset_author_build_passes();
    assert!(
        adapter
            .validate_retained_working_state_open_with_usage(asset, &bytes, &cloned)
            .unwrap()
            .is_some()
    );
    assert!(layout_adapter::author_build_passes() > 0);
    assert!(
        !cloned.has_opening_rule_success(),
        "A revalidation cannot mint the complete-opener-only proof"
    );
    let mut invalid_doc = doc.clone();
    invalid_doc
        .nodes
        .get_mut(&invalid_doc.root)
        .unwrap()
        .name
        .clear();
    let invalid_bytes =
        crate::author_codec::encode_document(&invalid_doc, LayoutBudget::default().max_bytes)
            .unwrap();
    let invalid_root = crate::owning_working::UiOwningWorking::open(
        asset,
        &invalid_bytes,
        invalid_doc,
        Vec::new(),
    )
    .unwrap();
    assert!(
        !invalid_root
            .as_any()
            .unwrap()
            .downcast_ref::<crate::owning_working::UiOwningWorking>()
            .unwrap()
            .has_opening_rule_success()
    );
    assert!(
        adapter
            .validate_retained_working_state_open_with_usage(
                asset,
                &invalid_bytes,
                invalid_root.as_ref()
            )
            .is_err()
    );
    // inline槽即使None也真实占RootArc payload，不能只对Some计量。
    let original = owning
        .full_metadata()
        .preparation_metrics(root.encoded_size_upper_bound() as u64)
        .unwrap();
    let added = root.preparation_metrics().unwrap().retained_bytes - original.retained_bytes;
    assert!(added > 0);
    assert_eq!(
        root.preparation_metrics().unwrap().retained_bytes,
        cloned.preparation_metrics().unwrap().retained_bytes
    );
}

#[test]
fn complete_open_rule_proof_covers_each_fixed_native_factory_with_actual_canonical_root() {
    let adapter = UiProjectAdapter::new();
    let mut ids = SequenceIdGenerator::new(0x7b41e8);
    let asset = ids.generate();
    let registry = cell_ui_eui::author_registry();
    for tag in ["OverlayPanel", "AnchorPanel", "HBox", "VBox", "Label"] {
        let mut doc =
            LayoutDocument::new("pure rules", UiLayoutNode::new_with_id(tag, ids.generate()));
        if tag != "Label" {
            let mut child = UiLayoutNode::new_with_id("Label", ids.generate());
            child.text = "independent canonical text".into();
            let slot = doc.default_slot(doc.root, &registry).unwrap();
            doc.add_node(doc.root, 0, child, slot, &registry, LayoutBudget::default())
                .unwrap();
        }
        let bytes = adapter.encode_layout(&doc).unwrap();
        let root = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
        let owning = root
            .as_any()
            .unwrap()
            .downcast_ref::<crate::owning_working::UiOwningWorking>()
            .unwrap();
        assert!(
            owning.has_opening_rule_success(),
            "fixed actual native factory must be eligible"
        );
        assert_eq!(
            root.encode(),
            bytes,
            "baseline membership writer must equal the measured view"
        );
        let report = adapter
            .validate_retained_working_state_open_with_usage(asset, &bytes, root.as_ref())
            .unwrap()
            .unwrap();
        assert_eq!(report.canonical_digest, db::BlobId::for_bytes(&bytes));
        assert_eq!(
            report.usage.unwrap().staged_bytes,
            retained_open_proof::check_frame_bytes()
        );
    }
}

#[test]
fn rule_proof_owner_codec_schema_budget_recipe_and_hash_misses_preserve_current_checks() {
    let (adapter, asset, mut doc) = fixture();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let root = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
    let owning = root
        .as_any()
        .unwrap()
        .downcast_ref::<crate::owning_working::UiOwningWorking>()
        .unwrap();
    let rules = retained_open_proof::current_rules(&adapter).unwrap();
    assert!(owning.opening_rule_match(asset, &bytes, rules).is_some());
    for kind in 0..7 {
        assert!(
            owning
                .opening_rule_match(asset, &bytes, rules.altered(kind))
                .is_none()
        );
    }
    let foreign = SequenceIdGenerator::new(0x7b41e0).generate();
    assert!(owning.opening_rule_match(foreign, &bytes, rules).is_none());
    assert!(
        adapter
            .validate_retained_working_state_open_with_usage(foreign, &bytes, root.as_ref())
            .is_err()
    );
    doc.nodes
        .values_mut()
        .find(|node| node.tag == "Label")
        .unwrap()
        .text = "changed complete input".into();
    let changed = adapter.encode_layout(&doc).unwrap();
    assert!(owning.opening_rule_match(asset, &changed, rules).is_none());
    assert!(
        adapter
            .validate_retained_working_state_open_with_usage(asset, &changed, root.as_ref())
            .is_err()
    );
    assert!(
        adapter
            .validate_retained_working_state_open_with_usage(asset, b"{bad", root.as_ref())
            .is_err()
    );
    assert_eq!(root.encode(), bytes);
}

#[test]
fn noncanonical_wide_hidden_and_other_native_roots_do_not_receive_rule_proof() {
    let (adapter, asset, doc) = fixture();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let compact =
        serde_json::to_vec(&serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()).unwrap();
    let root = adapter
        .open_working_state(asset, &compact)
        .unwrap()
        .unwrap();
    assert!(
        !root
            .as_any()
            .unwrap()
            .downcast_ref::<crate::owning_working::UiOwningWorking>()
            .unwrap()
            .has_opening_rule_success()
    );
    assert!(
        adapter
            .validate_retained_working_state_open_with_usage(asset, &compact, root.as_ref())
            .unwrap()
            .is_some()
    );
    assert_eq!(root.encode(), bytes);
    for kind in 0..4 {
        let mut wide = doc.clone();
        let label = wide
            .nodes
            .values_mut()
            .find(|node| node.tag == "Label")
            .unwrap();
        match kind {
            0 => {
                label.attributes.insert("font-size".into(), "24".into());
            }
            1 => label.visible = false,
            2 => label.tag = "Button".into(),
            _ => wide.stylesheet = "Label { color: #ffffff; }".into(),
        }
        let bytes = adapter.encode_layout(&wide).unwrap();
        let root = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
        assert!(
            !root
                .as_any()
                .unwrap()
                .downcast_ref::<crate::owning_working::UiOwningWorking>()
                .unwrap()
                .has_opening_rule_success()
        );
        assert!(
            adapter
                .validate_retained_working_state_open_with_usage(asset, &bytes, root.as_ref())
                .unwrap()
                .is_some()
        );
    }
}

#[test]
fn typed_and_structural_derived_roots_clear_rule_proof_while_original_arc_stays_valid() {
    let (adapter, asset, mut doc) = fixture();
    let registry = cell_ui_eui::author_registry();
    let mut ids = SequenceIdGenerator::new(0x7b41e1);
    let sibling = UiLayoutNode::new_with_id("Label", ids.generate());
    let slot = doc.default_slot(doc.root, &registry).unwrap();
    doc.add_node(
        doc.root,
        1,
        sibling,
        slot,
        &registry,
        LayoutBudget::default(),
    )
    .unwrap();
    let label = doc.nodes[&doc.root].children[0].child;
    let bytes = adapter.encode_layout(&doc).unwrap();
    let root = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
    let request = |operation: &str, arguments| SemanticActionRequest {
        request_id: SequenceIdGenerator::new(0x7b41e2).generate(),
        operation: operation.parse().unwrap(),
        target: widget_ref(asset, label),
        arguments,
        expected_revision: Some(0),
        dry_run: false,
    };
    let typed = request(
        "ui.property_set",
        BTreeMap::from([
            (
                "ui.property_name".parse().unwrap(),
                SemanticValue::Text("text".into()),
            ),
            (
                "ui.property_value".parse().unwrap(),
                SemanticValue::Text("derived".into()),
            ),
        ]),
    );
    let prepared = root.prepare_action(asset, 0, &typed).unwrap().unwrap();
    let next = root.transition(&prepared.delta, false).unwrap();
    assert!(
        !next
            .as_any()
            .unwrap()
            .downcast_ref::<crate::owning_working::UiOwningWorking>()
            .unwrap()
            .has_opening_rule_success()
    );
    let structural = request(
        "ui.widget_reorder",
        BTreeMap::from([("ui.index".parse().unwrap(), SemanticValue::Integer(1))]),
    );
    let context = cell_project::ProjectDomainPrepareContext::new(
        ids.generate(),
        asset,
        ids.generate(),
        cell_project::ProjectEditCursor {
            session: ids.generate(),
            seq: 0,
        },
    );
    let prepared = root
        .prepare_action_with_context(asset, 0, &structural, Some(&context))
        .unwrap()
        .unwrap();
    let next = root.transition(&prepared.delta, false).unwrap();
    assert!(
        !next
            .as_any()
            .unwrap()
            .downcast_ref::<crate::owning_working::UiOwningWorking>()
            .unwrap()
            .has_opening_rule_success()
    );
    assert!(
        root.as_any()
            .unwrap()
            .downcast_ref::<crate::owning_working::UiOwningWorking>()
            .unwrap()
            .has_opening_rule_success()
    );
    assert_eq!(root.encode(), bytes);
}

/// 原RawBody的UI费用诊断；不调用Provider/Cold、不发布、不改项目。
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "explicit readonly retained RawBody cost observation; not a Cold acceptance gate"]
fn retained_raw_body_usage_readonly_diagnostic() {
    #[derive(serde::Deserialize)]
    struct Case {
        path: std::path::PathBuf,
        owner: AssetId,
        length: u64,
        digest: db::BlobId,
    }
    let environment = std::env::var("CELL_UI_RETAINED_RAW_CASES")
        .expect("explicit four hash-bound RawBody cases required");
    assert!(
        environment.len() <= 8 * 1024,
        "readonly RawBody case metadata exceeds diagnostic limit"
    );
    let cases: Vec<Case> = serde_json::from_str(&environment).unwrap();
    assert_eq!(cases.len(), 4);
    let adapter = UiProjectAdapter::new();
    for (index, case) in cases.iter().enumerate() {
        let file_len = std::fs::metadata(&case.path).unwrap().len();
        assert_eq!(file_len, case.length);
        assert!(file_len > 0 && file_len <= LayoutBudget::default().max_bytes as u64);
        let bytes = std::fs::read(&case.path).unwrap();
        assert_eq!(db::BlobId::for_bytes(&bytes), case.digest);
        let root = adapter
            .open_working_state(case.owner, &bytes)
            .unwrap()
            .unwrap();
        let report = adapter
            .validate_retained_working_state_open_with_usage(case.owner, &bytes, root.as_ref())
            .unwrap()
            .unwrap();
        // 只读诊断独立重算，不把这里额外decode/build声称为正式Cold费用。
        let registry = cell_ui_eui::author_registry();
        let decoded = RetainedDecoded::decode(&bytes, &registry, LayoutBudget::default()).unwrap();
        let fresh = decoded.document();
        let ir = layout_adapter::validate_build_with_stage(&decoded).unwrap();
        let (canonical, initial) = crate::author_codec::encode_document_with_capacity(
            &fresh,
            LayoutBudget::default().max_bytes,
            bytes.len(),
        )
        .unwrap();
        let owning = root
            .as_any()
            .unwrap()
            .downcast_ref::<crate::owning_working::UiOwningWorking>()
            .unwrap();
        let (previous, previous_initial) = owning.encode_retained_validation(bytes.len()).unwrap();
        let stage = ir.and_then(|ir| {
            retained_open_usage::stage(
                &bytes,
                &fresh,
                &registry,
                &canonical,
                &previous,
                ir,
                (initial, previous_initial),
            )
        });
        let metrics = root.preparation_metrics().unwrap();
        let old_stage = bytes.len() as u64 * 16
            + metrics.snapshot_bytes * 4
            + metrics.static_schema_bytes * 4
            + metrics.style_staged_bytes * 8;
        let simple = fresh.stylesheet.is_empty()
            && fresh.attachment.is_none()
            && fresh.public_slots.is_empty()
            && fresh.plot_curves.is_empty()
            && fresh.nodes.values().all(|node| {
                node.visible
                    && node.attributes.is_empty()
                    && node.resource_instance.is_none()
                    && matches!(
                        node.tag.as_str(),
                        "Label" | "OverlayPanel" | "AnchorPanel" | "HBox" | "VBox"
                    )
            });
        eprintln!(
            "UI_RAW_USAGE_DIAG case={index} bytes={} nodes={} registry={:?} ir={ir:?} stage={stage:?} old_stage={old_stage} initial={initial} capacity={} retained_initial={previous_initial} retained_capacity={} canonical_eq={} native={} simple={simple} no_refs={} actual_usage={:?}",
            bytes.len(),
            fresh.nodes.len(),
            registry.registration_allocation_usage(),
            canonical.capacity(),
            previous.capacity(),
            bytes == canonical && canonical == previous,
            fresh
                .nodes
                .values()
                .all(|node| registry.is_builtin(&node.tag)),
            root.referenced_assets().is_empty(),
            report.usage
        );
        assert!(
            canonical == previous,
            "readonly current canonical author comparison differs"
        );
        assert_eq!(report.canonical_digest, db::BlobId::for_bytes(&canonical));
        assert_eq!(report.canonical_bytes, canonical.len() as u64);
        let after = std::fs::read(&case.path).unwrap();
        assert_eq!(db::BlobId::for_bytes(&after), case.digest);
    }
}
