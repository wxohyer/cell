use super::*;

#[test]
fn event_group_is_compact_and_secondary_menu_never_creates_a_handler() {
    let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
    let document = (*document).clone();
    views.set_document(Some(Arc::new(document)), 7);
    views.set_selection(Some(node));
    rows.set_author_project_context(Some(cell_project::ProjectRevision::new(12)));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let button = control(&mut rows, "behavior.event:ui.activate", "ui-row-toggle");
    let menu = control(&mut rows, "behavior.event:ui.activate", "ui-row-more");
    let options = control(
        &mut rows,
        "behavior.event:ui.activate",
        "ui-row-bind-options",
    );
    assert_eq!(
        ui.runtime().scene().with_widget(button, |w| {
            let button = w.as_any().downcast_ref::<eui::Button>().unwrap();
            (
                button.label().to_owned(),
                button.icon_ref().cloned(),
                button.semantics().label,
            )
        }),
        Some((
            String::new(),
            Some(cell_icons::builtin::editor::EVENT_UNBOUND),
            Some("添加事件：点击 Click".into())
        ))
    );
    assert_eq!(
        ui.runtime()
            .scene()
            .with_widget(options, |w| w.visibility()),
        Some(eui::WidgetVisibility::Collapsed)
    );
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(360., 600.), Default::default());
    let button_bounds = ui
        .runtime()
        .scene()
        .with_widget(button, |w| w.bounds())
        .unwrap();
    let menu_bounds = ui
        .runtime()
        .scene()
        .with_widget(menu, |w| w.bounds())
        .unwrap();
    assert!(
        menu_bounds.width() >= 20. && menu_bounds.height() >= 20.,
        "事件更多菜单必须可见并能点击: {menu_bounds:?}"
    );
    assert!(
        button_bounds.width() >= 24.0 && button_bounds.height() >= 20.0,
        "事件动作按钮必须具有可见宽高: {button_bounds:?}"
    );
    assert!(
        button_bounds.max.x <= menu_bounds.min.x,
        "事件动作按钮应位于更多菜单左侧: button={button_bounds:?}, menu={menu_bounds:?}"
    );
    rows.begin_action_batch(&views);
    assert!(rows.handle_action(
        &UiAction::new(menu, UiActionKind::Activated),
        &views,
        &mut ui
    ));
    assert!(views.drain_actions().is_empty());
    let group = ui.output().id("ui-event-group").unwrap();
    ui.runtime_mut().scene_mut().with_widget_mut(group, |w| {
        w.as_any_mut()
            .downcast_mut::<eui::Collapse>()
            .unwrap()
            .set_expanded("events", false)
    });
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert_eq!(
        control(&mut rows, "behavior.event:ui.activate", "ui-row-toggle"),
        button
    );
    assert!(views.drain_actions().is_empty());
}

