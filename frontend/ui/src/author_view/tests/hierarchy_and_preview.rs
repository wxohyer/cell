use super::*;

#[test]
fn time_picker_authoring_uses_the_clock_icon() {
    let tags = ui_editor::layout_document::author_widget_tags(&WidgetFactoryRegistry::new());
    assert!(tags.iter().any(|tag| tag == "TimePicker"));
    assert_eq!(author_widget_icon("TimePicker"), builtin::widgets::CLOCK);
}

#[test]
fn layout_icons_are_specific_and_aliases_keep_their_semantics() {
    let tags = [
        "Panel",
        "Frame",
        "AnchorPanel",
        "OverlayPanel",
        "SizeBox",
        "Visibility",
        "DockPanel",
        "GridPanel",
        "UniformGridPanel",
        "WrapBox",
        "ScrollView",
        "InputNumber",
        "Checkbox",
        "Switch",
    ];
    let mut keys = std::collections::HashSet::new();
    for tag in tags {
        let icon = author_widget_icon(tag);
        assert_ne!(
            icon,
            builtin::editor::NODE,
            "{tag} must not use the node fallback"
        );
        assert!(
            keys.insert(icon.to_string()),
            "{tag} must have a distinct layout identity"
        );
    }
    assert_eq!(
        author_widget_icon("Frame"),
        author_widget_icon("FrameContainer")
    );
    assert_eq!(
        author_widget_icon("Canvas"),
        author_widget_icon("CanvasPanel")
    );
    assert_eq!(
        author_widget_icon("VBox"),
        author_widget_icon("VerticalBox")
    );
    assert_eq!(
        author_widget_icon("HBox"),
        author_widget_icon("HorizontalBox")
    );
    for (tag, icon) in [
        ("BorderBeam", builtin::widgets::BORDER_BEAM),
        ("ColorPicker", builtin::widgets::COLOR_PICKER),
        ("ProgressBar", builtin::widgets::PROGRESS_BAR),
    ] {
        assert_eq!(author_widget_icon(tag), icon);
    }
    let mut icon_registry = cell_icons::IconRegistry::default();
    icon_registry
        .register_pack(builtin::pack().unwrap())
        .unwrap();
    for tag in ui_editor::layout_document::author_widget_tags(&WidgetFactoryRegistry::new()) {
        assert_ne!(
            author_widget_icon(&tag),
            builtin::editor::NODE,
            "{tag} is authorable"
        );
        assert!(
            icon_registry.get(&author_widget_icon(&tag)).is_some(),
            "{tag} must resolve in the actual embedded icon pack"
        );
    }
    assert_eq!(
        author_widget_icon("UnknownExtension"),
        builtin::editor::NODE
    );
}

#[test]
fn ui_basics_managed_delete_never_double_dispatches_canvas_action() {
    let (views, mut scene, node) = canvas_fixture();
    views.set_selection(Some(node));
    scene.update(Vec2::new(600., 400.), Default::default());
    let canvas = views.canvas_widget_id(&scene).unwrap();
    scene.request_focus(canvas);
    scene.update(Vec2::new(600., 400.), Default::default());
    views.set_input_actions(UiAuthorInputActions {
        author_shortcuts_managed: true,
        delete: true,
        ..Default::default()
    });
    for key in [UiKey::Delete, UiKey::Backspace] {
        scene.update_with_event(
            Vec2::new(600., 400.),
            Default::default(),
            UiEventKind::Key(eui::UiKeyEvent {
                key,
                repeat_count: 1,
                modifiers: Default::default(),
            }),
        );
    }
    assert!(views.drain_actions().is_empty());
    views.set_input_actions(UiAuthorInputActions {
        delete: true,
        ..Default::default()
    });
    scene.update_with_event(
        Vec2::new(600., 400.),
        Default::default(),
        UiEventKind::Key(eui::UiKeyEvent {
            key: UiKey::Delete,
            repeat_count: 1,
            modifiers: Default::default(),
        }),
    );
    assert!(
        matches!(views.drain_actions().as_slice(), [UiAuthorAction::DeleteMany { nodes, .. }] if nodes == &[node])
    );
}

