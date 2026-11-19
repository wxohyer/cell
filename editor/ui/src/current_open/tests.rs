use super::*;
use crate::layout_document::{LayoutBudget, LayoutDocument};
use crate::owning_working::{author_work_stats, reset_author_work_stats, stop_author_work_stats};
use crate::project_adapter::domain_full_oracle_tests::allocation_meter::measure;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainAdapter;
use std::fmt::Write;

struct UncappedQuote;
impl ProjectDomainPreparationBudget for UncappedQuote {
    fn reserve(&mut self, _: u64, _: u64, _: u64) -> Result<(), ProjectCommandError> {
        Ok(())
    }
}

fn styled_dock() -> (UiProjectAdapter, AssetId, LayoutDocument) {
    let adapter = crate::project_adapter::prepared_test_adapter();
    let mut ids = SequenceIdGenerator::new(0x70445);
    let asset = ids.generate();
    let mut root = UiLayoutNode::new_with_id("DockPanel", ids.generate());
    root.name = "root".into();
    let mut doc = LayoutDocument::new("Full opening", root);
    let registry = cell_ui_eui::author_registry();
    let mut label = UiLayoutNode::new_with_id("Label", ids.generate());
    label.name = "dock_label".into();
    label.visible = false;
    label.attributes.insert("class".into(), "selected".into());
    doc.add_node(
        doc.root,
        0,
        label,
        cell_ui::StoredSlot::dock(cell_ui::StoredDockRegion::Top),
        &registry,
        LayoutBudget::default(),
    )
    .unwrap();
    doc.stylesheet = "lAbEl.selected, #dock_label { font-size: 12px; }\n\
         Visibility { opacity: 0.5; }\nTop { opacity: 0.7; }\n"
        .into();
    for i in 0..64 {
        writeln!(
            &mut doc.stylesheet,
            "#absent-{i} {{ color: #ffffff; font-size: 14px; }}"
        )
        .unwrap();
    }
    (adapter, asset, doc)
}

#[test]
fn full_open_combines_current_codec_and_root_and_revalidates_distinct_exact_bytes() {
    let (adapter, asset, doc) = styled_dock();
    let canonical = adapter.encode_layout(&doc).unwrap();
    let value = serde_json::from_slice::<serde_json::Value>(&canonical).unwrap();
    let compact = serde_json::to_vec(&value).unwrap();
    assert_ne!(compact, canonical);

    let current = ProjectDomainFullImageOpenKind::Current;
    let exact = ProjectDomainFullImageOpenKind::Exact;
    let legacy = adapter
        .working_state_open_upper_bound(asset, &compact, &mut UncappedQuote)
        .unwrap()
        .unwrap();
    let quote = |raw: &[u8], kind| {
        adapter
            .full_image_open_upper_bound(asset, raw, kind, &mut UncappedQuote)
            .unwrap()
            .unwrap()
    };
    assert!(quote(&compact, current).staged_bytes < quote(&compact, exact).staged_bytes);
    assert!(quote(&compact, exact).staged_bytes < legacy.staged_bytes);

    for (kind, raw, validations) in [
        (current, compact.as_slice(), 1),
        (exact, canonical.as_slice(), 1),
        (exact, compact.as_slice(), 2),
    ] {
        let upper = quote(raw, kind);
        let expected = adapter.open_working_state(asset, raw).unwrap().unwrap();
        reset_author_work_stats();
        let (opened, allocation) = measure(|| adapter.open_full_image(asset, raw, kind));
        let stats = author_work_stats();
        stop_author_work_stats();
        let opened = opened.unwrap();
        assert_eq!(stats.full_decodes, validations);
        assert_eq!(stats.cold_opens, 1);
        assert_eq!(stats.full_encodes, 1);
        assert_eq!(opened.canonical, canonical);
        assert_eq!(opened.working_state.encode(), expected.encode());
        assert!(allocation.allocated <= upper.staged_bytes, "{allocation:?}");
        assert!(allocation.peak <= upper.resident_bytes, "{allocation:?}");
        let retained = adapter
            .full_image_open_retained_root_upper_bound(asset, kind, opened.working_state.as_ref())
            .unwrap();
        let returned = retained + opened.canonical.capacity() as u64;
        assert!(
            allocation.live <= returned,
            "{allocation:?}; quoted return {returned}"
        );
        let different_owner = SequenceIdGenerator::new(0x70446).generate();
        assert_ne!(different_owner, asset);
        assert!(
            adapter
                .full_image_open_retained_root_upper_bound(
                    different_owner,
                    kind,
                    opened.working_state.as_ref(),
                )
                .is_none()
        );
    }
}

#[test]
fn full_open_preserves_dock_region_checks_and_checks_exact_bounds_first() {
    let (adapter, asset, mut doc) = styled_dock();
    let canonical = adapter.encode_layout(&doc).unwrap();
    let compact =
        serde_json::to_vec(&serde_json::from_slice::<serde_json::Value>(&canonical).unwrap())
            .unwrap();
    assert!(compact.len() < canonical.len());

    doc.stylesheet = "Top { slot-width: 12px; }".into();
    let bad =
        crate::author_codec::encode_document(&doc, LayoutBudget::default().max_bytes).unwrap();
    assert!(adapter.validate_document(&bad).is_err());
    assert!(
        adapter
            .open_full_image(asset, &bad, ProjectDomainFullImageOpenKind::Current)
            .is_err()
    );

    let limit = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(compact.len() as u64));
    let adapter = adapter.with_body_limit_for_test(limit);
    reset_author_work_stats();
    let result = adapter.open_full_image(asset, &compact, ProjectDomainFullImageOpenKind::Exact);
    let stats = author_work_stats();
    stop_author_work_stats();
    assert!(result.is_err());
    assert_eq!(stats.full_decodes, 1);
}