#[test]
fn bound_event_navigates_and_menu_unbind_uses_frozen_command_context() {
    use cell_id::IdGeneratorExt;
    use cell_project::ProjectDomainAdapter;
    let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
    let document = (*document).clone();
    let adapter = ui_editor::UiProjectAdapter::new();
    let request = cell_semantics::SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: blueprint_editor_owner_ref(owner.1),
        operation: "behavior.event_handler_ensure".parse().unwrap(),
        arguments: BTreeMap::from([
            (
                "behavior.host_event".parse().unwrap(),
                cell_semantics::SemanticValue::Text("ui.activate".into()),
            ),
            (
                "behavior.target".parse().unwrap(),
                cell_semantics::SemanticValue::Reference(Box::new(ui_editor::widget_ref(
                    owner.1, node,
                ))),
            ),
        ]),
        expected_revision: Some(7),
        dry_run: false,
    };
    let result = adapter
        .apply_action(
            owner.1,
            &adapter.encode_layout(&document).unwrap(),
            7,
            &request,
        )
        .unwrap();
    views.set_document(
        Some(Arc::new(adapter.decode_layout(&result.bytes).unwrap())),
        8,
    );
    views.set_selection(Some(node));
    rows.set_author_project_context(Some(cell_project::ProjectRevision::new(12)));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let button = control(&mut rows, "behavior.event:ui.activate", "ui-row-toggle");
    assert_eq!(
        ui.runtime().scene().with_widget(button, |w| w
            .as_any()
            .downcast_ref::<eui::Button>()
            .unwrap()
            .icon_ref()
            .cloned()),
        Some(Some(cell_icons::builtin::editor::EVENT_BOUND))
    );
    let menu = control(&mut rows, "behavior.event:ui.activate", "ui-row-more");
    rows.begin_action_batch(&views);
    rows.set_author_project_context(Some(cell_project::ProjectRevision::new(13)));
    // 验证真实的非选择型 Dropdown：它发出 Activated(Text)，
    // 而非 Select 控件使用的 SelectionChanged 动作。
    let viewport = Vec2::new(400., 600.);
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(menu, |widget| {
            let dropdown = widget.as_any_mut().downcast_mut::<eui::Dropdown>().unwrap();
            dropdown.set_open(true);
        })
        .unwrap();
    ui.runtime_mut()
        .scene_mut()
        .update(viewport, eui::UiInput::default());
    let position = ui
        .runtime()
        .scene()
        .with_widget(menu, |widget| {
            let dropdown = widget.as_any().downcast_ref::<eui::Dropdown>().unwrap();
            let popup = dropdown.popup_bounds().unwrap();
            popup.min
                + Vec2::new(
                    20.,
                    dropdown.menu().style().padding.y + dropdown.menu().style().item_height * 1.5,
                )
        })
        .unwrap();
    let mut actions = Vec::new();
    for pressed in [true, false] {
        actions.extend(
            ui.runtime_mut()
                .scene_mut()
                .update(
                    viewport,
                    eui::UiInput {
                        pointer: Some(eui::PointerState {
                            position,
                            pressed,
                            released: !pressed,
                        }),
                        ..Default::default()
                    },
                )
                .actions,
        );
    }
    assert!(
        actions
            .iter()
            .any(|action| action.kind == UiActionKind::Activated
                && action.value == UiActionValue::Text("unbind".into()))
    );
    for action in &actions {
        rows.handle_action(action, &views, &mut ui);
    }
    assert!(
        matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::EnsureEventHandler(intent)] if intent.project_revision.value() == 12 && intent.revision == 8 && intent.action == crate::author_view::UiEventHandlerAction::Unbind)
    );
}
fn blueprint_editor_owner_ref(asset: AssetId) -> cell_semantics::SemanticRef {
    cell_semantics::SemanticRef::document_path(
        "behavior.owner".parse().unwrap(),
        asset.into_raw(),
        cell_semantics::SemanticPath::new("behavior").unwrap(),
    )
}

