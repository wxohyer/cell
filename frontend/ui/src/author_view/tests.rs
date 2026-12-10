//! UI 作者视图（`author_view`）的单元测试套件。

use eui::BoundedSemanticsWidget;
use super::*;
use eui::{UiInput, UiKey};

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
fn text_preview_fixture() -> (UiAuthorViews, eui::UiScene, UiNodeId) {
    let (views, mut scene, node) = canvas_fixture();
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    doc.nodes.get_mut(&node).unwrap().tag = "TextInput".into();
    doc.nodes.get_mut(&node).unwrap().text = "original".into();
    views.set_document(Some(Arc::new(doc)), 9);
    views.state.borrow_mut().mode = UiAuthorMode::Preview;
    // 独立夹具显式模拟 Host 激活状态观察。
    views.set_preview_host_window_focused(scene.is_window_focused());
    scene.update(
        Vec2::new(600., 400.),
        pointer(Vec2::new(40., 39.), true, false),
    );
    scene.update(
        Vec2::new(600., 400.),
        pointer(Vec2::new(40., 39.), false, true),
    );
    (views, scene, node)
}
fn preview_text(views: &UiAuthorViews, node: UiNodeId) -> String {
    let s = views.state.borrow();
    let preview = s.preview.as_ref().unwrap();
    let widget = preview.geometry().unwrap().nodes[&node].widget;
    preview
        .scene()
        .with_widget(widget, |w| {
            w.as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text()
                .to_owned()
        })
        .unwrap()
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
fn preview_command(
    views: &UiAuthorViews,
    scene: &mut eui::UiScene,
    command: eui::UiCommand,
) -> eui::UiFrame {
    let mut frame = scene.update_with_event(
        Vec2::new(600., 400.),
        eui::UiInput::default(),
        UiEventKind::Command(eui::UiCommandEvent {
            command,
            text: None,
        }),
    );
    views.merge_platform_frame(&mut frame);
    frame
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
fn canvas_fixture() -> (UiAuthorViews, eui::UiScene, UiNodeId) {
    use ui_editor::layout_document::{ChildLink, UiLayoutNode};
    let views = UiAuthorViews::new();
    {
        let mut state = views.state.borrow_mut();
        state.canvas.size_mode = UiCanvasSizeMode::Fixed {
            width: 800,
            height: 600,
        };
        state.canvas.pan = Vec2::new(24., 24.);
    }
    let mut doc = LayoutDocument::new("测试", UiLayoutNode::new("AnchorPanel"));
    let button = UiLayoutNode::new("Button");
    let id = button.id;
    doc.nodes
        .get_mut(&doc.root)
        .unwrap()
        .children
        .push(ChildLink {
            public_slot: None,
            child: id,
            slot: StoredSlot::Anchor {
                item: StoredItemLayout {
                    width: StoredLength::Pixels(100.),
                    height: StoredLength::Pixels(40.),
                    ..Default::default()
                },
                x: StoredAnchorAxis::default(),
                y: StoredAnchorAxis::default(),
                pivot: [0., 0.],
            },
        });
    doc.nodes.insert(id, button);
    views.set_document(Some(Arc::new(doc)), 7);
    assert!(
        views.state.borrow().error.is_none(),
        "{:?}",
        views.state.borrow().error
    );
    let scene = eui::UiScene::new(AuthorView::new(Kind::Canvas, views.state.clone()));
    (views, scene, id)
}

#[test]
fn selected_horizontal_draft_and_accepted_receipt_publish_only_x() {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_project::{ProjectEditCursor, ProjectRevision};

    let (views, mut scene, node) = canvas_fixture();
    views.set_selection(Some(node));
    let size = Vec2::new(500., 400.);
    scene.update(size, Default::default());
    let (start, structure) = views.inspector_change(None).unwrap();
    assert_eq!(structure, UiInspectorChange::Structure);
    const X: &str = "slot.anchor.x.point.offset";
    const Y: &str = "slot.anchor.y.point.offset";
    let only_x = UiInspectorChange::Fields(vec![X.into()]);
    for key in [X, Y] {
        assert_eq!(views.inspector_field(key).unwrap().value, "0");
        assert!(
            views
                .inspector_structure()
                .into_iter()
                .find(|field| field.key == key)
                .unwrap()
                .value
                .is_empty()
        );
    }
    let press = Vec2::new(58., 50.);
    scene.update(size, pointer(press, true, false));
    views.drain_actions();
    let moved = press + Vec2::new(19., 0.);
    scene.update(size, pointer(moved, false, false));
    assert!(views.inspector_has_change_since(&start));
    let (draft, change) = views.inspector_change(Some(&start)).unwrap();
    assert_eq!(change, only_x);
    assert_eq!(views.inspector_field(X).unwrap().value, "19");
    assert_eq!(views.inspector_field(Y).unwrap().value, "0");
    assert_eq!(views.inspector_frame().unwrap().revision, 7);
    assert!(views.drain_actions().is_empty());

    scene.update(size, pointer(moved, false, true));
    let [UiAuthorAction::SetSlot { slot, .. }]: [UiAuthorAction; 1] = views
        .drain_actions()
        .try_into()
        .ok()
        .expect("single confirmed command")
    else {
        panic!("expected slot edit");
    };
    views.set_busy(true);
    assert_eq!(views.inspector_field(X).unwrap().value, "19");
    assert_eq!(views.inspector_frame().unwrap().revision, 7);
    assert!(!views.inspector_has_change_since(&draft));
    let mut ids = SequenceIdGenerator::new(183_526_100);
    let cursor = ProjectEditCursor {
        session: ids.generate(),
        seq: 7,
    };
    let next = ProjectEditCursor { seq: 8, ..cursor };
    let (before, prior_widget, preview_generation) = {
        let state = views.state.borrow();
        let document = state.document.as_ref().unwrap();
        let preview = state.preview.as_ref().unwrap().geometry().unwrap();
        (
            document.nodes[&document.root].clone(),
            preview.nodes[&node].widget,
            preview.generation,
        )
    };
    let mut after = before.clone();
    after.children[0].slot = slot;
    views.bind_author_cursor(Some(cursor));
    let receipt = crate::UiPropertyReceipt {
        project: ids.generate(),
        asset: ids.generate(),
        project_revision: ProjectRevision::new(7),
        before_revision: 7,
        after_revision: 8,
        before_cursor: cursor,
        after_cursor: next,
        nodes: vec![crate::UiPropertyNodePatch {
            before: before.clone(),
            after: after.clone(),
        }],
    };
    assert!(views.apply_property_receipt(&receipt));
    let (accepted, change) = views.inspector_change(Some(&draft)).unwrap();
    assert_eq!(change, UiInspectorChange::Context);
    assert_eq!(views.inspector_field(X).unwrap().value, "19");
    assert_eq!(views.inspector_frame().unwrap().selected, node);
    assert!(!views.state.borrow().inspector.pending_canvas());
    {
        let state = views.state.borrow();
        let preview = state.preview.as_ref().unwrap().geometry().unwrap();
        assert_eq!(preview.nodes[&node].widget, prior_widget);
        assert!(preview.generation.same_instance(preview_generation));
    }
    let undo = crate::UiPropertyReceipt {
        before_revision: 8,
        after_revision: 9,
        before_cursor: next,
        after_cursor: ProjectEditCursor { seq: 9, ..cursor },
        nodes: vec![crate::UiPropertyNodePatch {
            before: after,
            after: before,
        }],
        ..receipt
    };
    assert!(views.apply_property_receipt(&undo));
    assert_eq!(views.inspector_change(Some(&accepted)).unwrap().1, only_x);
    assert_eq!(views.inspector_field(X).unwrap().value, "0");
}

#[test]
fn cancelled_or_rejected_canvas_display_returns_to_the_accepted_slot() {
    const X: &str = "slot.anchor.x.point.offset";
    for release in [false, true] {
        let (views, mut scene, node) = canvas_fixture();
        views.set_selection(Some(node));
        let size = Vec2::new(500., 400.);
        let press = Vec2::new(58., 50.);
        let moved = press + Vec2::new(19., 0.);
        scene.update(size, Default::default());
        scene.update(size, pointer(press, true, false));
        views.drain_actions();
        scene.update(size, pointer(moved, false, false));
        let (draft, _) = views.inspector_change(None).unwrap();
        assert_eq!(views.inspector_field(X).unwrap().value, "19");

        if release {
            scene.update(size, pointer(moved, false, true));
            assert!(matches!(
                views.drain_actions().as_slice(),
                [UiAuthorAction::SetSlot { .. }]
            ));
            views.set_busy(true);
            assert_eq!(views.inspector_field(X).unwrap().value, "19");
            assert!(!views.inspector_has_change_since(&draft));
            views.set_busy(false);
            views.discard_pending_canvas_inspector_preview();
        } else {
            views.cancel_canvas_drafts(&mut scene);
            scene.update(size, pointer(moved, false, true));
        }
        assert!(views.inspector_has_change_since(&draft));
        assert_eq!(
            views.inspector_change(Some(&draft)).unwrap().1,
            UiInspectorChange::Fields(vec![X.into()]),
        );
        assert_eq!(views.inspector_field(X).unwrap().value, "0");
        assert_eq!(views.inspector_frame().unwrap().revision, 7);
        assert!(views.drain_actions().is_empty());
    }
}

#[test]
fn fullscreen_preview_waits_for_the_first_actual_slot_and_preserves_resize() {
    let views = UiAuthorViews::new();
    let mut canvas = views.canvas_widget();
    let document = Arc::new(LayoutDocument::new(
        "Initial viewport",
        ui_editor::layout_document::UiLayoutNode::new("OverlayPanel"),
    ));
    views.set_document(Some(document.clone()), 1);
    assert!(views.geometry_generation().is_none());
    canvas.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
    assert!(views.geometry_generation().is_none());
    let initial = Rect::from_min_max(Vec2::ZERO, Vec2::new(800., 600.));
    canvas.arrange_in_slot(initial);
    let first_geometry = views.geometry_generation().expect("actual initial slot");
    canvas.arrange_in_slot(initial);
    assert_eq!(views.geometry_generation(), Some(first_geometry));
    let resized = Rect::from_min_max(Vec2::ZERO, Vec2::new(900., 700.));
    canvas.arrange_in_slot(resized);
    assert_ne!(views.geometry_generation(), Some(first_geometry));
    canvas.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
    views.set_document(Some(document), 2);
    let state = views.state.borrow();
    let geometry = state.preview.as_ref().unwrap().geometry().unwrap();
    assert_eq!(geometry.viewport, resized.size());
}
fn pointer(position: Vec2, down: bool, up: bool) -> eui::UiInput {
    eui::UiInput {
        pointer: Some(eui::PointerState {
            position,
            pressed: !up,
            released: up,
        }),
        pointer_pressed: down,
        ..Default::default()
    }
}
#[test]
fn canvas_keeps_root_frame_and_only_shows_container_guides_on_hover_or_request() {
    let (views, _, container) = canvas_fixture();
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    doc.nodes.get_mut(&container).unwrap().tag = "HBox".into();
    views.set_document(Some(Arc::new(doc)), 8);
    let mut canvas = AuthorView::new(Kind::Canvas, views.state.clone());
    canvas.layout(Vec2::ZERO, Vec2::new(900., 700.));
    let mut font = eui::FontAtlas::default();
    let mut colors = |canvas: &AuthorView| {
        let mut renderer = Renderer::new(&mut font, None);
        canvas.render(&mut renderer);
        let mesh = renderer.into_mesh();
        let has_color = |color| mesh.vertices.iter().any(|vertex| vertex.color == color);
        (
            has_color(Color32::from_rgb(109, 126, 149)),
            has_color(Color32::from_rgb(122, 142, 168).with_alpha(145)),
            has_color(Color32::from_rgb(86, 157, 255)),
        )
    };
    assert_eq!(colors(&canvas), (true, false, false));
    canvas.layout_hover_point = Some(Vec2::new(60., 42.));
    assert_eq!(colors(&canvas), (true, true, false));
    canvas.layout_hover_point = None;
    views.toggle_layout_bounds();
    assert_eq!(colors(&canvas), (true, true, false));
    views.set_selection(Some(container));
    assert_eq!(colors(&canvas), (true, false, true));
    views.activate_titlebar_mode(UiAuthorMode::Preview);
    assert_eq!(colors(&canvas), (false, false, false));
    assert!(views.drain_actions().is_empty());
}

#[test]
fn canvas_guides_keep_grid_spacing_readable_across_zoom() {
    for zoom in [0.000592, 0.00125, 0.01, 0.05, 0.25, 1.0, 2.0, 8.0] {
        let step = canvas_grid_step(zoom);
        let pixels = step * zoom;
        assert!(step.is_finite() && step > 0.0);
        assert!((12.0..=48.0).contains(&pixels), "zoom={zoom} step={step}");
    }
    assert_eq!(canvas_ruler_value(0.0), "0");
    assert_eq!(canvas_ruler_value(100.0), "100");
}
#[test]
fn canvas_guides_render_at_the_actual_content_scale() {
    let (views, _, _) = canvas_fixture();
    let mut canvas = AuthorView::new(Kind::Canvas, views.state.clone());
    canvas.layout(Vec2::new(91., 57.), Vec2::new(600., 400.));
    let mut state = views.state.borrow_mut();
    state.canvas.zoom = 0.0005;
    state.canvas.pan = Vec2::new(100., 80.);
    let expected =
        canvas.bounds.min.x + state.canvas.pan.x + canvas_grid_step(state.canvas.zoom) * state.canvas.zoom;
    let mut font = eui::FontAtlas::default();
    for ruler in [false, true] {
        let mut renderer = Renderer::new(&mut font, None);
        if ruler {
            canvas.render_canvas_rulers(&mut renderer, &state);
        } else {
            canvas.render_canvas_grid(&mut renderer, &state);
        }
        let mesh = renderer.into_mesh();
        let tick = Color32::from_rgb(136, 148, 166).with_alpha(190);
        assert!(
            mesh.vertices.chunks_exact(4).any(|quad| {
                let min_x = quad.iter().map(|v| v.pos.x).fold(f32::INFINITY, f32::min);
                let max_x = quad
                    .iter()
                    .map(|v| v.pos.x)
                    .fold(f32::NEG_INFINITY, f32::max);
                let min_y = quad.iter().map(|v| v.pos.y).fold(f32::INFINITY, f32::min);
                let max_y = quad
                    .iter()
                    .map(|v| v.pos.y)
                    .fold(f32::NEG_INFINITY, f32::max);
                max_x - min_x <= 1.51
                    && max_y - min_y >= 4.9
                    && (!ruler || quad[0].color == tick)
                    && ((min_x + max_x) * 0.5 - expected).abs() < 0.001
            }),
            "ruler={ruler}: guides must use the exact same scale as content and hit testing"
        );
    }
}

#[test]
fn canvas_ruler_large_negative_values_stay_on_one_line() {
    let (views, _, _) = canvas_fixture();
    let mut canvas = AuthorView::new(Kind::Canvas, views.state.clone());
    canvas.layout(Vec2::ZERO, Vec2::new(600., 400.));
    let mut s = views.state.borrow_mut();
    s.canvas.zoom = 2.;
    s.canvas.pan = Vec2::new(24., 3400.);
    let mut font = eui::FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    canvas.render_canvas_rulers(&mut renderer, &s);
    let mesh = renderer.into_mesh();
    // -1650 主刻度位于 y=100；五个字符必须保持在同一标签行，
    // 不能将“50”换到第二行。
    let glyphs: Vec<_> = mesh
        .glyphs
        .iter()
        .filter(|g| g.min.x < 24. && g.min.y >= 102. && g.min.y < 140.)
        .collect();
    assert_eq!(glyphs.len(), 5);
    assert!(glyphs.iter().all(|g| g.max.y <= 114. && g.max.x <= 24.));
}

#[test]
fn canvas_zoom_out_after_a_small_fit_never_zooms_in() {
    for pinch in [false, true] {
        let (views, mut scene, _) = canvas_fixture();
        scene.update(Vec2::new(60., 60.), Default::default());
        assert!(views.fit_canvas());
        let before = views.zoom_factor();
        if pinch {
            assert!(!views.zoom_canvas_at(Vec2::new(40., 40.), 1.));
            views.zoom_canvas_at(Vec2::new(40., 40.), 0.8);
        } else {
            views.activate_titlebar_action(UiAuthorToolbarAction::ZoomOut);
        }
        assert!(
            views.zoom_factor() <= before,
            "Zoom Out must not jump a tiny fit to 10%"
        );
    }
}

#[test]
fn canvas_rulers_do_not_select_or_drag_the_hidden_content() {
    let (views, mut scene, _) = canvas_fixture();
    views.state.borrow_mut().canvas.pan = Vec2::ZERO;
    let size = Vec2::new(600., 400.);
    scene.update(size, Default::default());
    for point in [Vec2::new(10., 30.), Vec2::new(30., 10.)] {
        scene.update(size, pointer(point, true, false));
        scene.update(size, pointer(point + Vec2::new(40., 40.), false, false));
        scene.update(size, pointer(point + Vec2::new(40., 40.), false, true));
        assert!(
            views.drain_actions().is_empty(),
            "rulers cannot hit hidden author nodes"
        );
    }
}

#[test]
fn canvas_moving_host_bounds_cancels_old_drag_coordinates() {
    let (views, mut scene, _) = canvas_fixture();
    let size = Vec2::new(600., 400.);
    scene.update(size, pointer(Vec2::new(40., 39.), true, false));
    views.drain_actions();
    scene.update(size, pointer(Vec2::new(65., 54.), false, false));
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.drag()
            .is_some()
    );
    let id = scene.root().id();
    scene.with_widget_mut_preserving_structure(id, |canvas| {
        canvas.arrange_in_slot(Rect::from_min_max(
            Vec2::new(100., 80.),
            Vec2::new(700., 480.),
        ));
    });
    scene.update(size, pointer(Vec2::new(65., 54.), false, true));
    assert!(
        views.drain_actions().is_empty(),
        "moving the host must not submit an old-coordinate Draft"
    );
}

#[test]
fn canvas_coordinates_and_hits_survive_pan_zoom_and_size_presets() {
    let (views, mut scene, button) = canvas_fixture();
    views.set_read_only(true);
    let size = Vec2::new(600., 400.);
    scene.update(size, Default::default());
    let document = views.state.borrow().document.clone().unwrap();
    for factor in [0.8, 1.25, 0.8, 1.25] {
        let before = {
            let s = views.state.borrow();
            (s.canvas.pan, s.canvas.zoom)
        };
        views.activate_titlebar_action(UiAuthorToolbarAction::CycleCanvasSize);
        scene.update(size, Default::default());
        {
            let s = views.state.borrow();
            assert_eq!((s.canvas.pan, s.canvas.zoom), before);
        }
        assert!(views.zoom_canvas_at(Vec2::new(300., 200.), factor));
        let delta = {
            let s = views.state.borrow();
            let bounds =
                s.preview.as_ref().unwrap().geometry().unwrap().nodes[&button].actual_bounds;
            let world = (bounds.min + bounds.max) * 0.5;
            // 先将控件平移到可见客户区，再测试命中。
            s.canvas.origin + s.canvas.pan + world * s.canvas.zoom - Vec2::new(200., 150.)
        };
        scene.update(
            size,
            UiInput {
                pointer: Some(eui::PointerState {
                    position: Vec2::new(300., 200.),
                    ..Default::default()
                }),
                scroll_delta: delta,
                ..Default::default()
            },
        );
        let screen = {
            let s = views.state.borrow();
            let bounds =
                s.preview.as_ref().unwrap().geometry().unwrap().nodes[&button].actual_bounds;
            let world = (bounds.min + bounds.max) * 0.5;
            let screen = s.canvas.origin + s.canvas.pan + world * s.canvas.zoom;
            let canvas = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
            assert!((canvas.point(screen, &s) - world).length() < 0.001);
            assert_eq!(s.revision, 7);
            assert!(Arc::ptr_eq(&document, s.document.as_ref().unwrap()));
            screen
        };
        assert!(views.canvas_point_available(screen));
        scene.update(size, pointer(screen, true, false));
        scene.update(size, pointer(screen, false, true));
        assert_eq!(views.state.borrow().selected, Some(button));
        assert!(
            views
                .drain_actions()
                .iter()
                .all(|a| matches!(a, UiAuthorAction::SelectMany { .. }))
        );
    }
}

#[test]
fn canvas_preset_switch_cancels_old_drag_coordinates() {
    let (views, mut scene, _) = canvas_fixture();
    let size = Vec2::new(600., 400.);
    scene.update(size, pointer(Vec2::new(40., 39.), true, false));
    views.drain_actions();
    scene.update(size, pointer(Vec2::new(65., 54.), false, false));
    views.activate_titlebar_action(UiAuthorToolbarAction::CycleCanvasSize);
    scene.update(size, pointer(Vec2::new(65., 54.), false, true));
    assert!(views.drain_actions().is_empty());
    assert_eq!(views.state.borrow().revision, 7);
}

#[test]
fn canvas_pan_follows_direct_manipulation_direction() {
    let (views, mut scene, _) = canvas_fixture();
    let size = Vec2::new(600., 400.);
    scene.update(
        size,
        UiInput {
            pointer: Some(eui::PointerState {
                position: Vec2::new(300., 200.),
                ..Default::default()
            }),
            scroll_delta: Vec2::new(-18.0, 12.0),
            ..Default::default()
        },
    );
    assert_eq!(views.state.borrow().canvas.pan, Vec2::new(42.0, 12.0));
}

#[test]
fn canvas_pan_keeps_gliding_after_trackpad_release() {
    let (views, mut scene, _) = canvas_fixture();
    let size = Vec2::new(600., 400.);
    scene.update(
        size,
        UiInput {
            pointer: Some(eui::PointerState {
                position: Vec2::new(300., 200.),
                ..Default::default()
            }),
            scroll_delta: Vec2::new(-18.0, 12.0),
            ..Default::default()
        },
    );
    let direct = views.state.borrow().canvas.pan;
    assert!(views.tick_pan_inertia(1. / 60.));
    let after_release = views.state.borrow().canvas.pan;
    assert!(after_release.x > direct.x && after_release.y < direct.y);
}
#[test]
fn canvas_pinch_zoom_keeps_pointer_anchored() {
    let (views, mut scene, _) = canvas_fixture();
    let size = Vec2::new(600., 400.);
    scene.update(size, UiInput::default());
    let point = Vec2::new(260., 180.);
    let before = views.state.borrow();
    let before_document = (point - before.canvas.origin - before.canvas.pan) / before.canvas.zoom;
    drop(before);
    assert!(views.zoom_canvas_at(point, 1.5));
    let after = views.state.borrow();
    let after_document = (point - after.canvas.origin - after.canvas.pan) / after.canvas.zoom;
    assert!((after_document.x - before_document.x).abs() < 0.0001);
    assert!((after_document.y - before_document.y).abs() < 0.0001);
    assert_eq!(after.canvas.zoom, 1.5);
}
#[test]
fn drag_submits_once_on_release_and_keeps_snapshot_immutable() {
    let (views, mut scene, id) = canvas_fixture();
    let size = Vec2::new(600., 400.);
    scene.update(size, pointer(Vec2::new(40., 39.), true, false));
    views.drain_actions();
    scene.update(size, pointer(Vec2::new(55., 44.), false, false));
    let transient_ids = |scene: &eui::UiScene| {
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .transient
            .as_ref()
            .unwrap()
            .geometry()
            .unwrap()
            .nodes
            .values()
            .map(|node| node.widget)
            .collect::<Vec<_>>()
    };
    let first_ids = transient_ids(&scene);
    scene.update(size, pointer(Vec2::new(65., 54.), false, false));
    assert_eq!(
        transient_ids(&scene),
        first_ids,
        "subsequent drag moves retain the preview tree"
    );
    assert!(views.drain_actions().is_empty());
    let original = *views
        .state
        .borrow()
        .document
        .as_ref()
        .unwrap()
        .layout(id)
        .unwrap();
    scene.update(size, pointer(Vec2::new(65., 54.), false, true));
    let actions = views.drain_actions();
    assert_eq!(actions.len(), 1);
    assert!(
        matches!(&actions[0],UiAuthorAction::SetSlot{node,revision:7,generation:Some(_),slot:StoredSlot::Anchor{x:StoredAnchorAxis::Point{offset:25.,..},y:StoredAnchorAxis::Point{offset:15.,..},..}} if *node==id)
    );
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .transient
            .is_some(),
        "keep the committed preview visible until the ProjectSession result arrives"
    );
    scene.update(size, pointer(Vec2::new(65., 54.), false, true));
    assert!(views.drain_actions().is_empty());
    assert_eq!(
        *views
            .state
            .borrow()
            .document
            .as_ref()
            .unwrap()
            .layout(id)
            .unwrap(),
        original
    );
}
#[test]
fn escape_and_readonly_cancel_drag_without_commit() {
    for cancel in [true, false] {
        let (views, mut scene, _) = canvas_fixture();
        let size = Vec2::new(600., 400.);
        scene.update(size, pointer(Vec2::new(40., 39.), true, false));
        views.drain_actions();
        scene.update(size, pointer(Vec2::new(65., 54.), false, false));
        if cancel {
            scene.update(
                size,
                eui::UiInput {
                    cancel: true,
                    ..Default::default()
                },
            );
        } else {
            views.set_read_only(true);
        }
        scene.update(size, pointer(Vec2::new(65., 54.), false, true));
        assert!(views.drain_actions().is_empty());
    }
}
#[test]
fn clean_canvas_reuses_second_frame_and_unchanged_setters_do_not_invalidate() {
    let (views, mut scene, _) = canvas_fixture();
    let size = Vec2::new(600., 400.);
    scene.update(size, eui::UiInput::default());
    views.set_selection(None);
    views.set_read_only(false);
    views.set_busy(false);
    views.set_error(None);
    views.invalidate_changed_views(&mut scene);
    let frame = scene.update(size, eui::UiInput::default());
    assert!(!frame.mesh_changed);
    assert_eq!(frame.timings.layout_passes, 0);
    views.set_busy(true);
    assert!(scene.root().is_dirty());
    views.invalidate_changed_views(&mut scene);
    let changed = scene.update(size, eui::UiInput::default());
    assert!(changed.mesh_changed);
    assert!(!scene.update(size, eui::UiInput::default()).mesh_changed);
}
#[test]
fn preview_and_transient_use_host_resources() {
    let (views, mut scene, _) = canvas_fixture();
    let font = scene.font_atlas();
    let images = scene.image_atlas();
    views.set_resources(font.clone(), images.clone());
    {
        let s = views.state.borrow();
        let p = s.preview.as_ref().unwrap();
        assert!(Rc::ptr_eq(&font, &p.scene().font_atlas()));
        assert!(Rc::ptr_eq(&images, &p.scene().image_atlas()));
    }
    let epoch = views.state.borrow().epoch;
    views.set_resources(font.clone(), images.clone());
    assert_eq!(epoch, views.state.borrow().epoch);
    let size = Vec2::new(600., 400.);
    scene.update(size, pointer(Vec2::new(40., 39.), true, false));
    scene.update(size, pointer(Vec2::new(65., 54.), false, false));
    let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
    let p = view.transient.as_ref().unwrap();
    assert!(Rc::ptr_eq(&font, &p.scene().font_atlas()));
    assert!(Rc::ptr_eq(&images, &p.scene().image_atlas()));
}
#[test]
fn root_exposes_content_properties_without_incoming_slot() {
    let (views, _, _) = canvas_fixture();
    let root = views.state.borrow().document.as_ref().unwrap().root;
    views.set_selection(Some(root));
    let rows = inspector_fields(&views.state.borrow());
    let labels: Vec<_> = rows.iter().map(|(label, _)| label.as_str()).collect();
    assert_eq!(
        labels,
        ["名称", "文本", "可见", "控件配置与外观", "内容边距", "离屏表面"]
    );
    assert_eq!(
        property_edit("可见", "false"),
        Some(("visible".into(), cell_semantics::SemanticValue::Bool(false)))
    );
    assert!(property_edit("可见", "maybe").is_none());
}
#[test]
fn preview_animation_ticks_preserve_pointer_position_and_press_state() {
    let (views, mut scene, _) = canvas_fixture();
    views.state.borrow_mut().mode = UiAuthorMode::Preview;
    let size = Vec2::new(600., 400.);
    scene.update(size, pointer(Vec2::new(40., 39.), true, false));
    let expected = views.state.borrow().preview_input.pointer.unwrap();
    assert!(expected.pressed);
    scene
        .root_mut()
        .as_any_mut()
        .downcast_mut::<AuthorView>()
        .unwrap()
        .update_frame(0.016, eui::MotionTheme::default());
    let after = views.state.borrow().preview_input.pointer.unwrap();
    assert_eq!(expected.position, after.position);
    assert!(after.pressed);
    assert!(!after.released);
    scene.update(size, pointer(Vec2::new(40., 39.), false, true));
    assert!(!views.state.borrow().preview_input.pointer.unwrap().pressed);
}
#[test]
fn switching_preview_back_to_design_clears_preview_input_and_restores_picking() {
    let (views, mut scene, id) = canvas_fixture();
    let size = Vec2::new(600., 400.);
    assert!(views.activate_titlebar_mode(UiAuthorMode::Preview));
    scene.update(size, pointer(Vec2::new(40., 39.), true, false));
    scene.update(size, pointer(Vec2::new(40., 39.), false, true));
    assert!(views.state.borrow().preview_input.pointer.is_some());
    assert!(views.activate_titlebar_mode(UiAuthorMode::Design));
    assert_eq!(views.state.borrow().mode, UiAuthorMode::Design);
    assert!(!views.state.borrow().preview_input.focused);
    assert!(views.state.borrow().preview_input.pointer.is_none());
    views.set_selection(None);
    scene.update(size, pointer(Vec2::new(40., 39.), true, false));
    assert_eq!(views.state.borrow().selected, Some(id));
}
#[test]
fn preview_mode_switch_preserves_mode_relative_view_offset() {
    for zoom in [0.1, 1., 2.] {
        let (views, mut scene, _) = canvas_fixture();
        scene.update(Vec2::new(600., 400.), Default::default());
        assert!(views.set_zoom_factor(zoom));
        scene.update(
            Vec2::new(600., 400.),
            UiInput {
                pointer: Some(eui::PointerState {
                    position: Vec2::new(300., 200.),
                    ..Default::default()
                }),
                scroll_delta: Vec2::new(-18., 12.),
                ..Default::default()
            },
        );
        let (bounds, design_pan, scale) = views.preview_canvas_transform();
        let geometry = views.geometry_generation();
        let original = views.state.borrow().document.clone().unwrap();
        for _ in 0..20 {
            views.activate_titlebar_mode(UiAuthorMode::Preview);
            let (_, pan, current_scale) = views.preview_canvas_transform();
            assert!((pan - (design_pan - Vec2::splat(24.))).length() < 0.0001);
            assert_eq!(current_scale, scale);
            views.activate_titlebar_mode(UiAuthorMode::Preview);
            assert_eq!(views.preview_canvas_transform().1, pan);
            views.activate_titlebar_mode(UiAuthorMode::Design);
            let (current_bounds, pan, current_scale) = views.preview_canvas_transform();
            assert_eq!(current_bounds, bounds);
            assert!((pan - design_pan).length() < 0.0001);
            assert_eq!(current_scale, scale);
            views.activate_titlebar_mode(UiAuthorMode::Design);
            assert_eq!(views.preview_canvas_transform().1, pan);
        }
        assert!(!views.pan_inertia_active());
        assert_eq!(views.geometry_generation(), geometry);
        assert_eq!(views.state.borrow().revision, 7);
        assert!(Arc::ptr_eq(
            &original,
            views.state.borrow().document.as_ref().unwrap()
        ));
        assert!(views.drain_actions().is_empty());
    }
}

