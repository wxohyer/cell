//! Fresh-project offline controls; no VM, compatibility fixture or author writes.
use super::super::blueprint_tests::settle;
use super::*;
use crate::command::ProjectSelection;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use eui_winit::PlatformKind;
use std::time::{Duration, Instant};

fn fixture() -> (tempfile::TempDir, CellEditor, BreakpointRecord) {
    let root = "/Volumes/App/codex/cell-blueprint-debugging-20261011";
    std::fs::create_dir_all(root).unwrap();
    let directory = tempfile::Builder::new()
        .prefix("p3-offline-controls-")
        .tempdir_in(root)
        .unwrap();
    let mut app =
        CellEditor::new_with_platform(PlatformCapabilities::for_platform(PlatformKind::Windows));
    app.project_controller
        .set_product_user_state_provider_for_test(directory.path().join("user-state"));
    let outcome = app
        .project_controller
        .create_project(ProjectSelection::NativePath(
            directory
                .path()
                .join("offline.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut app, Some(outcome));
    let deadline = Instant::now() + Duration::from_secs(30);
    while app.project_controller.breakpoint_configuration().is_err() {
        if let Some(outcome) = app.project_controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            app.apply_project_outcome(outcome);
        }
        assert!(
            Instant::now() < deadline,
            "personal configuration did not load"
        );
        std::thread::yield_now();
    }
    let mut ids = SequenceIdGenerator::new(100);
    let record = BreakpointRecord {
        target: BreakpointTarget {
            project: app.project_controller.current_project_id().unwrap(),
            asset: ids.generate(),
            definition: ids.generate(),
            graph: ids.generate(),
            node: ids.generate(),
        },
        enabled: true,
    };
    (directory, app, record)
}

fn records(app: &CellEditor) -> Vec<BreakpointRecord> {
    let configuration = app.project_controller.breakpoint_configuration().unwrap();
    configuration
        .page(
            configuration.project(),
            configuration.generation(),
            0,
            MAX_PAGE_RECORDS,
        )
        .unwrap()
        .records
}

#[test]
fn offline_selected_controls_keep_disabled_records_and_require_explicit_clear() {
    let (_directory, mut app, record) = fixture();
    app.project_controller.set_breakpoint(0, record).unwrap();
    app.open_runtime_debugger().unwrap();
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert!(app.breakpoint_list_model().available);
    assert!(
        app.execute_debugger_intent(DebuggerIntent::RemoveSelectedBreakpoint)
            .is_err()
    );
    assert_eq!(records(&app), vec![record]);

    app.execute_debugger_intent(DebuggerIntent::SelectBreakpoint(0))
        .unwrap();
    app.execute_debugger_intent(DebuggerIntent::ToggleSelectedBreakpoint)
        .unwrap();
    assert_eq!(
        records(&app),
        vec![BreakpointRecord {
            enabled: false,
            ..record
        }]
    );
    assert_eq!(app.debugger_ui.selected_breakpoint, Some(record.target));
    app.execute_debugger_intent(DebuggerIntent::Refresh)
        .unwrap();
    app.sync_runtime_debugger();
    assert_eq!(app.debugger_ui.selected_breakpoint, Some(record.target));
    app.execute_debugger_intent(DebuggerIntent::ToggleSelectedBreakpoint)
        .unwrap();
    assert_eq!(records(&app), vec![record]);
    app.execute_debugger_intent(DebuggerIntent::RemoveSelectedBreakpoint)
        .unwrap();
    assert!(records(&app).is_empty());

    let generation = app
        .project_controller
        .breakpoint_configuration()
        .unwrap()
        .generation();
    app.project_controller
        .set_breakpoint(generation, record)
        .unwrap();
    app.sync_runtime_debugger();
    assert_eq!(app.debugger_ui.selected_breakpoint, None);
    app.execute_debugger_intent(DebuggerIntent::ClearBreakpoints)
        .unwrap();
    assert!(records(&app).is_empty());
    assert!(app.application_run_ui.shared.borrow().is_none());
}

#[test]
fn first_offline_debugger_tab_selection_mounts_personal_breakpoints_without_run() {
    let (_directory, mut app, record) = fixture();
    app.project_controller.set_breakpoint(0, record).unwrap();
    assert!(app.debugger_ui.view.is_none());
    assert!(!app.poll_runtime_debugger());
    let (_, host, container) = app.tool_view_owner("debugger").unwrap();
    assert_eq!(host, app.ids.secondary_side_bar);
    let action = select_tool_tab(&mut app, host, &container);
    assert_ne!(action.source, app.ids.panel);
    assert_ne!(action.source, host);
    let before = app.project_controller.history_state_for_test();
    process_first_tab_selection(&mut app, action);
    assert_eq!(app.project_controller.history_state_for_test(), before);
    assert!(app.breakpoint_list_model().available);
    assert_eq!(
        app.debugger_ui.breakpoint_page.as_ref().unwrap().records,
        vec![record]
    );
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert!(app.application_run_ui.preparing.is_none());
}

/// TabView updates its selection before emitting this device-independent action.
/// Do not call CellEditor::update/poll after it: that would conceal the first-frame bug.
fn select_tool_tab(app: &mut CellEditor, host: WidgetId, container: &str) -> eui::UiAction {
    let (source, index) = app
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(host, |widget| {
            let host = widget
                .as_any_mut()
                .downcast_mut::<eui_components::SideBarHost>()
                .unwrap();
            assert!(host.set_active_key(container));
            let index = host
                .pages()
                .iter()
                .position(|page| page.key == container)
                .unwrap();
            (host.tab_id(), index)
        })
        .unwrap();
    eui::UiAction::new(source, eui::UiActionKind::SelectionChanged).with_value(
        eui::UiActionValue::Selection {
            index,
            key: Some(eui::UiSelectionKey::Text(container.into())),
        },
    )
}

fn process_first_tab_selection(app: &mut CellEditor, action: eui::UiAction) {
    assert!(app.debugger_ui.view.is_none());
    let mut frame = eui::UiFrame::default();
    frame.actions.push(action);
    app.process_frame(frame, Vec2::new(1440., 1000.));
    assert!(
        app.debugger_ui.view.is_some(),
        "first selection must mount before a second input/update"
    );
    let breakpoint_list = app
        .debugger_ui
        .template_output_mut()
        .unwrap()
        .id("debug-breakpoint-list")
        .unwrap();
    assert!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(breakpoint_list, |widget| {
                widget.as_any().is::<eui::widgets::ListView>()
            })
            .unwrap(),
        "the first processed frame must expose the actual breakpoint list"
    );
    assert!(app.breakpoint_list_model().available);
    assert!(app.debugger_ui.proof.is_none());
    assert!(app.debugger_ui.lease.is_none());
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert!(app.application_run_ui.preparing.is_none());
    assert!(!app.application_run_ui.tasks.is_pending());
}

#[test]
fn first_debugger_selection_follows_moved_host_and_nonliteral_container_without_author_writes() {
    use super::super::blueprint_tests::{create_asset, open};
    let (_directory, mut app, _) = fixture();
    let asset = create_asset(
        &mut app,
        crate::project_controller::ProjectAssetTemplate::Blueprint,
    );
    open(&mut app, asset);
    let before = app.project_controller.blueprint_snapshot().unwrap().clone();
    let before_bytes = serde_json::to_vec(before.author_definition.as_deref().unwrap()).unwrap();
    let history = app.project_controller.history_state_for_test();
    assert!(app.debugger_ui.view.is_none());
    let (_, original_host, original_container) = app.tool_view_owner("debugger").unwrap();
    let mut page = app
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(original_host, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui_components::SideBarHost>()
                .unwrap()
                .take_page(&original_container)
                .unwrap()
        })
        .unwrap();
    page.key = "p6-moved-debugger-container".into();
    let destination = app.ids.primary_side_bar;
    app.declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(destination, |widget| {
            assert!(
                widget
                    .as_any_mut()
                    .downcast_mut::<eui_components::SideBarHost>()
                    .unwrap()
                    .insert_page(0, page)
            );
        });
    let (_, host, container) = app.tool_view_owner("debugger").unwrap();
    assert_eq!(host, destination);
    assert_ne!(container, "debugger");
    let action = select_tool_tab(&mut app, host, &container);
    process_first_tab_selection(&mut app, action);
    assert_eq!(
        app.debugger_ui.start_graph,
        app.project_controller.blueprint_edit_context()
    );
    assert_eq!(app.project_controller.history_state_for_test(), history);
    let after = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(
        serde_json::to_vec(after.author_definition.as_deref().unwrap()).unwrap(),
        before_bytes
    );
    assert_eq!(after.project_revision, before.project_revision);
    assert_eq!(after.document_revision, before.document_revision);
    assert_eq!(after.dirty, before.dirty);
}