#[test]
fn behavior_event_row_freezes_full_project_context_for_keyboard_batch() {
    let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
    let behavior = (*document).clone();
    views.set_document(Some(Arc::new(behavior)), 7);
    views.set_selection(Some(node));
    rows.set_author_project_context(Some(cell_project::ProjectRevision::new(12)));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let button = control(&mut rows, "behavior.event:ui.activate", "ui-row-toggle");
    rows.begin_action_batch(&views);
    rows.set_author_project_context(Some(cell_project::ProjectRevision::new(13)));
    ui.runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: button,
            action: eui::SemanticsAction::Activate,
        });
    let frame = ui.runtime_mut().update(Vec2::new(360., 600.));
    for action in &frame.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    let actions = views.drain_actions();
    assert!(
        matches!(actions.as_slice(), [crate::UiAuthorAction::EnsureEventHandler(intent)]
            if intent.project == owner.0 && intent.asset == owner.1 && intent.project_revision.value() == 12
                && intent.revision == 7 && intent.root == document.root && intent.target == Some(node)
                && intent.host_event == "ui.activate")
    );
    assert_eq!(views.inspector_snapshot().unwrap().revision, 7);
    rows.set_author_project_context(Some(cell_project::ProjectRevision::new(14)));
    rows.begin_action_batch(&views);
    rows.set_author_project_context(Some(cell_project::ProjectRevision::new(15)));
    ui.runtime_mut().scene_mut().request_focus(button);
    ui.runtime_mut().update(Vec2::new(360., 600.));
    let frame = ui.runtime_mut().scene_mut().update_with_event(
        Vec2::new(360., 600.),
        Default::default(),
        eui::UiEventKind::Key(eui::UiKeyEvent {
            key: eui::UiKey::Enter,
            repeat_count: 1,
            modifiers: Default::default(),
        }),
    );
    for action in &frame.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    assert!(
        matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::EnsureEventHandler(intent)]
            if intent.project_revision.value()==14 && intent.revision==7)
    );
}

#[test]
fn event_pressed_lease_rejects_later_author_revision_and_old_owner() {
    let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
    let document = (*original).clone();
    let document = Arc::new(document);
    views.set_document(Some(document.clone()), 7);
    views.set_selection(Some(node));
    rows.set_author_project_context(Some(cell_project::ProjectRevision::new(4)));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let old = control(&mut rows, "behavior.event:ui.activate", "ui-row-toggle");
    rows.begin_action_batch(&views);
    rows.handle_action(&UiAction::new(old, UiActionKind::Pressed), &views, &mut ui);
    views.set_document(Some(document.clone()), 8);
    views.set_selection(Some(node));
    rows.handle_action(
        &UiAction::new(old, UiActionKind::Activated),
        &views,
        &mut ui,
    );
    assert!(views.drain_actions().is_empty());
    let next_owner = (ProjectId::from_bytes([9; 16]).unwrap(), owner.1);
    rows.sync(&mut ui, &views, Some(next_owner)).unwrap();
    rows.begin_action_batch(&views);
    assert!(!rows.handle_action(
        &UiAction::new(old, UiActionKind::Activated),
        &views,
        &mut ui
    ));
    assert!(views.drain_actions().is_empty());
}

#[test]
fn current_event_entry_is_available_and_logic_hides_entries() {
    let (views, mut ui, mut rows, _, _, owner) = fixture("OverlayPanel");
    rows.set_author_project_context(Some(cell_project::ProjectRevision::new(1)));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(
        views
            .inspector_snapshot()
            .unwrap()
            .events
            .iter()
            .any(|event| event.host_event == "ui.activate" && event.runtime_supported)
    );
    let button = control(&mut rows, "behavior.event:ui.activate", "ui-row-toggle");
    rows.handle_action(
        &UiAction::new(button, UiActionKind::Activated),
        &views,
        &mut ui,
    );
    assert!(matches!(
        views.drain_actions().as_slice(),
        [crate::UiAuthorAction::EnsureEventHandler(_)]
    ));
    views.set_surface(crate::UiAuthorSurface::Logic);
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    assert!(views.inspector_snapshot().unwrap().events.is_empty());
    assert!(!rows.current.iter().any(|key| key.variant == "event-v1"));
}