#[test]
fn preview_fit_returns_to_design_below_the_rulers() {
    let views = UiAuthorViews::new();
    let mut scene = eui::UiScene::from_boxed(views.canvas_widget());
    scene.update(Vec2::new(600., 400.), Default::default());
    assert_eq!(views.preview_canvas_transform().1, Vec2::splat(24.));
    views.activate_titlebar_mode(UiAuthorMode::Preview);
    assert!(views.fit_canvas());
    assert_eq!(views.preview_canvas_transform().1, Vec2::ZERO);
    assert_eq!(views.zoom_factor(), 1.);
    views.activate_titlebar_mode(UiAuthorMode::Design);
    assert_eq!(views.preview_canvas_transform().1, Vec2::splat(24.));
    assert_eq!(views.zoom_factor(), 1.);
}

#[test]
fn preview_mode_round_trip_cancels_the_previous_author_drag() {
    let (views, mut scene, _) = canvas_fixture();
    let size = Vec2::new(600., 400.);
    scene.update(size, pointer(Vec2::new(40., 39.), true, false));
    views.drain_actions();
    scene.update(size, pointer(Vec2::new(65., 54.), false, false));
    views.activate_titlebar_mode(UiAuthorMode::Preview);
    views.activate_titlebar_mode(UiAuthorMode::Design);
    scene.update(size, pointer(Vec2::new(65., 54.), false, true));
    assert!(views.drain_actions().is_empty());
    assert_eq!(views.state.borrow().revision, 7);
}

#[test]
fn titlebar_mode_is_document_local_and_preserves_author_state() {
    let (first, _, _) = canvas_fixture();
    let (second, _, _) = canvas_fixture();
    let original = first.state.borrow().document.clone().unwrap();
    let revision = first.state.borrow().revision;
    let epoch = first.state.borrow().epoch;
    first.set_read_only(true);
    first.set_busy(true);
    assert!(first.activate_titlebar_mode(UiAuthorMode::Preview));
    assert_eq!(first.mode(), UiAuthorMode::Preview);
    assert_eq!(second.mode(), UiAuthorMode::Design);
    assert!(first.state.borrow().epoch > epoch);
    assert!(second.activate_titlebar_mode(UiAuthorMode::Preview));
    assert!(first.activate_titlebar_mode(UiAuthorMode::Design));
    assert_eq!(first.mode(), UiAuthorMode::Design);
    assert_eq!(second.mode(), UiAuthorMode::Preview);
    assert_eq!(first.state.borrow().revision, revision);
    assert!(Arc::ptr_eq(
        &original,
        first.state.borrow().document.as_ref().unwrap()
    ));
    assert!(first.drain_actions().is_empty());
    assert!(second.drain_actions().is_empty());
}

#[test]
fn titlebar_design_mode_rejects_previous_preview_clipboard_session() {
    let (views, mut scene, _) = text_preview_fixture();
    let request = preview_command(&views, &mut scene, eui::UiCommand::Paste)
        .clipboard_requests
        .remove(0);
    let before = views.state.borrow().epoch;
    assert!(views.activate_titlebar_mode(UiAuthorMode::Design));
    assert!(!views.state.borrow().preview_input.focused);
    assert!(views.state.borrow().preview_input.pointer.is_none());
    assert!(views.state.borrow().epoch > before);
    assert!(!views.complete_clipboard(request.completion(Ok(Some("old preview".into())))));
    assert!(views.drain_actions().is_empty());
}

#[test]
fn titlebar_save_uses_current_revision_and_respects_author_write_access() {
    let (views, _, _) = canvas_fixture();
    let original = views.state.borrow().document.clone().unwrap();
    let root = original.root;
    let revision = views.state.borrow().revision;
    assert!(views.activate_titlebar_action(UiAuthorToolbarAction::Save));
    assert!(matches!(views.drain_actions().as_slice(),
        [UiAuthorAction::Save { root: saved_root, revision: saved_revision }]
        if *saved_root == root && *saved_revision == revision));
    views.set_read_only(true);
    assert!(!views.toolbar_state().save_enabled);
    assert!(!views.activate_titlebar_action(UiAuthorToolbarAction::Save));
    views.set_read_only(false);
    views.set_busy(true);
    assert!(!views.toolbar_state().save_enabled);
    assert!(!views.activate_titlebar_action(UiAuthorToolbarAction::Save));
    views.set_busy(false);
    assert!(views.toolbar_state().save_enabled);
    assert!(views.drain_actions().is_empty());
    assert_eq!(views.state.borrow().revision, revision);
    assert!(Arc::ptr_eq(
        &original,
        views.state.borrow().document.as_ref().unwrap()
    ));
}

#[test]
fn titlebar_view_tools_reuse_original_state_without_author_commands() {
    let (views, _, _) = canvas_fixture();
    let original = views.state.borrow().document.clone().unwrap();
    let revision = views.state.borrow().revision;
    let geometry = views.geometry_generation();
    assert_eq!(views.toolbar_state().canvas_size_label, "800×600 ▾");
    let initial_zoom = views.state.borrow().canvas.zoom;
    assert!(views.activate_titlebar_action(UiAuthorToolbarAction::ZoomOut));
    assert_eq!(views.state.borrow().canvas.zoom, initial_zoom / 1.25);
    assert_eq!(views.geometry_generation(), geometry);
    assert!(views.activate_titlebar_action(UiAuthorToolbarAction::ZoomIn));
    assert_eq!(views.state.borrow().canvas.zoom, initial_zoom);
    assert!(views.activate_titlebar_action(UiAuthorToolbarAction::CycleCanvasSize));
    assert_eq!(views.toolbar_state().canvas_size_label, "1024×768 ▾");
    assert_ne!(views.geometry_generation(), geometry);
    assert!(views.drain_actions().is_empty());
    assert_eq!(views.state.borrow().revision, revision);
    assert!(Arc::ptr_eq(
        &original,
        views.state.borrow().document.as_ref().unwrap()
    ));
}

