use super::*;

#[test]
fn mounted_inspector_theme_switch_keeps_draft_and_updates_controls_and_popup() {
    let (views, mut ui, mut rows, _, _, owner) = fixture_with_theme("OverlayPanel", Theme::light());
    let name = control(&mut rows, "widget.name", "ui-row-text");
    let label = control(&mut rows, "widget.name", "ui-row-label");
    let number = control(&mut rows, "slot.item.margin.left", "ui-row-text");
    let choice = control(&mut rows, "attribute.type", "ui-row-choice");
    let event = control(&mut rows, "behavior.event:ui.activate", "ui-row-toggle");
    let more = control(&mut rows, "behavior.event:ui.activate", "ui-row-more");
    ui.runtime_mut().scene_mut().request_focus(name);
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(360., 600.), Default::default());
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(name, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_text("未提交");
        });

    // 首轮直接检查浅色启动时动态挂载的行，后两轮检查原地换肤。
    for theme in [Theme::light(), Theme::dark(), Theme::light()] {
        if ui.theme().mode != theme.mode {
            ui.set_theme_with_mounted_outputs(theme, &mut rows.outputs_mut())
                .unwrap();
            rows.sync(&mut ui, &views, Some(owner)).unwrap();
        }
        let scene = ui.runtime().scene();
        let palette = theme.palette;
        assert_eq!(scene.focused_widget(), Some(name));
        assert_eq!(text(&ui, name).0, "未提交");
        scene
            .with_widget(name, |w| {
                let style = w.as_any().downcast_ref::<eui::TextInput>().unwrap().style();
                assert_eq!(style.background, palette.field);
                assert_eq!(style.text_color, palette.text);
                assert_eq!(style.border_focus, palette.accent);
            })
            .unwrap();
        scene
            .with_widget(label, |w| {
                let style = w.as_any().downcast_ref::<eui::Label>().unwrap().style();
                assert_eq!(style.text_color, palette.text);
            })
            .unwrap();
        scene
            .with_widget(number, |w| {
                let style = w
                    .as_any()
                    .downcast_ref::<eui::InputNumber>()
                    .unwrap()
                    .style();
                assert_eq!(style.background_color, palette.field);
                assert_eq!(style.border_color, palette.border);
                assert_eq!(style.text_color, palette.text);
            })
            .unwrap();
        scene
            .with_widget(choice, |w| {
                let select = w.as_any().downcast_ref::<eui::Select>().unwrap();
                assert_eq!(select.placeholder(), "secondary");
                assert_eq!(select.style().background, palette.field);
                assert_eq!(select.style().text_color, palette.text);
                assert_eq!(select.style().popup_background, palette.elevated);
                assert_eq!(select.style().focus_border, palette.accent);
            })
            .unwrap();
        scene
            .with_widget(event, |w| {
                let style = w.as_any().downcast_ref::<eui::Button>().unwrap().style();
                assert_eq!(style.normal.text_color, palette.text);
            })
            .unwrap();
        scene
            .with_widget(more, |w| {
                let style = w.as_any().downcast_ref::<eui::Dropdown>().unwrap().style();
                assert_eq!(style.text_color, palette.text);
            })
            .unwrap();
        assert!(views.drain_actions().is_empty());
    }
}

#[test]
fn unchanged_inspector_projection_keeps_layout_and_mesh_clean() {
    let (views, mut ui, mut rows, _, _, owner) = fixture("OverlayPanel");
    let size = Vec2::new(360., 600.);
    for _ in 0..2 {
        ui.runtime_mut()
            .scene_mut()
            .update(size, Default::default());
    }
    let choice = control(&mut rows, "slot.width_unit", "ui-row-choice");
    for _ in 0..3 {
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let frame = ui
            .runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(!frame.mesh_changed);
        assert!(frame.timings.base_mesh_reused);
        assert_eq!(
            control(&mut rows, "slot.width_unit", "ui-row-choice"),
            choice
        );
    }
}

