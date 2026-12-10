use super::*;

fn inspector_color_event(
    rows: &mut UiWidgetInspector,
    views: &UiAuthorViews,
    ui: &mut DeclarativeUi,
    kind: UiActionKind,
    rgba: [u8; 4],
) -> WidgetId {
    let picker = control(rows, "attribute.background", "ui-row-color");
    rows.handle_action(
        &UiAction::new(picker, kind).with_value(UiActionValue::Color { rgba, source: None }),
        views,
        ui,
    );
    picker
}

fn inspector_color_change(
    rows: &mut UiWidgetInspector,
    views: &UiAuthorViews,
    ui: &mut DeclarativeUi,
    rgba: [u8; 4],
) -> WidgetId {
    rows.begin_action_batch(views);
    inspector_color_event(rows, views, ui, UiActionKind::EditStarted, rgba);
    let picker = inspector_color_event(rows, views, ui, UiActionKind::ValueChanged, rgba);
    inspector_color_event(rows, views, ui, UiActionKind::Completed, rgba);
    picker
}

#[test]
fn inspector_color_native_confirmation_submits_once_and_preserves_source_path() {
    let (views, mut ui, mut rows, document, node, _) = fixture("OverlayPanel");
    let rgba = [17, 24, 39, 128];
    let picker = inspector_color_change(&mut rows, &views, &mut ui, rgba);
    assert!(views.drain_actions().is_empty());
    assert!(!document.nodes[&node].attributes.contains_key("background"));
    assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
    for _ in 0..2 {
        inspector_color_event(
            &mut rows,
            &views,
            &mut ui,
            UiActionKind::EditConfirmed,
            rgba,
        );
    }
    let source = control(&mut rows, "attribute.background", "ui-row-text");
    rows.handle_action(
        &UiAction::new(source, UiActionKind::Submitted)
            .with_value(UiActionValue::Text("#11182780".into())),
        &views,
        &mut ui,
    );
    assert!(
        matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::SetProperties { edits, revision: 7 }] if edits.len() == 1 && edits[0].node == node && edits[0].value == cell_semantics::SemanticValue::Text("#11182780".into()))
    );
    rows.finish_dispatch(picker, UiInspectorDispatchResult::Completed);
    rows.sync_color_draft(&mut ui, &views);
    assert!(!rows.color_has_unconfirmed_draft());
}

#[test]
fn inspector_color_cancel_close_and_surface_transition_discard_only_local_candidate() {
    let (views, mut ui, mut rows, _, _, _) = fixture("OverlayPanel");
    for kind in [UiActionKind::EditCancelled, UiActionKind::Closed] {
        inspector_color_change(&mut rows, &views, &mut ui, [10, 20, 30, 128]);
        inspector_color_event(&mut rows, &views, &mut ui, kind, [10, 20, 30, 128]);
        assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
        assert!(views.drain_actions().is_empty());
    }
    inspector_color_change(&mut rows, &views, &mut ui, [10, 20, 30, 128]);
    assert!(rows.cancel_focused_draft_for_transition(&mut ui, &views));
    assert!(!rows.color_has_unconfirmed_draft());
    assert!(views.drain_actions().is_empty());
}

#[test]
fn inspector_color_source_entry_keeps_exact_hex_token_and_rejects_invalid_value() {
    let (views, mut ui, mut rows, _, _, _) = fixture("OverlayPanel");
    let toggle = control(&mut rows, "attribute.background", "ui-color-source-toggle");
    rows.handle_action(
        &UiAction::new(toggle, UiActionKind::Activated),
        &views,
        &mut ui,
    );
    let source = control(&mut rows, "attribute.background", "ui-row-text");
    for value in ["bad hex", "#11182780"] {
        rows.begin_action_batch(&views);
        rows.handle_action(
            &UiAction::new(source, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Text(value.into())),
            &views,
            &mut ui,
        );
        rows.handle_action(
            &UiAction::new(source, UiActionKind::Submitted)
                .with_value(UiActionValue::Text(value.into())),
            &views,
            &mut ui,
        );
        let actions = views.drain_actions();
        if value == "bad hex" {
            assert!(actions.is_empty());
        } else {
            assert!(
                matches!(actions.as_slice(), [crate::UiAuthorAction::SetProperties { edits, .. }] if edits[0].value == cell_semantics::SemanticValue::Text("#11182780".into()))
            );
        }
    }
}