#[test]
fn fit_canvas_keeps_the_whole_frame_below_design_rulers() {
    for mode in [UiAuthorMode::Design, UiAuthorMode::Preview] {
        for fixed in [false, true] {
            let views = UiAuthorViews::new();
            let original = Arc::new(LayoutDocument::new(
                "Fit rulers",
                ui_editor::layout_document::UiLayoutNode::new("AnchorPanel"),
            ));
            views.set_document(Some(original.clone()), 31);
            let mut scene = eui::UiScene::from_boxed(views.canvas_widget());
            views.activate_titlebar_mode(mode);
            scene.update(Vec2::new(600., 400.), Default::default());
            if fixed {
                views.activate_titlebar_action(UiAuthorToolbarAction::CycleCanvasSize);
            }
            for size in [
                Vec2::new(600., 400.),
                Vec2::new(390., 844.),
                Vec2::new(60., 60.),
                Vec2::new(24.5, 24.5),
            ] {
                scene.update(size, Default::default());
                let before = views.geometry_generation();
                assert!(views.fit_canvas());
                let state = views.state.borrow();
                let inset = if mode == UiAuthorMode::Design {
                    24.
                } else {
                    0.
                };
                let client_min = Vec2::new(inset, inset);
                let frame_min = state.canvas.pan;
                let frame_max = state.canvas.pan + state.canvas.viewport * state.canvas.zoom;
                assert!(frame_min.x >= client_min.x - 0.001);
                assert!(frame_min.y >= client_min.y - 0.001);
                assert!(frame_max.x <= size.x + 0.001);
                assert!(frame_max.y <= size.y + 0.001);
                assert!(
                    ((frame_min + frame_max) * 0.5 - (client_min + size) * 0.5).length()
                        < 0.001
                );
                assert_eq!(views.geometry_generation(), before);
                assert_eq!(state.revision, 31);
                assert!(Arc::ptr_eq(&original, state.document.as_ref().unwrap()));
                drop(state);
                assert!(views.drain_actions().is_empty());
            }
        }
    }
}

#[test]
fn fit_canvas_rejects_clients_covered_by_rulers_without_changing_the_view() {
    let (views, _, _) = canvas_fixture();
    let mut canvas = views.canvas_widget();
    for size in [Vec2::ZERO, Vec2::new(24., 400.), Vec2::new(400., 24.)] {
        canvas.layout(Vec2::new(91., 57.), size);
        let before = {
            let state = views.state.borrow();
            (
                state.canvas.pan,
                state.canvas.zoom,
                state.epoch,
                state.canvas.interaction_generation,
            )
        };
        assert!(!views.fit_canvas());
        let state = views.state.borrow();
        assert_eq!(
            (
                state.canvas.pan,
                state.canvas.zoom,
                state.epoch,
                state.canvas.interaction_generation
            ),
            before
        );
    }
    canvas.layout(Vec2::new(91., 57.), Vec2::new(600., 400.));
    assert!(views.fit_canvas());
    let state = views.state.borrow();
    assert_eq!(state.canvas.origin, Vec2::new(91., 57.));
    assert!(state.canvas.origin.x + state.canvas.pan.x >= 115.);
    assert!(state.canvas.origin.y + state.canvas.pan.y >= 81.);
}

#[test]
fn fullscreen_resize_only_invalidates_canvas_paint() {
    let views = UiAuthorViews::new();
    let document = LayoutDocument::new(
        "Host UI",
        ui_editor::layout_document::UiLayoutNode::new("AnchorPanel"),
    );
    views.set_document(Some(Arc::new(document)), 1);
    let mut scene = eui::UiScene::from_boxed(views.canvas_widget());
    let mut hierarchy = AuthorView::new(Kind::Hierarchy, views.state.clone());
    let mut palette = AuthorView::new(Kind::Palette, views.state.clone());
    hierarchy.mark_clean();
    palette.mark_clean();
    for size in [
        Vec2::new(650., 450.),
        Vec2::new(730., 450.),
        Vec2::new(730., 550.),
    ] {
        let frame = scene.update(size, Default::default());
        assert!(frame.mesh_changed);
        assert_eq!(views.state.borrow().canvas.viewport, size);
        assert!(!hierarchy.is_dirty());
        assert!(!palette.is_dirty());
    }
    views.set_busy(true);
    assert!(hierarchy.is_dirty());
    assert!(palette.is_dirty());
}

#[test]
fn fullscreen_host_resize_fills_root_without_author_change_or_automatic_zoom_reset() {
    let views = UiAuthorViews::new();
    let original = Arc::new(LayoutDocument::new(
        "Host UI",
        ui_editor::layout_document::UiLayoutNode::new("AnchorPanel"),
    ));
    views.set_document(Some(original.clone()), 31);
    let mut scene = eui::UiScene::from_boxed(views.canvas_widget());
    assert_eq!(views.canvas_size_mode(), UiCanvasSizeMode::Fullscreen);
    assert_eq!(views.toolbar_state().canvas_size_label, "全屏 ▾");
    for size in [Vec2::new(600., 400.), Vec2::new(900., 700.)] {
        scene.update(size, Default::default());
        let state = views.state.borrow();
        assert_eq!(state.canvas.viewport, size);
        assert_eq!(
            state.preview.as_ref().unwrap().scene().root().bounds(),
            Rect::from_min_max(Vec2::ZERO, size)
        );
        assert_eq!(state.canvas.pan, Vec2::splat(24.));
        assert_eq!(state.canvas.zoom, 1.);
    }
    assert!(views.set_zoom_factor(2.));
    scene.update(Vec2::new(750., 550.), Default::default());
    assert_eq!(views.zoom_factor(), 2.);
    assert!(views.fit_canvas());
    let fitted_zoom = (750.0_f32 - 24.) / 750.;
    let fitted_zoom = fitted_zoom.min((550. - 24.) / 550.);
    assert_eq!(views.zoom_factor(), fitted_zoom);
    assert_eq!(
        views.state.borrow().canvas.pan,
        Vec2::new(24., 24.)
            + (Vec2::new(726., 526.) - Vec2::new(750., 550.) * fitted_zoom) * 0.5
    );
    assert_eq!(views.state.borrow().revision, 31);
    assert!(Arc::ptr_eq(
        &original,
        views.state.borrow().document.as_ref().unwrap()
    ));
    assert!(views.drain_actions().is_empty());
}

#[test]
fn fullscreen_cycle_keeps_desktop_and_mobile_fixed_presets_then_restores_host_size() {
    let views = UiAuthorViews::new();
    let mut scene = eui::UiScene::from_boxed(views.canvas_widget());
    let size = Vec2::new(600., 400.);
    scene.update(size, Default::default());
    for expected in [
        Vec2::new(800., 600.),
        Vec2::new(1024., 768.),
        Vec2::new(390., 844.),
    ] {
        assert!(views.activate_titlebar_action(UiAuthorToolbarAction::CycleCanvasSize));
        assert_eq!(views.state.borrow().canvas.viewport, expected);
        assert_eq!(
            views.canvas_size_mode(),
            UiCanvasSizeMode::Fixed {
                width: expected.x as u32,
                height: expected.y as u32
            }
        );
        scene.update(Vec2::new(700., 500.), Default::default());
        assert_eq!(views.state.borrow().canvas.viewport, expected);
        assert!(views.fit_canvas());
        let state = views.state.borrow();
        assert!(state.canvas.pan.x >= 47.999 && state.canvas.pan.y >= 47.999);
        assert!(state.canvas.pan.x + state.canvas.viewport.x * state.canvas.zoom <= 676.001);
        assert!(state.canvas.pan.y + state.canvas.viewport.y * state.canvas.zoom <= 476.001);
    }
    assert!(views.activate_titlebar_action(UiAuthorToolbarAction::CycleCanvasSize));
    assert_eq!(views.canvas_size_mode(), UiCanvasSizeMode::Fullscreen);
    assert_eq!(views.state.borrow().canvas.viewport, Vec2::new(700., 500.));
    assert!(views.drain_actions().is_empty());
}

#[test]
fn absolute_zoom_anchors_center_and_can_replace_a_fit_below_ten_percent() {
    let (views, mut scene, _) = canvas_fixture();
    scene.update(Vec2::new(60., 60.), Default::default());
    assert!(views.fit_canvas());
    assert!(views.zoom_factor() < 0.1);
    let point = Vec2::new(30., 30.);
    let before = {
        let state = views.state.borrow();
        (point - state.canvas.pan) / state.canvas.zoom
    };
    assert!(views.set_zoom_factor(1.));
    assert_eq!(views.zoom_factor(), 1.);
    let state = views.state.borrow();
    let after = (point - state.canvas.pan) / state.canvas.zoom;
    assert!((after - before).length() < 0.001);
    let pan = state.canvas.pan;
    let epoch = state.epoch;
    drop(state);
    for bad in [f32::NAN, f32::INFINITY, 0., 0.09, 8.01] {
        assert!(!views.set_zoom_factor(bad));
        assert_eq!(views.zoom_factor(), 1.);
        assert_eq!(views.state.borrow().canvas.pan, pan);
        assert_eq!(views.state.borrow().epoch, epoch);
    }
    assert!(views.set_zoom_factor(8.));
    scene.update(Vec2::new(120., 90.), Default::default());
    assert_eq!(views.zoom_factor(), 8.);
    assert!(views.drain_actions().is_empty());
}

#[test]
fn manual_zoom_cancels_author_drag_candidate_without_submitting_it() {
    for zoom in [1.0, 1.5] {
        let (views, mut scene, _) = canvas_fixture();
        let size = Vec2::new(600., 400.);
        scene.update(size, pointer(Vec2::new(40., 39.), true, false));
        views.drain_actions();
        scene.update(size, pointer(Vec2::new(65., 54.), false, false));
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<AuthorView>()
                .unwrap()
                .interaction.drag()
                .is_some()
        );
        assert!(views.set_zoom_factor(zoom));
        views.invalidate_changed_views(&mut scene);
        scene.update(size, pointer(Vec2::new(65., 54.), false, true));
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<AuthorView>()
                .unwrap()
                .interaction.drag()
                .is_none()
        );
        assert!(views.drain_actions().is_empty());
        assert_eq!(views.state.borrow().revision, 7);
    }
}

fn inspector_lease(views: &UiAuthorViews) -> UiInspectorLease {
    let snapshot = views.inspector_snapshot().unwrap();
    UiInspectorLease {
        revision: snapshot.revision,
        selected: snapshot.selected,
        selected_nodes: snapshot.selected_nodes,
        geometry: snapshot.geometry,
    }
}

#[test]
fn realtime_canvas_repaint_keeps_the_author_state_clean() {
    let (views, mut host, _) = canvas_fixture();
    let viewport = Vec2::new(960., 720.);
    host.update(viewport, Default::default());
    let id = views.canvas_widget_id(&host).unwrap();
    let before = views.state.borrow().revision;

    assert!(views.request_canvas_repaint(&mut host));
    assert!(host.with_widget(id, |canvas| canvas.is_dirty()).unwrap());
    host.update(viewport, Default::default());
    assert!(!host.with_widget(id, |canvas| canvas.is_dirty()).unwrap());
    assert_eq!(views.state.borrow().revision, before);
    assert!(views.drain_actions().is_empty());
}

#[test]
fn render_surface_inspector_confirms_once_and_updates_the_embedded_scene_in_place() {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_project::{ProjectEditCursor, ProjectRevision};
    use cell_semantics::SemanticValue;
    const FIELD: &str = crate::inspector_schema::RENDER_SURFACE_FIELD;
    let (views, mut host, button) = canvas_fixture();
    let viewport = Vec2::new(960., 720.);
    host.set_surface_cache_enabled(false);
    host.update(viewport, Default::default());
    views.set_selection(Some(button));
    assert!(views.inspector_field(FIELD).is_none());
    let original = views.state.borrow().document.as_ref().unwrap().clone();
    views.set_selection(Some(original.root));
    let field = views.inspector_field(FIELD).unwrap();
    assert_eq!(field.value, "direct");
    assert!(!field.attribute.unwrap().resettable);
    assert!(
        views
            .submit_inspector_field(inspector_lease(&views), FIELD, "cached")
            .unwrap()
    );
    assert!(matches!(views.drain_actions().as_slice(),
        [UiAuthorAction::SetProperties { edits, revision: 7 }]
        if edits.len() == 1 && edits[0].node == original.root
        && edits[0].property == FIELD && edits[0].value == SemanticValue::Text("cached".into())));
    assert_eq!(views.inspector_field(FIELD).unwrap().value, "direct");
    assert!(host.surface_plans().is_empty());

    let before = original.nodes[&original.root].clone();
    drop(original);
    let mut after = before.clone();
    after
        .attributes
        .insert("render-surface".into(), "cached".into());
    let mut ids = SequenceIdGenerator::new(183_526_200);
    let cursor = ProjectEditCursor {
        session: ids.generate(),
        seq: 7,
    };
    let next = ProjectEditCursor { seq: 8, ..cursor };
    views.bind_author_cursor(Some(cursor));
    let receipt = crate::UiPropertyReceipt {
        project: ids.generate(),
        asset: ids.generate(),
        project_revision: ProjectRevision::new(7),
        before_revision: 7,
        after_revision: 8,
        before_cursor: cursor,
        after_cursor: next,
        nodes: vec![crate::UiPropertyNodePatch {
            before: before.clone(),
            after: after.clone(),
        }],
    };
    let inner_root = views
        .state
        .borrow()
        .preview
        .as_ref()
        .unwrap()
        .scene()
        .root()
        .id();
    assert!(views.apply_property_receipt(&receipt));
    views.invalidate_changed_views(&mut host);
    host.update(viewport, Default::default());
    assert!(
        host.surface_plans()
            .iter()
            .any(|plan| plan.owner == inner_root)
    );
    assert!(
        views
            .state
            .borrow()
            .preview
            .as_ref()
            .unwrap()
            .scene()
            .surface_plans()
            .is_empty()
    );
    assert_eq!(views.inspector_field(FIELD).unwrap().value, "cached");
    assert!(
        views
            .reset_inspector_attribute(inspector_lease(&views), FIELD)
            .unwrap()
    );
    assert!(matches!(views.drain_actions().as_slice(),
        [UiAuthorAction::SetProperties { edits, revision: 8 }]
        if edits.len() == 1 && edits[0].property == FIELD && edits[0].value == SemanticValue::Null));
    let clear = crate::UiPropertyReceipt {
        before_revision: 8,
        after_revision: 9,
        before_cursor: next,
        after_cursor: ProjectEditCursor { seq: 9, ..cursor },
        nodes: vec![crate::UiPropertyNodePatch {
            before: after,
            after: before,
        }],
        ..receipt
    };
    assert!(views.apply_property_receipt(&clear));
    views.invalidate_changed_views(&mut host);
    host.update(viewport, Default::default());
    assert!(host.surface_plans().is_empty());
    assert_eq!(
        views
            .state
            .borrow()
            .preview
            .as_ref()
            .unwrap()
            .scene()
            .root()
            .id(),
        inner_root
    );
    assert_eq!(views.inspector_field(FIELD).unwrap().value, "direct");
}

#[test]
fn single_leaf_attribute_preflights_without_cloning_the_layout() {
    use ui_editor::owning_working::{author_work_stats, reset_author_work_stats, stop_author_work_stats};
    let (views, _, button) = canvas_fixture();
    views.set_selection(Some(button));
    let lease = inspector_lease(&views);
    reset_author_work_stats();
    let result = views.submit_inspector_field(lease, "attribute.enabled", "false");
    let work = author_work_stats();
    stop_author_work_stats();
    assert!(result.unwrap());
    assert_eq!(work.full_layout_clones, 0);
    assert!(matches!(views.drain_actions().as_slice(),
        [UiAuthorAction::SetProperties { edits, .. }] if edits.len() == 1 && edits[0].node == button));
}

#[test]
fn typed_input_attributes_preserve_whitespace_and_confirm_current_read_only_without_mutation() {
    let (views, _, node) = canvas_fixture();
    let mut document = (**views.state.borrow().document.as_ref().unwrap()).clone();
    document.nodes.get_mut(&node).unwrap().tag = "TextInput".into();
    document
        .nodes
        .get_mut(&node)
        .unwrap()
        .attributes
        .insert("read-only".into(), "true".into());
    let original = Arc::new(document);
    views.set_document(Some(original.clone()), 10);
    views.set_selection(Some(node));
    assert!(
        views
            .submit_inspector_field(inspector_lease(&views), "attribute.read-only", "false")
            .unwrap()
    );
    let actions = views.drain_actions();
    let [
        UiAuthorAction::SetProperties {
            edits,
            revision: 10,
        },
    ] = actions.as_slice()
    else {
        panic!("one batch expected")
    };
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].property, "attribute.read-only");
    assert_eq!(
        edits[0].value,
        cell_semantics::SemanticValue::Text("false".into())
    );
    assert!(
        views
            .reset_inspector_attribute(inspector_lease(&views), "attribute.read-only")
            .unwrap()
    );
    assert!(matches!(views.drain_actions().as_slice(),
        [UiAuthorAction::SetProperties { edits, revision: 10 }]
        if edits.len() == 1 && edits[0].property == "attribute.read-only"
            && edits[0].value == cell_semantics::SemanticValue::Null));
    assert!(
        views
            .submit_inspector_field(
                inspector_lease(&views),
                "attribute.placeholder",
                "  多个值  "
            )
            .unwrap()
    );
    assert!(
        matches!(views.drain_actions().as_slice(), [UiAuthorAction::SetProperties { edits, .. }] if edits[0].value == cell_semantics::SemanticValue::Text("  多个值  ".into()))
    );
    assert!(
        !views
            .submit_inspector_field(inspector_lease(&views), "attribute.bind", "secret")
            .unwrap()
    );
    assert!(Arc::ptr_eq(
        &original,
        views.state.borrow().document.as_ref().unwrap()
    ));
    assert_eq!(views.state.borrow().revision, 10);
}

#[test]
fn common_multi_selection_attribute_is_one_batch_and_invalid_candidate_is_not_enqueued() {
    let (views, _, first) = canvas_fixture();
    let mut document = (**views.state.borrow().document.as_ref().unwrap()).clone();
    document.nodes.get_mut(&first).unwrap().tag = "Label".into();
    document
        .nodes
        .get_mut(&first)
        .unwrap()
        .attributes
        .insert("font-size".into(), "12".into());
    let mut other = ui_editor::layout_document::UiLayoutNode::new("Button");
    let second = other.id;
    other.attributes.insert("font-size".into(), "20".into());
    let slot = *document.layout(first).unwrap();
    document
        .nodes
        .get_mut(&document.root)
        .unwrap()
        .children
        .push(ui_editor::layout_document::ChildLink {
            public_slot: None,
            child: second,
            slot,
        });
    document.nodes.insert(second, other);
    let original = Arc::new(document);
    views.set_document(Some(original.clone()), 20);
    views.set_selections(Some(first), vec![first, second]);
    let fields = views.inspector_snapshot().unwrap().fields;
    assert!(
        fields
            .iter()
            .find(|field| field.key == "attribute.font-size")
            .unwrap()
            .mixed
    );
    assert!(!fields.iter().any(|field| field.key == "attribute.type"));
    assert!(
        views
            .submit_inspector_field(inspector_lease(&views), "attribute.font-size", "30")
            .unwrap()
    );
    assert!(
        matches!(views.drain_actions().as_slice(), [UiAuthorAction::SetProperties { edits, revision: 20 }] if edits.len() == 2 && edits.iter().all(|edit| edit.property == "attribute.font-size"))
    );
    assert!(
        views
            .submit_inspector_field(inspector_lease(&views), "attribute.font-size", "-2")
            .is_err()
    );
    assert!(views.drain_actions().is_empty());
    assert!(Arc::ptr_eq(
        &original,
        views.state.borrow().document.as_ref().unwrap()
    ));
}