#[test]
fn projection_cache_keeps_focus_draft_and_restores_unfocused_buffer() {
    let (views, mut ui, mut rows, _, _, owner) = fixture("OverlayPanel");
    let input = control(&mut rows, "widget.name", "ui-row-text");
    let original = text(&ui, input).0;
    let size = Vec2::new(360., 600.);
    ui.runtime_mut().scene_mut().request_focus(input);
    ui.runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(input, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_text("focused draft");
        });
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    ui.runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let frame = ui
        .runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    assert_eq!(text(&ui, input).0, "focused draft");
    assert_eq!(ui.runtime().scene().focused_widget(), Some(input));
    assert_eq!(frame.timings.layout_passes, 0);
    assert!(!frame.mesh_changed);
    let next = control(&mut rows, "widget.text", "ui-row-text");
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(input, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .retire_edit_session(true);
        });
    ui.runtime_mut().scene_mut().request_focus(next);
    ui.runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(text(&ui, input).0, original);
    assert!(views.drain_actions().is_empty());
}

#[test]
fn projection_cache_refreshes_mixed_choice_author_changes_and_undo() {
    let (views, mut ui, mut rows, original, first, owner) = fixture("OverlayPanel");
    let mut document = (*original).clone();
    let mut second = UiLayoutNode::new("Button");
    second.attributes.insert("type".into(), "primary".into());
    let second_id = second.id;
    document.nodes.insert(second_id, second);
    let mut link = document.nodes[&document.root].children[0].clone();
    link.child = second_id;
    document
        .nodes
        .get_mut(&document.root)
        .unwrap()
        .children
        .push(link);
    views.set_document(Some(Arc::new(document)), 8);
    views.set_selections(Some(first), vec![first, second_id]);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let mixed = control(&mut rows, "attribute.type", "ui-row-choice");
    assert!(
        ui.runtime()
            .scene()
            .with_widget(mixed, |w| {
                let select = w.as_any().downcast_ref::<eui::Select>().unwrap();
                select.value().is_none() && select.placeholder() == "多个值"
            })
            .unwrap()
    );
    views.set_selections(Some(first), vec![first]);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let single = control(&mut rows, "attribute.type", "ui-row-choice");
    let mut changed = (*original).clone();
    changed
        .nodes
        .get_mut(&first)
        .unwrap()
        .attributes
        .insert("type".into(), "primary".into());
    // 不能单独使用修订号标识投影缓存。
    views.set_document(Some(Arc::new(changed)), 8);
    views.set_selection(Some(first));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(single, |w| {
                w.as_any()
                    .downcast_ref::<eui::Select>()
                    .unwrap()
                    .value()
                    .map(str::to_owned)
            })
            .flatten()
            .as_deref(),
        Some("primary")
    );
    views.set_document(Some(original), 9);
    views.set_selection(Some(first));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(
        control(&mut rows, "attribute.type", "ui-row-choice"),
        single
    );
    assert_eq!(
        ui.runtime().scene().with_widget(single, |w| {
            let select = w.as_any().downcast_ref::<eui::Select>().unwrap();
            (
                select.value().map(str::to_owned),
                select.placeholder().to_owned(),
            )
        }),
        Some((Some("secondary".into()), "secondary".into()))
    );
}