#[test]
fn debugger_tab_intent_rejects_wrong_source_key_and_not_yet_selected_container() {
    let (_directory, mut app, _) = fixture();
    let (_, host, container) = app.tool_view_owner("debugger").unwrap();
    let source = app
        .declarative
        .runtime()
        .scene()
        .with_widget(host, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui_components::SideBarHost>()
                .unwrap()
                .tab_id()
        })
        .unwrap();
    let intent = |source, key: &str| {
        eui::UiAction::new(source, eui::UiActionKind::SelectionChanged).with_value(
            eui::UiActionValue::Selection {
                index: 0,
                key: Some(eui::UiSelectionKey::Text(key.into())),
            },
        )
    };
    assert!(!app.handle_runtime_debugger_tab_action(&intent(source, &container)));
    let actual = select_tool_tab(&mut app, host, &container);
    assert!(!app.handle_runtime_debugger_tab_action(&intent(app.ids.panel, &container)));
    assert!(!app.handle_runtime_debugger_tab_action(&intent(source, "properties")));
    assert!(app.debugger_ui.view.is_none());
    process_first_tab_selection(&mut app, actual);
}

#[test]
fn failed_remount_retires_previous_actions_until_a_new_panel_is_installed() {
    let (_directory, mut app, record) = fixture();
    app.project_controller.set_breakpoint(0, record).unwrap();
    app.open_runtime_debugger().unwrap();
    let old_source = app
        .debugger_ui
        .template_output_mut()
        .unwrap()
        .id("debug-breakpoint-clear")
        .unwrap();
    let clear = eui::UiAction::new(old_source, UiActionKind::Activated);
    let slot = app.ids.debugger_panel;
    for unavailable in [WidgetId::nil(), old_source] {
        app.ids.debugger_panel = unavailable;
        assert!(app.mount_runtime_debugger().is_err());
        assert!(app.debugger_ui.projection_stale);
        assert!(!app.handle_debugger_action(&clear));
    }
    app.ids.debugger_panel = slot;
    app.mount_runtime_debugger().unwrap();
    assert!(!app.debugger_ui.projection_stale);
    assert!(!app.handle_debugger_action(&clear));
    assert_eq!(records(&app), [record]);
}