#[test]
fn run_draft_query_counts_edit_or_ime_but_not_focus_or_pending() {
    let (views, mut ui, mut rows, _, _, _) = fixture("OverlayPanel");
    let input = control(&mut rows, "widget.name", "ui-row-text");
    ui.runtime_mut().scene_mut().request_focus(input);
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(360., 600.), Default::default());
    assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
    rows.begin_action_batch(&views);
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(input, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_text("local draft");
        });
    assert!(
        rows.has_unconfirmed_draft(ui.runtime().scene()),
        "query runs before action dispatch"
    );
    confirm(&mut rows, &views, &mut ui, input, "local draft");
    // Enter 确认后焦点跳到下一字段；本例继续在本字段验证 IME 草稿，先点回。
    ui.runtime_mut().scene_mut().request_focus(input);
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(360., 600.), Default::default());
    rows.finish_dispatch(input, UiInspectorDispatchResult::Pending);
    assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
    ui.runtime_mut().scene_mut().update_with_event(
        Vec2::new(360., 600.),
        Default::default(),
        eui::UiEventKind::Ime(eui::UiImeEvent {
            preedit: "候选".into(),
            cursor: Some((0, 6)),
        }),
    );
    assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
    assert!(rows.cancel_focused_draft_for_transition(&mut ui, &views));
    assert_eq!(text(&ui, input).0, "local draft");
    assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
    assert_eq!(ui.runtime().scene().focused_widget(), Some(input));
    assert!(
        rows.row_state
            .values()
            .filter_map(|r| r.submitted.as_ref())
            .any(|submission| submission.pending.is_some())
    );
}
#[test]
fn protected_value_event_rows_are_disabled_and_cannot_queue_handler_intents() {
    let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
    let mut protected = (*document).clone();

    protected.nodes.get_mut(&node).unwrap().tag = "TextInput".into();
    protected
        .nodes
        .get_mut(&node)
        .unwrap()
        .attributes
        .insert("password".into(), "true".into());
    views.set_document(Some(Arc::new(protected)), 7);
    views.set_selection(Some(node));
    rows.set_author_project_context(Some(cell_project::ProjectRevision::new(2)));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let events = views.inspector_snapshot().unwrap().events;
    assert_eq!(events.len(), 2);
    assert!(
        events
            .iter()
            .all(|event| !event.runtime_supported && event.runtime_note.is_some())
    );
    for event in events {
        let button = control(
            &mut rows,
            &format!("behavior.event:{}", event.host_event),
            "ui-row-toggle",
        );
        let semantics = ui
            .runtime()
            .scene()
            .with_widget(button, |widget| widget.semantics())
            .unwrap();
        assert_eq!(
            ui.runtime()
                .scene()
                .with_widget(button, |widget| widget.is_enabled()),
            Some(false)
        );
        assert!(semantics.label.unwrap().contains("安全宿主"));
        rows.handle_action(
            &UiAction::new(button, UiActionKind::Activated),
            &views,
            &mut ui,
        );
    }
    assert!(views.drain_actions().is_empty());
}
#[test]
fn activating_event_entry_preserves_focused_draft_until_host_surface_transition() {
    let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
    let document = (*document).clone();
    views.set_document(Some(Arc::new(document)), 7);
    views.set_selection(Some(node));
    rows.set_author_project_context(Some(cell_project::ProjectRevision::new(2)));
    rows.sync(&mut ui, &views, Some(owner)).unwrap();
    let input = control(&mut rows, "widget.name", "ui-row-text");
    let button = control(&mut rows, "behavior.event:ui.activate", "ui-row-toggle");
    ui.runtime_mut().scene_mut().request_focus(input);
    ui.runtime_mut().update(Vec2::new(360., 600.));
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(input, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_text("unconfirmed")
        });
    rows.begin_action_batch(&views);
    ui.runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: button,
            action: eui::SemanticsAction::Activate,
        });
    let frame = ui.runtime_mut().update(Vec2::new(360., 600.));
    assert!(
        !frame
            .actions
            .iter()
            .any(|action| action.kind == UiActionKind::Submitted)
    );
    assert_eq!(ui.runtime().scene().focused_widget(), Some(input));
    assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
    for action in &frame.actions {
        rows.handle_action(action, &views, &mut ui);
    }
    assert!(matches!(
        views.drain_actions().as_slice(),
        [crate::UiAuthorAction::EnsureEventHandler(_)]
    ));
    assert!(rows.cancel_focused_draft_for_transition(&mut ui, &views));
    assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
}