#[test]
fn inspector_color_open_close_and_format_selection_preserve_css_source() {
    let (views, mut ui, mut rows, mut document, node, owner) = fixture("OverlayPanel");
    Arc::make_mut(&mut document).stylesheet = "Button { background: token(color.accent); }".into();
    views.set_document(Some(document.clone()), 7);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    rows.begin_action_batch(&views);
    for kind in [
        UiActionKind::Opened,
        UiActionKind::SelectionChanged,
        UiActionKind::Closed,
    ] {
        inspector_color_event(&mut rows, &views, &mut ui, kind, [22, 119, 255, 255]);
    }
    assert!(views.drain_actions().is_empty());
    assert_eq!(
        document.stylesheet,
        "Button { background: token(color.accent); }"
    );
    assert!(!document.nodes[&node].attributes.contains_key("background"));
    assert_eq!(views.inspector_snapshot().unwrap().revision, 7);
}

#[test]
fn inspector_color_noop_confirmation_preserves_literal_token_and_none() {
    for source in ["#00112233", "token(color.accent)", "none"] {
        let (views, mut ui, mut rows, mut document, node, owner) = fixture("OverlayPanel");
        Arc::make_mut(&mut document)
            .nodes
            .get_mut(&node)
            .unwrap()
            .attributes
            .insert("background".into(), source.into());
        views.set_document(Some(document.clone()), 7);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let rgba = editor_ui_shared::color_editor::css_color(source, &ui.theme())
            .unwrap()
            .to_rgba();
        rows.begin_action_batch(&views);
        for kind in [
            UiActionKind::Opened,
            UiActionKind::EditStarted,
            UiActionKind::SelectionChanged,
            UiActionKind::EditConfirmed,
            UiActionKind::Closed,
        ] {
            inspector_color_event(&mut rows, &views, &mut ui, kind, rgba);
        }
        assert!(views.drain_actions().is_empty());
        assert_eq!(document.nodes[&node].attributes["background"], source);
    }
}

#[test]
fn inspector_color_mixed_selection_clear_is_one_atomic_none_request() {
    let (views, mut ui, mut rows, mut document, node, owner) = fixture("OverlayPanel");
    let doc = Arc::make_mut(&mut document);
    doc.nodes
        .get_mut(&node)
        .unwrap()
        .attributes
        .insert("background".into(), "#112233".into());
    let mut other = UiLayoutNode::new("Button");
    other
        .attributes
        .insert("background".into(), "#445566".into());
    let other_id = other.id;
    doc.nodes.insert(other_id, other);
    let mut edge = doc.nodes[&doc.root].children[0].clone();
    edge.child = other_id;
    doc.nodes.get_mut(&doc.root).unwrap().children.push(edge);
    views.set_document(Some(document), 7);
    views.set_selections(Some(node), vec![node, other_id]);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(
        views
            .inspector_snapshot()
            .unwrap()
            .fields
            .iter()
            .find(|field| field.key == "attribute.background")
            .unwrap()
            .mixed
    );
    rows.begin_action_batch(&views);
    inspector_color_event(
        &mut rows,
        &views,
        &mut ui,
        UiActionKind::Cleared,
        [0, 0, 0, 0],
    );
    inspector_color_event(
        &mut rows,
        &views,
        &mut ui,
        UiActionKind::EditConfirmed,
        [0, 0, 0, 0],
    );
    assert!(
        matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::SetProperties { edits, revision: 7 }] if edits.len() == 2 && edits.iter().all(|edit| edit.value == cell_semantics::SemanticValue::Text("none".into())))
    );
}

#[test]
fn inspector_color_busy_candidate_requires_new_explicit_gesture() {
    let (views, mut ui, mut rows, _, _, owner) = fixture("OverlayPanel");
    let rgba = [17, 24, 39, 128];
    inspector_color_change(&mut rows, &views, &mut ui, rgba);
    views.set_busy(true);
    inspector_color_event(
        &mut rows,
        &views,
        &mut ui,
        UiActionKind::EditConfirmed,
        rgba,
    );
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(views.drain_actions().is_empty());
    assert!(rows.color_has_unconfirmed_draft());
    views.set_busy(false);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(views.drain_actions().is_empty());
    inspector_color_change(&mut rows, &views, &mut ui, rgba);
    inspector_color_event(
        &mut rows,
        &views,
        &mut ui,
        UiActionKind::EditConfirmed,
        rgba,
    );
    assert!(
        matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::SetProperties { edits, .. }] if edits[0].value == cell_semantics::SemanticValue::Text("#11182780".into()))
    );
}

