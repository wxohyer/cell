use super::*;

#[test]
fn json_string_accounting_matches_serde_for_all_ascii_and_unicode() {
    let mut samples = vec![
        String::new(),
        "中文😀\u{2028}\u{2029}".into(),
        "\\\"\n\r\t".into(),
    ];
    samples.extend((0u8..=127).map(|byte| char::from(byte).to_string()));
    samples.push((0u8..=127).map(char::from).collect());
    for sample in samples {
        assert_eq!(
            json_string_len(&sample).unwrap(),
            serde_json::to_vec(&sample).unwrap().len(),
            "{sample:?}"
        );
    }
}
#[test]
fn maintained_length_is_exact_for_growth_shrink_undo_and_rejects_overflow() {
    let before = "";
    for after in [
        "short",
        "中文😀",
        "\u{0001}\u{0002}\\\"",
        "longer and longer",
    ] {
        let body = 100 + json_string_len(before).unwrap();
        let next = replace_json_string_len(body, before, after).unwrap();
        assert_eq!(next, 100 + serde_json::to_vec(after).unwrap().len());
        assert_eq!(replace_json_string_len(next, after, before).unwrap(), body);
    }
    assert!(replace_json_string_len(1, "", "x").is_err());
    assert!(replace_json_string_len(usize::MAX, "", "x").is_err());
}
#[test]
fn bounded_canonical_writer_and_counter_agree_at_exact_boundary() {
    let adapter = crate::UiProjectAdapter::new();
    let mut asset = cell_id::SequenceIdGenerator::new(981_800_000);
    use cell_id::IdGeneratorExt;
    let asset = asset.generate();
    let bytes = adapter.create_layout_document(asset).unwrap();
    let mut doc = adapter.decode_layout(&bytes).unwrap();
    doc.title = "title \"中文\n\u{0001}".into();
    doc.stylesheet = "#unknown { custom: \\\"; }".into();
    doc.nodes
        .get_mut(&doc.root)
        .unwrap()
        .attributes
        .insert("data-unknown".into(), "😀\"\n\\".into());
    let full = encode_document(&doc, usize::MAX).unwrap();
    assert_eq!(encode_document(&doc, full.len()).unwrap(), full);
    assert!(encode_document(&doc, full.len() - 1).is_err());
    assert_eq!(
        measured_len_nodes(
            &doc,
            doc.nodes.values(),
            doc.attachment.as_ref(),
            None,
            full.len()
        )
        .unwrap(),
        full.len()
    );
    assert!(
        measured_len_nodes(
            &doc,
            doc.nodes.values(),
            doc.attachment.as_ref(),
            None,
            full.len() - 1
        )
        .is_err()
    );
    assert!(!full.ends_with(b"\n"));
}

#[test]
fn borrowed_canonical_matches_prior_wire_for_composition_variants() {
    use crate::resource_instance::{
        UiPublicSlot, UiResourceInstance, UiSlotCardinality, UiSlotLayout,
    };
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    let mut ids = SequenceIdGenerator::new(981_900_000);
    let mut doc = LayoutDocument::new("Codec corpus \"中文\n", UiLayoutNode::new("OverlayPanel"));
    let reference = cell_project::ProjectDomainAssetReference {
        asset: ids.generate(),
        expected_kind: Some(db::AssetKind::Custom("ui".into())),
        pinned_revision: Some(ids.generate()),
    };
    let mut resource = UiLayoutNode::new("ResourceInstance");
    resource.resource_instance = Some(UiResourceInstance {
        instance: ids.generate(),
        resource: reference.clone(),
        properties: BTreeMap::new(),
    });
    doc.nodes.insert(resource.id, resource);
    let slot = ids.generate();
    doc.public_slots.insert(
        slot,
        UiPublicSlot {
            id: slot,
            name: "slot\"😀".into(),
            target: doc.root,
            layout: UiSlotLayout::Overlay,
            cardinality: UiSlotCardinality::Multiple,
        },
    );
    let embedded = blueprint_editor::behavior::deterministic_initial_behavior::<
        UiBehaviorResource,
        UiBehaviorTarget,
    >(*ids.generate::<db::AssetId>().as_raw());
    doc.attachment = Some(BehaviorAttachment::from_inline(ids.generate(), embedded));
    let definition = doc
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap()
        .clone();
    doc.plot_curves.push(cell_ui::plot::PlotCurveBinding {
        version: 1,
        id: ids.generate(),
        target: doc.root,
        behavior_slot: doc.attachment.as_ref().unwrap().slot_id,
        definition: definition.id,
        function: ids.generate(),
        x: ids.generate(),
        y: ids.generate(),
        valid: None,
        parameters: BTreeMap::new(),
        label: "plot\n😀".into(),
        color: [0.1, 0.2, 0.3, 1.],
        domain: Some([-2., 2.]),
    });
    let compare = |doc: &LayoutDocument| {
        let original = encode_document(doc, usize::MAX).unwrap();
        assert_eq!(
            original,
            crate::layout_document::composition::legacy_encode_oracle(doc)
        );
        let (hinted, initial) =
            encode_document_with_capacity(doc, original.len(), original.len()).unwrap();
        assert_eq!(hinted, original);
        assert_eq!(initial, hinted.capacity());
    };
    compare(&doc);
    let mut replacement = definition.clone();
    replacement.graphs[0].name.push_str(" replaced");
    let actual = encode_nodes_with_definition(
        &doc,
        doc.nodes.values(),
        doc.attachment.as_ref(),
        Some(&replacement),
        usize::MAX,
    )
    .unwrap();
    let (hinted, initial) = encode_nodes_with_definition_capacity(
        &doc,
        doc.nodes.values(),
        doc.attachment.as_ref(),
        Some(&replacement),
        actual.len(),
        Some(actual.len()),
    )
    .unwrap();
    assert_eq!(hinted, actual);
    assert_eq!(initial, hinted.capacity());
    let mut expected = doc.clone();
    if let BehaviorSource::Inline { definition } = &mut expected.attachment.as_mut().unwrap().source
    {
        **definition = replacement;
    }
    assert_eq!(
        actual,
        crate::layout_document::composition::legacy_encode_oracle(&expected)
    );
    doc.attachment.as_mut().unwrap().source = BehaviorSource::Shared {
        resource: reference,
        definition: definition.id,
    };
    compare(&doc);
    assert!(
        encode_nodes_with_definition(
            &doc,
            doc.nodes.values(),
            doc.attachment.as_ref(),
            Some(&definition),
            usize::MAX
        )
        .is_err()
    );
    doc.attachment = None;
    doc.plot_curves.clear();
    compare(&doc);
}

#[test]
fn retained_capacity_hint_preserves_canonical_limits_and_records_actual_growth() {
    let mut doc = LayoutDocument::new("hint writer", UiLayoutNode::new("OverlayPanel"));
    doc.nodes.get_mut(&doc.root).unwrap().text = "q\n".repeat(4096);
    let original = encode_document(&doc, usize::MAX).unwrap();
    for hint in [0, 1, original.len()] {
        let (hinted, initial) = encode_document_with_capacity(&doc, original.len(), hint).unwrap();
        assert_eq!(hinted, original);
        if hint < original.len() {
            assert!(hinted.capacity() > initial);
        } else {
            assert_eq!(hinted.capacity(), initial);
        }
    }
    assert!(encode_document_with_capacity(&doc, original.len(), original.len() + 1).is_err());
    assert!(encode_document_with_capacity(&doc, original.len() - 1, original.len() - 1).is_err());
    assert_eq!(encode_document(&doc, usize::MAX).unwrap(), original);
}
