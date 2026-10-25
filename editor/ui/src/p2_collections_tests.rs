use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_ui_eui::IntoStoredSlot;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn owning_membership_keeps_old_lease_and_exact_canonical_body() {
    for count in [32, 256, 1024] {
        let mut ids = SequenceIdGenerator::new(905_000_000);
        let asset = ids.generate();
        let mut doc = LayoutDocument::new("P2 中\"文", UiLayoutNode::new("AnchorPanel"));
        let mut target = doc.root;
        for index in 0..count {
            let mut node = UiLayoutNode::new("Label");
            node.id = ids.generate();
            node.name = format!("label{index}");
            node.text = format!("before {index}");
            target = node.id;
            doc.nodes.get_mut(&doc.root).unwrap().children.push(
                crate::layout_document::ChildLink {
                    public_slot: None,
                    child: node.id,
                    slot: eui::layout::AnchorSlot::default().into_stored(),
                },
            );
            doc.nodes.insert(node.id, node);
        }
        let bytes = crate::author_codec::encode_document(&doc, usize::MAX).unwrap();
        let body = UiOwningWorking::open(asset, &bytes, doc.clone(), Vec::new()).unwrap();
        let old = body
            .as_any()
            .unwrap()
            .downcast_ref::<UiOwningWorking>()
            .unwrap();
        assert!(matches!(
            old.nodes.get(&target),
            Some(UiNodeImage::Baseline)
        ));
        let retained = UiWorkingLayout { state: old.clone() };
        let request = SemanticActionRequest {
            request_id: ids.generate(),
            target: crate::widget_ref(asset, target),
            operation: "ui.property_set".parse().unwrap(),
            arguments: BTreeMap::from([
                (
                    "ui.property_name".parse().unwrap(),
                    SemanticValue::Text("text".into()),
                ),
                (
                    "ui.property_value".parse().unwrap(),
                    SemanticValue::Text("after \"中\n文".into()),
                ),
            ]),
            expected_revision: Some(0),
            dry_run: false,
        };
        reset_author_work_stats();
        let prepared = body.prepare_action(asset, 0, &request).unwrap().unwrap();
        let next = body.transition(&prepared.delta, false).unwrap();
        let current = next
            .as_any()
            .unwrap()
            .downcast_ref::<UiOwningWorking>()
            .unwrap();
        let undone = next.transition(&prepared.delta, true).unwrap();
        let stats = author_work_stats();
        assert_eq!(
            (
                stats.full_layout_clones,
                stats.full_decodes,
                stats.full_encodes,
                stats.materializations
            ),
            (0, 0, 0, 0)
        );
        assert_eq!(retained.node(target).unwrap().text, doc.nodes[&target].text);
        assert_eq!(current.node(target).unwrap().text, "after \"中\n文");
        assert!(std::ptr::eq(
            old.node(doc.root).unwrap(),
            current.node(doc.root).unwrap()
        ));
        assert!(Arc::ptr_eq(&old.base, &current.base));
        assert_eq!(current.nodes().len(), count + 1);
        assert_eq!(
            current.nodes().map(|n| n.id).collect::<Vec<_>>(),
            doc.nodes.keys().copied().collect::<Vec<_>>()
        );
        assert!(current.collection_edit_stats.branch_nodes_created < 16 * (old.nodes.height() + 1));
        assert_eq!(current.collection_edit_stats.payload_entries_replaced, 3);
        let mut expected = doc.clone();
        expected.nodes.get_mut(&target).unwrap().text = "after \"中\n文".into();
        assert_eq!(
            next.encode(),
            crate::author_codec::encode_document(&expected, usize::MAX).unwrap()
        );
        assert_eq!(undone.encode(), bytes);
        assert!(next.transition(&prepared.delta, false).is_err());
        // A retired full-membership entry must never resurrect the cold node.
        let mut retired = current.clone();
        retired.nodes = retired.nodes.inserted(target, UiNodeImage::Retired).0;
        retired.live_nodes -= 1;
        assert!(retired.node(target).is_none());
        assert_eq!(retired.nodes().len(), count);
        assert!(!retired.nodes().any(|node| node.id == target));
        assert!(retained.node(target).is_some());
    }
}