#[test]
fn stale_configuration_rejects_retained_clear_before_reprojection() {
    let (_directory, mut app, record) = fixture();
    app.project_controller.set_breakpoint(0, record).unwrap();
    app.open_runtime_debugger().unwrap();
    app.execute_debugger_intent(DebuggerIntent::SelectBreakpoint(0))
        .unwrap();
    let disabled = BreakpointRecord {
        enabled: false,
        ..record
    };
    app.project_controller.set_breakpoint(1, disabled).unwrap();
    assert!(
        app.execute_debugger_intent(DebuggerIntent::ClearBreakpoints)
            .is_err()
    );
    assert!(
        app.execute_debugger_intent(DebuggerIntent::ToggleSelectedBreakpoint)
            .is_err()
    );
    assert_eq!(records(&app), vec![disabled]);
    app.sync_runtime_debugger();
    assert_eq!(app.debugger_ui.selected_breakpoint, Some(record.target));
    app.execute_debugger_intent(DebuggerIntent::RemoveSelectedBreakpoint)
        .unwrap();
    assert!(records(&app).is_empty());
}

#[test]
fn retained_list_rejects_another_project_and_reopened_session_even_at_same_generation() {
    let mut ids = SequenceIdGenerator::new(1);
    let project = ids.generate();
    let other_project = ids.generate();
    let configuration = BreakpointConfiguration::new(project);
    let lease = BreakpointListLease {
        project,
        session: 7,
        generation: 0,
    };
    assert!(lease.validate(Some(project), 7, &configuration).is_ok());
    assert!(lease.validate(Some(project), 8, &configuration).is_err());
    assert!(
        lease
            .validate(Some(other_project), 7, &configuration)
            .is_err()
    );
    assert!(lease.validate(None, 7, &configuration).is_err());
    assert!(
        lease
            .validate(
                Some(project),
                7,
                &BreakpointConfiguration::new(other_project)
            )
            .is_err()
    );
}