#[test]
fn reset_reveals_css_source_and_theme_update_retains_preview_identity_and_author_revision() {
    let (views, _, node) = canvas_fixture();
    let mut document = (**views.state.borrow().document.as_ref().unwrap()).clone();
    document.nodes.get_mut(&node).unwrap().tag = "Label".into();
    document.nodes.get_mut(&node).unwrap().text = "Theme".into();
    document
        .nodes
        .get_mut(&node)
        .unwrap()
        .attributes
        .insert("font-size".into(), "34".into());
    document.stylesheet = "Label { font-size: 21; color: token(color.text); }".into();
    views.set_document(Some(Arc::new(document.clone())), 30);
    views.set_selection(Some(node));
    assert!(
        views
            .reset_inspector_attribute(inspector_lease(&views), "attribute.font-size")
            .unwrap()
    );
    assert!(
        matches!(views.drain_actions().as_slice(), [UiAuthorAction::SetProperties { edits, .. }] if edits[0].value == cell_semantics::SemanticValue::Null)
    );
    document
        .nodes
        .get_mut(&node)
        .unwrap()
        .attributes
        .remove("font-size");
    let original = Arc::new(document);
    views.set_document(Some(original.clone()), 31);
    views.set_selection(Some(node));
    let field = views
        .inspector_snapshot()
        .unwrap()
        .fields
        .into_iter()
        .find(|field| field.key == "attribute.font-size")
        .unwrap();
    assert_eq!(field.value, "21");
    assert_eq!(
        field.attribute.unwrap().source,
        crate::inspector_schema::UiInspectorValueSource::CssLiteral
    );
    let (widget, generation) = {
        let state = views.state.borrow();
        let geometry = state.preview.as_ref().unwrap().geometry().unwrap();
        (geometry.nodes[&node].widget, geometry.generation)
    };
    assert!(views.set_theme(eui::Theme::light()).unwrap());
    let state = views.state.borrow();
    let preview = state.preview.as_ref().unwrap();
    assert_eq!(preview.geometry().unwrap().nodes[&node].widget, widget);
    assert!(
        preview
            .geometry()
            .unwrap()
            .generation
            .same_instance(generation)
    );
    preview
        .scene()
        .with_widget(widget, |widget| {
            let label = widget.as_any().downcast_ref::<eui::Label>().unwrap();
            assert_eq!(label.style().font_size, 21.);
            assert_eq!(label.style().text_color, eui::Theme::light().palette.text);
        })
        .unwrap();
    assert_eq!(state.revision, 31);
    assert!(Arc::ptr_eq(&original, state.document.as_ref().unwrap()));
    drop(state);
    assert!(views.drain_actions().is_empty());
}

#[test]
fn canvas_uses_full_origin_independent_of_floating_toolbar() {
    let (views, _, _) = canvas_fixture();
    let mut canvas = AuthorView::new(Kind::Canvas, views.state.clone());
    canvas.arrange_in_slot(Rect::from_min_max(
        Vec2::new(20., 50.),
        Vec2::new(620., 450.),
    ));
    let state = views.state.borrow();
    assert_eq!(
        canvas.point(canvas.bounds.min + state.canvas.pan, &state),
        Vec2::ZERO
    );
    assert_eq!(state.canvas.origin, canvas.bounds.min);
}

#[test]
fn viewport_preset_arranges_preview_and_invalidates_drag_lease_without_document_edit() {
    let (views, mut scene, id) = canvas_fixture();
    let size = Vec2::new(600., 400.);
    let old = views.geometry_generation().unwrap();
    let original = views.state.borrow().document.clone().unwrap();
    scene.update(size, pointer(Vec2::new(40., 39.), true, false));
    views.drain_actions();
    scene.update(size, pointer(Vec2::new(65., 54.), false, false));
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.drag()
            .is_some()
    );
    assert!(views.activate_titlebar_action(UiAuthorToolbarAction::CycleCanvasSize));
    views.invalidate_changed_views(&mut scene);
    scene.update(size, eui::UiInput::default());
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.drag()
            .is_none()
    );
    assert_ne!(views.geometry_generation(), Some(old));
    {
        let s = views.state.borrow();
        assert_eq!(s.canvas.viewport, Vec2::new(1024., 768.));
        assert_eq!(
            s.preview.as_ref().unwrap().geometry().unwrap().viewport,
            s.canvas.viewport
        );
        assert!(Arc::ptr_eq(&original, s.document.as_ref().unwrap()));
        assert_eq!(s.document.as_ref().unwrap().layout(id), original.layout(id));
    }
    assert!(views.drain_actions().is_empty());
    let lease = views.geometry_generation();
    assert!(views.activate_titlebar_action(UiAuthorToolbarAction::ZoomIn));
    assert_eq!(views.geometry_generation(), lease);
    assert_eq!(views.state.borrow().canvas.viewport, Vec2::new(1024., 768.));
}
#[test]
fn rebinding_existing_sidebar_source_keeps_layout_mesh_and_identity_clean() {
    for kind in [Kind::Hierarchy, Kind::Palette] {
        let (views, _, _) = canvas_fixture();
        let view = AuthorView::new(kind, views.state.clone());
        let id = view.id;
        let mut scene = eui::UiScene::new(view);
        let size = Vec2::new(400., 600.);
        scene.update(size, Default::default());
        for _ in 0..3 {
            views.rebind_sidebars(&mut scene, &[id]);
            let frame = scene.update(size, Default::default());
            assert_eq!(
                frame.timings.layout_passes, 0,
                "same source sidebar must not request layout"
            );
            assert!(
                !frame.mesh_changed,
                "same source sidebar must not invalidate mesh"
            );
            assert_eq!(
                frame.timings.tree_nodes_visited, 0,
                "same source binding must not invalidate the structural index or rescan the tree"
            );
            scene
                .with_widget(id, |widget| {
                    assert!(Rc::ptr_eq(
                        &widget.as_any().downcast_ref::<AuthorView>().unwrap().state,
                        &views.state
                    ))
                })
                .unwrap();
        }
    }
}
#[test]
fn palette_is_a_separate_accessible_view_and_rebind_discards_old_input() {
    let (views, _, _) = canvas_fixture();
    let palette = AuthorView::new(Kind::Palette, views.state.clone());
    let hierarchy = AuthorView::new(Kind::Hierarchy, views.state.clone());
    assert_eq!(palette.semantics_children().len(), 0);
    assert_eq!(
        hierarchy.semantics_children().len(),
        hierarchy.rows(&views.state.borrow()).len() + 3
    );
    let mut hierarchy = hierarchy;
    let id = hierarchy.id;
    hierarchy.keyboard_revision = Some(views.state.borrow().revision);
    let mut scene = eui::UiScene::new(hierarchy);
    let (next, _, _) = canvas_fixture();
    let old_palette_target = palette.palette_controls.as_ref().unwrap().id();
    let mut next_palette = AuthorView::new(Kind::Palette, next.state.clone());
    next_palette.id = palette.id;
    assert!(
        next_palette
            .perform_semantics_action(old_palette_target, &eui::SemanticsAction::Activate)
            .is_none()
    );
    next.rebind_sidebars(&mut scene, &[id]);
    scene
        .with_widget(id, |widget| {
            let view = widget.as_any().downcast_ref::<AuthorView>().unwrap();
            assert!(Rc::ptr_eq(&view.state, &next.state));
            assert!(view.keyboard_revision.is_none());
        })
        .unwrap();
    assert!(!views.state.borrow().chrome.view_ids.contains(&id));
    assert_eq!(
        next.state
            .borrow()
            .chrome
            .view_ids
            .iter()
            .filter(|candidate| **candidate == id)
            .count(),
        1
    );
    let canvas = next.canvas_widget();
    assert!(matches!(
        canvas.as_any().downcast_ref::<AuthorView>().unwrap().kind,
        Kind::Canvas
    ));
    assert!(Rc::ptr_eq(
        &canvas.as_any().downcast_ref::<AuthorView>().unwrap().state,
        &next.state
    ));
}

