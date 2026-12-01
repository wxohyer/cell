use super::*;
#[allow(unused_imports)]
use crate::layout_document::IntoStoredSlot;

fn fixture(tag: &str) -> (LayoutDocument, UiNodeId) {
    let registry = WidgetFactoryRegistry::new();
    let mut root = UiLayoutNode::new(tag);
    root.attributes.insert("padding".into(), "0".into());
    if tag == "UniformGridPanel" {
        root.attributes.insert("columns".into(), "2".into());
    }
    if tag.contains("Grid") {
        root.attributes.insert("cell-size".into(), "100 60".into());
    }
    let mut document = LayoutDocument::new(tag, root);
    let slot = document.default_slot(document.root, &registry).unwrap();
    let child = document
        .add_node(
            document.root,
            0,
            UiLayoutNode::new("Button"),
            slot,
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
    (document, child)
}

#[test]
fn remaining_families_roundtrip_and_build_real_widgets_with_hidden_sources() {
    let registry = WidgetFactoryRegistry::new();
    let budget = LayoutBudget::default();
    for tag in ["GridPanel", "UniformGridPanel", "WrapBox", "DockPanel"] {
        assert!(author_widget_tags(&registry).contains(&tag.to_string()));
        let (mut doc, child) = fixture(tag);
        let mut slot = *doc.layout(child).unwrap();
        match &mut slot {
            StoredSlot::Grid { item, .. }
            | StoredSlot::Dock { item, .. }
            | StoredSlot::Wrap { item } => {
                item.width = StoredLength::Percent(0.5);
                item.height = StoredLength::Pixels(20.5);
            }
            _ => unreachable!(),
        }
        doc.set_layout(child, slot, &registry, budget).unwrap();
        doc.nodes.get_mut(&child).unwrap().visible = false;
        let bytes = doc.encode(&registry, budget).unwrap();
        assert_eq!(
            LayoutDocument::decode(&bytes, &registry, budget).unwrap(),
            doc
        );
        let ir = doc.to_ir(&registry, budget).unwrap();
        let built = ir
            .document
            .build(&StyleSheet::default(), &registry)
            .unwrap();
        let source = ir.sources.iter().find(|(_, id)| **id == child).unwrap().0;
        assert_eq!(
            built.source_widget(*source),
            built.id(&doc.nodes[&child].name)
        );
        let outer = &ir.document.root.children[0];
        let visibility = if tag == "DockPanel" {
            assert_eq!(outer.tag, "Center");
            assert!(!ir.sources.contains_key(&outer.source_key.unwrap()));
            &outer.children[0]
        } else {
            outer
        };
        assert_eq!(visibility.tag, "Visibility");
        assert!(!ir.sources.contains_key(&visibility.source_key.unwrap()));
        assert_eq!(visibility.attributes["slot-width"], "50%");
        assert!(!visibility.children[0].attributes.contains_key("slot-width"));
        assert_eq!(visibility.children[0].source_key, Some(*source));
    }
}

#[test]
fn grid_basis_and_typed_positions_cannot_be_bypassed_or_partially_applied() {
    let registry = WidgetFactoryRegistry::new();
    let budget = LayoutBudget::default();
    for tag in ["GridPanel", "UniformGridPanel"] {
        let (mut doc, first) = fixture(tag);
        let second_slot = doc.default_slot(doc.root, &registry).unwrap();
        let second = doc
            .add_node(
                doc.root,
                1,
                UiLayoutNode::new("Label"),
                second_slot,
                &registry,
                budget,
            )
            .unwrap();
        let before = doc.clone();
        assert!(
            doc.set_layout(second, *doc.layout(first).unwrap(), &registry, budget)
                .is_err()
        );
        assert_eq!(doc, before);
        // Atomic cell exchange is valid even though either individual change would collide.
        doc.set_layouts(
            vec![
                (first, second_slot),
                (second, *before.layout(first).unwrap()),
            ],
            &registry,
            budget,
        )
        .unwrap();
        for key in ["row", "column", "ROW", " min_size "] {
            let mut bypass = doc.clone();
            bypass
                .nodes
                .get_mut(&second)
                .unwrap()
                .attributes
                .insert(key.into(), "2".into());
            assert!(bypass.encode(&registry, budget).is_err(), "{key}");
        }
        let mut css = doc.clone();
        css.stylesheet = "Label { row: 2; }".into();
        assert!(css.encode(&registry, budget).is_err());
        let mut percent = *doc.layout(first).unwrap();
        if let StoredSlot::Grid { item, .. } = &mut percent {
            item.width = StoredLength::Percent(0.5);
        }
        doc.nodes
            .get_mut(&doc.root)
            .unwrap()
            .attributes
            .remove("cell-size");
        let before = doc.clone();
        assert!(doc.set_layout(first, percent, &registry, budget).is_err());
        assert_eq!(doc, before);
        if tag == "UniformGridPanel" {
            doc.nodes
                .get_mut(&doc.root)
                .unwrap()
                .attributes
                .insert("columns".into(), "0".into());
            assert!(doc.encode(&registry, budget).is_err());
        }
    }
}

#[test]
fn dock_regions_limits_and_unknown_dto_fields_are_strict_and_atomic() {
    let registry = WidgetFactoryRegistry::new();
    let budget = LayoutBudget::default();
    let (mut doc, center) = fixture("DockPanel");
    let mut children = vec![center];
    for index in 1..5 {
        let slot = doc.default_slot(doc.root, &registry).unwrap();
        children.push(
            doc.add_node(
                doc.root,
                index,
                UiLayoutNode::new("Label"),
                slot,
                &registry,
                budget,
            )
            .unwrap(),
        );
    }
    assert!(doc.default_slot(doc.root, &registry).is_err());
    assert_eq!(doc.insertion_parent(Some(center), &registry), None);
    assert_eq!(doc.insertion_parent(Some(doc.root), &registry), None);
    let before = doc.clone();
    assert!(
        doc.set_layout(
            children[1],
            StoredSlot::dock(StoredDockRegion::Center),
            &registry,
            budget
        )
        .is_err()
    );
    assert_eq!(doc, before);
    for invalid in [f32::NAN, -1.0, f32::INFINITY, 1.01] {
        let mut slot = StoredSlot::dock(StoredDockRegion::Top);
        if let StoredSlot::Dock { size, .. } = &mut slot {
            *size = StoredDockSize::Fraction(invalid);
        }
        assert!(
            doc.set_layout(children[1], slot, &registry, budget)
                .is_err()
        );
        assert_eq!(doc, before);
    }
    let mut slot = StoredSlot::dock(StoredDockRegion::Center);
    if let StoredSlot::Dock { resizable, .. } = &mut slot {
        *resizable = true;
    }
    assert!(slot.validate().is_err());
    let mut top = StoredSlot::dock(StoredDockRegion::Top);
    if let StoredSlot::Dock {
        size,
        min_size,
        max_size,
        resizable,
        ..
    } = &mut top
    {
        *size = StoredDockSize::Fraction(0.5);
        *min_size = 12.0;
        *max_size = Some(200.0);
        *resizable = true;
    }
    doc.set_layout(children[1], top, &registry, budget).unwrap();
    let ir = doc.to_ir(&registry, budget).unwrap();
    let top_ir = ir
        .document
        .root
        .children
        .iter()
        .find(|e| e.tag == "Top")
        .unwrap();
    assert_eq!(top_ir.attributes["size"], "0.5fr");
    assert_eq!(top_ir.attributes["min-size"], "12");
    assert_eq!(top_ir.attributes["max-size"], "200");
    ir.document
        .build(&StyleSheet::default(), &registry)
        .unwrap();
    for slot in [
        StoredSlot::grid(0, 1),
        StoredSlot::Wrap {
            item: Default::default(),
        },
        top,
        StoredSlot::Content {},
    ] {
        let mut json = serde_json::to_value(slot).unwrap();
        json.as_object_mut()
            .unwrap()
            .insert("ignored".into(), true.into());
        assert!(serde_json::from_value::<StoredSlot>(json).is_err());
    }
    assert!(serde_json::from_value::<StoredSlot>(serde_json::json!({"kind":"future"})).is_err());
}

#[test]
fn clone_reorder_and_reset_preserve_internal_slots_and_allocate_unused_positions() {
    let registry = WidgetFactoryRegistry::new();
    let budget = LayoutBudget::default();
    for tag in ["GridPanel", "UniformGridPanel", "WrapBox", "DockPanel"] {
        let (mut doc, first) = fixture(tag);
        let original = *doc.layout(first).unwrap();
        let copied = doc
            .clone_subtree(first, doc.root, 1, ReparentLayout::Reset, &registry, budget)
            .unwrap();
        doc.reorder(copied.root, 0, &registry, budget).unwrap();
        assert_eq!(doc.layout(first), Some(&original));
        let mut destination = UiLayoutNode::new("AnchorPanel");
        destination.name = "destination".into();
        let slot = doc.default_slot(doc.root, &registry).unwrap();
        let target = doc
            .add_node(doc.root, 2, destination, slot, &registry, budget)
            .unwrap();
        doc.reparent(first, target, 0, ReparentLayout::Reset, &registry, budget)
            .unwrap();
        assert!(matches!(doc.layout(first), Some(StoredSlot::Anchor { .. })));
        doc.reparent(first, doc.root, 0, ReparentLayout::Reset, &registry, budget)
            .unwrap();
        assert_eq!(doc.layout(first), Some(&original));
        let nested_slot: StoredSlot = AnchorSlot::default().into_stored();
        let nested = doc
            .add_node(
                target,
                0,
                UiLayoutNode::new("Label"),
                nested_slot,
                &registry,
                budget,
            )
            .unwrap();
        let cloned = doc
            .clone_subtree(
                target,
                doc.root,
                3,
                ReparentLayout::Reset,
                &registry,
                budget,
            )
            .unwrap();
        assert_ne!(cloned.identities[&nested], nested);
        assert_eq!(doc.layout(cloned.identities[&nested]), Some(&nested_slot));
        assert_eq!(doc.parent_of(cloned.identities[&nested]), Some(cloned.root));
        doc.encode(&registry, budget).unwrap();
    }
}
