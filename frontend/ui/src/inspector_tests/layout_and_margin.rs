use super::*;

#[test]
fn unchanged_margin_submission_does_not_start_another_command() {
    let (views, mut ui, mut rows, _, _, _) = fixture("OverlayPanel");
    let input = control(&mut rows, "slot.item.margin", "ui-row-text");
    rows.handle_action(
        &UiAction::new(input, UiActionKind::Submitted).with_value(UiActionValue::Text("0".into())),
        &views,
        &mut ui,
    );
    assert!(views.drain_actions().is_empty());
    assert!(rows.submitted_count() == 0);
}

#[test]
fn pending_margin_text_waits_for_author_receipt_despite_an_existing_warning() {
    let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
    views.set_error(Some("Existing preview warning".into()));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let input = control(&mut rows, "slot.item.margin", "ui-row-text");
    ui.runtime_mut().scene_mut().request_focus(input);
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(360., 600.), Default::default());
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(input, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_text("4")
        });
    rows.handle_action(
        &UiAction::new(input, UiActionKind::Submitted).with_value(UiActionValue::Text("4".into())),
        &views,
        &mut ui,
    );
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(
        ui.runtime().scene().with_widget(input, |widget| widget
            .as_any()
            .downcast_ref::<eui::TextInput>()
            .unwrap()
            .text()
            .to_owned()),
        Some("4".into())
    );
    views.set_busy(true);
    views.set_error(Some("编辑 UI…".into()));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(
        ui.runtime().scene().with_widget(input, |widget| widget
            .as_any()
            .downcast_ref::<eui::TextInput>()
            .unwrap()
            .text()
            .to_owned()),
        Some("4".into())
    );
    assert!(
        rows.submitted_count() != 0,
        "progress is not a completion receipt"
    );
    views.set_busy(false);
    views.set_error(None);
    let actions = views.drain_actions();
    let [crate::author_view::UiAuthorAction::SetSlots { edits, .. }] = actions.as_slice() else {
        panic!("expected aggregate intent")
    };
    let mut next = (*document).clone();
    next.nodes.get_mut(&next.root).unwrap().children[0].slot = edits[0].1;
    views.set_document(Some(Arc::new(next)), 8);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(
        ui.runtime().scene().with_widget(input, |widget| widget
            .as_any()
            .downcast_ref::<eui::TextInput>()
            .unwrap()
            .text()
            .to_owned()),
        Some("4".into())
    );
    assert!(rows.submitted_count() == 0);
}

#[test]
fn margin_fields_align_with_the_slot_width_row() {
    let (_, mut ui, mut rows, _, _, _) = fixture("OverlayPanel");
    let summary = control(&mut rows, "slot.item.margin", "ui-row-text");
    let width_label = control(&mut rows, "slot.item.width", "ui-row-label");
    let width_input = control(&mut rows, "slot.item.width", "ui-row-text");
    let bounds = |ui: &DeclarativeUi, id| {
        ui.runtime()
            .scene()
            .with_widget(id, |widget| widget.bounds())
            .unwrap()
    };
    let x_edges = |ui: &DeclarativeUi, id| {
        let rect = bounds(ui, id);
        (rect.min.x, rect.max.x)
    };

    let arrow_origin = ui
        .runtime()
        .scene()
        .with_widget(rows.chrome.padding_group, |widget| {
            let group = widget.as_any().downcast_ref::<eui::Collapse>().unwrap();
            assert!(!group.item("padding").unwrap().is_expanded());
            group.bounds().min.x + group.style().header_padding.x
        })
        .unwrap();
    assert_eq!(arrow_origin, bounds(&ui, width_label).min.x);
    assert_eq!(x_edges(&ui, summary), x_edges(&ui, width_input));

    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(rows.chrome.padding_group, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Collapse>()
                .unwrap()
                .set_expanded("padding", true);
        });
    ui.runtime_mut().scene_mut().update(
        Vec2::new(360., 600.),
        eui::UiInput {
            delta_seconds: 1.,
            ..Default::default()
        },
    );
    let value_edges = x_edges(&ui, width_input);
    assert_eq!(x_edges(&ui, summary), value_edges);
    for side in ["left", "top", "right", "bottom"] {
        let key = format!("slot.item.margin.{side}");
        let label = control(&mut rows, &key, "ui-row-label");
        let input = control(&mut rows, &key, "ui-row-text");
        assert!(bounds(&ui, label).min.x > bounds(&ui, width_label).min.x);
        assert!(bounds(&ui, input).min.y >= bounds(&ui, summary).max.y);
        assert_eq!(x_edges(&ui, input), value_edges);
    }
}