#[test]
fn palette_uses_author_registry_and_defaults_to_root() {
    let (views, _, _) = canvas_fixture();
    let root = views.state.borrow().document.as_ref().unwrap().root;
    assert_eq!(
        views.state.borrow().resources.palette,
        ui_editor::layout_document::author_widget_tags(
            &ui_editor::layout_document::author_registry()
        )
    );
    let mut scene = eui::UiScene::new(AuthorView::new(Kind::Palette, views.state.clone()));
    // 搜索框、插入目标提示条和首个 Collapse 标题下方的第一张卡片。
    scene.update(
        Vec2::new(260., 500.),
        pointer(Vec2::new(30., 114.), true, false),
    );
    scene.update(
        Vec2::new(260., 500.),
        pointer(Vec2::new(30., 114.), false, true),
    );
    assert!(
        matches!(views.drain_actions().as_slice(),[UiAuthorAction::Create{parent,..}] if *parent==root)
    );
}
#[test]
fn selection_tools_preserve_other_slots_and_exclude_descendant_moves() {
    let (views, _, id) = canvas_fixture();
    let root = views.state.borrow().document.as_ref().unwrap().root;
    views.set_selections(Some(id), vec![id, root]);
    let s = views.state.borrow();
    assert!(
        selected_move_roots(&s).is_empty(),
        "root selection cannot move the viewport root"
    );
    drop(s);
    views.set_selection(Some(id));
    let mut s = views.state.borrow_mut();
    AuthorView::select(
        &mut s,
        Some(root),
        eui::UiModifiers {
            shift: true,
            ..Default::default()
        },
    );
    assert_eq!(s.selected_nodes.len(), 2);
    AuthorView::select(
        &mut s,
        Some(root),
        eui::UiModifiers {
            command: true,
            ..Default::default()
        },
    );
    assert_eq!(s.selected_nodes, vec![id]);
    let original = *s.document.as_ref().unwrap().layout(id).unwrap();
    let changed = edit_field(original, "宽度", "50%").unwrap();
    if let (
        StoredSlot::Anchor {
            item: a,
            x: ax,
            y: ay,
            ..
        },
        StoredSlot::Anchor {
            item: b,
            x: bx,
            y: by,
            ..
        },
    ) = (original, changed)
    {
        assert_eq!(a.height, b.height);
        assert_eq!(a.margin, b.margin);
        assert_eq!((ax, ay), (bx, by));
    } else {
        panic!();
    }
}
#[test]
fn presets_and_unit_conversion_require_current_geometry_and_keep_rect() {
    let (views, _, id) = canvas_fixture();
    views.set_selection(Some(id));
    let mut s = views.state.borrow_mut();
    let lease = s.preview.as_ref().unwrap().geometry().unwrap().generation;
    let original = *s.document.as_ref().unwrap().layout(id).unwrap();
    for preset in [
        "左上",
        "上中",
        "右上",
        "左中",
        "居中",
        "右中",
        "左下",
        "下中",
        "右下",
        "横拉伸",
        "纵拉伸",
        "全拉伸",
    ] {
        assert!(
            lower_layout_tool(&s, "锚点预设", preset, Some(lease)).is_ok(),
            "{preset}"
        );
    }
    let percent = lower_layout_tool(&s, "宽度单位", "%", Some(lease)).unwrap()[0].1;
    assert!(
        matches!(percent, StoredSlot::Anchor { item: StoredItemLayout { width: StoredLength::Percent(v), .. }, .. } if (v - 0.125).abs() < 0.00001)
    );
    let auto = lower_layout_tool(&s, "宽度单位", "Auto", Some(lease)).unwrap()[0].1;
    assert!(matches!(
        auto,
        StoredSlot::Anchor {
            item: StoredItemLayout {
                width: StoredLength::Auto,
                ..
            },
            ..
        }
    ));
    assert!(lower_layout_tool(&s, "宽度单位", "%", None).is_err());
    cycle_viewport(&mut s);
    assert!(lower_layout_tool(&s, "锚点预设", "居中", Some(lease)).is_err());
    assert_eq!(*s.document.as_ref().unwrap().layout(id).unwrap(), original);
    s.read_only = true;
    let lease = s.preview.as_ref().unwrap().geometry().unwrap().generation;
    assert!(lower_layout_tool(&s, "宽度单位", "Auto", Some(lease)).is_err());
}
#[test]
fn multi_selection_field_edit_preserves_distinct_values_and_group_move_offsets_parent_once() {
    use ui_editor::layout_document::UiLayoutNode;
    let (views, _, id) = canvas_fixture();
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    let panel = UiLayoutNode::new("AnchorPanel");
    let parent = panel.id;
    doc.add_node(
        doc.root,
        1,
        panel,
        eui::AnchorSlot::default().into_stored(),
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    doc.reparent(
        id,
        parent,
        0,
        ui_editor::layout_document::ReparentLayout::Preserve,
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    views.set_document(Some(Arc::new(doc)), 8);
    views.set_selections(Some(id), vec![id, parent]);
    let s = views.state.borrow();
    let roots = selected_move_roots(&s);
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0].0, parent);
    let fields = inspector_fields(&s);
    assert_eq!(
        fields.iter().find(|(key, _)| key == "宽度").unwrap().1,
        "多个值"
    );
    let document = s.document.as_ref().unwrap();
    let edits: Vec<_> = s
        .selected_nodes
        .iter()
        .map(|node| {
            (
                *node,
                edit_field(*document.layout(*node).unwrap(), "宽度", "240px").unwrap(),
            )
        })
        .collect();
    for (node, slot) in edits {
        let before = document.layout(node).unwrap().item().unwrap();
        let after = slot.item().unwrap();
        assert_eq!(after.width, StoredLength::Pixels(240.));
        assert_eq!(after.height, before.height);
        assert_eq!(after.margin, before.margin);
    }
}
#[test]
fn keep_rect_stretch_rejects_overflow_and_reset_remains_explicit() {
    let (views, _, id) = canvas_fixture();
    views.set_selection(Some(id));
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    let mut slot = *doc.layout(id).unwrap();
    if let StoredSlot::Anchor { x, .. } = &mut slot {
        *x = StoredAnchorAxis::Point {
            at: 0.,
            offset: -20.,
        };
    }
    doc.set_layout(
        id,
        slot,
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    views.set_document(Some(Arc::new(doc)), 8);
    let mut s = views.state.borrow_mut();
    let lease = s.preview.as_ref().unwrap().geometry().unwrap().generation;
    assert!(lower_layout_tool(&s, "锚点预设", "全拉伸", Some(lease)).is_err());
    s.preset_keep_rect = false;
    assert!(lower_layout_tool(&s, "锚点预设", "全拉伸", Some(lease)).is_ok());
    s.canvas.viewport.x = 0.;
    let viewport = s.canvas.viewport;
    s.preview.as_mut().unwrap().arrange(viewport).unwrap();
    let lease = s.preview.as_ref().unwrap().geometry().unwrap().generation;
    assert!(lower_layout_tool(&s, "宽度单位", "%", Some(lease)).is_err());
    assert_eq!(*s.document.as_ref().unwrap().layout(id).unwrap(), slot);
}
#[test]
fn overlay_and_linear_units_use_real_layout_and_grow_is_not_silently_cleared() {
    for tag in ["OverlayPanel", "HBox", "VBox"] {
        let (views, _, id) = canvas_fixture();
        let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
        doc.nodes.get_mut(&doc.root).unwrap().tag = tag.into();
        let item = StoredItemLayout {
            width: StoredLength::Pixels(100.),
            height: StoredLength::Pixels(40.),
            ..Default::default()
        };
        let slot = if tag == "OverlayPanel" {
            StoredSlot::Overlay {
                item,
                horizontal: StoredAlign::Start,
                vertical: StoredAlign::Start,
            }
        } else {
            StoredSlot::Linear {
                item,
                grow: 0.,
                cross_align: StoredAlign::Start,
            }
        };
        doc.nodes.get_mut(&doc.root).unwrap().children[0].slot = slot;
        views.set_document(Some(Arc::new(doc)), 8);
        views.set_selection(Some(id));
        let s = views.state.borrow();
        assert!(s.error.is_none(), "{tag}: {:?}", s.error);
        let lease = s.preview.as_ref().unwrap().geometry().unwrap().generation;
        for key in ["宽度单位", "高度单位"] {
            let edits = lower_layout_tool(&s, key, "%", Some(lease))
                .unwrap_or_else(|error| panic!("{tag} {key}: {error}"));
            assert_eq!(edits.len(), 1);
        }
        assert!(lower_layout_tool(&s, "锚点预设", "居中", Some(lease)).is_err());
    }
    let (views, _, id) = canvas_fixture();
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    doc.nodes.get_mut(&doc.root).unwrap().tag = "HBox".into();
    doc.nodes.get_mut(&doc.root).unwrap().children[0].slot = StoredSlot::Linear {
        item: StoredItemLayout {
            width: StoredLength::Auto,
            height: StoredLength::Pixels(40.),
            ..Default::default()
        },
        grow: 1.,
        cross_align: StoredAlign::Start,
    };
    views.set_document(Some(Arc::new(doc)), 8);
    views.set_selection(Some(id));
    let s = views.state.borrow();
    let lease = s.preview.as_ref().unwrap().geometry().unwrap().generation;
    assert!(
        lower_layout_tool(&s, "宽度单位", "px", Some(lease))
            .unwrap_err()
            .contains("Grow")
    );
    assert!(lower_layout_tool(&s, "宽度单位", "Auto", Some(lease)).is_ok());
    assert!(matches!(
        s.document.as_ref().unwrap().layout(id).unwrap(),
        StoredSlot::Linear { grow: 1., .. }
    ));
}
#[test]
fn canvas_group_drag_submits_one_batch_and_keeps_document_immutable() {
    use ui_editor::layout_document::UiLayoutNode;
    let (views, mut scene, first) = canvas_fixture();
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    let node = UiLayoutNode::new("Button");
    let second = node.id;
    let second_slot = translated_slot(*doc.layout(first).unwrap(), Vec2::new(200., 0.));
    doc.add_node(
        doc.root,
        1,
        node,
        second_slot,
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    views.set_document(Some(Arc::new(doc)), 8);
    views.set_selections(Some(first), vec![first, second]);
    let size = Vec2::new(600., 400.);
    scene.update(size, pointer(Vec2::new(40., 39.), true, false));
    views.drain_actions();
    scene.update(size, pointer(Vec2::new(65., 54.), false, false));
    assert!(views.drain_actions().is_empty());
    scene.update(size, pointer(Vec2::new(65., 54.), false, true));
    let actions = views.drain_actions();
    let [
        UiAuthorAction::SetSlots {
            edits,
            revision: 8,
            generation: Some(_),
            ..
        },
    ] = actions.as_slice()
    else {
        panic!("{actions:?}");
    };
    assert_eq!(edits.len(), 2);
    let s = views.state.borrow();
    let doc = s.document.as_ref().unwrap();
    for (id, slot) in edits {
        assert_eq!(
            *slot,
            translated_slot(*doc.layout(*id).unwrap(), Vec2::new(25., 15.))
        );
    }
    assert_eq!(doc.layout(second), Some(&second_slot));
}
#[test]
fn dragging_selected_linear_descendant_moves_selected_ancestor_once() {
    use ui_editor::layout_document::{ReparentLayout, UiLayoutNode};
    let (views, mut scene, child) = canvas_fixture();
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    let node = UiLayoutNode::new("VBox");
    let parent = node.id;
    let slot = StoredSlot::Anchor {
        item: StoredItemLayout {
            width: StoredLength::Pixels(300.),
            height: StoredLength::Pixels(200.),
            ..Default::default()
        },
        x: Default::default(),
        y: Default::default(),
        pivot: [0., 0.],
    };
    doc.add_node(
        doc.root,
        1,
        node,
        slot,
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    let child_slot = StoredSlot::Linear {
        item: StoredItemLayout {
            width: StoredLength::Pixels(100.),
            height: StoredLength::Pixels(40.),
            ..Default::default()
        },
        grow: 0.,
        cross_align: StoredAlign::Start,
    };
    doc.reparent(
        child,
        parent,
        0,
        ReparentLayout::Explicit(child_slot),
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    views.set_document(Some(Arc::new(doc)), 8);
    views.set_selections(Some(child), vec![child, parent]);
    let size = Vec2::new(600., 400.);
    scene.update(size, pointer(Vec2::new(40., 39.), true, false));
    views.drain_actions();
    scene.update(size, pointer(Vec2::new(65., 54.), false, false));
    scene.update(size, pointer(Vec2::new(65., 54.), false, true));
    let actions = views.drain_actions();
    let [UiAuthorAction::SetSlots { edits, .. }] = actions.as_slice() else {
        panic!("{actions:?}");
    };
    assert_eq!(
        edits,
        &vec![(parent, translated_slot(slot, Vec2::new(25., 15.)))]
    );
    assert_eq!(
        views
            .state
            .borrow()
            .document
            .as_ref()
            .unwrap()
            .layout(child),
        Some(&child_slot)
    );
}
#[test]
fn remaining_slot_fields_validate_and_preserve_independent_values() {
    let item = StoredItemLayout {
        margin: [1., 2., 3., 4.],
        ..Default::default()
    };
    let grid = StoredSlot::Grid {
        row: 2,
        column: 3,
        item,
        horizontal: StoredAlign::End,
        vertical: StoredAlign::Center,
    };
    assert!(matches!(
        edit_field(grid, "行", "5"),
        Some(StoredSlot::Grid {
            row: 5,
            column: 3,
            horizontal: StoredAlign::End,
            vertical: StoredAlign::Center,
            ..
        })
    ));
    assert!(edit_field(grid, "列", "65536").is_none());
    assert!(edit_field(grid, "行", "-1").is_none());
    assert!(edit_field(grid, "水平对齐", "Center").is_some());
    let wrap = StoredSlot::Wrap { item };
    assert_eq!(
        edit_field(wrap, "宽度", "35%")
            .unwrap()
            .item()
            .unwrap()
            .margin,
        item.margin
    );
    let dock = StoredSlot::Dock {
        region: StoredDockRegion::Left,
        size: StoredDockSize::Pixels(100.),
        min_size: 20.,
        max_size: Some(300.),
        resizable: true,
        item,
        horizontal: StoredAlign::End,
        vertical: StoredAlign::Center,
    };
    assert!(matches!(
        edit_field(dock, "区域尺寸", "0.5fr"),
        Some(StoredSlot::Dock {
            size: StoredDockSize::Fraction(0.5),
            min_size: 20.,
            max_size: Some(300.),
            resizable: true,
            ..
        })
    ));
    assert!(edit_field(dock, "区域尺寸", "NaNfr").is_none());
    assert!(edit_field(dock, "区域最大尺寸", "10").is_none());
    let center = edit_field(dock, "停靠区域", "Center").unwrap();
    assert!(matches!(
        center,
        StoredSlot::Dock {
            region: StoredDockRegion::Center,
            size: StoredDockSize::Pixels(0.),
            min_size: 0.,
            max_size: None,
            resizable: false,
            ..
        }
    ));
    assert_eq!(center.item(), Some(item));
    assert!(
        !slot_field_specs(center)
            .iter()
            .any(|field| field.label == "区域尺寸")
    );
    for region in ["Top", "Bottom", "Left", "Right"] {
        let edge = edit_field(center, "停靠区域", region).unwrap();
        assert!(matches!(
            edge,
            StoredSlot::Dock {
                size: StoredDockSize::Pixels(120.),
                min_size: 0.,
                max_size: None,
                resizable: false,
                horizontal: StoredAlign::End,
                vertical: StoredAlign::Center,
                ..
            }
        ));
        assert_eq!(edge.item(), Some(item));
    }
    assert!(matches!(
        edit_field(dock, "停靠区域", "Right"),
        Some(StoredSlot::Dock {
            size: StoredDockSize::Pixels(100.),
            min_size: 20.,
            max_size: Some(300.),
            resizable: true,
            ..
        })
    ));
}

fn remaining_grid_document() -> (LayoutDocument, Vec<UiNodeId>) {
    use ui_editor::layout_document::UiLayoutNode;
    let mut root = UiLayoutNode::new("UniformGridPanel");
    root.attributes.insert("cell-size".into(), "200 100".into());
    root.attributes.insert("columns".into(), "2".into());
    let mut doc = LayoutDocument::new("Grid fields", root);
    let mut ids = Vec::new();
    for column in 0..2 {
        let id = doc
            .add_node(
                doc.root,
                column as usize,
                UiLayoutNode::new("Button"),
                StoredSlot::Grid {
                    row: 0,
                    column,
                    item: StoredItemLayout {
                        width: StoredLength::Pixels(80.),
                        height: StoredLength::Pixels(30.),
                        margin: [column as f32, 0., 0., 0.],
                        ..Default::default()
                    },
                    horizontal: if column == 0 {
                        StoredAlign::Start
                    } else {
                        StoredAlign::End
                    },
                    vertical: StoredAlign::Start,
                },
                &WidgetFactoryRegistry::new(),
                LayoutBudget::default(),
            )
            .unwrap();
        ids.push(id);
    }
    (doc, ids)
}

#[test]
fn grid_conversion_uses_cell_basis_and_rejects_auto_and_old_viewport() {
    let (doc, ids) = remaining_grid_document();
    let views = UiAuthorViews::new();
    views.set_document(Some(Arc::new(doc.clone())), 12);
    views.set_selection(Some(ids[0]));
    let mut canvas = views.canvas_widget();
    canvas.layout(Vec2::ZERO, Vec2::new(800., 600.));
    let lease = views.geometry_generation().unwrap();
    let edits = lower_layout_tool(&views.state.borrow(), "宽度单位", "%", Some(lease)).unwrap();
    assert_eq!(edits[0].1.item().unwrap().width, StoredLength::Percent(0.4));
    // 首次 Fullscreen 宿主尺寸为 800×600，因此第一个固定预设的几何相同；
    // 下一个预设才会改变实际宿主尺寸。
    cycle_viewport(&mut views.state.borrow_mut());
    cycle_viewport(&mut views.state.borrow_mut());
    assert!(lower_layout_tool(&views.state.borrow(), "宽度单位", "%", Some(lease)).is_err());
    let mut auto = doc;
    auto.nodes
        .get_mut(&auto.root)
        .unwrap()
        .attributes
        .remove("cell-size");
    views.set_document(Some(Arc::new(auto)), 13);
    let generation = views.geometry_generation();
    assert_eq!(
        lower_layout_tool(&views.state.borrow(), "宽度单位", "Auto", generation).unwrap()[0]
            .1
            .item()
            .unwrap()
            .width,
        StoredLength::Auto
    );
    assert_eq!(
        lower_layout_tool(&views.state.borrow(), "宽度单位", "px", generation).unwrap()[0]
            .1
            .item()
            .unwrap()
            .width,
        StoredLength::Pixels(80.)
    );
    assert!(lower_layout_tool(&views.state.borrow(), "宽度单位", "px", Some(lease)).is_err());
    assert!(lower_layout_tool(&views.state.borrow(), "宽度单位", "Auto", Some(lease)).is_err());
    assert!(
        lower_layout_tool(
            &views.state.borrow(),
            "宽度单位",
            "%",
            views.geometry_generation()
        )
        .is_err()
    );
}

#[test]
fn grid_canvas_requires_cell_coordinates_for_moves_but_supports_resize() {
    let (doc, ids) = remaining_grid_document();
    let views = UiAuthorViews::new();
    views.set_document(Some(Arc::new(doc)), 12);
    // 将测试控件置于可见客户区内，避开标尺覆盖区域。
    views.state.borrow_mut().canvas.pan = Vec2::new(24., 24.);
    let mut scene = eui::UiScene::new(AuthorView::new(Kind::Canvas, views.state.clone()));
    let size = Vec2::new(600., 400.);
    scene.update(size, eui::UiInput::default());
    let (bounds, origin) = {
        let state = views.state.borrow();
        (
            state.preview.as_ref().unwrap().geometry().unwrap().nodes[&ids[0]].actual_bounds,
            state.canvas.pan,
        )
    };
    assert_eq!(bounds.size(), Vec2::new(80., 30.));
    let interior = origin + bounds.min + Vec2::new(20., 10.);
    scene.update(size, pointer(interior, true, false));
    assert_eq!(views.state.borrow().selected, Some(ids[0]));
    views.drain_actions();
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.drag()
            .is_none()
    );
    scene.update(size, pointer(interior + Vec2::new(20., 10.), false, true));
    assert!(views.drain_actions().is_empty());
    let handle = origin + bounds.max - Vec2::new(1., 1.);
    scene.update(size, pointer(handle, true, false));
    assert_eq!(views.state.borrow().selected, Some(ids[0]));
    views.drain_actions();
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.drag()
            .is_some_and(|drag| drag.resize)
    );
    scene.update(size, pointer(handle + Vec2::new(10., 10.), false, false));
    scene.update(size, pointer(handle + Vec2::new(10., 10.), false, true));
    assert!(
        matches!(views.drain_actions().as_slice(), [UiAuthorAction::SetSlot { node, slot: StoredSlot::Grid { row: 0, column: 0, item: StoredItemLayout { width: StoredLength::Pixels(90.), height: StoredLength::Pixels(40.), .. }, .. }, .. }] if *node == ids[0])
    );
}
#[test]
fn dock_center_to_edge_default_remains_visible_in_real_preview() {
    use ui_editor::layout_document::UiLayoutNode;
    let registry = WidgetFactoryRegistry::new();
    for region in ["Top", "Bottom", "Left", "Right"] {
        let mut doc = LayoutDocument::new("Dock region edit", UiLayoutNode::new("DockPanel"));
        let slot = edit_field(
            StoredSlot::dock(StoredDockRegion::Center),
            "停靠区域",
            region,
        )
        .unwrap();
        let id = doc
            .add_node(
                doc.root,
                0,
                UiLayoutNode::new("Button"),
                slot,
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        let mut preview =
            LayoutPreview::build(&doc, 1, &registry, LayoutBudget::default()).unwrap();
        preview.arrange(Vec2::new(600., 400.)).unwrap();
        let geometry = &preview.geometry().unwrap().nodes[&id];
        assert!(geometry.visible);
        assert!(
            geometry.actual_bounds.width() > 0. && geometry.actual_bounds.height() > 0.,
            "{region}: {:?}",
            geometry.actual_bounds
        );
    }
}
#[test]
fn author_surface_is_orthogonal_and_cancels_only_canvas_draft() {
    let (views, mut scene, _) = canvas_fixture();
    let size = Vec2::new(600., 400.);
    scene.update(size, pointer(Vec2::new(40., 39.), true, false));
    views.drain_actions();
    scene.update(size, pointer(Vec2::new(55., 44.), false, false));
    assert!(views.has_unconfirmed_canvas_draft(&scene));
    let root = views.state.borrow().document.as_ref().unwrap().root;
    views
        .state
        .borrow_mut()
        .actions
        .push(UiAuthorAction::Save { root, revision: 7 });
    assert!(views.set_surface(UiAuthorSurface::Logic));
    views.cancel_canvas_drafts(&mut scene);
    assert!(!views.has_unconfirmed_canvas_draft(&scene));
    assert_eq!(views.mode(), UiAuthorMode::Design);
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::Save { revision: 7, .. }]
    ));
    assert_eq!(views.inspector_snapshot().unwrap().revision, 7);
    scene.update(size, pointer(Vec2::new(65., 54.), false, true));
    scene.update(size, pointer(Vec2::new(40., 39.), true, false));
    assert!(!views.has_unconfirmed_canvas_draft(&scene));
    assert!(views.drain_actions().is_empty());
    assert!(hierarchy_command(&views.state.borrow(), 0).is_none());
    assert!(palette_command(&views.state.borrow(), 0).is_none());
    views.activate_titlebar_mode(UiAuthorMode::Preview);
    assert_eq!(views.surface(), UiAuthorSurface::Logic);
    assert!(views.set_surface(UiAuthorSurface::Layout));
    assert_eq!(views.mode(), UiAuthorMode::Preview);
    assert!(views.drain_actions().is_empty());
}

#[test]
fn behavior_entries_use_domain_widget_capabilities() {
    use ui_editor::layout_document::UiLayoutNode;
    for (tag, expected) in [
        ("Button", vec!["ui.activate"]),
        ("TextInput", vec!["ui.value_changed", "ui.submitted"]),
        ("Label", vec![]),
    ] {
        let root = UiLayoutNode::new(tag);
        let id = root.id;
        let document = LayoutDocument::new("capabilities", root);
        let events = behavior_events(&document, Some(id));
        assert_eq!(
            events
                .iter()
                .map(|event| event.host_event.as_str())
                .collect::<Vec<_>>(),
            expected
        );
        let owner_events = behavior_events(&document, None);
        assert_eq!(
            owner_events
                .iter()
                .map(|event| event.host_event.as_str())
                .collect::<Vec<_>>(),
            vec!["ui.mount", "ui.unmount"]
        );
    }
}
#[test]
fn logic_surface_rejects_preview_input_and_automation_without_runtime_mutation() {
    use crate::author_preview::automation::PreviewAutomationTarget;
    let (views, mut scene, node) = text_preview_fixture();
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
    views.set_surface(UiAuthorSurface::Logic);
    assert!(
        views
            .perform_preview_automation(
                &target,
                eui::SemanticsAction::SetValue("wrong".into()),
                true
            )
            .is_err()
    );
    scene.update_with_event(
        Vec2::new(600., 400.),
        Default::default(),
        UiEventKind::Text(eui::UiTextEvent {
            text: "wrong".into(),
        }),
    );
    assert_eq!(preview_text(&views, node), "original");
    assert!(views.clipboard_context().is_none());
    assert!(views.drain_actions().is_empty());
    assert_eq!(views.mode(), UiAuthorMode::Preview);
}

#[test]
fn canvas_child_eight_handle_gizmo_resizes_edges_corners_and_outer_handle_area() {
    use ui_editor::layout_document::{ChildLink, UiLayoutNode};

    let make_canvas_fixture = || {
        let views = UiAuthorViews::new();
        {
            let mut state = views.state.borrow_mut();
            state.canvas.size_mode = UiCanvasSizeMode::Fixed {
                width: 800,
                height: 600,
            };
            state.canvas.pan = Vec2::new(24., 24.);
        }
        let mut doc = LayoutDocument::new("Canvas Gizmo", UiLayoutNode::new("Canvas"));
        let button = UiLayoutNode::new("Button");
        let id = button.id;
        doc.nodes
            .get_mut(&doc.root)
            .unwrap()
            .children
            .push(ChildLink {
                public_slot: None,
                child: id,
                slot: StoredSlot::Canvas {
                    x: 80.,
                    y: 60.,
                    width: StoredLength::Pixels(120.),
                    height: StoredLength::Pixels(44.),
                    z_index: 2,
                },
            });
        doc.nodes.insert(id, button);
        views.set_document(Some(Arc::new(doc)), 15);
        views.set_selection(Some(id));
        let mut scene = eui::UiScene::new(AuthorView::new(Kind::Canvas, views.state.clone()));
        let size = Vec2::new(600., 400.);
        scene.update(size, Default::default());
        views.drain_actions();
        (views, scene, id, size)
    };

    // 1. 悬停不同手柄时更新 hovered_resize_handle 并反馈对应缩放光标
    {
        let (views, mut scene, id, size) = make_canvas_fixture();
        let (bounds, origin) = {
            let state = views.state.borrow();
            (
                state.preview.as_ref().unwrap().geometry().unwrap().nodes[&id].actual_bounds,
                state.canvas.pan,
            )
        };
        let screen_bounds = Rect::from_min_max(origin + bounds.min, origin + bounds.max);
        for (handle, expected_cursor) in [
            (ResizeHandle::Right, eui::CursorIcon::EwResize),
            (ResizeHandle::Bottom, eui::CursorIcon::NsResize),
            (ResizeHandle::TopLeft, eui::CursorIcon::NwseResize),
            (ResizeHandle::TopRight, eui::CursorIcon::NeswResize),
        ] {
            let pos = handle.anchor_point(screen_bounds);
            let frame = scene.update(
                size,
                UiInput {
                    pointer: Some(eui::PointerState {
                        position: pos,
                        pressed: false,
                        released: false,
                    }),
                    ..Default::default()
                },
            );
            assert_eq!(
                scene
                    .root()
                    .as_any()
                    .downcast_ref::<AuthorView>()
                    .unwrap()
                    .hovered_resize_handle,
                Some(handle)
            );
            assert_eq!(frame.cursor_icon, Some(expected_cursor));
        }
    }

    // 2. 拖动右边中点仅修改宽度，保持位置与高度不变
    {
        let (views, mut scene, id, size) = make_canvas_fixture();
        let (bounds, origin) = {
            let state = views.state.borrow();
            (
                state.preview.as_ref().unwrap().geometry().unwrap().nodes[&id].actual_bounds,
                state.canvas.pan,
            )
        };
        let screen_bounds = Rect::from_min_max(origin + bounds.min, origin + bounds.max);
        let right_mid = ResizeHandle::Right.anchor_point(screen_bounds);
        scene.update(size, pointer(right_mid, true, false));
        scene.update(size, pointer(right_mid + Vec2::new(35., 18.), false, false));
        scene.update(size, pointer(right_mid + Vec2::new(35., 18.), false, true));
        assert!(matches!(
            views.drain_actions().as_slice(),
            [UiAuthorAction::SetSlot {
                node,
                slot: StoredSlot::Canvas {
                    x: 80.,
                    y: 60.,
                    width: StoredLength::Pixels(155.),
                    height: StoredLength::Pixels(44.),
                    z_index: 2,
                },
                ..
            }] if *node == id
        ));
    }

    // 3. 拖动下边中点仅修改高度，保持位置与宽度不变
    {
        let (views, mut scene, id, size) = make_canvas_fixture();
        let (bounds, origin) = {
            let state = views.state.borrow();
            (
                state.preview.as_ref().unwrap().geometry().unwrap().nodes[&id].actual_bounds,
                state.canvas.pan,
            )
        };
        let screen_bounds = Rect::from_min_max(origin + bounds.min, origin + bounds.max);
        let bottom_mid = ResizeHandle::Bottom.anchor_point(screen_bounds);
        scene.update(size, pointer(bottom_mid, true, false));
        scene.update(
            size,
            pointer(bottom_mid + Vec2::new(22., 26.), false, false),
        );
        scene.update(size, pointer(bottom_mid + Vec2::new(22., 26.), false, true));
        assert!(matches!(
            views.drain_actions().as_slice(),
            [UiAuthorAction::SetSlot {
                node,
                slot: StoredSlot::Canvas {
                    x: 80.,
                    y: 60.,
                    width: StoredLength::Pixels(120.),
                    height: StoredLength::Pixels(70.),
                    z_index: 2,
                },
                ..
            }] if *node == id
        ));
    }

    // 4. 拖动左边中点同步移动 x 并保持右边缘锚定
    {
        let (views, mut scene, id, size) = make_canvas_fixture();
        let (bounds, origin) = {
            let state = views.state.borrow();
            (
                state.preview.as_ref().unwrap().geometry().unwrap().nodes[&id].actual_bounds,
                state.canvas.pan,
            )
        };
        let screen_bounds = Rect::from_min_max(origin + bounds.min, origin + bounds.max);
        let left_mid = ResizeHandle::Left.anchor_point(screen_bounds);
        scene.update(size, pointer(left_mid, true, false));
        scene.update(size, pointer(left_mid + Vec2::new(-20., 9.), false, false));
        scene.update(size, pointer(left_mid + Vec2::new(-20., 9.), false, true));
        assert!(matches!(
            views.drain_actions().as_slice(),
            [UiAuthorAction::SetSlot {
                node,
                slot: StoredSlot::Canvas {
                    x: 60.,
                    y: 60.,
                    width: StoredLength::Pixels(140.),
                    height: StoredLength::Pixels(44.),
                    z_index: 2,
                },
                ..
            }] if *node == id
        ));
    }

    // 5. 拖动左上角手柄外侧区域不会取消选中，且同步调整 x/y/宽/高并锚定右下角
    {
        let (views, mut scene, id, size) = make_canvas_fixture();
        let (bounds, origin) = {
            let state = views.state.borrow();
            (
                state.preview.as_ref().unwrap().geometry().unwrap().nodes[&id].actual_bounds,
                state.canvas.pan,
            )
        };
        let screen_bounds = Rect::from_min_max(origin + bounds.min, origin + bounds.max);
        // 故意点在左上角控件边界外侧 3px 的手柄外半区
        let outer_top_left = ResizeHandle::TopLeft.anchor_point(screen_bounds) - Vec2::splat(3.);
        scene.update(size, pointer(outer_top_left, true, false));
        assert_eq!(views.state.borrow().selected, Some(id));
        scene.update(
            size,
            pointer(outer_top_left + Vec2::new(-15., -10.), false, false),
        );
        scene.update(
            size,
            pointer(outer_top_left + Vec2::new(-15., -10.), false, true),
        );
        assert!(matches!(
            views.drain_actions().as_slice(),
            [UiAuthorAction::SetSlot {
                node,
                slot: StoredSlot::Canvas {
                    x: 65.,
                    y: 50.,
                    width: StoredLength::Pixels(135.),
                    height: StoredLength::Pixels(54.),
                    z_index: 2,
                },
                ..
            }] if *node == id
        ));
    }
}