#[test]
fn inspector_heading_shows_the_selected_widget_type() {
    let (views, mut ui, mut rows, original, first, owner) = fixture("OverlayPanel");
    let title = rows.chrome.title;
    let heading = |ui: &DeclarativeUi| {
        ui.runtime()
            .scene()
            .with_widget(title, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::Label>()
                    .unwrap()
                    .text()
                    .to_owned()
            })
            .unwrap()
    };
    let icon_id = rows.chrome.type_icon;
    let icon = |ui: &DeclarativeUi| {
        ui.runtime()
            .scene()
            .with_widget(icon_id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::Icon>()
                    .unwrap()
                    .icon_ref()
                    .cloned()
            })
            .flatten()
    };
    assert_eq!(
        icon(&ui),
        Some(crate::author_view::author_widget_icon("Button"))
    );
    let scene = ui.runtime().scene();
    let icon_bounds = scene
        .with_widget(icon_id, |widget| widget.bounds())
        .unwrap();
    let title_bounds = scene.with_widget(title, |widget| widget.bounds()).unwrap();
    assert!(icon_bounds.width() > 0. && icon_bounds.max.x < title_bounds.min.x);
    assert_eq!(heading(&ui), "Button");

    let name = control(&mut rows, "widget.name", "ui-row-text");
    let mut document = (*original).clone();
    document.nodes.get_mut(&first).unwrap().name = "开始答题".into();
    let root = document.root;
    let slot = *document.layout(first).unwrap();
    let registry = ui_editor::layout_document::author_registry();
    let second = document
        .add_node(
            root,
            1,
            UiLayoutNode::new("Button"),
            slot,
            &registry,
            Default::default(),
        )
        .unwrap();
    let label = document
        .add_node(
            root,
            2,
            UiLayoutNode::new("Label"),
            slot,
            &registry,
            Default::default(),
        )
        .unwrap();
    views.set_document(Some(Arc::new(document)), 8);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(heading(&ui), "Button");
    assert_eq!(text(&ui, name).0, "开始答题");
    assert_eq!(rows.last_work.reads, ["widget.name"]);
    assert_eq!(rows.last_work.writes, ["widget.name"]);
    assert_eq!((rows.last_work.mounted, rows.last_work.removed), (0, 0));

    views.set_selections(Some(first), vec![first, second]);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(heading(&ui), "Button");

    views.set_selections(Some(first), vec![first, label]);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(heading(&ui), "多种控件");
    assert_eq!(icon(&ui), None);

    views.set_selection(Some(label));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(heading(&ui), "Label");
    assert_eq!(
        icon(&ui),
        Some(crate::author_view::author_widget_icon("Label"))
    );

    views.set_selection(Some(root));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(heading(&ui), "OverlayPanel");

    views.set_selection(None);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(heading(&ui), "请选择控件");
}

#[test]
fn cached_projection_restores_rename_handle_after_selection_round_trip() {
    let (views, mut ui, mut rows, _, node, owner) = fixture("OverlayPanel");
    let size = Vec2::new(360., 600.);
    ui.runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    let input = control(&mut rows, "widget.name", "ui-row-text");
    views.set_selection(None);
    views.set_selection(Some(node));
    assert!(!views.begin_rename(ui.runtime_mut().scene_mut()));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let frame = ui
        .runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    assert_eq!(frame.timings.layout_passes, 0);
    assert!(!frame.mesh_changed);
    assert!(views.begin_rename(ui.runtime_mut().scene_mut()));
    ui.runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    assert_eq!(ui.runtime().scene().focused_widget(), Some(input));
}

#[test]
fn unchanged_rejected_candidate_keeps_error_visible_without_dirtying_mesh() {
    let (views, mut ui, mut rows, _, _, owner) = fixture("OverlayPanel");
    let input = control(&mut rows, "slot.item.margin", "ui-row-text");
    rows.begin_action_batch(&views);
    confirm(&mut rows, &views, &mut ui, input, "invalid margin");
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let rejected = text(&ui, input);
    assert_eq!(rejected.0, "invalid margin");
    assert!(rejected.1.is_some());
    let size = Vec2::new(360., 600.);
    // 被拒绝的提交会请求焦点；测量重复的同值错误展示前，
    // 先完成真实焦点交接及其投影同步。
    for _ in 0..2 {
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        ui.runtime_mut()
            .scene_mut()
            .update(size, Default::default());
    }
    for _ in 0..3 {
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let frame = ui
            .runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(!frame.mesh_changed);
        assert_eq!(text(&ui, input), rejected);
    }
    assert!(views.drain_actions().is_empty());
    rows.begin_action_batch(&views);
    confirm(&mut rows, &views, &mut ui, input, "8");
    assert!(matches!(
        views.drain_actions().as_slice(),
        [crate::UiAuthorAction::SetSlots { .. }]
    ));
}