#[test]
fn margin_header_edits_while_folded_without_toggling_and_uses_one_slot_intent() {
    let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
    let input = control(&mut rows, "slot.item.margin", "ui-row-text");
    let bounds = ui
        .runtime()
        .scene()
        .with_widget(input, |widget| widget.bounds())
        .unwrap();
    let position = (bounds.min + bounds.max) * 0.5;
    for pressed in [true, false] {
        ui.runtime_mut().scene_mut().update(
            math::Vec2::new(360., 600.),
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position,
                    pressed,
                    released: !pressed,
                }),
                pointer_pressed: pressed,
                ..Default::default()
            },
        );
    }
    assert_eq!(ui.runtime().scene().focused_widget(), Some(input));
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(rows.chrome.padding_group, |widget| widget
                .as_any()
                .downcast_ref::<eui::Collapse>()
                .unwrap()
                .item("padding")
                .unwrap()
                .is_expanded()),
        Some(false)
    );
    rows.handle_action(
        &UiAction::new(input, UiActionKind::ValueChanged)
            .with_value(UiActionValue::Text("1,2,3,4".into())),
        &views,
        &mut ui,
    );
    assert!(views.drain_actions().is_empty());
    rows.handle_action(
        &UiAction::new(input, UiActionKind::Submitted)
            .with_value(UiActionValue::Text("1,2,3,4".into())),
        &views,
        &mut ui,
    );
    let actions = views.drain_actions();
    let [
        crate::author_view::UiAuthorAction::SetSlots {
            edits, revision: 7, ..
        },
    ] = actions.as_slice()
    else {
        panic!("expected one aggregate Slot intent")
    };
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].1.item().unwrap().margin, [1., 2., 3., 4.]);
    assert_eq!(
        document.layout(node).unwrap().item().unwrap().margin,
        [0.; 4]
    );
    let mut next = (*document).clone();
    next.nodes.get_mut(&next.root).unwrap().children[0].slot = edits[0].1;
    views.set_document(Some(Arc::new(next)), 8);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(control(&mut rows, "slot.item.margin", "ui-row-text"), input);
    assert_eq!(
        ui.runtime().scene().with_widget(input, |widget| widget
            .as_any()
            .downcast_ref::<eui::TextInput>()
            .unwrap()
            .text()
            .to_owned()),
        Some("1, 2, 3, 4".into())
    );
}

#[test]
fn numeric_margin_side_confirms_one_edit() {
    let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
    let input = control(&mut rows, "slot.item.margin.left", "ui-row-text");
    assert_eq!(
        ui.runtime().scene().with_widget(input, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::InputNumber>()
                .unwrap()
                .drag_to_adjust()
        }),
        Some(true),
    );
    let value = 12.;
    rows.handle_action(
        &UiAction::new(input, UiActionKind::EditStarted),
        &views,
        &mut ui,
    );
    rows.handle_action(
        &UiAction::new(input, UiActionKind::ValueChanged)
            .with_value(UiActionValue::Number(f64::from(value))),
        &views,
        &mut ui,
    );
    assert!(
        views.drain_actions().is_empty(),
        "drag updates must stay local"
    );
    rows.handle_action(
        &UiAction::new(input, UiActionKind::EditConfirmed)
            .with_value(UiActionValue::Number(f64::from(value))),
        &views,
        &mut ui,
    );
    let actions = views.drain_actions();
    let [
        crate::author_view::UiAuthorAction::SetSlots {
            edits, revision: 7, ..
        },
    ] = actions.as_slice()
    else {
        panic!("expected one aggregate Slot intent")
    };
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].1.item().unwrap().margin, [value, 0., 0., 0.]);
    assert_eq!(
        document.layout(node).unwrap().item().unwrap().margin,
        [0.; 4]
    );
    let mut next = (*document).clone();
    next.nodes.get_mut(&next.root).unwrap().children[0].slot = edits[0].1;
    views.set_document(Some(Arc::new(next)), 8);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(
        control(&mut rows, "slot.item.margin.left", "ui-row-text"),
        input
    );
    assert_eq!(text(&ui, input).0, value.to_string());
}