#[test]
fn inspector_color_stable_rejection_reuses_layout_mesh_and_keeps_candidate() {
    let (views, mut ui, mut rows, _, _, owner) = fixture("OverlayPanel");
    let rgba = [17, 24, 39, 128];
    let picker = inspector_color_change(&mut rows, &views, &mut ui, rgba);
    inspector_color_event(
        &mut rows,
        &views,
        &mut ui,
        UiActionKind::EditConfirmed,
        rgba,
    );
    assert_eq!(views.drain_actions().len(), 1);
    rows.finish_dispatch(
        picker,
        UiInspectorDispatchResult::Rejected("测试拒绝".into()),
    );
    let size = Vec2::new(700., 650.);
    for _ in 0..3 {
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        ui.runtime_mut()
            .scene_mut()
            .update(size, Default::default());
    }
    let source = control(&mut rows, "attribute.background", "ui-row-text");
    let retained = text(&ui, source);
    assert_eq!(retained.0, "#11182780");
    assert!(retained.1.is_some());
    for _ in 0..3 {
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let frame = ui
            .runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(!frame.mesh_changed);
        assert!(frame.timings.base_mesh_reused);
        assert_eq!(text(&ui, source), retained);
        assert!(views.drain_actions().is_empty());
    }
}

#[test]
fn inspector_color_closed_pending_keeps_late_rejection_visible() {
    let (views, mut ui, mut rows, _, _, owner) = fixture("OverlayPanel");
    let rgba = [17, 24, 39, 128];
    let picker = inspector_color_change(&mut rows, &views, &mut ui, rgba);
    inspector_color_event(
        &mut rows,
        &views,
        &mut ui,
        UiActionKind::EditConfirmed,
        rgba,
    );
    assert_eq!(views.drain_actions().len(), 1);
    rows.finish_dispatch(picker, UiInspectorDispatchResult::Pending);
    inspector_color_event(&mut rows, &views, &mut ui, UiActionKind::Closed, rgba);
    assert!(rows.color_draft.is_none());
    rows.finish_dispatch(
        picker,
        UiInspectorDispatchResult::Rejected("晚到拒绝".into()),
    );
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let source = control(&mut rows, "attribute.background", "ui-row-text");
    let visibility = control(&mut rows, "attribute.background", "ui-color-source-editor");
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(visibility, |widget| widget.visibility()),
        Some(eui::WidgetVisibility::Visible)
    );
    assert_eq!(text(&ui, source).0, "#11182780");
    assert!(text(&ui, source).1.unwrap().contains("晚到拒绝"));
    assert!(views.drain_actions().is_empty());
}

#[test]
fn inspector_color_revision_mismatch_keeps_rejected_candidate_visible() {
    let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
    let rgba = [17, 24, 39, 128];
    let picker = inspector_color_change(&mut rows, &views, &mut ui, rgba);
    inspector_color_event(
        &mut rows,
        &views,
        &mut ui,
        UiActionKind::EditConfirmed,
        rgba,
    );
    assert_eq!(views.drain_actions().len(), 1);
    rows.finish_dispatch(picker, UiInspectorDispatchResult::Pending);
    views.set_document(Some(document.clone()), 8);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let source = control(&mut rows, "attribute.background", "ui-row-text");
    let visibility = control(&mut rows, "attribute.background", "ui-color-source-editor");
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(visibility, |widget| widget.visibility()),
        Some(eui::WidgetVisibility::Visible)
    );
    assert_eq!(text(&ui, source).0, "#11182780");
    assert!(text(&ui, source).1.unwrap().contains("字段未匹配"));
    assert!(!document.nodes[&node].attributes.contains_key("background"));
    assert!(views.drain_actions().is_empty());
}