#[test]
fn author_hierarchy_semantics_selects_stable_identity_and_rejects_removed_rows() {
    let (views, _, node) = canvas_fixture();
    let mut view = AuthorView::new(Kind::Hierarchy, views.state.clone());
    view.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(300., 200.)));
    assert_eq!(view.semantics().role, eui::SemanticsRole::Tree);
    let rows = view.semantics_children();
    let index = view
        .rows(&views.state.borrow())
        .iter()
        .position(|(_, id)| *id == Some(node))
        .unwrap();
    let id = rows[index].id;
    assert_eq!(view.semantics_children()[index].id, id);
    assert!(
        view.perform_semantics_action(id, &eui::SemanticsAction::Activate)
            .is_some()
    );
    assert_eq!(views.state.borrow().selected, Some(node));
    // 只读作者模式仍允许选择，但写入继续受门禁约束。
    views.state.borrow_mut().read_only = true;
    assert!(
        view.perform_semantics_action(id, &eui::SemanticsAction::Focus)
            .is_some()
    );
    views.set_document(None, 99);
    assert!(
        view.perform_semantics_action(id, &eui::SemanticsAction::Activate)
            .is_none()
    );
}

#[test]
fn hierarchy_visible_clone_command_works_by_keyboard_and_accessibility_once() {
    let (views, _, node) = canvas_fixture();
    views.set_selection(Some(node));
    let scene = eui::UiScene::new(AuthorView::new(Kind::Hierarchy, views.state.clone()));
    let mut runtime = eui::UiRuntime::new(scene);
    runtime.update(Vec2::new(300., 500.));
    let clone_id = runtime
        .scene()
        .semantics_tree()
        .unwrap()
        .children
        .into_iter()
        .find(|n| n.semantics.label.as_deref() == Some("复制选中节点"))
        .unwrap()
        .id;
    runtime.perform_semantics_action(eui::SemanticsActionRequest {
        target: clone_id,
        action: eui::SemanticsAction::Focus,
    });
    runtime.update(Vec2::new(300., 500.));
    assert!(views.drain_actions().is_empty());
    for key in [UiKey::End, UiKey::ArrowUp, UiKey::ArrowUp, UiKey::Enter] {
        runtime.scene_mut().update_with_event(
            Vec2::new(300., 500.),
            Default::default(),
            UiEventKind::Key(eui::UiKeyEvent {
                key,
                repeat_count: 1,
                modifiers: Default::default(),
            }),
        );
    }
    assert!(
        matches!(views.drain_actions().as_slice(), [UiAuthorAction::Clone { node: actual, revision: 7 }] if *actual == node)
    );
    runtime.perform_semantics_action(eui::SemanticsActionRequest {
        target: clone_id,
        action: eui::SemanticsAction::Activate,
    });
    runtime.update(Vec2::new(300., 500.));
    assert!(
        matches!(views.drain_actions().as_slice(), [UiAuthorAction::Clone { node: actual, .. }] if *actual == node)
    );
    views.set_read_only(true);
    runtime.perform_semantics_action(eui::SemanticsActionRequest {
        target: clone_id,
        action: eui::SemanticsAction::Activate,
    });
    runtime.update(Vec2::new(300., 500.));
    assert!(views.drain_actions().is_empty());
}
#[test]
fn hierarchy_commands_and_reparent_validate_author_snapshot() {
    let (views, _, node) = canvas_fixture();
    views.set_selection(Some(node));
    let root = views.state.borrow().document.as_ref().unwrap().root;
    assert!(
        matches!(hierarchy_command(&views.state.borrow(), 0), Some(UiAuthorAction::Clone { node: id, revision: 7 }) if id == node)
    );
    assert!(hierarchy_command(&views.state.borrow(), 1).is_none());
    assert!(hierarchy_command(&views.state.borrow(), 2).is_none());
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    let mut parent = ui_editor::layout_document::UiLayoutNode::new("AnchorPanel");
    parent.name = "新父容器".into();
    let parent_id = parent.id;
    doc.nodes
        .get_mut(&root)
        .unwrap()
        .children
        .push(ui_editor::layout_document::ChildLink {
            public_slot: None,
            child: parent_id,
            slot: StoredSlot::Anchor {
                item: Default::default(),
                x: Default::default(),
                y: Default::default(),
                pivot: [0., 0.],
            },
        });
    doc.nodes.insert(parent_id, parent);
    views.set_document(Some(Arc::new(doc)), 8);
    views.set_selection(Some(node));
    assert!(matches!(
        hierarchy_command(&views.state.borrow(), 2),
        Some(UiAuthorAction::Reorder { index: 1, .. })
    ));
    assert!(
        matches!(reparent_command(&views.state.borrow(), "新父容器"), Ok(UiAuthorAction::Reparent { parent, index: 0, reset_layout: true, .. }) if parent == parent_id)
    );
    assert!(reparent_command(&views.state.borrow(), "不存在").is_err());
    views.set_selection(Some(parent_id));
    assert!(reparent_command(&views.state.borrow(), "新父容器").is_err());
    views.set_selections(Some(node), vec![node, parent_id]);
    assert!(hierarchy_command(&views.state.borrow(), 0).is_none());
    assert!(reparent_command(&views.state.borrow(), "新父容器").is_err());
    views.set_selection(Some(node));
    views.set_read_only(true);
    assert!(hierarchy_command(&views.state.borrow(), 0).is_none());
}

