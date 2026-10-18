use super::*;
use eui::layout::{
    AnchorAxis, AnchorSlot, ItemLayout, LayoutLength, LayoutSize, LinearSlot, OverlaySlot,
};
use ui_editor::layout_document::{
    ChildLink, StoredAnchorAxis, StoredItemLayout, StoredLength, UiLayoutNode,
};
#[allow(unused_imports)]
use ui_editor::layout_document::{EuiLayoutConvert, IntoStoredSlot};

fn fixed_slot(tag: &str, width: f32) -> StoredSlot {
    let item = ItemLayout {
        size: LayoutSize {
            width: LayoutLength::Pixels(width),
            height: LayoutLength::Pixels(40.0),
        },
        ..Default::default()
    };
    match tag {
        "AnchorPanel" => AnchorSlot {
            item,
            ..Default::default()
        }
        .into_stored(),
        "OverlayPanel" => OverlaySlot {
            item,
            ..Default::default()
        }
        .into_stored(),
        "HBox" | "VBox" => LinearSlot {
            item,
            ..Default::default()
        }
        .into_stored(),
        "GridPanel" | "UniformGridPanel" => {
            let StoredSlot::Grid {
                row,
                column,
                horizontal,
                vertical,
                ..
            } = StoredSlot::grid(0, 0)
            else {
                unreachable!()
            };
            StoredSlot::Grid {
                row,
                column,
                item: item.into_layout_value(),
                horizontal,
                vertical,
            }
        }
        "WrapBox" => StoredSlot::Wrap {
            item: item.into_layout_value(),
        },
        "DockPanel" => {
            let StoredSlot::Dock {
                region,
                min_size,
                max_size,
                resizable,
                horizontal,
                vertical,
                ..
            } = StoredSlot::dock(StoredDockRegion::Left)
            else {
                unreachable!()
            };
            StoredSlot::Dock {
                region,
                size: ui_editor::layout_document::StoredDockSize::Pixels(300.0),
                min_size,
                max_size,
                resizable,
                item: item.into_layout_value(),
                horizontal,
                vertical,
            }
        }
        _ => unreachable!(),
    }
}

fn fixture(tag: &str, hidden: bool) -> (LayoutDocument, UiNodeId) {
    let mut root = UiLayoutNode::new(tag);
    if matches!(tag, "GridPanel" | "UniformGridPanel") {
        root.attributes.insert("cell-size".into(), "240 100".into());
    }
    let mut document = LayoutDocument::new("Retained Slots", root);
    let mut button = UiLayoutNode::new("Button");
    button.visible = !hidden;
    let child = button.id;
    document
        .nodes
        .get_mut(&document.root)
        .unwrap()
        .children
        .push(ChildLink {
            public_slot: None,
            child,
            slot: fixed_slot(tag, 120.0),
        });
    document.nodes.insert(child, button);
    (document, child)
}

fn tree_identity(widget: &dyn eui::Widget, result: &mut Vec<(WidgetId, usize)>) {
    result.push((
        widget.id(),
        widget as *const dyn eui::Widget as *const () as usize,
    ));
    widget.visit_all_children(&mut |child| tree_identity(child, result));
}
fn identities(preview: &LayoutPreview) -> Vec<(WidgetId, usize)> {
    let mut result = Vec::new();
    tree_identity(preview.scene().root(), &mut result);
    result
}