#[test]
fn canvas_drag_snaps_pixels_locks_axis_with_shift_bypasses_with_alt_and_aligns_guides() {
    use ui_editor::layout_document::UiLayoutNode;

    let (views, mut scene, first) = canvas_fixture();
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    let sibling = UiLayoutNode::new("Button");
    let sibling_id = sibling.id;
    doc.add_node(
        doc.root,
        1,
        sibling,
        StoredSlot::Anchor {
            item: StoredItemLayout {
                width: StoredLength::Pixels(100.),
                height: StoredLength::Pixels(40.),
                ..Default::default()
            },
            x: StoredAnchorAxis::Point {
                at: 0.,
                offset: 200.,
            },
            y: StoredAnchorAxis::Point {
                at: 0.,
                offset: 120.,
            },
            pivot: [0., 0.],
        },
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    views.set_document(Some(Arc::new(doc)), 8);
    views.set_selection(Some(first));
    let size = Vec2::new(600., 400.);
    scene.update(size, Default::default());

    let drag = {
        let state = views.state.borrow();
        let geo = state.preview.as_ref().unwrap().geometry().unwrap();
        let slot = *state.document.as_ref().unwrap().layout(first).unwrap();
        Drag {
            base: DragBaseline::new(
                first,
                &state,
                geo.generation,
                Vec2::ZERO,
                geo.nodes[&first].actual_bounds,
            ),
            selection: vec![first],
            slot,
            current: slot,
            resize: false,
            resize_handle: None,
            group: vec![(first, slot)],
            group_current: vec![(first, slot)],
        }
    };

    let state = views.state.borrow();
    // 1. 普通拖拽四舍五入到 1px 整数像素
    let (snapped, guides) = snap_drag_delta(&state, &drag, Vec2::new(14.6, 22.3), Default::default());
    assert_eq!(snapped, Vec2::new(15.0, 22.0));
    assert!(guides.is_empty());

    // 2. 按住 Alt 绕过吸附与参考线
    let (free, free_guides) = snap_drag_delta(
        &state,
        &drag,
        Vec2::new(198.4, 22.3),
        eui::UiModifiers {
            alt: true,
            ..Default::default()
        },
    );
    assert_eq!(free, Vec2::new(198.4, 22.3));
    assert!(free_guides.is_empty());

    // 3. 按住 Shift 锁定主轴方向
    let (axis_locked, _) = snap_drag_delta(
        &state,
        &drag,
        Vec2::new(33.2, 8.4),
        eui::UiModifiers {
            shift: true,
            ..Default::default()
        },
    );
    assert_eq!(axis_locked, Vec2::new(33.0, 0.0));

    // 4. 靠近兄弟节点左边缘 (x=200) 和顶边缘 (y=120) 时触发智能对齐吸附并产出两条参考线
    let (aligned, aligned_guides) = snap_drag_delta(
        &state,
        &drag,
        Vec2::new(197.0, 122.0),
        Default::default(),
    );
    assert_eq!(aligned, Vec2::new(200.0, 120.0));
    assert_eq!(aligned_guides.len(), 2);
    assert!(aligned_guides.iter().any(|g| g.axis == GuideAxis::Vertical && (g.pos - 200.0).abs() < 0.01));
    assert!(aligned_guides.iter().any(|g| g.axis == GuideAxis::Horizontal && (g.pos - 120.0).abs() < 0.01));
    let _ = sibling_id;
}

#[test]
fn canvas_arrow_keys_nudge_selected_anchor_and_canvas_nodes() {
    let (views, mut scene, node) = canvas_fixture();
    views.set_selection(Some(node));
    let size = Vec2::new(600., 400.);
    scene.update(size, Default::default());
    let canvas = views.canvas_widget_id(&scene).unwrap();
    scene.request_focus(canvas);
    scene.update(size, Default::default());
    views.drain_actions();

    // 普通方向键微调 1px
    scene.update_with_event(
        size,
        Default::default(),
        UiEventKind::Key(eui::UiKeyEvent {
            key: UiKey::ArrowRight,
            repeat_count: 1,
            modifiers: Default::default(),
        }),
    );
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::SetSlot {
            node: target,
            slot: StoredSlot::Anchor {
                x: StoredAnchorAxis::Point { offset: 1.0, .. },
                y: StoredAnchorAxis::Point { offset: 0.0, .. },
                ..
            },
            ..
        }] if *target == node
    ));

    // Shift + 方向键微调 10px
    scene.update_with_event(
        size,
        Default::default(),
        UiEventKind::Key(eui::UiKeyEvent {
            key: UiKey::ArrowDown,
            repeat_count: 1,
            modifiers: eui::UiModifiers {
                shift: true,
                ..Default::default()
            },
        }),
    );
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::SetSlot {
            node: target,
            slot: StoredSlot::Anchor {
                x: StoredAnchorAxis::Point { offset: 0.0, .. },
                y: StoredAnchorAxis::Point { offset: 10.0, .. },
                ..
            },
            ..
        }] if *target == node
    ));
}

#[test]
fn set_canvas_size_mode_switches_presets_directly() {
    let views = UiAuthorViews::new();
    let mut scene = eui::UiScene::from_boxed(views.canvas_widget());
    scene.update(Vec2::new(600., 400.), Default::default());
    assert_eq!(views.canvas_size_mode(), UiCanvasSizeMode::Fullscreen);

    let fhd = UiCanvasSizeMode::Fixed {
        width: 1920,
        height: 1080,
    };
    assert!(views.set_canvas_size_mode(fhd));
    assert_eq!(views.canvas_size_mode(), fhd);
    assert_eq!(views.state.borrow().canvas.viewport, Vec2::new(1920., 1080.));
    assert_eq!(views.toolbar_state().canvas_size_label, "1920×1080 ▾");
    // 重复设置同一模式返回 false 且不触发无谓变更
    assert!(!views.set_canvas_size_mode(fhd));

    let mobile = UiCanvasSizeMode::Fixed {
        width: 390,
        height: 844,
    };
    assert!(views.set_canvas_size_mode(mobile));
    assert_eq!(views.canvas_size_mode(), mobile);
    assert_eq!(views.state.borrow().canvas.viewport, Vec2::new(390., 844.));

    assert!(views.set_canvas_size_mode(UiCanvasSizeMode::Fullscreen));
    assert_eq!(views.canvas_size_mode(), UiCanvasSizeMode::Fullscreen);
    assert_eq!(views.state.borrow().canvas.viewport, Vec2::new(600., 400.));
    assert!(views.drain_actions().is_empty());
}

#[test]
fn canvas_marquee_selects_intersecting_children_supports_shift_additive_and_paint_only() {
    use ui_editor::layout_document::UiLayoutNode;

    let (views, mut scene, first) = canvas_fixture();
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    let second_node = UiLayoutNode::new("Button");
    let second = second_node.id;
    doc.add_node(
        doc.root,
        1,
        second_node,
        StoredSlot::Anchor {
            item: StoredItemLayout {
                width: StoredLength::Pixels(100.),
                height: StoredLength::Pixels(40.),
                ..Default::default()
            },
            x: StoredAnchorAxis::Point {
                at: 0.,
                offset: 160.,
            },
            y: StoredAnchorAxis::Point {
                at: 0.,
                offset: 60.,
            },
            pivot: [0., 0.],
        },
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    let third_node = UiLayoutNode::new("Button");
    let third = third_node.id;
    doc.add_node(
        doc.root,
        2,
        third_node,
        StoredSlot::Anchor {
            item: StoredItemLayout {
                width: StoredLength::Pixels(100.),
                height: StoredLength::Pixels(40.),
                ..Default::default()
            },
            x: StoredAnchorAxis::Point {
                at: 0.,
                offset: 400.,
            },
            y: StoredAnchorAxis::Point {
                at: 0.,
                offset: 200.,
            },
            pivot: [0., 0.],
        },
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    views.set_document(Some(Arc::new(doc)), 8);
    let size = Vec2::new(700., 500.);
    scene.update(size, Default::default());
    views.drain_actions();

    // pan = (24, 24), zoom = 1.0:
    // first: world (0..100, 0..40) -> screen (24..124, 24..64)
    // second: world (160..260, 60..100) -> screen (184..284, 84..124)
    // third: world (400..500, 200..240) -> screen (424..524, 224..264)
    // 在空白/根背景 (140, 30) 开始向右下拉框到 (220, 110)，仅覆盖 second；再从 (30, 80) 拉框到 (220, 35) 覆盖 first 和 second
    let start = Vec2::new(140., 30.);
    let end = Vec2::new(220., 110.);
    scene.update(size, pointer(start, true, false));
    views.drain_actions();
    let drag_frame = scene.update(size, pointer(end, false, false));
    assert_eq!(drag_frame.timings.layout_passes, 0);
    assert!(drag_frame.mesh_changed);
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.marquee()
            .is_some_and(|m| m.active)
    );
    scene.update(size, pointer(end, false, true));
    assert_eq!(views.state.borrow().selected_nodes, vec![second]);
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::SelectMany { nodes, .. }] if nodes == &[second]
    ));

    // Shift 加选框选：保留 second 并加选 third
    let shift_start = Vec2::new(380., 180.);
    let shift_end = Vec2::new(460., 250.);
    let shift_pointer = |pos: Vec2, down: bool, up: bool| eui::UiInput {
        pointer: Some(eui::PointerState {
            position: pos,
            pressed: !up,
            released: up,
        }),
        pointer_pressed: down,
        modifiers: eui::UiModifiers {
            shift: true,
            ..Default::default()
        },
        ..Default::default()
    };
    scene.update(size, shift_pointer(shift_start, true, false));
    views.drain_actions();
    scene.update(size, shift_pointer(shift_end, false, false));
    scene.update(size, shift_pointer(shift_end, false, true));
    let mut expected = vec![second, third];
    expected.sort();
    assert_eq!(views.state.borrow().selected_nodes, expected);

    // 反向框选（从 second 右下空白处拖向 first 内部）同时覆盖 first 与 second
    let rev_start = Vec2::new(295., 135.);
    let rev_end = Vec2::new(60., 45.);
    scene.update(size, pointer(rev_start, true, false));
    views.drain_actions();
    scene.update(size, pointer(rev_end, false, false));
    scene.update(size, pointer(rev_end, false, true));
    let mut expected_two = vec![first, second];
    expected_two.sort();
    assert_eq!(views.state.borrow().selected_nodes, expected_two);
}

#[test]
fn canvas_multi_selection_align_distribute_and_floating_bar_interaction() {
    use ui_editor::layout_document::UiLayoutNode;

    let (views, mut scene, first) = canvas_fixture();
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    // first: (0, 0), 100x40
    // second: (120, 60), 80x40
    // third: (360, 180), 100x40
    let second_node = UiLayoutNode::new("Button");
    let second = second_node.id;
    doc.add_node(
        doc.root,
        1,
        second_node,
        StoredSlot::Anchor {
            item: StoredItemLayout {
                width: StoredLength::Pixels(80.),
                height: StoredLength::Pixels(40.),
                ..Default::default()
            },
            x: StoredAnchorAxis::Point {
                at: 0.,
                offset: 120.,
            },
            y: StoredAnchorAxis::Point {
                at: 0.,
                offset: 60.,
            },
            pivot: [0., 0.],
        },
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    let third_node = UiLayoutNode::new("Button");
    let third = third_node.id;
    doc.add_node(
        doc.root,
        2,
        third_node,
        StoredSlot::Anchor {
            item: StoredItemLayout {
                width: StoredLength::Pixels(100.),
                height: StoredLength::Pixels(40.),
                ..Default::default()
            },
            x: StoredAnchorAxis::Point {
                at: 0.,
                offset: 360.,
            },
            y: StoredAnchorAxis::Point {
                at: 0.,
                offset: 180.,
            },
            pivot: [0., 0.],
        },
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    views.set_document(Some(Arc::new(doc)), 8);
    let size = Vec2::new(700., 500.);
    scene.update(size, Default::default());

    // 1. 单选时对齐不可用，悬浮栏不显示
    views.set_selection(Some(first));
    assert!(!views.align_selection(UiAlignOp::Left));
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .alignment_bar_layout(&views.state.borrow())
            .is_none()
    );

    // 2. 选中 2 个控件时支持对齐，不支持分布，悬浮栏显示 6 个对齐按钮
    views.set_selections(Some(first), vec![first, second]);
    assert!(!views.align_selection(UiAlignOp::DistributeH));
    {
        let (_, buttons) = scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .alignment_bar_layout(&views.state.borrow())
            .unwrap();
        assert_eq!(buttons.len(), 6);
    }

    // 3. 选中 3 个控件时支持分布，悬浮栏显示 8 个按钮
    views.set_selections(Some(first), vec![first, second, third]);
    let (_, buttons) = scene
        .root()
        .as_any()
        .downcast_ref::<AuthorView>()
        .unwrap()
        .alignment_bar_layout(&views.state.borrow())
        .unwrap();
    assert_eq!(buttons.len(), 8);

    // 验证水平等距分布：span = 460 - 0 = 460, total_w = 100 + 80 + 100 = 280, gap = 90
    // 期望 middle(second) x = 100 + 90 = 190
    assert!(views.align_selection(UiAlignOp::DistributeH));
    let actions = views.drain_actions();
    let [UiAuthorAction::SetSlots { edits, revision: 8, generation: Some(_) }] = actions.as_slice() else {
        panic!("expected single atomic SetSlots: {actions:?}");
    };
    let second_edit = edits.iter().find(|(id, _)| *id == second).unwrap().1;
    assert!(matches!(
        second_edit,
        StoredSlot::Anchor {
            x: StoredAnchorAxis::Point { offset, .. },
            y: StoredAnchorAxis::Point { offset: 60.0, .. },
            ..
        } if (offset - 190.0).abs() < 0.01
    ));

    // 验证垂直等距分布：span = 220 - 0 = 220, total_h = 120, gap = 50 -> second y = 40 + 50 = 90
    assert!(views.align_selection(UiAlignOp::DistributeV));
    let actions = views.drain_actions();
    let [UiAuthorAction::SetSlots { edits, .. }] = actions.as_slice() else {
        panic!("expected single atomic SetSlots: {actions:?}");
    };
    let second_edit = edits.iter().find(|(id, _)| *id == second).unwrap().1;
    assert!(matches!(
        second_edit,
        StoredSlot::Anchor {
            x: StoredAnchorAxis::Point { offset: 120.0, .. },
            y: StoredAnchorAxis::Point { offset, .. },
            ..
        } if (offset - 90.0).abs() < 0.01
    ));

    // 4. 悬停并点击悬浮工具条上的「右对齐」按钮：
    //    悬停仅触发纯重绘（0 布局失效）与 Pointer 光标；点击不取消多选并产出 SetSlots
    scene.update(size, Default::default());
    let right_btn = buttons
        .iter()
        .find(|(op, _)| *op == UiAlignOp::Right)
        .unwrap()
        .1;
    let btn_center = (right_btn.min + right_btn.max) * 0.5;
    let hover_frame = scene.update(
        size,
        UiInput {
            pointer: Some(eui::PointerState {
                position: btn_center,
                pressed: false,
                released: false,
            }),
            ..Default::default()
        },
    );
    assert_eq!(hover_frame.timings.layout_passes, 0);
    assert!(hover_frame.mesh_changed);
    assert_eq!(hover_frame.cursor_icon, Some(eui::CursorIcon::Pointer));
    assert_eq!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .hovered_align_op,
        Some(UiAlignOp::Right)
    );

    scene.update(size, pointer(btn_center, true, false));
    scene.update(size, pointer(btn_center, false, true));
    // 多选保持不变
    assert_eq!(views.state.borrow().selected_nodes.len(), 3);
    // 右对齐目标 max_x = 460 -> first (w=100) x=360, second (w=80) x=380, third (w=100) x=360
    let actions = views.drain_actions();
    let [UiAuthorAction::SetSlots { edits, .. }] = actions.as_slice() else {
        panic!("expected single atomic SetSlots from floating bar click: {actions:?}");
    };
    let first_edit = edits.iter().find(|(id, _)| *id == first).unwrap().1;
    let second_edit = edits.iter().find(|(id, _)| *id == second).unwrap().1;
    assert!(matches!(
        first_edit,
        StoredSlot::Anchor {
            x: StoredAnchorAxis::Point { offset, .. },
            ..
        } if (offset - 360.0).abs() < 0.01
    ));
    assert!(matches!(
        second_edit,
        StoredSlot::Anchor {
            x: StoredAnchorAxis::Point { offset, .. },
            ..
        } if (offset - 380.0).abs() < 0.01
    ));
}