#[test]
fn preview_automation_wrappers_reject_failed_or_stale_preview_and_scroll_preserves_focus() {
    use crate::author_preview::automation::PreviewAutomationTarget;
    let (views, _, node) = text_preview_fixture();
    let observation = views.observe_preview_automation().unwrap();
    let inner = observation
        .nodes
        .iter()
        .find(|item| item.source == node)
        .unwrap();
    let target = PreviewAutomationTarget {
        generation: observation.generation,
        source: node,
        target: inner.target,
    };
    views.state.borrow_mut().preview_input.focused = false;
    views
        .perform_preview_automation(&target, eui::SemanticsAction::ScrollIntoView, true)
        .unwrap();
    assert!(!views.state.borrow().preview_input.focused);
    assert!(views.drain_actions().is_empty());
    views.state.borrow_mut().error = Some("failed rebuild".into());
    assert!(views.observe_preview_automation().is_err());
    assert!(
        views
            .perform_preview_automation(&target, eui::SemanticsAction::Focus, true)
            .is_err()
    );
    views.state.borrow_mut().error = None;
    views.state.borrow_mut().host_error = Some("host failed".into());
    assert!(views.observe_preview_automation().is_err());
    views.state.borrow_mut().host_error = None;
    views.state.borrow_mut().revision += 1;
    assert!(views.observe_preview_automation().is_err());
    assert!(
        views
            .perform_preview_automation(&target, eui::SemanticsAction::Focus, true)
            .is_err()
    );
    assert_eq!(preview_text(&views, node), "original");
    assert!(views.drain_actions().is_empty());
}

#[test]
fn preview_platform_requests_once_cut_failure_and_async_paste() {
    let (views, mut scene, node) = text_preview_fixture();
    preview_command(&views, &mut scene, eui::UiCommand::SelectAll);
    let context = views.clipboard_context().unwrap();
    assert_eq!(context.2.selected_text.as_deref(), Some("original"));
    let cut = preview_command(&views, &mut scene, eui::UiCommand::Cut);
    assert_eq!(cut.clipboard_requests.len(), 1);
    assert_eq!(cut.clipboard_requests[0].session, context.0);
    assert_eq!(preview_text(&views, node), "original");
    assert!(views.complete_clipboard(
        cut.clipboard_requests[0].completion(Err(eui::ClipboardFailure::Unavailable))
    ));
    let mut frame = eui::UiFrame::default();
    views.merge_platform_frame(&mut frame);
    assert_eq!(preview_text(&views, node), "original");
    assert_eq!(frame.clipboard_reports.len(), 1);
    let mut next = eui::UiFrame::default();
    views.merge_platform_frame(&mut next);
    assert!(next.clipboard_requests.is_empty() && next.clipboard_reports.is_empty());
    let paste = preview_command(&views, &mut scene, eui::UiCommand::Paste);
    assert_eq!(paste.clipboard_requests.len(), 1);
    views.complete_clipboard(paste.clipboard_requests[0].completion(Ok(Some("pasted".into()))));
    views.merge_platform_frame(&mut next);
    assert_eq!(preview_text(&views, node), "pasted");
    assert!(next.animations_active);
    assert!(views.drain_actions().is_empty());
}
#[test]
fn preview_focus_loss_and_rebuild_reject_old_clipboard_and_transform_ime() {
    let (views, mut scene, node) = text_preview_fixture();
    let paste = preview_command(&views, &mut scene, eui::UiCommand::Paste);
    views.complete_clipboard(paste.clipboard_requests[0].completion(Ok(Some("stale".into()))));
    let mut frame = scene.update(
        Vec2::new(600., 400.),
        eui::UiInput {
            window_focused: Some(false),
            ..Default::default()
        },
    );
    views.merge_platform_frame(&mut frame);
    assert_eq!(preview_text(&views, node), "original");
    assert!(views.clipboard_context().is_none());
    assert!(
        frame
            .clipboard_reports
            .iter()
            .any(|r| matches!(r.status, eui::ClipboardStatus::Rejected(_)))
    );
    scene.update(
        Vec2::new(600., 400.),
        eui::UiInput {
            window_focused: Some(true),
            ..Default::default()
        },
    );
    let paste = preview_command(&views, &mut scene, eui::UiCommand::Paste);
    let doc = views.state.borrow().document.clone();
    views.set_document(doc, 10);
    assert!(!views.complete_clipboard(
        paste.clipboard_requests[0].completion(Ok(Some("wrong document".into())))
    ));
    assert_eq!(preview_text(&views, node), "original");
    // 重新聚焦新运行实例，校验局部光标到宿主坐标的映射。
    scene.update(
        Vec2::new(600., 400.),
        pointer(Vec2::new(40., 39.), true, false),
    );
    scene.update(
        Vec2::new(600., 400.),
        pointer(Vec2::new(40., 39.), false, true),
    );
    let mut frame = scene.update_with_event(
        Vec2::new(600., 400.),
        eui::UiInput::default(),
        UiEventKind::Ime(eui::UiImeEvent {
            preedit: "拼音".into(),
            cursor: Some((0, 6)),
        }),
    );
    let local = views.state.borrow().preview_input.platform.ime_position.unwrap();
    {
        let mut s = views.state.borrow_mut();
        s.canvas.pan = Vec2::new(51., 19.);
        s.canvas.zoom = 1.75;
    }
    views.merge_platform_frame(&mut frame);
    assert_eq!(frame.ime_position, Some(Vec2::new(51., 19.) + local * 1.75));
}

