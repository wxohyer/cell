use super::*;
use eui_components::AlignmentAxis;
use ui_editor::layout_document::{StoredLength, author_registry};

const FIELD: &str = "slot.linear.cross_align";

fn linear(cross_align: StoredAlign) -> StoredSlot {
    StoredSlot::Linear {
        item: StoredItemLayout {
            width: StoredLength::Pixels(40.),
            height: StoredLength::Pixels(32.),
            ..Default::default()
        },
        grow: 0.,
        cross_align,
    }
}

fn state(ui: &DeclarativeUi, id: WidgetId) -> (AlignmentAxis, Option<AlignmentChoice>) {
    ui.runtime()
        .scene()
        .with_widget(id, |w| {
            let strip = w.as_any().downcast_ref::<AlignmentStripWidget>().unwrap();
            (strip.axis(), strip.selected())
        })
        .unwrap()
}

#[test]
fn linear_cross_axis_tracks_parent_changes_on_the_same_row_and_matches_layout() {
    let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
    let mut doc = (*original).clone();
    let mut retained = None;
    for (rev, tag, axis) in [
        (10, "HBox", AlignmentAxis::Vertical),
        (11, "VBox", AlignmentAxis::Horizontal),
    ] {
        let parent = doc.nodes.get_mut(&doc.root).unwrap();
        parent.tag = tag.into();
        parent.children[0].slot = linear(StoredAlign::Start);
        views.set_document(Some(Arc::new(doc.clone())), rev);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let id = control(&mut rows, FIELD, "ui-row-alignment");
        assert_eq!(*retained.get_or_insert(id), id);
        assert_eq!(state(&ui, id), (axis, Some(AlignmentChoice::Start)));
        // Compare the projected physical direction with native layout, not the icon mapping helper.
        let origin = |doc: &LayoutDocument| {
            let mut preview =
                crate::LayoutPreview::build(doc, rev, &author_registry(), Default::default())
                    .unwrap();
            preview.arrange(Vec2::new(320., 240.)).unwrap();
            preview.geometry().unwrap().nodes[&node].actual_bounds.min
        };
        let start = origin(&doc);
        doc.nodes.get_mut(&doc.root).unwrap().children[0].slot = linear(StoredAlign::End);
        let movement = origin(&doc) - start;
        match axis {
            AlignmentAxis::Vertical => {
                assert!(movement.y > 0. && movement.x.abs() < 0.01, "{movement:?}")
            }
            AlignmentAxis::Horizontal => {
                assert!(movement.x > 0. && movement.y.abs() < 0.01, "{movement:?}")
            }
            AlignmentAxis::Cross => unreachable!(),
        }
        assert!(views.drain_actions().is_empty());
    }
}

#[test]
fn mixed_linear_axes_preserve_relative_value_and_emit_one_original_batch() {
    let (views, mut ui, mut rows, original, hbox, owner) = fixture("OverlayPanel");
    let mut doc = (*original).clone();
    let vbox = UiLayoutNode::new("VBox");
    let vbox_id = vbox.id;
    doc.nodes.insert(vbox_id, vbox);
    let root = doc.nodes.get_mut(&doc.root).unwrap();
    root.children.push(ChildLink {
        child: vbox_id,
        slot: root.children[0].slot,
        public_slot: None,
    });
    doc.nodes.get_mut(&hbox).unwrap().tag = "HBox".into();
    let targets = [hbox, vbox_id].map(|parent| {
        let child = UiLayoutNode::new("Button");
        let id = child.id;
        doc.nodes.insert(id, child);
        doc.nodes
            .get_mut(&parent)
            .unwrap()
            .children
            .push(ChildLink {
                child: id,
                public_slot: None,
                slot: linear(StoredAlign::Start),
            });
        id
    });
    views.set_document(Some(Arc::new(doc.clone())), 12);
    views.set_selections(Some(targets[0]), targets.to_vec());
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let id = control(&mut rows, FIELD, "ui-row-alignment");
    assert_eq!(
        state(&ui, id),
        (AlignmentAxis::Cross, Some(AlignmentChoice::Start))
    );
    doc.nodes.get_mut(&hbox).unwrap().children[0].slot = linear(StoredAlign::End);
    views.set_document(Some(Arc::new(doc)), 13);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(control(&mut rows, FIELD, "ui-row-alignment"), id);
    assert_eq!(state(&ui, id), (AlignmentAxis::Cross, None));
    let size = Vec2::new(400., 1200.);
    ui.runtime_mut().update(size);
    let group = ui.runtime().scene().semantics_tree().unwrap();
    let end = group.find(id).unwrap().children[2].id;
    rows.begin_action_batch(&views);
    ui.runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: end,
            action: eui::SemanticsAction::Activate,
        });
    for action in &ui.runtime_mut().update(size).actions {
        rows.handle_action(action, &views, &mut ui);
    }
    let actions = views.drain_actions();
    assert!(
        matches!(actions.as_slice(), [crate::UiAuthorAction::SetSlots { edits, revision:13, generation:None }]
        if edits.len()==2 && targets.iter().all(|id| edits.contains(&(*id, linear(StoredAlign::End))))),
        "{actions:?}"
    );
}