#[test]
fn offline_pagination_reports_total_and_never_truncates_the_configuration() {
    let (_directory, mut app, record) = fixture();
    let mut ids = SequenceIdGenerator::new(1_000);
    for generation in 0..(MAX_PAGE_RECORDS + 1) {
        let mut record = record;
        record.target.node = ids.generate();
        app.project_controller
            .set_breakpoint(generation as u64, record)
            .unwrap();
    }
    app.open_runtime_debugger().unwrap();
    let page = app.debugger_ui.breakpoint_page.as_ref().unwrap();
    assert_eq!(page.total, MAX_PAGE_RECORDS + 1);
    assert_eq!(page.records.len(), MAX_PAGE_RECORDS);
    assert!(app.breakpoint_list_model().next);
    assert!(!app.breakpoint_list_model().previous);
    app.execute_debugger_intent(DebuggerIntent::NextBreakpoints)
        .unwrap();
    let page = app.debugger_ui.breakpoint_page.as_ref().unwrap();
    assert_eq!(page.offset, MAX_PAGE_RECORDS);
    assert_eq!(page.records.len(), 1);
    assert!(app.breakpoint_list_model().previous);
    assert!(!app.breakpoint_list_model().next);
    app.execute_debugger_intent(DebuggerIntent::PreviousBreakpoints)
        .unwrap();
    assert_eq!(app.debugger_ui.breakpoint_page.as_ref().unwrap().offset, 0);
    assert_eq!(
        app.project_controller
            .breakpoint_configuration()
            .unwrap()
            .len(),
        MAX_PAGE_RECORDS + 1
    );
}

#[test]
fn paused_personal_target_uses_code_identity_and_rejects_foreign_or_generated_locations() {
    let mut ids = SequenceIdGenerator::new(1);
    let project: db::ProjectId = ids.generate();
    let library: db::AssetId = ids.generate();
    let endpoint: db::AssetId = ids.generate();
    let definition = ids.generate();
    let source = ::blueprint::DefinitionSourceKey {
        resource: ::blueprint::FrozenResourceRef {
            project: project.into_raw(),
            resource: library.into_raw(),
            kind: ::blueprint::ResourceKind::Blueprint,
            version: ::blueprint::ResourceVersion::Author {
                project_revision: 1,
                document_revision: 1,
                fingerprint: [7; 32],
            },
        },
        definition,
    };
    let mut location = ::blueprint::SourceLocation {
        owner: ::blueprint::SourceOwner {
            project: project.into_raw(),
            resource: library.into_raw(),
            definition,
        },
        graph: ids.generate(),
        node: Some(ids.generate()),
        pin: None,
        port: None,
    };
    let target = personal_breakpoint_target(source, &location).unwrap();
    assert_eq!(target.asset, library);
    assert_ne!(target.asset, endpoint);
    location.owner.resource = endpoint.into_raw();
    assert!(personal_breakpoint_target(source, &location).is_err());
    location.owner.resource = library.into_raw();
    location.node = None;
    assert!(personal_breakpoint_target(source, &location).is_err());
}