#[test]
fn inspector_color_clear_is_none_and_new_revision_retires_unconfirmed_candidate() {
    let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
    let rgba = [17, 24, 39, 128];
    inspector_color_change(&mut rows, &views, &mut ui, rgba);
    inspector_color_event(&mut rows, &views, &mut ui, UiActionKind::Cleared, rgba);
    inspector_color_event(
        &mut rows,
        &views,
        &mut ui,
        UiActionKind::EditConfirmed,
        rgba,
    );
    assert!(
        matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::SetProperties { edits, .. }] if edits[0].value == cell_semantics::SemanticValue::Text("none".into()))
    );
    rows.cancel_color_draft(&mut ui);
    for r in rows.row_state.values_mut() { r.submitted = None; }
    inspector_color_change(&mut rows, &views, &mut ui, rgba);
    views.set_document(Some(document), 8);
    views.set_selection(Some(node));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(!rows.color_has_unconfirmed_draft());
    assert!(views.drain_actions().is_empty());
}

#[test]
fn inspector_color_source_row_keeps_rgb_readable_in_narrow_inspector() {
    let (views, mut ui, mut rows, _, _, owner) = fixture("OverlayPanel");
    for (name, keys) in [
        ("ui-slot-group", vec![]),
        ("ui-attribute-group", vec!["attributes"]),
    ] {
        let id = ui.output().id(name).unwrap();
        ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Collapse>()
                .unwrap()
                .set_active_keys(keys);
        });
    }
    let size = Vec2::new(300., 650.);
    ui.runtime_mut().scene_mut().update(
        size,
        eui::UiInput {
            delta_seconds: 1.,
            ..Default::default()
        },
    );
    let picker = control(&mut rows, "attribute.background", "ui-row-color");
    let source_toggle = control(&mut rows, "attribute.background", "ui-color-source-toggle");
    let reset = control(&mut rows, "attribute.background", "ui-row-reset");
    let picker_bounds = ui
        .runtime()
        .scene()
        .with_widget(picker, |w| w.bounds())
        .unwrap();
    let toggle_bounds = ui
        .runtime()
        .scene()
        .with_widget(source_toggle, |w| w.bounds())
        .unwrap();
    assert!(toggle_bounds.min.y >= picker_bounds.max.y);
    let reset_bounds = ui
        .runtime()
        .scene()
        .with_widget(reset, |w| w.bounds())
        .unwrap();
    assert!(reset_bounds.min.y >= picker_bounds.max.y);
    assert!(toggle_bounds.max.x <= reset_bounds.min.x);
    ui.runtime()
            .scene()
            .with_widget(picker, |widget| {
                let picker = widget.as_any().downcast_ref::<eui::ColorPicker>().unwrap();
                let style = picker.style();
                let text_width = picker_bounds.width()
                    - style.trigger_padding.x * 2.
                    - style.swatch_size
                    - style.trigger_gap;
                let required =
                    eui::widgets::widget::estimate_text_size("rgb(22, 119, 255)", style.font_size)
                        .x;
                assert!(
                    text_width >= required,
                    "RGB 文本不能被源码辅助入口挤成省略号：picker={picker_bounds:?}, text_width={text_width}, required={required}, source_toggle={toggle_bounds:?}"
                );
            })
            .unwrap();
    assert!(rows.handle_action(
        &UiAction::new(source_toggle, UiActionKind::Activated),
        &views,
        &mut ui,
    ));
    let source_section = control(&mut rows, "attribute.background", "ui-color-source-editor");
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(source_section, |w| w.visibility()),
        Some(eui::WidgetVisibility::Visible),
    );
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    ui.runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    let source = control(&mut rows, "attribute.background", "ui-row-text");
    let source_bounds = ui
        .runtime()
        .scene()
        .with_widget(source, |w| w.bounds())
        .unwrap();
    let toggle_bounds = ui
        .runtime()
        .scene()
        .with_widget(source_toggle, |w| w.bounds())
        .unwrap();
    assert!(source_bounds.max.x <= toggle_bounds.min.x);
    assert!(source_bounds.height() > 0.);
    assert!(views.drain_actions().is_empty());
}