#[test]
fn alignment_real_pointer_routes_one_frozen_slot_intent_and_rejection_keeps_author_value() {
    let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
    let alignment = control(&mut rows, "slot.overlay.horizontal", "ui-row-alignment");
    let size = Vec2::new(360., 600.);
    ui.runtime_mut().update(size);
    let point = ui
        .runtime()
        .scene()
        .with_widget(alignment, |widget| {
            let bounds = widget.bounds();
            // End is the third of four compact options; stay away from borders.
            Vec2::new(
                bounds.min.x + bounds.width() * 0.625,
                (bounds.min.y + bounds.max.y) * 0.5,
            )
        })
        .unwrap();
    rows.begin_action_batch(&views);
    ui.runtime_mut().pointer_moved(point);
    ui.runtime_mut().pointer_pressed();
    ui.runtime_mut().pointer_released();
    let frame = ui.runtime_mut().update(size);
    let selections: Vec<_> = frame
        .actions
        .iter()
        .filter(|action| {
            action.source == alignment && action.kind == UiActionKind::SelectionChanged
        })
        .collect();
    assert_eq!(selections.len(), 1, "real retained control must emit once");
    assert_eq!(selections[0].value, UiActionValue::Text("End".into()));
    assert!(rows.handle_action(selections[0], &views, &mut ui));
    let actions = views.drain_actions();
    assert!(
        matches!(actions.as_slice(), [crate::UiAuthorAction::SetSlots {
            revision: 7, edits, generation: None,
        }] if matches!(edits.as_slice(), [(target, StoredSlot::Overlay {
            horizontal: StoredAlign::End, vertical: StoredAlign::Start, ..
        })] if *target == node))
    );
    assert!(matches!(
        original.layout(node),
        Some(StoredSlot::Overlay {
            horizontal: StoredAlign::Start,
            ..
        })
    ));
    rows.finish_dispatch(
        alignment,
        UiInspectorDispatchResult::Rejected("denied".into()),
    );
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let selected = ui
        .runtime()
        .scene()
        .with_widget(alignment, |widget| {
            widget
                .as_any()
                .downcast_ref::<AlignmentStripWidget>()
                .unwrap()
                .selected()
        })
        .unwrap();
    assert_eq!(selected, Some(AlignmentChoice::Start));
    assert!(
        views.drain_actions().is_empty(),
        "projection cannot retry rejected command"
    );
}