#[test]
fn canvas_right_click_context_menu_supports_single_multi_and_empty_actions() {
    use ui_editor::layout_document::UiLayoutNode;

    let (views, mut scene, first) = canvas_fixture();
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    let second_node = UiLayoutNode::new("Button");
    let second = second_node.id;
    doc.add_node(
        doc.root,
        1,
        second_node,
        StoredSlot::Anchor {
            item: StoredItemLayout {
                width: StoredLength::Pixels(100.),
                height: StoredLength::Pixels(40.),
                ..Default::default()
            },
            x: StoredAnchorAxis::Point {
                at: 0.,
                offset: 180.,
            },
            y: StoredAnchorAxis::Point {
                at: 0.,
                offset: 60.,
            },
            pivot: [0., 0.],
        },
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    views.set_document(Some(Arc::new(doc)), 8);
    let size = Vec2::new(700., 500.);
    scene.update(size, Default::default());
    views.drain_actions();

    let right_click = |pos: Vec2| UiInput {
        pointer: Some(eui::PointerState {
            position: pos,
            pressed: false,
            released: false,
        }),
        secondary_pointer_pressed: true,
        ..Default::default()
    };

    // 1. 右键点击未选中的 first (screen 24..124, 24..64)：自动选中 first 并弹出单选菜单
    let frame = scene.update(size, right_click(Vec2::new(60., 40.)));
    assert_eq!(frame.timings.layout_passes, 0);
    assert!(frame.mesh_changed);
    assert_eq!(views.state.borrow().selected, Some(first));
    views.drain_actions();

    let clone_pos = {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let menu = view.interaction.context_menu().unwrap();
        let (_, rows) = view.context_menu_layout().unwrap();
        let idx = menu
            .items
            .iter()
            .position(|item| item.action == CanvasContextAction::Clone(first))
            .unwrap();
        (rows[idx].min + rows[idx].max) * 0.5
    };
    // 悬停菜单项为纯重绘（0 布局失效）并切 Pointer 光标
    let hover = scene.update(
        size,
        UiInput {
            pointer: Some(eui::PointerState {
                position: clone_pos,
                pressed: false,
                released: false,
            }),
            ..Default::default()
        },
    );
    assert_eq!(hover.timings.layout_passes, 0);
    assert_eq!(hover.cursor_icon, Some(eui::CursorIcon::Pointer));

    // 左键点击「复制节点」产出 Clone 动作并关闭菜单
    scene.update(size, pointer(clone_pos, true, false));
    scene.update(size, pointer(clone_pos, false, true));
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.context_menu()
            .is_none()
    );
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::Clone { node, revision: 8 }] if *node == first
    ));

    // 2. 多选 [first, second] 时右键保留多选并包含「删除选中 (2)」与对齐菜单项
    views.set_selections(Some(first), vec![first, second]);
    views.drain_actions();
    scene.update(size, right_click(Vec2::new(60., 40.)));
    assert_eq!(views.state.borrow().selected_nodes.len(), 2);
    let delete_pos = {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let menu = view.interaction.context_menu().unwrap();
        let (_, rows) = view.context_menu_layout().unwrap();
        assert!(
            menu.items
                .iter()
                .any(|item| item.action == CanvasContextAction::Align(UiAlignOp::Left))
        );
        let idx = menu
            .items
            .iter()
            .position(|item| item.action == CanvasContextAction::Delete)
            .unwrap();
        (rows[idx].min + rows[idx].max) * 0.5
    };
    scene.update(size, pointer(delete_pos, true, false));
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::DeleteMany { nodes, revision: 8 }] if nodes.len() == 2
    ));

    // 3. 无选中时右键空白画布弹出视图菜单，点击「显示布局边框」切换状态且不产作者动作
    views.set_selection(None);
    views.drain_actions();
    scene.update(size, right_click(Vec2::new(500., 350.)));
    let toggle_pos = {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let menu = view.interaction.context_menu().unwrap();
        let (_, rows) = view.context_menu_layout().unwrap();
        let idx = menu
            .items
            .iter()
            .position(|item| item.action == CanvasContextAction::ToggleLayoutBounds)
            .unwrap();
        (rows[idx].min + rows[idx].max) * 0.5
    };
    assert!(!views.toolbar_state().show_layout_bounds);
    scene.update(size, pointer(toggle_pos, true, false));
    assert!(views.toolbar_state().show_layout_bounds);
    assert!(views.drain_actions().is_empty());

    // 4. Escape 关闭菜单
    scene.update(size, right_click(Vec2::new(500., 350.)));
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.context_menu()
            .is_some()
    );
    scene.update(
        size,
        UiInput {
            cancel: true,
            ..Default::default()
        },
    );
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.context_menu()
            .is_none()
    );
}

#[test]
fn design_canvas_floating_zoom_bar_buttons_hover_and_absorb_padding_clicks() {
    let (views, mut scene, first) = canvas_fixture();
    views.set_canvas_size_mode(UiCanvasSizeMode::Fixed {
        width: 800,
        height: 600,
    });
    views.set_selection(Some(first));
    views.drain_actions();

    let size = Vec2::new(600., 400.);
    scene.update(size, UiInput::default());

    let (bar_rect, buttons) = {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let state = views.state.borrow();
        view.zoom_bar_layout(&state)
            .expect("设计模式下应显示右下角悬浮缩放条")
    };
    let center_of = |target: ZoomBarButton| {
        let (_, rect) = buttons
            .iter()
            .copied()
            .find(|(b, _)| *b == target)
            .unwrap();
        (rect.min + rect.max) * 0.5
    };

    // 悬停在「+」按钮上应高亮并切换指针光标（0 布局失效）
    let plus_pos = center_of(ZoomBarButton::ZoomIn);
    let hover = scene.update(
        size,
        UiInput {
            pointer: Some(eui::PointerState {
                position: plus_pos,
                pressed: false,
                released: false,
            }),
            ..Default::default()
        },
    );
    assert_eq!(hover.timings.layout_passes, 0);
    assert_eq!(hover.cursor_icon, Some(eui::CursorIcon::Pointer));
    assert_eq!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .hovered_zoom_button,
        Some(ZoomBarButton::ZoomIn)
    );

    // 点击「+」放大，且不改变选中项、不产出作者编辑动作
    scene.update(size, pointer(plus_pos, true, false));
    scene.update(size, pointer(plus_pos, false, true));
    assert!((views.zoom_factor() - 1.25).abs() < 1e-4);
    assert_eq!(views.state.borrow().selected, Some(first));
    assert!(views.drain_actions().is_empty());

    // 点击「-」缩小回 100%
    let minus_pos = center_of(ZoomBarButton::ZoomOut);
    scene.update(size, pointer(minus_pos, true, false));
    scene.update(size, pointer(minus_pos, false, true));
    assert!((views.zoom_factor() - 1.0).abs() < 1e-4);

    // 点击「适应」使 800×600 画布完整适配 600×400 视口（zoom < 0.7）
    let fit_pos = center_of(ZoomBarButton::FitCanvas);
    scene.update(size, pointer(fit_pos, true, false));
    scene.update(size, pointer(fit_pos, false, true));
    assert!(views.zoom_factor() < 0.7);
    assert_eq!(views.state.borrow().selected, Some(first));

    // 点击百分比按钮重置为 100%
    let reset_pos = center_of(ZoomBarButton::ResetZoom);
    scene.update(size, pointer(reset_pos, true, false));
    scene.update(size, pointer(reset_pos, false, true));
    assert!((views.zoom_factor() - 1.0).abs() < 1e-4);

    // 点击缩放条内部边距不应误取消当前选中控件
    let pad_pos = Vec2::new(bar_rect.min.x + 1.0, bar_rect.min.y + 1.0);
    scene.update(size, pointer(pad_pos, true, false));
    scene.update(size, pointer(pad_pos, false, true));
    assert_eq!(views.state.borrow().selected, Some(first));
    assert!(views.drain_actions().is_empty());

    // 切换到预览模式后悬浮缩放条隐藏
    AuthorView::activate_toolbar(&mut views.state.borrow_mut(), 1);
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .zoom_bar_layout(&views.state.borrow())
            .is_none()
    );
}

#[test]
fn design_canvas_zoom_keyboard_shortcuts_zoom_fit_and_reset() {
    let (views, mut scene, _first) = canvas_fixture();
    views.set_canvas_size_mode(UiCanvasSizeMode::Fixed {
        width: 800,
        height: 600,
    });

    let size = Vec2::new(600., 400.);
    scene.update(size, UiInput::default());
    // 先点击画布获取焦点
    scene.update(size, pointer(Vec2::new(100., 100.), true, false));
    scene.update(size, pointer(Vec2::new(100., 100.), false, true));

    let send_key = |scene: &mut eui::UiScene, ch: &str, command: bool, control: bool| {
        scene.update_with_event(
            size,
            UiInput::default(),
            eui::UiEventKind::KeyState {
                key: input::UiInputKey::Character(ch.into()),
                pressed: true,
                repeat: false,
                modifiers: eui::UiModifiers {
                    command,
                    control,
                    ..Default::default()
                },
            },
        );
    };

    // 未按 Cmd/Ctrl 时普通字符键不触发缩放
    send_key(&mut scene, "=", false, false);
    assert!((views.zoom_factor() - 1.0).abs() < 1e-4);

    // Cmd + = 放大
    send_key(&mut scene, "=", true, false);
    assert!((views.zoom_factor() - 1.25).abs() < 1e-4);

    // Ctrl + - 缩小
    send_key(&mut scene, "-", false, true);
    assert!((views.zoom_factor() - 1.0).abs() < 1e-4);

    // Cmd + 0 适应画布
    send_key(&mut scene, "0", true, false);
    assert!(views.zoom_factor() < 0.7);

    // Cmd + 1 重置 100%
    send_key(&mut scene, "1", true, false);
    assert!((views.zoom_factor() - 1.0).abs() < 1e-4);

    // 预览模式下不响应设计画布缩放快捷键
    AuthorView::activate_toolbar(&mut views.state.borrow_mut(), 1);
    send_key(&mut scene, "=", true, false);
    assert!((views.zoom_factor() - 1.0).abs() < 1e-4);
}

#[test]
fn design_canvas_space_hand_tool_pans_without_changing_selection() {
    let (views, mut scene, first) = canvas_fixture();
    views.set_selection(Some(first));
    views.drain_actions();

    let size = Vec2::new(600., 400.);
    scene.update(size, UiInput::default());
    // 点击画布获取焦点
    scene.update(size, pointer(Vec2::new(50., 50.), true, false));
    scene.update(size, pointer(Vec2::new(50., 50.), false, true));
    views.set_selection(Some(first));
    views.drain_actions();

    let initial_pan = views.state.borrow().canvas.pan;

    // 按住空格键进入抓手平移态
    let hold = scene.update_with_event(
        size,
        UiInput::default(),
        eui::UiEventKind::KeyState {
            key: input::UiInputKey::Space,
            pressed: true,
            repeat: false,
            modifiers: eui::UiModifiers::default(),
        },
    );
    assert_eq!(hold.cursor_icon, Some(eui::CursorIcon::Grabbing));

    // 左键拖拽平移画布
    scene.update(size, pointer(Vec2::new(200., 180.), true, false));
    scene.update(size, pointer(Vec2::new(260., 210.), false, false));
    scene.update(size, pointer(Vec2::new(260., 210.), false, true));

    let after_pan = views.state.borrow().canvas.pan;
    assert!((after_pan.x - (initial_pan.x + 60.)).abs() < 1e-3);
    assert!((after_pan.y - (initial_pan.y + 30.)).abs() < 1e-3);
    assert_eq!(views.state.borrow().selected, Some(first));
    assert!(views.drain_actions().is_empty());

    // 松开空格键恢复默认光标
    let release = scene.update_with_event(
        size,
        UiInput::default(),
        eui::UiEventKind::KeyState {
            key: input::UiInputKey::Space,
            pressed: false,
            repeat: false,
            modifiers: eui::UiModifiers::default(),
        },
    );
    assert_eq!(release.cursor_icon, Some(eui::CursorIcon::Default));
}

#[test]
fn design_canvas_alt_distance_measurements_between_parent_and_siblings() {
    use ui_editor::layout_document::UiLayoutNode;

    // 1. 纯几何计算：父子包含关系产生四周边距
    let parent_rect = Rect::from_min_max(Vec2::new(0., 0.), Vec2::new(400., 300.));
    let child_rect = Rect::from_min_max(Vec2::new(40., 20.), Vec2::new(140., 80.));
    let margins = compute_distance_measurements(child_rect, parent_rect);
    assert_eq!(margins.len(), 4);
    assert!((margins[0].distance - 40.).abs() < 1e-3); // left
    assert!((margins[1].distance - 260.).abs() < 1e-3); // right
    assert!((margins[2].distance - 20.).abs() < 1e-3); // top
    assert!((margins[3].distance - 220.).abs() < 1e-3); // bottom

    // 2. 纯几何计算：无垂直重叠的分离兄弟控件产生水平+垂直间距与延长辅助线
    let sib_rect = Rect::from_min_max(Vec2::new(200., 120.), Vec2::new(300., 160.));
    let gaps = compute_distance_measurements(child_rect, sib_rect);
    assert_eq!(gaps.len(), 2);
    assert!((gaps[0].distance - 60.).abs() < 1e-3); // horizontal gap: 200 - 140
    assert!(gaps[0].extension.is_some());
    assert!((gaps[1].distance - 40.).abs() < 1e-3); // vertical gap: 120 - 80
    assert!(gaps[1].extension.is_some());

    // 3. 画布交互：选中 first 并按住 Alt 悬停 second / 空白处
    let (views, mut scene, first) = canvas_fixture();
    let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
    let second_node = UiLayoutNode::new("Button");
    let second = second_node.id;
    doc.add_node(
        doc.root,
        1,
        second_node,
        StoredSlot::Anchor {
            item: StoredItemLayout {
                width: StoredLength::Pixels(100.),
                height: StoredLength::Pixels(40.),
                ..Default::default()
            },
            x: StoredAnchorAxis::Point {
                at: 0.,
                offset: 180.,
            },
            y: StoredAnchorAxis::Point {
                at: 0.,
                offset: 60.,
            },
            pivot: [0., 0.],
        },
        &WidgetFactoryRegistry::new(),
        LayoutBudget::default(),
    )
    .unwrap();
    views.set_document(Some(Arc::new(doc)), 8);
    views.set_selection(Some(first));
    let size = Vec2::new(700., 500.);
    scene.update(size, UiInput::default());

    // 按住 Alt 悬停在 second 上（screen ≈ 204..304, 84..124）
    let alt_hover = scene.update(
        size,
        UiInput {
            pointer: Some(eui::PointerState {
                position: Vec2::new(230., 100.),
                pressed: false,
                released: false,
            }),
            modifiers: eui::UiModifiers {
                alt: true,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    assert_eq!(alt_hover.timings.layout_passes, 0);
    {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let state = views.state.borrow();
        let g = state.preview.as_ref().unwrap().geometry().unwrap();
        let (src, tgt) = view
            .distance_measure_pair(&state, g)
            .expect("按住 Alt 悬停兄弟控件时应返回测量对");
        assert_eq!(src, g.nodes.get(&first).unwrap().actual_bounds);
        assert_eq!(tgt, g.nodes.get(&second).unwrap().actual_bounds);
    }

    // 按住 Alt 悬停在选中控件自身上时，回退测量其到父容器的边距
    scene.update(
        size,
        UiInput {
            pointer: Some(eui::PointerState {
                position: Vec2::new(60., 40.),
                pressed: false,
                released: false,
            }),
            modifiers: eui::UiModifiers {
                alt: true,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let state = views.state.borrow();
        let g = state.preview.as_ref().unwrap().geometry().unwrap();
        let root = state.document.as_ref().unwrap().root;
        let (src, tgt) = view
            .distance_measure_pair(&state, g)
            .expect("悬停自身时应回退测量相对父容器的边距");
        assert_eq!(src, g.nodes.get(&first).unwrap().actual_bounds);
        assert_eq!(tgt, g.nodes.get(&root).unwrap().actual_bounds);
    }

    // 松开 Alt 后隐藏测量红线
    scene.update(
        size,
        UiInput {
            pointer: Some(eui::PointerState {
                position: Vec2::new(230., 100.),
                pressed: false,
                released: false,
            }),
            modifiers: eui::UiModifiers::default(),
            ..Default::default()
        },
    );
    {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let state = views.state.borrow();
        let g = state.preview.as_ref().unwrap().geometry().unwrap();
        assert!(view.distance_measure_pair(&state, g).is_none());
    }
}

#[test]
fn design_canvas_double_click_inline_text_edit_commits_on_enter_and_outside_click_cancels_on_escape() {
    let (views, mut scene, button) = canvas_fixture();
    {
        let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
        doc.nodes.get_mut(&button).unwrap().text = "确定".into();
        views.set_document(Some(Arc::new(doc)), 8);
    }
    let size = Vec2::new(600., 400.);
    scene.update(size, UiInput::default());
    views.drain_actions();

    let center = Vec2::new(60., 44.);
    let double_click = |scene: &mut eui::UiScene| {
        scene.update(size, pointer(center, true, false));
        scene.update(size, pointer(center, false, true));
        scene.update(size, pointer(center, true, false));
        scene.update(size, pointer(center, false, true));
    };

    // 1. 双击 Button 进入内联编辑，全选原文本，输入替换后按 Enter 提交 SetProperty
    double_click(&mut scene);
    views.drain_actions();
    {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let edit = view
            .interaction.inline_text_edit()
            .expect("双击文本控件应进入内联编辑状态");
        assert_eq!(edit.node, button);
        assert_eq!(edit.draft, "确定");
        assert!(edit.select_all);
    }

    // 输入新文本替换全选内容
    scene.update_with_event(
        size,
        UiInput::default(),
        UiEventKind::Text(eui::UiTextEvent {
            text: "提交按钮!".into(),
        }),
    );
    // Backspace 删除感叹号
    scene.update_with_event(
        size,
        UiInput::default(),
        UiEventKind::Key(eui::UiKeyEvent {
            key: UiKey::Backspace,
            repeat_count: 1,
            modifiers: Default::default(),
        }),
    );
    // 方向键左移 + 插入文字不应触发画布微调
    scene.update_with_event(
        size,
        UiInput::default(),
        UiEventKind::Key(eui::UiKeyEvent {
            key: UiKey::ArrowLeft,
            repeat_count: 1,
            modifiers: Default::default(),
        }),
    );
    scene.update_with_event(
        size,
        UiInput::default(),
        UiEventKind::Text(eui::UiTextEvent {
            text: "主".into(),
        }),
    );
    // 组合态 IME 预览在按 Enter 提交前不会提前产出作者动作
    scene.update_with_event(
        size,
        UiInput::default(),
        UiEventKind::Ime(eui::UiImeEvent {
            preedit: "!".into(),
            cursor: None,
        }),
    );
    assert!(views.drain_actions().is_empty());

    // Enter 提交
    scene.update_with_event(
        size,
        UiInput::default(),
        UiEventKind::Key(eui::UiKeyEvent {
            key: UiKey::Enter,
            repeat_count: 1,
            modifiers: Default::default(),
        }),
    );
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.inline_text_edit()
            .is_none()
    );
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::SetProperty {
            node,
            revision: 8,
            property,
            value: cell_semantics::SemanticValue::Text(text),
        }] if *node == button && property == "text" && text == "提交按主!钮"
    ));

    // 2. 再次双击，修改后按 Escape 取消不产出任何动作
    double_click(&mut scene);
    views.drain_actions();
    scene.update_with_event(
        size,
        UiInput::default(),
        UiEventKind::Text(eui::UiTextEvent {
            text: "临时修改".into(),
        }),
    );
    scene.update_with_event(
        size,
        UiInput::default(),
        UiEventKind::Key(eui::UiKeyEvent {
            key: UiKey::Escape,
            repeat_count: 1,
            modifiers: Default::default(),
        }),
    );
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.inline_text_edit()
            .is_none()
    );
    assert!(views.drain_actions().is_empty());

    // 3. 再次双击，修改后点击画布空白处提交
    double_click(&mut scene);
    views.drain_actions();
    scene.update_with_event(
        size,
        UiInput::default(),
        UiEventKind::Text(eui::UiTextEvent {
            text: "外点提交".into(),
        }),
    );
    scene.update(size, pointer(Vec2::new(400., 300.), true, false));
    scene.update(size, pointer(Vec2::new(400., 300.), false, true));
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.inline_text_edit()
            .is_none()
    );
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::SetProperty {
            node,
            revision: 8,
            property,
            value: cell_semantics::SemanticValue::Text(text),
        }] if *node == button && property == "text" && text == "外点提交"
    ));

    // 4. 再次双击，未修改直接 Enter 不产出多余动作
    double_click(&mut scene);
    views.drain_actions();
    scene.update_with_event(
        size,
        UiInput::default(),
        UiEventKind::Key(eui::UiKeyEvent {
            key: UiKey::Enter,
            repeat_count: 1,
            modifiers: Default::default(),
        }),
    );
    assert!(views.drain_actions().is_empty());
}