#[test]
fn folding_slot_and_padding_retains_inputs_and_does_not_edit_the_document() {
    use eui::WidgetVisibility;
    let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
    let input = control(&mut rows, "slot.item.margin.left", "ui-row-text");
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(rows.chrome.padding_group, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Collapse>()
                .unwrap()
                .set_expanded("padding", true);
        });
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(rows.chrome.slot_group, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Collapse>()
                .unwrap()
                .set_expanded("slot", false);
        });
    views.set_document(Some(document.clone()), 8);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(
        control(&mut rows, "slot.item.margin.left", "ui-row-text"),
        input
    );
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(rows.chrome.slot_group, |widget| widget
                .as_any()
                .downcast_ref::<eui::Collapse>()
                .unwrap()
                .item("slot")
                .unwrap()
                .is_expanded()),
        Some(false)
    );
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(rows.chrome.padding_group, |widget| widget
                .as_any()
                .downcast_ref::<eui::Collapse>()
                .unwrap()
                .item("padding")
                .unwrap()
                .is_expanded()),
        Some(true)
    );
    assert!(views.drain_actions().is_empty());
    views.set_selection(Some(document.root));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(rows.chrome.slot_visible, |widget| widget.visibility()),
        Some(WidgetVisibility::Collapsed)
    );
}

#[test]
fn mounted_anchor_preset_uses_geometry_lease_and_keeps_author_immutable() {
    let (views, mut ui, mut rows, document, node, _) = fixture("AnchorPanel");
    let mut canvas = eui::UiScene::from_boxed(views.canvas_widget());
    canvas.update(Vec2::new(600., 450.), Default::default());
    assert!(views.geometry_generation().is_some());
    rows.begin_action_batch(&views);
    let picker = control(&mut rows, "anchor.preset", "ui-row-anchor");
    assert_eq!(
        ui.runtime().scene().with_widget(picker, |widget| widget
            .as_any()
            .downcast_ref::<AnchorPresetPickerWidget>()
            .unwrap()
            .value()
            .to_owned()),
        Some("左上".into())
    );
    let before = *document.layout(node).unwrap();
    assert!(
        rows.handle_action(
            &UiAction::new(picker, UiActionKind::SelectionChanged)
                .with_value(UiActionValue::Text("居中".into())),
            &views,
            &mut ui,
        )
    );
    let actions = views.drain_actions();
    assert!(
        matches!(actions.as_slice(), [crate::author_view::UiAuthorAction::SetSlots {
            edits, revision: 7, generation: Some(_)
        }] if edits.len() == 1 && edits[0].0 == node)
    );
    assert_eq!(*document.layout(node).unwrap(), before);
}

#[test]
fn focused_row_keeps_cursor_and_ime_preedit_during_value_reprojection() {
    let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
    let input = control(&mut rows, "widget.name", "ui-row-text");
    let size = Vec2::new(360., 600.);
    ui.runtime_mut().scene_mut().request_focus(input);
    ui.runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(input, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_cursor(2);
        });
    ui.runtime_mut().scene_mut().update_with_event(
        size,
        Default::default(),
        eui::UiEventKind::Ime(eui::UiImeEvent {
            preedit: "候选".into(),
            cursor: Some((0, 6)),
        }),
    );
    let mut changed = (*document).clone();
    changed.nodes.get_mut(&node).unwrap().name = "New authority value".into();
    views.set_document(Some(Arc::new(changed)), 8);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(control(&mut rows, "widget.name", "ui-row-text"), input);
    ui.runtime()
        .scene()
        .with_widget(input, |widget| {
            let field = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
            assert_eq!(field.cursor(), 2);
            assert_eq!(field.preedit(), "候选");
        })
        .unwrap();
}