#[test]
fn coordinate_group_projects_only_the_changed_axis_from_real_canvas_drafts() {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_project::{ProjectEditCursor, ProjectRevision};
    use ui_editor::layout_document::{StoredAnchorAxis, StoredLength};

    const X: &str = "slot.anchor.x.point.offset";
    const Y: &str = "slot.anchor.y.point.offset";
    let (views, mut ui, mut inspector, original, node, owner) = fixture("AnchorPanel");
    let mut document = (*original).clone();
    let before_parent = {
        let parent = document.nodes.get_mut(&document.root).unwrap();
        parent.children[0].slot = StoredSlot::Anchor {
            item: StoredItemLayout {
                width: StoredLength::Pixels(100.),
                height: StoredLength::Pixels(40.),
                ..Default::default()
            },
            x: StoredAnchorAxis::Point {
                at: 0.,
                offset: 60.,
            },
            y: StoredAnchorAxis::Point {
                at: 0.,
                offset: 60.,
            },
            pivot: [0., 0.],
        };
        parent.clone()
    };
    let mut generator = SequenceIdGenerator::new(70565);
    let cursor = ProjectEditCursor {
        session: generator.generate(),
        seq: 8,
    };
    views.set_document(Some(Arc::new(document)), 8);
    views.bind_author_cursor(Some(cursor));
    views.set_selection(Some(node));

    let size = Vec2::new(410., 650.);
    let mut canvas = eui::UiScene::from_boxed(views.canvas_widget());
    canvas.update(size, Default::default());
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    ui.runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    assert!(!inspector.needs_field_sync(&views));
    let original_name = control(&mut inspector, "widget.name", "ui-row-text");
    assert!(
        !inspector
            .current
            .iter()
            .any(|key| is_coordinate(&key.field))
    );

    let pointer = |position: Vec2, down: bool, up: bool| eui::UiInput {
        pointer: Some(eui::PointerState {
            position,
            pressed: !up,
            released: up,
        }),
        pointer_pressed: down,
        ..Default::default()
    };
    let (bounds, pan, zoom) = views.preview_canvas_transform();
    let start = bounds.min + pan + Vec2::new(95., 80.) * zoom;
    canvas.update(size, pointer(start, true, false));
    views.drain_actions();
    let moved = start + Vec2::new(21., 0.) * zoom;
    canvas.update(size, pointer(moved, false, false));
    assert!(inspector.needs_field_sync(&views));
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(!inspector.needs_field_sync(&views));
    assert!(views.has_unconfirmed_canvas_draft(&canvas));
    assert_eq!(views.inspector_field(X).unwrap().value, "81");
    assert_eq!(views.inspector_field(Y).unwrap().value, "60");
    assert!(views.drain_actions().is_empty());
    assert!(inspector.last_work.reads.is_empty());
    assert!(inspector.last_work.writes.is_empty());
    assert_eq!(
        (
            inspector.last_work.mounted,
            inspector.last_work.removed,
            inspector.last_work.layouts
        ),
        (0, 0, 0)
    );
    assert_eq!(
        ui.runtime_mut()
            .scene_mut()
            .update(size, Default::default())
            .timings
            .layout_passes,
        0
    );
    views.cancel_canvas_drafts(&mut canvas);
    canvas.update(size, pointer(moved, false, true));
    assert!(views.drain_actions().is_empty());

    let coordinate_group = inspector.chrome.coordinate_group;
    let group_bounds = ui
        .runtime()
        .scene()
        .with_widget(coordinate_group, |w| w.bounds())
        .unwrap();
    let header = group_bounds.min + Vec2::new(28., 13.);
    inspector.begin_action_batch(&views);
    let panel = ui.runtime_mut().scene_mut();
    let down = panel.update(size, pointer(header, true, false));
    let up = panel.update(size, pointer(header, false, true));
    assert!(
        down.actions.iter().chain(&up.actions).any(
            |action| action.source == coordinate_group && action.kind == UiActionKind::Expanded
        )
    );
    for action in down.actions.into_iter().chain(up.actions) {
        inspector.handle_action(&action, &views, &mut ui);
    }
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(inspector.coordinates_expanded);
    assert!(
        inspector
            .last_work
            .reads
            .iter()
            .all(|key| is_coordinate(key))
    );
    assert_eq!(
        control(&mut inspector, "widget.name", "ui-row-text"),
        original_name
    );
    let x = control(&mut inspector, X, "ui-row-text");
    let y = control(&mut inspector, Y, "ui-row-text");
    assert_eq!(text(&ui, x).0, "60");
    assert_eq!(text(&ui, y).0, "60");
    ui.runtime_mut()
        .scene_mut()
        .update(size, Default::default());

    canvas.update(size, pointer(start, true, false));
    views.drain_actions();
    canvas.update(size, pointer(moved, false, false));
    assert!(inspector.needs_field_sync(&views));
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(!inspector.needs_field_sync(&views));
    assert!(views.drain_actions().is_empty());
    assert_eq!(inspector.last_work.reads, [X]);
    assert_eq!(inspector.last_work.writes, [X]);
    assert_eq!(
        (
            inspector.last_work.mounted,
            inspector.last_work.removed,
            inspector.last_work.layouts
        ),
        (0, 0, 0)
    );
    assert_eq!(text(&ui, x).0, "81");
    assert_eq!(text(&ui, y).0, "60");
    assert_eq!(
        ui.runtime_mut()
            .scene_mut()
            .update(size, Default::default())
            .timings
            .layout_passes,
        0
    );

    canvas.update(size, pointer(moved, false, true));
    let [crate::UiAuthorAction::SetSlot { slot, .. }]: [crate::UiAuthorAction; 1] =
        views.drain_actions().try_into().ok().unwrap()
    else {
        panic!("expected one author command after confirming the canvas draft");
    };
    let mut after_parent = before_parent.clone();
    after_parent.children[0].slot = slot;
    let accepted_cursor = ProjectEditCursor { seq: 9, ..cursor };
    let receipt = crate::UiPropertyReceipt {
        project: owner.0,
        asset: owner.1,
        project_revision: ProjectRevision::new(9),
        before_revision: 8,
        after_revision: 9,
        before_cursor: cursor,
        after_cursor: accepted_cursor,
        nodes: vec![crate::UiPropertyNodePatch {
            before: before_parent.clone(),
            after: after_parent.clone(),
        }],
    };
    assert!(views.apply_property_receipt(&receipt));
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(text(&ui, x).0, "81");
    assert_eq!(text(&ui, y).0, "60");
    assert!(inspector.last_work.writes.is_empty());

    let undo = crate::UiPropertyReceipt {
        before_revision: 9,
        after_revision: 10,
        before_cursor: accepted_cursor,
        after_cursor: ProjectEditCursor { seq: 10, ..cursor },
        nodes: vec![crate::UiPropertyNodePatch {
            before: after_parent,
            after: before_parent,
        }],
        ..receipt
    };
    assert!(views.apply_property_receipt(&undo));
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(inspector.last_work.reads, [X]);
    assert_eq!(inspector.last_work.writes, [X]);
    assert_eq!(inspector.last_work.layouts, 0);
    assert_eq!(text(&ui, x).0, "60");
    assert_eq!(text(&ui, y).0, "60");

    let coordinate_rows = inspector
        .current
        .iter()
        .filter(|key| is_coordinate(&key.field))
        .count();
    let panel = ui.runtime_mut().scene_mut();
    panel.update(size, Default::default());
    let down = panel.update(size, pointer(header, true, false));
    let up = panel.update(size, pointer(header, false, true));
    assert!(down.actions.iter().chain(&up.actions).any(|action| {
        action.source == coordinate_group && action.kind == UiActionKind::Collapsed
    }));
    for action in down.actions.into_iter().chain(up.actions) {
        inspector.handle_action(&action, &views, &mut ui);
    }
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(inspector.last_work.reads.is_empty());
    assert_eq!(inspector.last_work.removed, coordinate_rows);
    assert!(inspector.rows.owner_for_widget(x).is_none());
    assert_eq!(
        control(&mut inspector, "widget.name", "ui-row-text"),
        original_name
    );
}