#[test]
fn retained_slots_update_all_container_kinds_and_hidden_direct_children() {
    let registry = WidgetFactoryRegistry::new();
    for tag in [
        "AnchorPanel",
        "OverlayPanel",
        "HBox",
        "VBox",
        "GridPanel",
        "UniformGridPanel",
        "WrapBox",
        "DockPanel",
    ] {
        for hidden in [false, true] {
            let (doc, node) = fixture(tag, hidden);
            let mut preview =
                LayoutPreview::build(&doc, 7, &registry, LayoutBudget::default()).unwrap();
            let viewport = Vec2::new(800.0, 600.0);
            preview.arrange(viewport).unwrap();
            let old = preview.geometry().unwrap().generation;
            let before = identities(&preview);
            let font = preview.scene.font_atlas();
            let images = preview.scene.image_atlas();
            preview
                .apply_layout_slots(&[(node, fixed_slot(tag, 180.0))], viewport)
                .unwrap();
            assert!(
                preview.node_geometry(old, node).is_err(),
                "{tag}, hidden={hidden}"
            );
            let geometry = preview.geometry().unwrap();
            assert_eq!(
                geometry.nodes[&node].actual_bounds.width(),
                180.0,
                "{tag}, hidden={hidden}"
            );
            assert_eq!(geometry.nodes[&node].visible, !hidden);
            assert_eq!(geometry.document_revision, 7);
            assert_eq!(before, identities(&preview));
            assert!(std::rc::Rc::ptr_eq(&font, &preview.scene.font_atlas()));
            assert!(std::rc::Rc::ptr_eq(&images, &preview.scene.image_atlas()));
            assert_eq!(preview.arrange(viewport).unwrap().timings.layout_passes, 0);
        }
    }
}

#[test]
fn invalid_batch_preserves_slots_and_bounds_and_expires_old_geometry() {
    let registry = WidgetFactoryRegistry::new();
    let (mut doc, first) = fixture("AnchorPanel", false);
    let second = UiLayoutNode::new("Button");
    let second_id = second.id;
    doc.nodes
        .get_mut(&doc.root)
        .unwrap()
        .children
        .push(ChildLink {
            public_slot: None,
            child: second_id,
            slot: fixed_slot("AnchorPanel", 120.0),
        });
    doc.nodes.insert(second_id, second);
    let mut preview = LayoutPreview::build(&doc, 7, &registry, LayoutBudget::default()).unwrap();
    let viewport = Vec2::new(800.0, 600.0);
    preview.arrange(viewport).unwrap();
    let before = identities(&preview);
    let original_slots = preview.slots.clone();
    let original_bounds: BTreeMap<_, _> = preview
        .geometry()
        .unwrap()
        .nodes
        .iter()
        .map(|(id, g)| (*id, g.actual_bounds))
        .collect();
    for bad in [
        StoredSlot::Anchor {
            item: StoredItemLayout {
                width: StoredLength::Pixels(f32::NAN),
                ..Default::default()
            },
            x: StoredAnchorAxis::Point {
                at: 0.0,
                offset: 0.0,
            },
            y: StoredAnchorAxis::Point {
                at: 0.0,
                offset: 0.0,
            },
            pivot: [0.0, 0.0],
        },
        // Individually valid values overflow only when the real EUI solver combines them.
        AnchorSlot {
            x: AnchorAxis::Point {
                at: 0.0,
                offset: f32::MAX,
            },
            item: ItemLayout {
                size: LayoutSize {
                    width: LayoutLength::Pixels(f32::MAX),
                    height: LayoutLength::Pixels(40.0),
                },
                ..Default::default()
            },
            ..Default::default()
        }
        .into_stored(),
    ] {
        let lease = preview.geometry().unwrap().generation;
        assert!(
            preview
                .apply_layout_slots(
                    &[(first, fixed_slot("AnchorPanel", 180.0)), (second_id, bad)],
                    Vec2::new(900.0, 700.0)
                )
                .is_err()
        );
        assert!(preview.node_geometry(lease, first).is_err());
        assert_eq!(preview.slots, original_slots);
        let restored = preview.geometry().unwrap();
        assert_eq!(restored.viewport, viewport);
        for (node, bounds) in &original_bounds {
            assert_eq!(restored.nodes[node].actual_bounds, *bounds);
        }
        assert_eq!(before, identities(&preview));
    }
    // A successful edit after rejection proves rollback did not poison layout invalidation.
    preview
        .apply_layout_slots(&[(first, fixed_slot("AnchorPanel", 160.0))], viewport)
        .unwrap();
    assert_eq!(
        preview.geometry().unwrap().nodes[&first]
            .actual_bounds
            .width(),
        160.0
    );
}