#[test]
fn inspector_color_native_popup_escapes_scroll_clip_and_drag_sync_preserves_candidate() {
    let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
    ui.set_theme_with_mounted_outputs(Theme::light(), &mut rows.outputs_mut())
        .unwrap();
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let size = Vec2::new(700., 650.);
    for (name, keys) in [
        ("ui-slot-group", vec![]),
        ("ui-attribute-group", vec!["attributes"]),
    ] {
        let id = ui.output().id(name).unwrap();
        ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Collapse>()
                .unwrap()
                .set_active_keys(keys);
        });
    }
    ui.runtime_mut().scene_mut().update(
        size,
        eui::UiInput {
            delta_seconds: 1.,
            ..Default::default()
        },
    );
    ui.runtime_mut().scene_mut().render(size);
    let picker = control(&mut rows, "attribute.background", "ui-row-color");
    let bounds = ui
        .runtime()
        .scene()
        .with_widget(picker, |widget| widget.bounds())
        .unwrap();
    assert!(bounds.width() > 100. && bounds.height() == 24.);
    assert!(bounds.max.x <= size.x);
    let scroll = ui.output().id("ui-inspector-scroll").unwrap();
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(scroll, |widget| {
            let scroll = widget
                .as_any_mut()
                .downcast_mut::<eui::widgets::ScrollView>()
                .unwrap();
            let y = (bounds.min.y - scroll.viewport_rect().min.y - 32.).max(0.);
            scroll.set_scroll_offset(Vec2::new(0., y));
        });
    ui.runtime_mut().scene_mut().render(size);
    let offset = ui
        .runtime()
        .scene()
        .with_widget(scroll, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::widgets::ScrollView>()
                .unwrap()
                .scroll_offset()
        })
        .unwrap();
    let point = (bounds.min + bounds.max) * 0.5 - offset;
    assert_eq!(ui.runtime().scene().hit_test_widget(point), Some(picker));
    rows.begin_action_batch(&views);
    let frame = ui.runtime_mut().scene_mut().update(
        size,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position: point,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..Default::default()
        },
    );
    assert!(
        frame
            .actions
            .iter()
            .any(|action| action.source == picker && action.kind == UiActionKind::Opened)
    );
    for action in &frame.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    let frame = ui.runtime_mut().scene_mut().update(
        size,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position: point,
                pressed: false,
                released: true,
            }),
            ..Default::default()
        },
    );
    for action in &frame.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    ui.runtime_mut().scene_mut().render(size);
    let entry = ui
        .runtime()
        .scene()
        .overlay_manager()
        .entries()
        .iter()
        .find(|entry| entry.owner == picker)
        .unwrap();
    assert!(entry.focus_scope);
    assert_eq!(entry.kind, eui::OverlayKind::ColorPicker);
    assert!(
        ui.runtime()
            .scene()
            .with_widget(picker, |widget| widget.overlay_escapes_parent_clip())
            .unwrap()
    );
    assert!(entry.bounds.width() >= 280. && entry.bounds.width() < size.x);
    assert!(entry.bounds.min.x >= 0. && entry.bounds.max.x <= size.x);
    let popup = entry.bounds;
    let style = ui
        .runtime()
        .scene()
        .with_widget(picker, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::ColorPicker>()
                .unwrap()
                .style()
                .clone()
        })
        .unwrap();
    ui.runtime()
        .scene()
        .with_widget(picker, |widget| {
            let picker = widget.as_any().downcast_ref::<eui::ColorPicker>().unwrap();
            let group = &picker.preset_groups()[0];
            assert_eq!(group.label, "常用颜色");
            assert!(group.default_open);
            assert_eq!(group.colors.len(), 8);
            assert!(!picker.allow_clear(), "属性颜色弹层不显示顶部清空按钮");
            // 对照同一样式开启清空入口的高度，确认关闭后连同标题留白一起收回。
            let mut with_clear = picker.clone();
            with_clear.set_allow_clear(true);
            let expanded = with_clear.popup_bounds().unwrap();
            assert!(expanded.height() > popup.height() + style.section_gap);
        })
        .unwrap();
    let alpha = popup.min
        + Vec2::new(
            popup.width() * 0.5,
            style.popup_padding.y
                + style.palette_height
                + style.section_gap
                + style.bar_height
                + style.bar_gap
                + style.bar_height * 0.5,
        );
    assert_eq!(ui.runtime().scene().hit_test_widget(alpha), Some(picker));
    rows.begin_action_batch(&views);
    let frame = ui.runtime_mut().scene_mut().update(
        size,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position: alpha,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..Default::default()
        },
    );
    for action in &frame.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    let value = ui
        .runtime()
        .scene()
        .with_widget(picker, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::ColorPicker>()
                .unwrap()
                .value()
        })
        .unwrap();
    assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
    for _ in 0..3 {
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        // 兼容 UiInput 的 pointer=None 明确表示设备离开并发送 Cancel；
        // 普通按住空帧保留指针位置和按下状态，不重复发送 pressed 边沿。
        let frame = ui.runtime_mut().scene_mut().update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: alpha,
                    pressed: true,
                    released: false,
                }),
                ..Default::default()
            },
        );
        assert!(
            !frame
                .actions
                .iter()
                .any(|action| action.kind == UiActionKind::EditCancelled)
        );
        for action in &frame.actions {
            rows.handle_action(action, &views, &mut ui);
        }
        assert_eq!(
            ui.runtime()
                .scene()
                .with_widget(picker, |widget| widget
                    .as_any()
                    .downcast_ref::<eui::ColorPicker>()
                    .unwrap()
                    .value())
                .unwrap(),
            value
        );
        assert!(views.drain_actions().is_empty());
    }
    // 真实丢失指针应恢复作者值并丢弃候选，不能伪装成一次提交。
    let frame = ui
        .runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    assert!(
        frame
            .actions
            .iter()
            .any(|action| action.source == picker && action.kind == UiActionKind::EditCancelled)
    );
    for action in &frame.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
    assert!(views.drain_actions().is_empty());
    // 同一弹层中下一次真实手势仍能正常确认一次。
    rows.begin_action_batch(&views);
    let frame = ui.runtime_mut().scene_mut().update(
        size,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position: alpha,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..Default::default()
        },
    );
    for action in &frame.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    let frame = ui.runtime_mut().scene_mut().update(
        size,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position: alpha,
                pressed: false,
                released: true,
            }),
            ..Default::default()
        },
    );
    for action in &frame.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    assert!(
        matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::SetProperties { edits, revision: 7 }] if edits.len() == 1)
    );
    assert_eq!(views.inspector_snapshot().unwrap().revision, 7);
    assert!(!document.nodes[&node].attributes.contains_key("background"));
}