#[test]
fn hidden_debugger_defers_projection_but_consumes_breakpoint_changes_and_restores_on_show() {
    let (_directory, mut app, record) = fixture();
    app.open_runtime_debugger().unwrap();
    assert!(
        app.runtime_debugger_visible(),
        "an explicit open must present its current model in the same call"
    );
    let (region, host, container) = app.tool_view_owner("debugger").unwrap();
    let old_source = app
        .debugger_ui
        .template_output_mut()
        .unwrap()
        .id("debug-breakpoint-clear")
        .unwrap();
    app.with_workbench_mut(|workbench| workbench.set_region_visible(region, false));
    let size = Vec2::new(1440., 900.);
    for _ in 0..3 {
        app.declarative
            .runtime_mut()
            .scene_mut()
            .update(size, eui::UiInput::default());
    }
    let history = app.project_controller.history_state_for_test();
    for _ in 0..8 {
        assert!(!app.poll_runtime_debugger());
        let frame = app
            .declarative
            .runtime_mut()
            .scene_mut()
            .update(size, eui::UiInput::default());
        assert!(!frame.mesh_changed);
        assert!(frame.timings.base_mesh_reused);
        assert_eq!(frame.timings.layout_passes, 0);
    }
    app.project_controller.set_breakpoint(0, record).unwrap();
    assert!(!app.poll_runtime_debugger());
    assert_eq!(
        app.debugger_ui.breakpoint_page.as_ref().unwrap().records,
        vec![record]
    );
    assert_eq!(
        app.debugger_ui
            .template_output_mut()
            .unwrap()
            .id("debug-breakpoint-clear"),
        Some(old_source),
        "hidden projection must retain old widgets until visible"
    );
    let frame = app
        .declarative
        .runtime_mut()
        .scene_mut()
        .update(size, eui::UiInput::default());
    assert!(!frame.mesh_changed);
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert_eq!(app.project_controller.history_state_for_test(), history);

    app.show_runtime_debugger_panel();
    assert!(!app.poll_runtime_debugger());
    assert_ne!(
        app.debugger_ui
            .template_output_mut()
            .unwrap()
            .id("debug-breakpoint-clear"),
        Some(old_source)
    );
    assert_eq!(
        app.declarative.runtime().scene().with_widget(
            app.debugger_ui
                .template_output_mut()
                .unwrap()
                .id("debug-breakpoint-list")
                .unwrap(),
            |widget| widget
                .as_any()
                .downcast_ref::<eui::ListView>()
                .unwrap()
                .items()
                .len()
        ),
        Some(1)
    );
    for _ in 0..3 {
        app.declarative
            .runtime_mut()
            .scene_mut()
            .update(size, eui::UiInput::default());
    }
    for _ in 0..8 {
        assert!(!app.poll_runtime_debugger());
        let frame = app
            .declarative
            .runtime_mut()
            .scene_mut()
            .update(size, eui::UiInput::default());
        assert!(!frame.mesh_changed);
        assert_eq!(frame.timings.layout_passes, 0);
    }
    // An expanded region with the debugger's individual view folded is hidden too.
    app.declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(host, |widget| {
            let host = widget
                .as_any_mut()
                .downcast_mut::<eui_components::SideBarHost>()
                .unwrap();
            assert!(host.merge_page_into(
                &container,
                eui_components::SideBarPage::new(
                    "debugger-other",
                    "Other",
                    Box::new(eui::Label::new("Other"))
                ),
                eui_components::SideBarViewPlacement::Bottom,
            ));
            host.set_view_expanded(&container, "debugger", false);
        });
    assert!(!app.runtime_debugger_visible());
    app.open_runtime_debugger().unwrap();
    assert!(
        app.runtime_debugger_visible(),
        "explicit reopen must expand a folded debugger view"
    );
    assert_eq!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(host, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui_components::SideBarHost>()
                    .unwrap()
                    .view_expanded(&container, "debugger")
            }),
        Some(Some(true))
    );
}