#[test]
fn grid_cell_and_dock_region_changes_require_rebuild() {
    let registry = WidgetFactoryRegistry::new();
    for tag in ["GridPanel", "UniformGridPanel", "DockPanel"] {
        let (doc, node) = fixture(tag, false);
        let mut preview =
            LayoutPreview::build(&doc, 1, &registry, LayoutBudget::default()).unwrap();
        let viewport = Vec2::new(800.0, 600.0);
        preview.arrange(viewport).unwrap();
        let lease = preview.geometry().unwrap().generation;
        let old = preview.slots[&node];
        let mut changed = old;
        match &mut changed {
            StoredSlot::Grid { column, .. } => *column += 1,
            StoredSlot::Dock { region, .. } => *region = StoredDockRegion::Right,
            _ => unreachable!(),
        }
        let error = preview
            .apply_layout_slots(&[(node, changed)], viewport)
            .unwrap_err();
        assert!(error.to_string().contains("rebuild required"));
        assert_eq!(preview.slots[&node], old);
        assert!(preview.node_geometry(lease, node).is_err());
    }
}

/// cargo test --locked -p cell_editor --release --lib retained_author_drag_release -- --ignored --nocapture --test-threads=1
#[test]
#[ignore = "explicit Release performance acceptance; no GPU/FPS claim"]
fn retained_author_drag_release() {
    use std::{hint::black_box, time::Instant};
    // Keep this guard at runtime so the ignored fixture still compiles in debug builds.
    assert!(
        !black_box(cfg!(debug_assertions)),
        "run this fixture with --release"
    );
    let registry = WidgetFactoryRegistry::new();
    let viewport = Vec2::new(2000.0, 600.0);
    for count in [100, 1_000] {
        let mut doc = LayoutDocument::new("Author drag baseline", UiLayoutNode::new("AnchorPanel"));
        let mut ids = Vec::new();
        for index in 0..count {
            let mut node = UiLayoutNode::new("Button");
            node.text = "Go".into();
            let mut slot = fixed_slot("AnchorPanel", 48.0);
            if let StoredSlot::Anchor { x, y, item, .. } = &mut slot {
                *x = StoredAnchorAxis::Point {
                    at: 0.0,
                    offset: (index % 40) as f32 * 50.0,
                };
                *y = StoredAnchorAxis::Point {
                    at: 0.0,
                    offset: (index / 40) as f32 * 20.0,
                };
                item.height = StoredLength::Pixels(18.0);
            }
            ids.push(node.id);
            doc.nodes
                .get_mut(&doc.root)
                .unwrap()
                .children
                .push(ChildLink {
                    public_slot: None,
                    child: node.id,
                    slot,
                });
            doc.nodes.insert(node.id, node);
        }
        let mut preview =
            LayoutPreview::build(&doc, 1, &registry, LayoutBudget::default()).unwrap();
        preview.arrange(viewport).unwrap();
        let before = identities(&preview);
        let mut timings = Vec::new();
        for index in 0..150 {
            let mut slot = *doc.layout(ids[0]).unwrap();
            if let StoredSlot::Anchor { x, .. } = &mut slot {
                *x = StoredAnchorAxis::Point {
                    at: 0.0,
                    offset: 5.0 + (index % 20) as f32,
                };
            }
            let start = Instant::now();
            preview
                .apply_layout_slots(&[(ids[0], slot)], viewport)
                .unwrap();
            let elapsed = start.elapsed().as_nanos();
            if index >= 30 {
                timings.push(elapsed);
            }
            black_box(preview.geometry());
            assert_eq!(before, identities(&preview));
        }
        timings.sort_unstable();
        println!(
            "author_retained_slot_drag/{count},warmup=30,samples=120,p50_ns={},p95_ns={},stable_ids_and_addresses={}",
            timings[60],
            timings[114],
            before.len()
        );
    }
}