#[test]
fn attribute_group_defaults_expanded_and_coordinates_fold_state_persists_across_selection() {
    let (views, mut ui, mut inspector, original, first, owner) = fixture("AnchorPanel");
    // 1. 控件配置与外观分组默认展开
    let attr_group = ui.output().id("ui-attribute-group").unwrap();
    let attr_expanded = ui
        .runtime()
        .scene()
        .with_widget(attr_group, |w| {
            w.as_any()
                .downcast_ref::<eui::Collapse>()
                .unwrap()
                .item("attributes")
                .unwrap()
                .is_expanded()
        })
        .unwrap();
    assert!(attr_expanded, "控件配置与外观分组应默认展开");

    // 2. 展开坐标分组后切换选中到另一个同级控件，展开状态应保持
    let mut document = (*original).clone();
    let second_node = UiLayoutNode::new("Button");
    let second = second_node.id;
    document.nodes.insert(second, second_node);
    let slot = *document.layout(first).unwrap();
    document
        .nodes
        .get_mut(&document.root)
        .unwrap()
        .children
        .push(ChildLink {
            public_slot: None,
            child: second,
            slot,
        });
    views.set_document(Some(Arc::new(document)), 8);
    views.set_selection(Some(first));
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();

    let coord_group = inspector.chrome.coordinate_group;
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(coord_group, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Collapse>()
                .unwrap()
                .set_expanded("coordinates", true);
        });
    inspector.handle_action(
        &UiAction::new(coord_group, UiActionKind::Expanded)
            .with_value(UiActionValue::Text("coordinates".into())),
        &views,
        &mut ui,
    );
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(inspector.coordinates_expanded);

    // 切换选中到第二个控件
    views.set_selection(Some(second));
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(inspector.coordinates_expanded);
    let coord_still_expanded = ui
        .runtime()
        .scene()
        .with_widget(coord_group, |w| {
            w.as_any()
                .downcast_ref::<eui::Collapse>()
                .unwrap()
                .item("coordinates")
                .unwrap()
                .is_expanded()
        })
        .unwrap();
    assert!(coord_still_expanded, "切换选中控件后坐标分组应保持原有展开状态");
}