#[test]
fn preview_return_to_design_restores_author_text_without_an_edit() {
    let (views, mut scene, node) = text_preview_fixture();
    let document = views.state.borrow().document.clone().unwrap();
    preview_command(&views, &mut scene, eui::UiCommand::SelectAll);
    let paste = preview_command(&views, &mut scene, eui::UiCommand::Paste);
    views.complete_clipboard(paste.clipboard_requests[0].completion(Ok(Some("temporary".into()))));
    views.merge_platform_frame(&mut eui::UiFrame::default());
    assert_eq!(preview_text(&views, node), "temporary");
    views.activate_titlebar_mode(UiAuthorMode::Design);
    assert_eq!(preview_text(&views, node), "original");
    assert!(Arc::ptr_eq(
        &document,
        views.state.borrow().document.as_ref().unwrap()
    ));
    assert_eq!(views.state.borrow().revision, 9);
    assert!(views.drain_actions().is_empty());
}

#[test]
fn preview_design_mode_invalidates_pending_completion_and_discards_user_actions() {
    let (views, mut scene, node) = text_preview_fixture();
    let request = preview_command(&views, &mut scene, eui::UiCommand::Paste)
        .clipboard_requests
        .remove(0);
    views.complete_clipboard(request.completion(Ok(Some("old mode".into()))));
    scene.update(
        Vec2::new(600., 400.),
        pointer(Vec2::new(20., 15.), true, false),
    );
    let mut frame = eui::UiFrame::default();
    views.merge_platform_frame(&mut frame);
    assert_eq!(preview_text(&views, node), "original");
    assert!(views.clipboard_context().is_none());
    let mut inner = eui::UiFrame::default();
    inner.actions.push(
        eui::UiAction::new(WidgetId::new_v4(), eui::UiActionKind::Custom)
            .with_value(eui::UiActionValue::Text("project-delete".into())),
    );
    views.state.borrow_mut().collect_platform(inner);
    views.merge_platform_frame(&mut frame);
    assert!(frame.actions.is_empty());
    assert!(views.drain_actions().is_empty());
}
#[test]
fn edits_preserve_other_fields_and_validate() {
    let slot = StoredSlot::Linear {
        item: StoredItemLayout {
            margin: [1., 2., 3., 4.],
            ..Default::default()
        },
        grow: 2.,
        cross_align: StoredAlign::Center,
    };
    let changed = edit_field(slot, "宽度", "35%").unwrap();
    assert_eq!(changed.item().unwrap().margin, [1., 2., 3., 4.]);
    assert_eq!(changed.item().unwrap().width, StoredLength::Percent(0.35));
    assert!(matches!(
        changed,
        StoredSlot::Linear {
            grow: 2.,
            cross_align: StoredAlign::Center,
            ..
        }
    ));
    assert!(edit_field(slot, "宽度", "NaN").is_none());
    assert!(edit_field(slot, "扩展权重", "-1").is_none());
}
#[test]
fn readonly_state_and_document_are_not_mutated_by_field_edit() {
    let views = UiAuthorViews::new();
    views.set_read_only(true);
    assert!(views.drain_actions().is_empty());
    assert!(edit_field(StoredSlot::Content {}, "宽度", "10px").is_none());
}