#[test]
fn inspector_color_trigger_focus_without_draft_is_safe_to_cancel() {
    let (views, mut ui, mut rows, _, _, _) = fixture("OverlayPanel");
    let picker = control(&mut rows, "attribute.background", "ui-row-color");
    ui.runtime_mut().scene_mut().request_focus(picker);
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(700., 650.), Default::default());
    assert!(!rows.cancel_focused_draft_for_transition(&mut ui, &views));
    assert!(views.drain_actions().is_empty());
}

#[test]
fn inspector_color_accepted_revision_keeps_popup_and_next_gesture_uses_new_lease() {
    let (views, mut ui, mut rows, mut document, node, owner) = fixture("OverlayPanel");
    let picker = control(&mut rows, "attribute.background", "ui-row-color");
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(picker, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::ColorPicker>()
                .unwrap()
                .set_open(true)
        });
    let rgba = [17, 24, 39, 128];
    inspector_color_change(&mut rows, &views, &mut ui, rgba);
    inspector_color_event(
        &mut rows,
        &views,
        &mut ui,
        UiActionKind::EditConfirmed,
        rgba,
    );
    assert_eq!(views.drain_actions().len(), 1);
    Arc::make_mut(&mut document)
        .nodes
        .get_mut(&node)
        .unwrap()
        .attributes
        .insert("background".into(), "#11182780".into());
    views.set_document(Some(document), 8);
    views.set_selection(Some(node));
    rows.finish_dispatch(picker, UiInspectorDispatchResult::Completed);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(
        ui.runtime()
            .scene()
            .with_widget(picker, |widget| widget
                .as_any()
                .downcast_ref::<eui::ColorPicker>()
                .unwrap()
                .is_popup_visible())
            .unwrap()
    );
    let rgba = [30, 40, 50, 64];
    inspector_color_change(&mut rows, &views, &mut ui, rgba);
    inspector_color_event(
        &mut rows,
        &views,
        &mut ui,
        UiActionKind::EditConfirmed,
        rgba,
    );
    assert!(
        matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::SetProperties { edits, revision: 8 }] if edits[0].value == cell_semantics::SemanticValue::Text("#1E283240".into()))
    );
}

