use super::*;
#[allow(unused_imports)]
use crate::layout_document::{EuiSlotExt, IntoStoredSlot};

fn content_document(tag: &str) -> (LayoutDocument, UiNodeId) {
    let mut root = UiLayoutNode::new(tag);
    let child = UiLayoutNode::new("Button");
    let child_id = child.id;
    root.children.push(ChildLink {
        public_slot: None,
        child: child_id,
        slot: StoredSlot::Content {},
    });
    let mut document = LayoutDocument::new("Content", root);
    document.nodes.insert(child_id, child);
    (document, child_id)
}

#[test]
fn content_edges_roundtrip_without_external_layout_fields() {
    let registry = WidgetFactoryRegistry::new();
    for tag in ["Frame", "FrameContainer", "SizeBox", "ScrollView"] {
        let (document, child) = content_document(tag);
        assert_eq!(
            default_slot(&registry, tag).unwrap(),
            StoredSlot::Content {}
        );
        document
            .validate_tree(&registry, LayoutBudget::default())
            .unwrap();
        let encoded = document.encode(&registry, LayoutBudget::default()).unwrap();
        assert_eq!(
            LayoutDocument::decode(&encoded, &registry, LayoutBudget::default()).unwrap(),
            document
        );
        assert_eq!(
            document.layout(child).copied(),
            Some(StoredSlot::Content {})
        );
    }
    assert_eq!(StoredSlot::Content {}.item(), None);
    assert_eq!(StoredSlot::Content {}.to_eui().unwrap(), EuiSlot::Content);
    assert!(StoredSlot::Content {}.to_attributes().is_empty());
    assert_eq!(
        serde_json::to_value(StoredSlot::Content {}).unwrap(),
        serde_json::json!({"kind":"content"})
    );
    assert!(
        serde_json::from_value::<StoredSlot>(serde_json::json!({"kind":"content", "width":20}))
            .is_err()
    );
}

#[test]
fn canvas_multi_child_slot_roundtrip_with_position_size_and_z_index() {
    let registry = WidgetFactoryRegistry::new();
    let budget = LayoutBudget::default();
    assert_eq!(
        default_slot(&registry, "Canvas").unwrap(),
        StoredSlot::Canvas {
            item: StoredItemLayout::default(),
            x: 0.0,
            y: 0.0,
            z_index: 0,
        }
    );
    let mut document = LayoutDocument::new("CanvasLayout", UiLayoutNode::new("Canvas"));
    let first = document
        .add_node(
            document.root,
            0,
            UiLayoutNode::new("Button"),
            StoredSlot::Canvas {
                item: StoredItemLayout {
                    width: StoredLength::Pixels(120.0),
                    height: StoredLength::Pixels(40.0),
                    ..Default::default()
                },
                x: 24.0,
                y: 36.0,
                z_index: 2,
            },
            &registry,
            budget,
        )
        .unwrap();
    let second = document
        .add_node(
            document.root,
            1,
            UiLayoutNode::new("Button"),
            StoredSlot::Canvas {
                item: StoredItemLayout {
                    width: StoredLength::Pixels(90.0),
                    height: StoredLength::Pixels(32.0),
                    ..Default::default()
                },
                x: 40.0,
                y: 50.0,
                z_index: -1,
            },
            &registry,
            budget,
        )
        .unwrap();
    document.validate_tree(&registry, budget).unwrap();
    let encoded = document.encode(&registry, budget).unwrap();
    let decoded = LayoutDocument::decode(&encoded, &registry, budget).unwrap();
    assert_eq!(decoded, document);
    assert_eq!(
        decoded.layout(first),
        Some(&StoredSlot::Canvas {
            item: StoredItemLayout {
                width: StoredLength::Pixels(120.0),
                height: StoredLength::Pixels(40.0),
                ..Default::default()
            },
            x: 24.0,
            y: 36.0,
            z_index: 2,
        })
    );
    assert_eq!(
        decoded.layout(second),
        Some(&StoredSlot::Canvas {
            item: StoredItemLayout {
                width: StoredLength::Pixels(90.0),
                height: StoredLength::Pixels(32.0),
                ..Default::default()
            },
            x: 40.0,
            y: 50.0,
            z_index: -1,
        })
    );
}

#[test]
fn insertion_into_content_targets_the_existing_layout_and_preserves_an_occupied_leaf() {
    let registry = WidgetFactoryRegistry::new();
    let (mut doc, content) = content_document("ScrollView");
    assert_eq!(doc.insertion_parent(Some(doc.root), &registry), None);
    assert_eq!(doc.insertion_parent(Some(content), &registry), None);
    doc.nodes.get_mut(&content).unwrap().tag = "AnchorPanel".into();
    assert_eq!(
        doc.insertion_parent(Some(doc.root), &registry),
        Some(content)
    );
}

#[test]
fn content_contract_rejects_leaf_layout_parents_and_multiple_children() {
    let registry = WidgetFactoryRegistry::new();
    for tag in [
        "Button",
        "Label",
        "Canvas",
        "AnchorPanel",
        "OverlayPanel",
        "HBox",
        "VBox",
    ] {
        assert!(validate_slot_parent(&registry, tag, "Button", StoredSlot::Content {}).is_err());
    }
    assert!(default_slot(&registry, "Button").is_err());
    for tag in ["Frame", "SizeBox", "ScrollView"] {
        let (mut document, child) = content_document(tag);
        let before = document.clone();
        assert!(
            document
                .set_layout(
                    child,
                    AnchorSlot::default().into_stored(),
                    &registry,
                    LayoutBudget::default()
                )
                .is_err()
        );
        assert_eq!(document, before);
        assert!(
            document
                .add_node(
                    document.root,
                    1,
                    UiLayoutNode::new("Button"),
                    StoredSlot::Content {},
                    &registry,
                    LayoutBudget::default()
                )
                .is_err()
        );
        assert_eq!(document, before);
    }
}

#[test]
fn reset_reparent_converts_content_and_slot_edges_atomically() {
    let registry = WidgetFactoryRegistry::new();
    let budget = LayoutBudget::default();
    let mut document = LayoutDocument::new("Reset", UiLayoutNode::new("AnchorPanel"));
    let size_box = document
        .add_node(
            document.root,
            0,
            UiLayoutNode::new("SizeBox"),
            AnchorSlot::default().into_stored(),
            &registry,
            budget,
        )
        .unwrap();
    let button = document
        .add_node(
            document.root,
            1,
            UiLayoutNode::new("Button"),
            AnchorSlot::default().into_stored(),
            &registry,
            budget,
        )
        .unwrap();
    let before = document.clone();
    assert!(
        document
            .reparent(
                button,
                size_box,
                0,
                ReparentLayout::Preserve,
                &registry,
                budget
            )
            .is_err()
    );
    assert_eq!(document, before);
    document
        .reparent(button, size_box, 0, ReparentLayout::Reset, &registry, budget)
        .unwrap();
    assert_eq!(document.layout(button), Some(&StoredSlot::Content {}));
    let before = document.clone();
    assert!(
        document
            .reparent(
                button,
                document.root,
                1,
                ReparentLayout::Preserve,
                &registry,
                budget
            )
            .is_err()
    );
    assert_eq!(document, before);
    document
        .reparent(
            button,
            document.root,
            1,
            ReparentLayout::Reset,
            &registry,
            budget,
        )
        .unwrap();
    assert!(matches!(
        document.layout(button),
        Some(StoredSlot::Anchor { .. })
    ));
}
