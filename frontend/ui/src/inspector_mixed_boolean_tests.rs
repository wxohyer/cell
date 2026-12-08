use eui::BoundedSemanticsWidget;
use super::*;
use ui_editor::layout_document::{StoredDockRegion, StoredDockSize};

#[test]
fn dock_multi_selection_keeps_one_checkbox_for_mixed_true_and_false() {
    let (views, mut ui, mut rows, _, _, owner) = fixture("OverlayPanel");
    let mut document = LayoutDocument::new("Dock", UiLayoutNode::new("DockPanel"));
    let nodes = [UiLayoutNode::new("Button"), UiLayoutNode::new("Button")];
    let ids = [nodes[0].id, nodes[1].id];
    for (node, region) in nodes
        .into_iter()
        .zip([StoredDockRegion::Left, StoredDockRegion::Right])
    {
        let child = node.id;
        document.nodes.insert(child, node);
        document
            .nodes
            .get_mut(&document.root)
            .unwrap()
            .children
            .push(ChildLink {
                public_slot: None,
                child,
                slot: StoredSlot::Dock {
                    region,
                    size: StoredDockSize::Pixels(100.),
                    min_size: 0.,
                    max_size: None,
                    resizable: child == ids[0],
                    item: StoredItemLayout::default(),
                    horizontal: StoredAlign::Start,
                    vertical: StoredAlign::Start,
                },
            });
    }
    let mut retained = None;
    for (revision, mixed, checked) in [(12, true, false), (13, false, true), (14, false, false)] {
        if !mixed {
            for link in &mut document.nodes.get_mut(&document.root).unwrap().children {
                let StoredSlot::Dock { resizable, .. } = &mut link.slot else {
                    unreachable!()
                };
                *resizable = checked;
            }
        }
        views.set_document(Some(Arc::new(document.clone())), revision);
        views.set_selections(Some(ids[0]), ids.to_vec());
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let id = control(&mut rows, "slot.dock.resizable", "ui-row-boolean");
        assert_eq!(*retained.get_or_insert(id), id);
        use eui::widgets::CheckedState;
        let state = ui.runtime().scene().with_widget(id, |widget| {
            let checkbox = widget.as_any().downcast_ref::<eui::Checkbox>().unwrap();
            (
                checkbox.is_indeterminate(),
                checkbox.is_checked(),
                checkbox.semantics().checked,
            )
        });
        let expected = if mixed {
            CheckedState::Mixed
        } else if checked {
            CheckedState::True
        } else {
            CheckedState::False
        };
        assert_eq!(state, Some((mixed, checked, Some(expected))));
        assert!(
            views.drain_actions().is_empty(),
            "projection is not an edit"
        );
        if mixed {
            rows.begin_action_batch(&views);
            ui.runtime_mut().update(Vec2::new(400., 1800.));
            ui.runtime_mut()
                .perform_semantics_action(eui::SemanticsActionRequest {
                    target: id,
                    action: eui::SemanticsAction::Activate,
                });
            let frame = ui.runtime_mut().update(Vec2::new(400., 1800.));
            for action in &frame.actions {
                rows.handle_action(action, &views, &mut ui);
            }
            let actions = views.drain_actions();
            assert!(
                matches!(actions.as_slice(), [crate::UiAuthorAction::SetSlots { edits, revision: 12, .. }]
                if edits.len() == 2 && edits.iter().all(|(_, slot)| matches!(slot, StoredSlot::Dock { resizable: true, .. }))),
                "{actions:?}"
            );
        }
    }
}