#[test]
fn inspector_search_filters_fields_and_events_dynamically_with_zero_idle_churn() {
    use eui::WidgetVisibility;
    let (views, mut ui, mut inspector, _, node, owner) = fixture("OverlayPanel");
    let size = Vec2::new(360., 600.);

    // 1. 选中控件时搜索栏可见；取消选中时收起
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(inspector.chrome.search_visible, |w| w.visibility()),
        Some(WidgetVisibility::Visible)
    );
    let total_rows = inspector.current.len();
    assert!(total_rows > 5);

    // 2. 输入搜索词 "background"（按属性 key 过滤）
    let search_input = inspector.chrome.search_input;
    ui.runtime_mut().scene_mut().request_focus(search_input);
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(search_input, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_text("background");
        });
    assert!(inspector.handle_action(
        &UiAction::new(search_input, UiActionKind::ValueChanged)
            .with_value(UiActionValue::Text("background".into())),
        &views,
        &mut ui,
    ));
    assert!(!inspector.has_unconfirmed_draft(ui.runtime().scene()));
    assert!(views.drain_actions().is_empty());

    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(
        !inspector.current.is_empty() && inspector.current.len() < total_rows,
        "搜索应缩减挂载行数: current={}, total={}",
        inspector.current.len(),
        total_rows
    );
    assert!(
        inspector
            .current
            .iter()
            .any(|k| k.field == "attribute.background"),
        "匹配的属性应保留"
    );
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(inspector.chrome.attribute_visible, |w| w.visibility()),
        Some(WidgetVisibility::Visible)
    );
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(inspector.chrome.slot_visible, |w| w.visibility()),
        Some(WidgetVisibility::Collapsed)
    );
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(inspector.chrome.event_visible, |w| w.visibility()),
        Some(WidgetVisibility::Collapsed)
    );

    // 3. 搜索后空闲帧 0 布局失效
    ui.runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    for _ in 0..3 {
        inspector.sync(&mut ui, &views, Some(owner)).unwrap();
        let frame = ui
            .runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(!frame.mesh_changed);
    }

    // 4. 输入事件关键词 "click" 应只显示事件分组
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(search_input, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_text("click");
        });
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(
        inspector
            .current
            .iter()
            .any(|k| k.field == "behavior.event:ui.activate")
    );
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(inspector.chrome.event_visible, |w| w.visibility()),
        Some(WidgetVisibility::Visible)
    );
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(inspector.chrome.attribute_visible, |w| w.visibility()),
        Some(WidgetVisibility::Collapsed)
    );

    // 5. 清空搜索词后恢复所有属性行与分组
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(search_input, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_text("");
        });
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(inspector.current.len(), total_rows);
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(inspector.chrome.slot_visible, |w| w.visibility()),
        Some(WidgetVisibility::Visible)
    );
    assert!(views.drain_actions().is_empty());

    // 6. 取消选中时搜索栏自动隐藏
    views.set_selection(None);
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(inspector.chrome.search_visible, |w| w.visibility()),
        Some(WidgetVisibility::Collapsed)
    );
    // 重新选中后恢复可见
    views.set_selection(Some(node));
    inspector.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(inspector.chrome.search_visible, |w| w.visibility()),
        Some(WidgetVisibility::Visible)
    );
}