fn two_scroll_document() -> (LayoutDocument, UiNodeId, UiNodeId, UiNodeId) {
    fn node(tag: &str) -> UiLayoutNode {
        let mut node = UiLayoutNode::new(tag);
        if matches!(tag, "ScrollView" | "VBox") {
            node.attributes.insert("padding".into(), "0".into());
        }
        if tag == "VBox" {
            node.attributes.insert("spacing".into(), "0".into());
        }
        node
    }
    fn add(
        doc: &mut LayoutDocument,
        parent: UiNodeId,
        child: UiLayoutNode,
        slot: StoredSlot,
    ) -> UiNodeId {
        let id = child.id;
        doc.nodes
            .get_mut(&parent)
            .unwrap()
            .children
            .push(ChildLink {
                public_slot: None,
                child: id,
                slot,
            });
        doc.nodes.insert(id, child);
        id
    }
    fn linear(height: f32) -> StoredSlot {
        LinearSlot {
            item: ItemLayout {
                size: LayoutSize {
                    width: LayoutLength::Pixels(240.0),
                    height: LayoutLength::Pixels(height),
                },
                ..Default::default()
            },
            ..Default::default()
        }
        .into_stored()
    }
    let mut doc = LayoutDocument::new("Nested scrolling", node("ScrollView"));
    let outer = doc.root;
    let outer_content = add(&mut doc, outer, node("VBox"), StoredSlot::Content {});
    add(&mut doc, outer_content, node("SizeBox"), linear(40.0));
    let inner = add(&mut doc, outer_content, node("ScrollView"), linear(180.0));
    add(&mut doc, outer_content, node("SizeBox"), linear(600.0));
    let inner_content = add(&mut doc, inner, node("VBox"), StoredSlot::Content {});
    add(&mut doc, inner_content, node("SizeBox"), linear(70.0));
    let target = add(&mut doc, inner_content, node("Button"), linear(40.0));
    add(&mut doc, inner_content, node("SizeBox"), linear(600.0));
    (doc, outer, inner, target)
}

#[test]
fn paint_only_nested_scroll_refreshes_author_geometry_and_lease() {
    let (doc, outer, inner, target) = two_scroll_document();
    let mut preview = LayoutPreview::build(
        &doc,
        1,
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    let viewport = Vec2::new(400.0, 300.0);
    preview.arrange(viewport).unwrap();
    let lease = preview.geometry().unwrap().generation;
    let original = preview.geometry().unwrap().nodes[&target].actual_bounds;
    for (node, offset) in [(outer, 20.0), (inner, 40.0)] {
        let id = preview.widgets[&node];
        preview
            .scene
            .with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::widgets::ScrollView>()
                    .unwrap()
                    .set_scroll_offset(Vec2::new(0.0, offset));
            })
            .unwrap();
    }
    let frame = preview.arrange(viewport).unwrap();
    assert_eq!(
        frame.timings.layout_passes, 0,
        "ScrollView moves retained paint geometry without a layout pass"
    );
    let current = preview.geometry().unwrap();
    assert_ne!(
        current.generation, lease,
        "paint-only nested scrolling must expire the author geometry lease"
    );
    assert_eq!(
        current.nodes[&target].actual_bounds,
        Rect::from_min_max(
            original.min + Vec2::new(0.0, -60.0),
            original.max + Vec2::new(0.0, -60.0)
        )
    );
    let idle_lease = current.generation;
    preview.arrange(viewport).unwrap();
    assert_eq!(preview.geometry().unwrap().generation, idle_lease);
    let point = preview.geometry().unwrap().nodes[&target].actual_bounds.min + Vec2::splat(4.0);
    let hover = preview
        .update(
            viewport,
            UiInput {
                pointer: Some(eui::PointerState {
                    position: point,
                    pressed: false,
                    released: false,
                }),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(hover.timings.layout_passes, 0);
    assert_eq!(preview.geometry().unwrap().generation, idle_lease);

    let inner_widget = preview.widgets[&inner];
    preview
        .scene
        .with_widget_mut_preserving_structure(inner_widget, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::widgets::ScrollView>()
                .unwrap()
                .set_scroll_offset(Vec2::new(0.0, 80.0));
        })
        .unwrap();
    preview.arrange(viewport).unwrap();
    let clipped = &preview.geometry().unwrap().nodes[&target];
    assert!(clipped.actual_bounds.min.y < clipped.clip_rect.min.y);
    let outside = clipped.actual_bounds.min + Vec2::splat(4.0);
    let inside = Vec2::new(outside.x, clipped.clip_rect.min.y + 4.0);
    assert!(outside.y >= 0.0, "probe remains inside the outer viewport");
    assert!(!clipped.contains_visible_point(outside));
    assert!(clipped.contains_visible_point(inside));
}