#[test]
fn design_canvas_double_click_ignores_non_text_containers() {
    let (views, mut scene, container) = canvas_fixture();
    {
        let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
        doc.nodes.get_mut(&container).unwrap().tag = "HBox".into();
        views.set_document(Some(Arc::new(doc)), 8);
    }
    let size = Vec2::new(600., 400.);
    scene.update(size, UiInput::default());
    views.drain_actions();

    let center = Vec2::new(60., 44.);
    scene.update(size, pointer(center, true, false));
    scene.update(size, pointer(center, false, true));
    scene.update(size, pointer(center, true, false));
    scene.update(size, pointer(center, false, true));

    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.inline_text_edit()
            .is_none(),
        "容器控件双击不应进入内联文本编辑"
    );
}

fn linear_reorder_fixture(
    container_tag: &str,
    child_count: usize,
) -> (UiAuthorViews, eui::UiScene, UiNodeId, Vec<UiNodeId>) {
    use ui_editor::layout_document::UiLayoutNode;
    let views = UiAuthorViews::new();
    {
        let mut state = views.state.borrow_mut();
        state.canvas.size_mode = UiCanvasSizeMode::Fixed {
            width: 800,
            height: 600,
        };
        state.canvas.pan = Vec2::new(24., 24.);
    }
    let mut container = UiLayoutNode::new(container_tag);
    container.attributes.insert("spacing".into(), "8".into());
    let container_id = container.id;
    let mut doc = LayoutDocument::new("Linear Reorder", container);
    let registry = WidgetFactoryRegistry::new();
    let mut children = Vec::with_capacity(child_count);
    for i in 0..child_count {
        let mut btn = UiLayoutNode::new("Button");
        btn.text = format!("Item {i}");
        let id = doc
            .add_node(
                container_id,
                i,
                btn,
                StoredSlot::Linear {
                    item: StoredItemLayout {
                        width: StoredLength::Pixels(100.),
                        height: StoredLength::Pixels(40.),
                        ..Default::default()
                    },
                    grow: 0.,
                    cross_align: StoredAlign::Start,
                },
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        children.push(id);
    }
    views.set_document(Some(Arc::new(doc)), 12);
    assert!(
        views.state.borrow().error.is_none(),
        "{:?}",
        views.state.borrow().error
    );
    let mut scene = eui::UiScene::new(AuthorView::new(Kind::Canvas, views.state.clone()));
    scene.update(Vec2::new(700., 500.), UiInput::default());
    views.drain_actions();
    (views, scene, container_id, children)
}

#[test]
fn design_canvas_vbox_children_drag_to_reorder_vertically() {
    let (views, mut scene, _container, children) = linear_reorder_fixture("VBox", 3);
    let size = Vec2::new(700., 500.);
    let screen_center = |node: UiNodeId| {
        let s = views.state.borrow();
        let b = s.preview.as_ref().unwrap().geometry().unwrap().nodes[&node].actual_bounds;
        s.canvas.pan + (b.min + b.max) * 0.5
    };

    let c0 = screen_center(children[0]);
    let c1 = screen_center(children[1]);
    let c2 = screen_center(children[2]);
    assert!(c1.y > c0.y + 30. && c2.y > c1.y + 30.);

    // 1. 向下拖动第 0 项经过第 1 项并继续拖到第 2 项下方
    scene.update(size, pointer(c0, true, false));
    views.drain_actions();
    let mid_frame = scene.update(size, pointer(Vec2::new(c0.x, c1.y + 12.), false, false));
    assert_eq!(mid_frame.timings.layout_passes, 0);
    assert!(mid_frame.mesh_changed);
    assert!(views.has_unconfirmed_canvas_draft(&scene));
    assert!(views.drain_actions().is_empty());
    {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let drag = view.interaction.reorder_drag().expect("应处于纵向拖动排序态");
        assert!(drag.active);
        assert!(drag.can_drop);
        assert_eq!(drag.axis, LinearReorderAxis::Vertical);
        assert_eq!(drag.original_index, 0);
        assert_eq!(drag.target_index, 1);
        let (a, b) = drag.indicator_line.expect("应生成水平插入指示线");
        assert!((a.y - b.y).abs() < 0.01 && (b.x - a.x).abs() > 10.0);
    }

    // 继续拖到最后一项下方并释放 -> Reorder { index: 2 }
    let drop_end = Vec2::new(c0.x, c2.y + 30.);
    scene.update(size, pointer(drop_end, false, false));
    scene.update(size, pointer(drop_end, false, true));
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.reorder_drag()
            .is_none()
    );
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::Reorder {
            node,
            index: 2,
            revision: 12,
        }] if *node == children[0]
    ));

    // 2. 向上拖动第 2 项到第 0 项上方 -> Reorder { index: 0 }
    scene.update(size, pointer(c2, true, false));
    views.drain_actions();
    let drop_top = Vec2::new(c2.x, c0.y - 16.);
    scene.update(size, pointer(drop_top, false, false));
    scene.update(size, pointer(drop_top, false, true));
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::Reorder {
            node,
            index: 0,
            revision: 12,
        }] if *node == children[2]
    ));
}

#[test]
fn design_canvas_hbox_children_drag_to_reorder_horizontally() {
    let (views, mut scene, _container, children) = linear_reorder_fixture("HBox", 3);
    let size = Vec2::new(700., 500.);
    let screen_center = |node: UiNodeId| {
        let s = views.state.borrow();
        let b = s.preview.as_ref().unwrap().geometry().unwrap().nodes[&node].actual_bounds;
        s.canvas.pan + (b.min + b.max) * 0.5
    };

    let c0 = screen_center(children[0]);
    let c1 = screen_center(children[1]);
    let c2 = screen_center(children[2]);
    assert!(c1.x > c0.x + 80. && c2.x > c1.x + 80.);

    // 1. 向右拖动第 0 项到第 2 项右侧 -> Reorder { index: 2 }
    scene.update(size, pointer(c0, true, false));
    views.drain_actions();
    let drop_right = Vec2::new(c2.x + 40., c0.y);
    let drag_frame = scene.update(size, pointer(drop_right, false, false));
    assert_eq!(drag_frame.timings.layout_passes, 0);
    {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let drag = view.interaction.reorder_drag().expect("应处于横向拖动排序态");
        assert!(drag.active);
        assert!(drag.can_drop);
        assert_eq!(drag.axis, LinearReorderAxis::Horizontal);
        assert_eq!(drag.target_index, 2);
        let (a, b) = drag.indicator_line.expect("应生成竖直插入指示线");
        assert!((a.x - b.x).abs() < 0.01 && (b.y - a.y).abs() > 10.0);
    }
    scene.update(size, pointer(drop_right, false, true));
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::Reorder {
            node,
            index: 2,
            revision: 12,
        }] if *node == children[0]
    ));

    // 2. 向左拖动第 2 项到第 0 项左侧 -> Reorder { index: 0 }
    scene.update(size, pointer(c2, true, false));
    views.drain_actions();
    let drop_left = Vec2::new(c0.x - 40., c2.y);
    scene.update(size, pointer(drop_left, false, false));
    scene.update(size, pointer(drop_left, false, true));
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::Reorder {
            node,
            index: 0,
            revision: 12,
        }] if *node == children[2]
    ));
}

#[test]
fn design_canvas_linear_reorder_edge_cases_and_no_conflict_with_resize_and_inline_edit() {
    let (views, mut scene, _container, children) = linear_reorder_fixture("VBox", 3);
    let size = Vec2::new(700., 500.);
    let screen_bounds = |node: UiNodeId| {
        let s = views.state.borrow();
        let b = s.preview.as_ref().unwrap().geometry().unwrap().nodes[&node].actual_bounds;
        Rect::from_min_max(s.canvas.pan + b.min, s.canvas.pan + b.max)
    };
    let b0 = screen_bounds(children[0]);
    let c0 = (b0.min + b0.max) * 0.5;
    let b1 = screen_bounds(children[1]);
    let c1 = (b1.min + b1.max) * 0.5;
    let b2 = screen_bounds(children[2]);
    let c2 = (b2.min + b2.max) * 0.5;

    // 1. 小于 4px 抖动不激活排序，不产出 Reorder
    scene.update(size, pointer(c0, true, false));
    views.drain_actions();
    scene.update(size, pointer(c0 + Vec2::new(1., 2.), false, false));
    assert!(!views.has_unconfirmed_canvas_draft(&scene));
    scene.update(size, pointer(c0 + Vec2::new(1., 2.), false, true));
    assert!(views.drain_actions().is_empty());

    // 2. 拖出阈值后再拖回原位松手不产出 Reorder（使用第 1 项避免与步骤 1 构成双击）
    scene.update(size, pointer(c1, true, false));
    views.drain_actions();
    scene.update(size, pointer(c2 + Vec2::new(0., 25.), false, false));
    assert!(views.has_unconfirmed_canvas_draft(&scene));
    scene.update(size, pointer(c1, false, false));
    {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let drag = view.interaction.reorder_drag().unwrap();
        assert!(!drag.can_drop);
        assert!(drag.indicator_line.is_none());
    }
    scene.update(size, pointer(c1, false, true));
    assert!(views.drain_actions().is_empty());

    // 3. 拖到容器外部不可落入区域时：保留原位虚框且不显示插入线，松手回到原位不产出 Reorder
    {
        use ui_editor::layout_document::UiLayoutNode;
        let nested_views = UiAuthorViews::new();
        {
            let mut state = nested_views.state.borrow_mut();
            state.canvas.size_mode = UiCanvasSizeMode::Fixed {
                width: 800,
                height: 600,
            };
            state.canvas.pan = Vec2::new(24., 24.);
        }
        let mut doc = LayoutDocument::new("Nested VBox", UiLayoutNode::new("AnchorPanel"));
        let registry = WidgetFactoryRegistry::new();
        let mut vbox = UiLayoutNode::new("VBox");
        vbox.attributes.insert("spacing".into(), "8".into());
        let vbox_id = doc
            .add_node(
                doc.root,
                0,
                vbox,
                StoredSlot::Anchor {
                    item: StoredItemLayout {
                        width: StoredLength::Pixels(120.),
                        height: StoredLength::Pixels(160.),
                        ..Default::default()
                    },
                    x: StoredAnchorAxis::default(),
                    y: StoredAnchorAxis::default(),
                    pivot: [0., 0.],
                },
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        let mut nested_children = Vec::new();
        for i in 0..3 {
            let mut btn = UiLayoutNode::new("Button");
            btn.text = format!("Nested {i}");
            let id = doc
                .add_node(
                    vbox_id,
                    i,
                    btn,
                    StoredSlot::Linear {
                        item: StoredItemLayout {
                            width: StoredLength::Pixels(100.),
                            height: StoredLength::Pixels(40.),
                            ..Default::default()
                        },
                        grow: 0.,
                        cross_align: StoredAlign::Start,
                    },
                    &registry,
                    LayoutBudget::default(),
                )
                .unwrap();
            nested_children.push(id);
        }
        nested_views.set_document(Some(Arc::new(doc)), 12);
        let mut nested_scene =
            eui::UiScene::new(AuthorView::new(Kind::Canvas, nested_views.state.clone()));
        nested_scene.update(size, UiInput::default());
        nested_views.drain_actions();

        let nested_center = |node: UiNodeId| {
            let s = nested_views.state.borrow();
            let b = s.preview.as_ref().unwrap().geometry().unwrap().nodes[&node].actual_bounds;
            s.canvas.pan + (b.min + b.max) * 0.5
        };
        let nc0 = nested_center(nested_children[0]);
        let nc2 = nested_center(nested_children[2]);

        nested_scene.update(size, pointer(nc0, true, false));
        nested_views.drain_actions();
        let far_outside = Vec2::new(560., 360.);
        nested_scene.update(size, pointer(far_outside, false, false));
        {
            let view = nested_scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
            let drag = view.interaction.reorder_drag().expect("拖出容器外仍保持拖拽态");
            assert!(drag.active);
            assert!(!drag.can_drop);
            assert!(drag.indicator_line.is_none());

            let mut font = eui::FontAtlas::default();
            let mut renderer = Renderer::new(&mut font, None);
            view.render(&mut renderer);
            let mesh = renderer.into_mesh();
            let dashed_color = Color32::from_rgb(86, 157, 255).with_alpha(195);
            assert!(
                mesh.vertices.iter().any(|v| v.color == dashed_color),
                "不可落入时应在原位置渲染虚线占位框"
            );
        }
        // 移入有效新位置时：虚线框消失，转为高亮插入指示线
        nested_scene.update(size, pointer(Vec2::new(nc0.x, nc2.y + 20.), false, false));
        {
            let view = nested_scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
            let drag = view.interaction.reorder_drag().unwrap();
            assert!(drag.can_drop);
            assert!(drag.indicator_line.is_some());

            let mut font = eui::FontAtlas::default();
            let mut renderer = Renderer::new(&mut font, None);
            view.render(&mut renderer);
            let mesh = renderer.into_mesh();
            let dashed_color = Color32::from_rgb(86, 157, 255).with_alpha(195);
            assert!(
                !mesh.vertices.iter().any(|v| v.color == dashed_color),
                "可落入新位置时原位虚线占位框应消失"
            );
        }
        // 再次移出容器外并松开鼠标 -> 不提交 Reorder
        nested_scene.update(size, pointer(far_outside, false, false));
        nested_scene.update(size, pointer(far_outside, false, true));
        assert!(nested_views.drain_actions().is_empty());
    }

    // 4. 拖动过程中按 Escape 取消不产出 Reorder
    scene.update(size, pointer(c2, true, false));
    views.drain_actions();
    scene.update(size, pointer(c0 - Vec2::new(0., 16.), false, false));
    assert!(views.has_unconfirmed_canvas_draft(&scene));
    scene.update(
        size,
        UiInput {
            cancel: true,
            ..Default::default()
        },
    );
    assert!(!views.has_unconfirmed_canvas_draft(&scene));
    scene.update(size, pointer(c0 - Vec2::new(0., 16.), false, true));
    assert!(views.drain_actions().is_empty());

    // 4. 双击 VBox 内 Button 仍可进入内联文本编辑
    scene.update(size, pointer(c0, true, false));
    scene.update(size, pointer(c0, false, true));
    scene.update(size, pointer(c0, true, false));
    scene.update(size, pointer(c0, false, true));
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.inline_text_edit()
            .is_some_and(|edit| edit.node == children[0])
    );
    scene.update_with_event(
        size,
        UiInput::default(),
        UiEventKind::Key(eui::UiKeyEvent {
            key: UiKey::Escape,
            repeat_count: 1,
            modifiers: Default::default(),
        }),
    );

    // 5. 拖动右侧缩放手柄仍走 SetSlot 缩放，不触发排序
    views.set_selection(Some(children[0]));
    scene.update(size, UiInput::default());
    views.drain_actions();
    let right_handle = ResizeHandle::Right.anchor_point(b0);
    scene.update(size, pointer(right_handle, true, false));
    views.drain_actions();
    scene.update(size, pointer(right_handle + Vec2::new(30., 0.), false, false));
    {
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        assert!(view.interaction.drag().is_some_and(|d| d.resize));
        assert!(view.interaction.reorder_drag().is_none());
    }
    scene.update(size, pointer(right_handle + Vec2::new(30., 0.), false, true));
    assert!(matches!(
        views.drain_actions().as_slice(),
        [UiAuthorAction::SetSlot { node, .. }] if *node == children[0]
    ));

    // 6. 单子节点的 VBox 不进入拖动排序
    let (single_views, mut single_scene, _single_container, single_children) =
        linear_reorder_fixture("VBox", 1);
    let sb0 = {
        let s = single_views.state.borrow();
        let b = s.preview.as_ref().unwrap().geometry().unwrap().nodes[&single_children[0]]
            .actual_bounds;
        s.canvas.pan + (b.min + b.max) * 0.5
    };
    single_scene.update(size, pointer(sb0, true, false));
    single_views.drain_actions();
    single_scene.update(size, pointer(sb0 + Vec2::new(0., 30.), false, false));
    assert!(
        single_scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.reorder_drag()
            .is_none()
    );
    single_scene.update(size, pointer(sb0 + Vec2::new(0., 30.), false, true));
    assert!(single_views.drain_actions().is_empty());
}


