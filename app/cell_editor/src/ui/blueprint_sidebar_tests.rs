//! Sidebar initialization exercises real pointer actions and the production menu route.
use super::blueprint_tests::{fixture, settle};
use super::*;
use blueprint_editor_frontend::author_members::DeclarationContext;
use eui::{OverlayPanel, UiAction, Widget};
use eui_components::SideBarHost;
use input::UiInputCollector;
use std::sync::Arc;

#[cfg(feature = "memory-first-authoring")]
#[path = "retained_sidebar_tests.rs"]
mod retained_sidebar_tests;

const SIZE: Vec2 = Vec2::new(1440.0, 1000.0);
const FUNCTIONS: &str = "function-declarations";
const VARIABLES: &str = "variable-declarations";
const MEMBERS: &str = "blueprint-variables";

#[derive(Debug, PartialEq)]
struct AuthorState {
    definition: Option<Arc<blueprint_editor::BlueprintDefinition>>,
    document_revision: u64,
    project_revision: cell_project::ProjectRevision,
    document_history: Option<cell_project::ProjectHistoryState>,
    dirty: bool,
    history: (bool, bool, usize, usize),
}

fn author_state(app: &CellEditor) -> AuthorState {
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    let history = app.project_controller.history_state_for_test();
    AuthorState {
        definition: snapshot.author_definition.clone(),
        document_revision: snapshot.document_revision,
        project_revision: snapshot.project_revision,
        document_history: app
            .project_controller
            .automation_session()
            .unwrap()
            .document_session()
            .map(|_| app.project_controller.document_history_for_test()),
        dirty: snapshot.dirty,
        history: (
            history.can_undo,
            history.can_redo,
            history.undo_len,
            history.redo_len,
        ),
    }
}

#[cfg(feature = "memory-first-authoring")]
fn author_cursor(source: &cell_project::ProjectSessionHandle) -> cell_project::ProjectEditCursor {
    pollster::block_on(cell_project::retry_immutable_session_read(
        &cell_storage::OperationContext::default(),
        "read sidebar author cursor",
        || async { source.author_cursor() },
    ))
    .unwrap()
    .expect("document session author cursor")
}

fn active_key(app: &CellEditor) -> String {
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.ids.secondary_side_bar, |widget| {
            widget
                .as_any()
                .downcast_ref::<SideBarHost>()
                .unwrap()
                .active_key()
                .unwrap()
                .to_owned()
        })
        .unwrap()
}

fn assert_member_trees(app: &CellEditor) {
    assert!(app.variable_tree.is_some());
    assert!(app.function_tree.is_some());
    assert!(app.blueprint_functions.is_none());
    assert!(app.blueprint_variables.is_none());
    assert_eq!(active_key(app), MEMBERS);
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.ids.secondary_side_bar, |widget| {
            let host = widget.as_any().downcast_ref::<SideBarHost>().unwrap();
            assert_eq!(
                host.view_keys(MEMBERS).unwrap(),
                [MEMBERS, "blueprint-functions"]
            );
            let top = host.view_content_bounds(MEMBERS, MEMBERS).unwrap();
            let bottom = host
                .view_content_bounds(MEMBERS, "blueprint-functions")
                .unwrap();
            assert!(top.height() > 0.0 && bottom.height() > 0.0);
            assert!(top.max.y <= bottom.min.y);
        })
        .unwrap();
    for name in ["blueprint-functions-panel", "blueprint-variables-panel"] {
        let id = app.declarative.output().id(name).unwrap();
        app.declarative
            .runtime()
            .scene()
            .with_widget(id, |widget| {
                assert_eq!(
                    widget
                        .as_any()
                        .downcast_ref::<OverlayPanel>()
                        .unwrap()
                        .children()
                        .count(),
                    1
                );
            })
            .unwrap();
    }
}

fn click_secondary_tab(app: &mut CellEditor, key: &str) {
    assert_ne!(active_key(app), key, "exercise a real selection change");
    let (source, bounds) = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.ids.secondary_side_bar, |widget| {
            let host = widget.as_any().downcast_ref::<SideBarHost>().unwrap();
            let tab = host
                .tabs()
                .pages()
                .iter()
                .find(|page| page.key() == Some(key))
                .unwrap()
                .id();
            (host.tab_id(), host.tabs().tab_bounds(tab).unwrap())
        })
        .unwrap();
    assert_ne!(source, app.ids.secondary_side_bar);
    assert!(bounds.width() > 0.0 && bounds.height() > 0.0);

    let mut input = UiInputCollector::default();
    input.pointer_moved((bounds.min + bounds.max) * 0.5);
    let mut selected = false;
    for pressed in [true, false] {
        if pressed {
            input.primary_pressed();
        } else {
            input.primary_released();
        }
        let frame = app.update(&input.next_frame_with_delta(None, 0.0), SIZE);
        selected |= frame.actions.iter().any(|action| {
            action.source == source
                && action.kind == UiActionKind::SelectionChanged
                && matches!(
                    &action.value,
                    UiActionValue::Selection {
                        key: Some(UiSelectionKey::Text(selected_key)),
                        ..
                    } if selected_key == key
                )
        });
        app.process_frame(frame, SIZE);
    }
    assert!(
        selected,
        "pointer must emit the internal tab selection action"
    );
    settle(app, None);
    assert_eq!(active_key(app), key);
}

fn panel_projection(app: &CellEditor, key: &str) -> (DeclarationContext, Vec<WidgetId>) {
    assert_eq!(active_key(app), key);
    let (form, slot) = match key {
        FUNCTIONS => (
            app.blueprint_functions.as_ref().unwrap(),
            app.ids.function_declarations_panel,
        ),
        VARIABLES => (
            app.blueprint_variables.as_ref().unwrap(),
            app.ids.variable_declarations_panel,
        ),
        _ => panic!("not a declaration page: {key}"),
    };
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    let expected = DeclarationContext::from_graph(
        app.project_controller.blueprint_edit_context().unwrap(),
        snapshot.author_definition.as_ref().unwrap().id,
    );
    assert_eq!(form.context(), expected);
    let roots = app
        .declarative
        .runtime()
        .scene()
        .with_widget(slot, |widget| {
            let panel = widget.as_any().downcast_ref::<OverlayPanel>().unwrap();
            assert!(panel.bounds().width() > 0.0 && panel.bounds().height() > 0.0);
            panel
                .children()
                .map(|child| {
                    assert!(
                        child.bounds().width() > 0.0 && child.bounds().height() > 0.0,
                        "installed form must occupy the visible slot"
                    );
                    child.id()
                })
                .collect::<Vec<_>>()
        })
        .unwrap();
    assert_eq!(roots.len(), 1, "exactly one form fills the slot");
    (form.context(), roots)
}

fn open_from_menu(app: &mut CellEditor, key: &str) {
    let command_key = match key {
        FUNCTIONS => "view.blueprint-functions",
        VARIABLES => "view.blueprint-variables",
        _ => panic!("not a declaration page: {key}"),
    };
    let mut frame = UiFrame::default();
    frame.actions.push(
        UiAction::new(app.ids.title_menu, UiActionKind::Activated)
            .with_value(UiActionValue::Text(command_key.to_owned())),
    );
    app.process_frame(frame, SIZE);
    settle(app, None);
}

#[test]
fn blueprint_opens_with_stacked_member_trees_and_tab_switching_preserves_them() {
    let (_temporary, mut app, _) = fixture();
    assert_member_trees(&app);
    let before = author_state(&app);
    for key in ["properties", "debugger"] {
        click_secondary_tab(&mut app, key);
        click_secondary_tab(&mut app, MEMBERS);
        assert_member_trees(&app);
    }
    assert_eq!(author_state(&app), before);
}

#[test]
fn switching_documents_selects_members_only_for_blueprints() {
    use super::blueprint_tests::{create_asset, open};
    use crate::project_controller::ProjectAssetTemplate;
    let (_temporary, mut app, blueprint) = fixture();
    app.declarative.runtime_mut().scene_mut().with_widget_mut(
        app.ids.secondary_side_bar,
        |widget| {
            let host = widget.as_any_mut().downcast_mut::<SideBarHost>().unwrap();
            assert!(host.set_view_expanded(MEMBERS, MEMBERS, false));
        },
    );
    let ui = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, ui);
    assert_eq!(active_key(&app), "properties");
    open(&mut app, blueprint);
    assert_member_trees(&app);
}

#[test]
fn sidebar_menu_and_pointer_keep_the_same_form_and_author_state() {
    for key in [FUNCTIONS, VARIABLES] {
        let (_temporary, mut app, _) = fixture();
        assert_member_trees(&app);
        let before = author_state(&app);
        open_from_menu(&mut app, key);
        let menu = panel_projection(&app, key);
        assert_eq!(author_state(&app), before);
        click_secondary_tab(&mut app, "properties");
        assert_eq!(author_state(&app), before);
        click_secondary_tab(&mut app, key);
        assert_eq!(panel_projection(&app, key), menu);
        assert_eq!(author_state(&app), before);
        open_from_menu(&mut app, key);
        assert_eq!(panel_projection(&app, key), menu);
        assert_eq!(author_state(&app), before);
    }
}

#[cfg(feature = "memory-first-authoring")]
#[test]
fn sidebar_switching_preserves_dirty_author_revision_and_history() {
    let (_temporary, mut app, _) = fixture();
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(crate::blueprint_actions::BlueprintEditAction {
        context,
        kind: crate::blueprint_actions::BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Float,
            position: Vec2::new(100.0, 100.0),
        },
    });
    settle(&mut app, None);
    assert_member_trees(&app);
    let before = author_state(&app);
    assert!(before.dirty);
    assert!(before.document_history.unwrap().undo_len > 0);
    for key in ["properties", MEMBERS, "debugger", MEMBERS] {
        click_secondary_tab(&mut app, key);
        if key == MEMBERS {
            assert_member_trees(&app);
        }
        assert_eq!(author_state(&app), before);
    }
}

fn declaration_source(app: &mut CellEditor, page: &str, key: &str) -> WidgetId {
    let form = match page {
        FUNCTIONS => app.blueprint_functions.as_mut().unwrap(),
        VARIABLES => app.blueprint_variables.as_mut().unwrap(),
        _ => panic!("not a declaration page"),
    };
    form.outputs_mut()[0].id(key).unwrap()
}

fn declaration_action(
    app: &mut CellEditor,
    page: &str,
    key: &str,
    kind: UiActionKind,
    value: UiActionValue,
) {
    let source = declaration_source(app, page, key);
    let mut frame = UiFrame::default();
    frame
        .actions
        .push(UiAction::new(source, kind).with_value(value));
    app.process_frame(frame, SIZE);
    settle(app, None);
}

#[cfg(feature = "memory-first-authoring")]
fn await_accepted_declaration(app: &mut CellEditor) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    // This fence is only for successful confirmations, including successful
    // setup in rejection tests. Uncertain/rejected drafts use their own guards.
    while app.blueprint_member_submission.is_some() {
        let frame = app.update(&Default::default(), SIZE);
        app.process_frame(frame, SIZE);
        assert!(
            std::time::Instant::now() < deadline,
            "accepted declaration's UI confirmation did not finish: {:?}",
            app.project_controller.blueprint_edit_context()
        );
        std::thread::yield_now();
    }
}

#[cfg(feature = "memory-first-authoring")]
fn declaration_acceptance_case(page: &str) {
    use super::blueprint_tests::{create_asset, open};
    use crate::project_controller::ProjectAssetTemplate;
    #[cfg(feature = "memory-authoring-test")]
    use crate::project_controller::ProjectAuthoringMode;
    use blueprint_editor::{FunctionPurity, InterfaceVisibility, PinType};
    use cell_project::ProjectAuthorDocumentRequest;

    let (_temporary, mut app, asset) = fixture();
    #[cfg(feature = "memory-authoring-test")]
    assert_eq!(
        app.project_controller.production_authoring_mode().unwrap(),
        ProjectAuthoringMode::Document
    );
    let other = create_asset(&mut app, ProjectAssetTemplate::Ui);
    // Explicit setup publication makes the later document-only save distinct
    // from resource creation; production refresh must never initiate a save.
    let initialized = app.project_controller.save_project();
    settle(&mut app, Some(initialized));
    open(&mut app, other);
    let changed = app.project_controller.ui_create_widget("Button", None);
    settle(&mut app, Some(changed));
    open(&mut app, asset);
    open_from_menu(&mut app, page);
    let source = app.project_controller.automation_session().unwrap();
    let read_other = |source: &cell_project::ProjectSessionHandle| {
        let context = cell_storage::OperationContext::default();
        let request = ProjectAuthorDocumentRequest {
            project: source.manifest().project_id,
            asset: other,
            expected_project_revision: cell_project::ProjectRevision::new(
                author_cursor(source).seq,
            ),
            max_bytes: 32 * 1024 * 1024,
        };
        pollster::block_on(cell_project::retry_immutable_session_read(
            &context,
            "read other dirty document",
            || source.read_author_document(request.clone(), context.clone()),
        ))
        .unwrap()
    };
    let other_before = read_other(&source);
    assert!(other_before.document.dirty);
    let before = author_state(&app);
    assert!(!before.dirty);
    let cursor = author_cursor(&source);
    let saved = app
        .project_controller
        .document_state_for_test()
        .saved_through;
    let expected_name = if page == FUNCTIONS {
        "DoubleValue"
    } else {
        "Counter"
    };
    declaration_action(
        &mut app,
        page,
        "member-name",
        UiActionKind::ValueChanged,
        UiActionValue::Text(expected_name.into()),
    );
    if page == FUNCTIONS {
        declaration_action(
            &mut app,
            page,
            "member-pure",
            UiActionKind::ValueChanged,
            UiActionValue::Bool(true),
        );
        declaration_action(
            &mut app,
            page,
            "member-add-input",
            UiActionKind::Activated,
            UiActionValue::None,
        );
        declaration_action(
            &mut app,
            page,
            "member-add-output",
            UiActionKind::Activated,
            UiActionValue::None,
        );
    } else {
        declaration_action(
            &mut app,
            page,
            "member-initial",
            UiActionKind::ValueChanged,
            UiActionValue::Text("42".into()),
        );
    }
    assert_eq!(
        author_state(&app),
        before,
        "Draft must not modify accepted author state"
    );
    assert_eq!(author_cursor(&source), cursor);
    declaration_action(
        &mut app,
        page,
        "member-apply",
        UiActionKind::Activated,
        UiActionValue::None,
    );
    let accepted = author_state(&app);
    assert!(accepted.dirty);
    assert_eq!(
        accepted.project_revision.value(),
        before.project_revision.value() + 1
    );
    assert_eq!(accepted.document_revision, before.document_revision + 1);
    assert_eq!(author_cursor(&source).session, cursor.session);
    assert_eq!(author_cursor(&source).seq, cursor.seq + 1);
    assert_eq!(
        accepted.document_history.unwrap().undo_len,
        before.document_history.unwrap().undo_len + 1
    );
    assert_eq!(accepted.history, before.history);
    let definition = accepted.definition.as_ref().unwrap();
    if page == FUNCTIONS {
        let function = definition
            .interfaces
            .iter()
            .find(|item| item.name == expected_name)
            .unwrap();
        assert_eq!(function.purity, FunctionPurity::Pure);
        assert_eq!(function.visibility, InterfaceVisibility::Public);
        assert_eq!(function.inputs.len(), 1);
        assert_eq!(function.outputs.len(), 1);
        assert_eq!(function.inputs[0].name, "value1");
        assert_eq!(function.outputs[0].name, "value1");
        assert_eq!(function.inputs[0].data_type, PinType::Integer);
        assert_eq!(function.outputs[0].data_type, PinType::Integer);
        assert_eq!(
            definition.graphs.len(),
            before.definition.as_ref().unwrap().graphs.len() + 1
        );
    } else {
        let variable = definition
            .variables
            .iter()
            .find(|item| item.name == expected_name)
            .unwrap();
        assert_eq!(variable.data_type, PinType::Integer);
        assert_eq!(variable.default, blueprint_editor::AuthorValue::Integer(42));
    }
    await_accepted_declaration(&mut app);
    let dropdown = declaration_source(&mut app, page, "member-existing");
    let options = app
        .declarative
        .runtime()
        .scene()
        .with_widget(dropdown, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::Select>()
                .unwrap()
                .options()
                .iter()
                .map(|option| (option.value().to_owned(), option.label().to_owned()))
                .collect::<Vec<_>>()
        })
        .unwrap();
    eprintln!(
        "accepted sidebar: page={page} member={expected_name} author={} doc={} -> {} seq={} -> {} undo={} -> {} options={options:?}",
        accepted.project_revision.value(),
        before.document_revision,
        accepted.document_revision,
        cursor.seq,
        author_cursor(&source).seq,
        before.document_history.unwrap().undo_len,
        accepted.document_history.unwrap().undo_len
    );
    let form = if page == FUNCTIONS {
        app.blueprint_functions.as_ref().unwrap()
    } else {
        app.blueprint_variables.as_ref().unwrap()
    };
    eprintln!(
        "sidebar receipt: pending={:?} form={:?} current={:?} receipt={:?} draft={} author_pending={}",
        app.blueprint_member_submission.is_some(),
        form.context(),
        app.project_controller.blueprint_edit_context(),
        app.project_controller
            .blueprint_applied_receipt()
            .map(|receipt| (receipt.before, receipt.after)),
        form.has_draft(app.declarative.runtime().scene()),
        app.project_controller.has_pending_author_operation(),
    );
    let selected = options
        .iter()
        .position(|(_, label)| label == expected_name)
        .expect("accepted, unsaved declaration must immediately appear in the mounted dropdown");
    declaration_action(
        &mut app,
        page,
        "member-existing",
        UiActionKind::SelectionChanged,
        UiActionValue::Selection {
            index: selected,
            key: Some(UiSelectionKey::Text(options[selected].0.clone())),
        },
    );
    panel_projection(&app, page);
    let form = if page == FUNCTIONS {
        app.blueprint_functions.as_ref().unwrap()
    } else {
        app.blueprint_variables.as_ref().unwrap()
    };
    assert!(form.selected_member().target.is_some());
    assert!(!form.has_draft(app.declarative.runtime().scene()));
    let confirm = declaration_source(&mut app, page, "member-apply");
    assert!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(confirm, |widget| widget
                .as_any()
                .downcast_ref::<eui::Button>()
                .unwrap()
                .is_enabled())
            .unwrap()
    );
    if page == FUNCTIONS {
        let purity = declaration_source(&mut app, page, "member-pure");
        assert!(
            app.declarative
                .runtime()
                .scene()
                .with_widget(purity, |widget| widget
                    .as_any()
                    .downcast_ref::<eui::Checkbox>()
                    .unwrap()
                    .is_checked())
                .unwrap()
        );
        let visibility = declaration_source(&mut app, page, "member-visibility");
        assert_eq!(
            app.declarative
                .runtime()
                .scene()
                .with_widget(visibility, |widget| widget
                    .as_any()
                    .downcast_ref::<eui::Select>()
                    .unwrap()
                    .value()
                    .map(str::to_owned))
                .unwrap(),
            Some("public".into())
        );
        let rows = app
            .blueprint_functions
            .as_mut()
            .unwrap()
            .outputs_mut()
            .into_iter()
            .skip(1)
            .map(|row| (row.id("row-name").unwrap(), row.id("row-type").unwrap()))
            .collect::<Vec<_>>();
        assert_eq!(rows.len(), 2);
        for (name, ty) in rows {
            assert_eq!(
                app.declarative
                    .runtime()
                    .scene()
                    .with_widget(name, |widget| widget
                        .as_any()
                        .downcast_ref::<eui::TextInput>()
                        .unwrap()
                        .text()
                        .to_owned())
                    .unwrap(),
                "value1"
            );
            assert_eq!(
                app.declarative
                    .runtime()
                    .scene()
                    .with_widget(ty, |widget| widget
                        .as_any()
                        .downcast_ref::<eui::Select>()
                        .unwrap()
                        .selected_option()
                        .unwrap()
                        .label()
                        .to_owned())
                    .unwrap(),
                "整数"
            );
        }
    } else {
        let initial = declaration_source(&mut app, page, "member-initial");
        assert_eq!(
            app.declarative
                .runtime()
                .scene()
                .with_widget(initial, |widget| widget
                    .as_any()
                    .downcast_ref::<eui::TextInput>()
                    .unwrap()
                    .text()
                    .to_owned())
                .unwrap(),
            "42"
        );
    }
    assert!(app.blueprint_member_submission.is_none());
    app.handle_blueprint_command("blueprint-undo");
    settle(&mut app, None);
    assert_eq!(author_cursor(&source).seq, cursor.seq + 2);
    let undone = author_state(&app);
    assert_eq!(
        undone.document_history.unwrap().undo_len,
        before.document_history.unwrap().undo_len
    );
    assert_eq!(undone.document_history.unwrap().redo_len, 1);
    assert_eq!(
        undone.project_revision.value(),
        before.project_revision.value() + 2
    );
    assert_eq!(undone.definition, before.definition);
    if page == FUNCTIONS {
        assert!(
            !undone
                .definition
                .as_ref()
                .unwrap()
                .interfaces
                .iter()
                .any(|item| item.name == expected_name)
        );
    } else {
        assert!(
            !undone
                .definition
                .as_ref()
                .unwrap()
                .variables
                .iter()
                .any(|item| item.name == expected_name)
        );
    }
    app.handle_blueprint_command("blueprint-redo");
    settle(&mut app, None);
    assert_eq!(author_cursor(&source).seq, cursor.seq + 3);
    let redone = author_state(&app);
    assert_eq!(redone.document_history, accepted.document_history);
    assert_eq!(redone.document_history.unwrap().redo_len, 0);
    assert_eq!(redone.definition, accepted.definition);
    assert_eq!(
        redone.project_revision.value(),
        before.project_revision.value() + 3
    );
    assert_eq!(
        app.project_controller
            .document_state_for_test()
            .saved_through,
        saved
    );
    assert_toolbar_save_requires_project(&mut app);
    assert_eq!(author_state(&app), redone);
    assert_eq!(
        app.project_controller
            .document_state_for_test()
            .saved_through,
        saved
    );
    let other_after = read_other(&source);
    assert!(
        other_after.document.dirty,
        "document Save must retain the other accepted dirty body"
    );
    assert_eq!(other_after.document.bytes, other_before.document.bytes);
    assert_eq!(
        other_after.document.revision,
        other_before.document.revision
    );
    assert_eq!(other_after.saved_revision, other_before.saved_revision);
    assert_eq!(author_cursor(&source).seq, cursor.seq + 3);
}

#[cfg(feature = "memory-first-authoring")]
fn assert_toolbar_save_requires_project(app: &mut CellEditor) {
    use crate::project_controller::ProjectControllerErrorCode;
    app.handle_blueprint_command("blueprint-save");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if let Some(outcome) = app.project_controller.poll_async() {
            let rejected = outcome.error_code.is_some();
            if rejected {
                assert_eq!(
                    outcome.error_code,
                    Some(ProjectControllerErrorCode::Session(
                        cell_project::ProjectSessionErrorCode::InvalidRequest
                    )),
                    "{outcome:?}"
                );
                assert!(outcome.status.contains("保存项目"), "{outcome:?}");
            }
            app.apply_project_outcome(outcome);
            if rejected {
                break;
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "toolbar save must reject a non-isolated plan"
        );
        std::thread::yield_now();
    }
    settle(app, None);
}

#[cfg(feature = "memory-first-authoring")]
#[test]
fn sidebar_memory_toolbar_save_requires_an_existing_owner_and_preserves_its_history() {
    let (_temporary, mut app, _) = fixture();
    open_from_menu(&mut app, VARIABLES);
    let initial = author_state(&app);
    assert!(initial.dirty);
    assert_toolbar_save_requires_project(&mut app);
    assert_eq!(author_state(&app), initial);
    let initialized = app.project_controller.save_project();
    settle(&mut app, Some(initialized));
    assert!(!author_state(&app).dirty);
    declaration_action(
        &mut app,
        VARIABLES,
        "member-name",
        UiActionKind::ValueChanged,
        UiActionValue::Text("OnlyChange".into()),
    );
    declaration_action(
        &mut app,
        VARIABLES,
        "member-apply",
        UiActionKind::Activated,
        UiActionValue::None,
    );
    await_accepted_declaration(&mut app);
    let accepted = author_state(&app);
    assert!(accepted.dirty);
    assert!(
        accepted
            .definition
            .as_ref()
            .unwrap()
            .variables
            .iter()
            .any(|item| item.name == "OnlyChange")
    );
    app.handle_blueprint_command("blueprint-save");
    settle(&mut app, None);
    let published = author_state(&app);
    assert!(!published.dirty);
    assert_eq!(published.definition, accepted.definition);
    assert_eq!(published.document_revision, accepted.document_revision);
    assert_eq!(published.document_history, accepted.document_history);
    let state = app.project_controller.document_state_for_test();
    assert_eq!(state.saved_through, accepted.project_revision.value() + 1);
    assert_eq!(state.author, state.saved_through);
    assert!(!state.dirty);
}

#[cfg(feature = "memory-first-authoring")]
#[test]
fn sidebar_memory_unconfirmed_draft_cancel_does_not_change_author_state() {
    for page in [FUNCTIONS, VARIABLES] {
        let (_temporary, mut app, _) = fixture();
        open_from_menu(&mut app, page);
        let before = author_state(&app);
        let source = app.project_controller.automation_session().unwrap();
        let cursor = author_cursor(&source);
        declaration_action(
            &mut app,
            page,
            "member-name",
            UiActionKind::ValueChanged,
            UiActionValue::Text("Unsubmitted".into()),
        );
        for _ in 0..3 {
            settle(&mut app, None);
        }
        assert_eq!(author_state(&app), before);
        assert_eq!(author_cursor(&source), cursor);
        let form = if page == FUNCTIONS {
            app.blueprint_functions.as_ref().unwrap()
        } else {
            app.blueprint_variables.as_ref().unwrap()
        };
        assert!(form.has_draft(app.declarative.runtime().scene()));
        assert!(app.blueprint_member_submission.is_none());
        declaration_action(
            &mut app,
            page,
            "member-cancel",
            UiActionKind::Activated,
            UiActionValue::None,
        );
        let form = if page == FUNCTIONS {
            app.blueprint_functions.as_ref().unwrap()
        } else {
            app.blueprint_variables.as_ref().unwrap()
        };
        assert!(!form.has_draft(app.declarative.runtime().scene()));
        assert_eq!(author_state(&app), before);
        assert_eq!(author_cursor(&source), cursor);
    }
}

#[cfg(feature = "memory-first-authoring")]
#[test]
fn sidebar_memory_pending_submission_survives_unknown_and_unrelated_notifications() {
    let (_temporary, mut app, _) = fixture();
    open_from_menu(&mut app, VARIABLES);
    declaration_action(
        &mut app,
        VARIABLES,
        "member-name",
        UiActionKind::ValueChanged,
        UiActionValue::Text("PendingCounter".into()),
    );
    let source = app.project_controller.automation_session().unwrap();
    let cursor = author_cursor(&source);
    let release = app.project_controller.pause_writer_for_test();
    let confirm = declaration_source(&mut app, VARIABLES, "member-apply");
    let mut frame = UiFrame::default();
    frame
        .actions
        .push(UiAction::new(confirm, UiActionKind::Activated));
    app.process_frame(frame, SIZE);
    assert!(app.blueprint_member_submission.is_some());
    assert!(app.project_controller.has_pending_author_operation());
    app.consume_blueprint_member_outcome(&ProjectControllerOutcome {
        status: "unrelated source observation".into(),
        model_changed: true,
        ..Default::default()
    });
    app.consume_blueprint_member_outcome(&ProjectControllerOutcome {
        status: "write outcome is unknown".into(),
        discard_submitted_edit: true,
        error_code: Some(
            crate::project_controller::ProjectControllerErrorCode::Session(
                cell_project::ProjectSessionErrorCode::StorageUnavailable,
            ),
        ),
        ..Default::default()
    });
    assert!(app.blueprint_member_submission.is_some());
    assert!(
        app.blueprint_variables
            .as_ref()
            .unwrap()
            .has_draft(app.declarative.runtime().scene())
    );
    assert_eq!(author_cursor(&source), cursor);
    release.send(()).unwrap();
    settle(&mut app, None);
    assert!(app.blueprint_member_submission.is_none());
    assert!(
        !app.blueprint_variables
            .as_ref()
            .unwrap()
            .has_draft(app.declarative.runtime().scene())
    );
    assert_eq!(author_cursor(&source).seq, cursor.seq + 1);
}

#[cfg(feature = "memory-first-authoring")]
#[test]
fn sidebar_memory_reconfirm_existing_value_does_not_leave_a_pending_lock() {
    let (_temporary, mut app, _) = fixture();
    open_from_menu(&mut app, VARIABLES);
    declaration_action(
        &mut app,
        VARIABLES,
        "member-name",
        UiActionKind::ValueChanged,
        UiActionValue::Text("ReconfirmCounter".into()),
    );
    declaration_action(
        &mut app,
        VARIABLES,
        "member-apply",
        UiActionKind::Activated,
        UiActionValue::None,
    );
    await_accepted_declaration(&mut app);
    let dropdown = declaration_source(&mut app, VARIABLES, "member-existing");
    let index = app
        .declarative
        .runtime()
        .scene()
        .with_widget(dropdown, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::Select>()
                .unwrap()
                .options()
                .iter()
                .position(|option| option.label() == "ReconfirmCounter")
                .unwrap()
        })
        .unwrap();
    declaration_action(
        &mut app,
        VARIABLES,
        "member-existing",
        UiActionKind::SelectionChanged,
        UiActionValue::Selection {
            index,
            key: Some(UiSelectionKey::Text(index.to_string())),
        },
    );
    let source = app.project_controller.automation_session().unwrap();
    let before = author_state(&app);
    let cursor = author_cursor(&source);
    let context = app.project_controller.blueprint_edit_context().unwrap();
    // Edit back to the original value. The form still owns a real Draft,
    // and only the matching command's no-change result may retire it.
    for name in ["TemporaryCounter", "ReconfirmCounter"] {
        declaration_action(
            &mut app,
            VARIABLES,
            "member-name",
            UiActionKind::ValueChanged,
            UiActionValue::Text(name.into()),
        );
    }
    assert!(
        app.blueprint_variables
            .as_ref()
            .unwrap()
            .has_draft(app.declarative.runtime().scene())
    );
    let release = app.project_controller.pause_writer_for_test();
    let confirm = declaration_source(&mut app, VARIABLES, "member-apply");
    let mut frame = UiFrame::default();
    frame
        .actions
        .push(UiAction::new(confirm, UiActionKind::Activated));
    app.process_frame(frame, SIZE);
    let request = app.blueprint_member_pending_request_for_test().unwrap();
    release.send(()).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if let Some(outcome) = app.project_controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            let complete = outcome.blueprint_submission.is_some();
            if let Some(receipt) = &outcome.blueprint_submission {
                assert_eq!(receipt.request, request);
                assert_eq!(
                    receipt.result,
                    crate::project_controller::BlueprintSubmissionResult::Unchanged {
                        before: context
                    }
                );
            }
            app.apply_project_outcome(outcome);
            if complete {
                break;
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "missing matching no-change receipt"
        );
        std::thread::yield_now();
    }
    await_accepted_declaration(&mut app);
    eprintln!(
        "reconfirm: cursor={:?} -> {:?}, pending={}",
        cursor,
        author_cursor(&source),
        app.blueprint_member_submission.is_some()
    );
    assert!(app.blueprint_member_submission.is_none());
    assert!(
        !app.blueprint_variables
            .as_ref()
            .unwrap()
            .has_draft(app.declarative.runtime().scene())
    );
    assert_eq!(author_state(&app), before);
    assert_eq!(author_cursor(&source), cursor);
}

#[cfg(feature = "memory-first-authoring")]
#[test]
fn sidebar_memory_rejected_declaration_retains_unconfirmed_draft() {
    let (_temporary, mut app, _) = fixture();
    open_from_menu(&mut app, VARIABLES);
    declaration_action(
        &mut app,
        VARIABLES,
        "member-name",
        UiActionKind::ValueChanged,
        UiActionValue::Text("CollisionCounter".into()),
    );
    declaration_action(
        &mut app,
        VARIABLES,
        "member-apply",
        UiActionKind::Activated,
        UiActionValue::None,
    );
    await_accepted_declaration(&mut app);
    let before = author_state(&app);
    let source = app.project_controller.automation_session().unwrap();
    let cursor = author_cursor(&source);
    declaration_action(
        &mut app,
        VARIABLES,
        "member-existing",
        UiActionKind::SelectionChanged,
        UiActionValue::Selection {
            index: 0,
            key: Some(UiSelectionKey::Text("0".into())),
        },
    );
    declaration_action(
        &mut app,
        VARIABLES,
        "member-name",
        UiActionKind::ValueChanged,
        UiActionValue::Text("CollisionCounter".into()),
    );
    let release = app.project_controller.pause_writer_for_test();
    let confirm = declaration_source(&mut app, VARIABLES, "member-apply");
    let mut frame = UiFrame::default();
    frame
        .actions
        .push(UiAction::new(confirm, UiActionKind::Activated));
    app.process_frame(frame, SIZE);
    release.send(()).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut rejected = false;
    loop {
        if let Some(outcome) = app.project_controller.poll_async() {
            rejected |= outcome.error_code.is_some();
            app.apply_project_outcome(outcome);
        }
        if !app.project_controller.has_pending_operation()
            && !app.project_controller.has_pending_author_operation()
        {
            break;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert!(
        rejected,
        "duplicate declaration must produce a real Core rejection"
    );
    settle(&mut app, None);
    assert_eq!(author_state(&app), before);
    assert_eq!(author_cursor(&source), cursor);
    assert!(
        app.blueprint_variables
            .as_ref()
            .unwrap()
            .has_draft(app.declarative.runtime().scene())
    );
    let name = declaration_source(&mut app, VARIABLES, "member-name");
    assert_eq!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(name, |widget| widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text()
                .to_owned())
            .unwrap(),
        "CollisionCounter"
    );
}

#[cfg(feature = "memory-first-authoring")]
#[test]
fn sidebar_memory_function_is_selectable_before_save_and_partial_save_keeps_other_dirty() {
    declaration_acceptance_case(FUNCTIONS);
}

#[cfg(feature = "memory-first-authoring")]
#[test]
fn sidebar_memory_accepted_receipt_waits_for_projection_without_replaying_command() {
    use std::sync::atomic::Ordering;
    for page in [FUNCTIONS, VARIABLES] {
        let (_temporary, mut app, _) = fixture();
        open_from_menu(&mut app, page);
        let name = if page == FUNCTIONS {
            "DelayedReceiptFunction"
        } else {
            "DelayedReceiptVariable"
        };
        declaration_action(
            &mut app,
            page,
            "member-name",
            UiActionKind::ValueChanged,
            UiActionValue::Text(name.into()),
        );
        let source = app.project_controller.automation_session().unwrap();
        let before = author_state(&app);
        let cursor = author_cursor(&source);
        let release_writer = app.project_controller.pause_writer_for_test();
        let confirm = declaration_source(&mut app, page, "member-apply");
        let mut frame = UiFrame::default();
        frame
            .actions
            .push(UiAction::new(confirm, UiActionKind::Activated));
        app.process_frame(frame, SIZE);
        let projection = app.pause_blueprint_member_projection_for_test();
        let submitted_request = app.blueprint_member_pending_request_for_test().unwrap();
        let submitted_context = app.project_controller.blueprint_edit_context().unwrap();
        release_writer.send(()).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut accepted_cursor = None;
        loop {
            if let Some(outcome) = app.project_controller.poll_async_without_publication() {
                assert!(outcome.error_code.is_none(), "{outcome:?}");
                if let Some(receipt) = outcome
                    .blueprint_submission
                    .as_deref()
                    .filter(|receipt| receipt.request == submitted_request)
                {
                    match &receipt.result {
                        crate::project_controller::BlueprintSubmissionResult::Accepted {
                            before: origin,
                            cursor: None,
                        } => {
                            assert_eq!(*origin, submitted_context);
                            // The document receipt identifies the request. The original
                            // session and the installed snapshot must agree on its cursor.
                            let to = author_cursor(&source);
                            assert_eq!(to.session, cursor.session);
                            assert_eq!(to.seq, cursor.seq + 1);
                            assert!(accepted_cursor.replace(to).is_none());
                        }
                        other => panic!(
                            "original declaration did not accept with its authoritative cursor: {other:?}"
                        ),
                    }
                }
                app.apply_project_outcome(outcome);
            }
            if accepted_cursor.is_some_and(|to| {
                app.project_controller
                    .blueprint_snapshot()
                    .is_some_and(|snapshot| snapshot.edit_cursor == Some(to))
            }) && !app.project_controller.has_pending_author_operation()
                && !app.project_controller.background_read_in_flight_for_test()
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "real declaration receipt/projection did not arrive: accepted={accepted_cursor:?}"
            );
            std::thread::yield_now();
        }
        let accepted = author_state(&app);
        assert_eq!(accepted.document_revision, before.document_revision + 1);
        assert_eq!(
            accepted.project_revision.value(),
            before.project_revision.value() + 1
        );
        assert_eq!(
            accepted.document_history.unwrap().undo_len,
            before.document_history.unwrap().undo_len + 1
        );
        assert_eq!(accepted.history, before.history);
        assert_eq!(author_cursor(&source).seq, cursor.seq + 1);
        assert!(app.blueprint_member_submission.is_some());
        app.consume_blueprint_member_outcome(&ProjectControllerOutcome {
            status: "unrelated projection notification".into(),
            model_changed: true,
            ..Default::default()
        });
        assert!(app.blueprint_member_submission.is_some());
        let form = if page == FUNCTIONS {
            app.blueprint_functions.as_ref().unwrap()
        } else {
            app.blueprint_variables.as_ref().unwrap()
        };
        assert!(form.has_draft(app.declarative.runtime().scene()));
        projection.store(true, Ordering::SeqCst);
        // Normal projection refresh, with no replay of the accepted label/Command.
        for _ in 0..2 {
            let frame = app.update(&Default::default(), SIZE);
            app.process_frame(frame, SIZE);
        }
        assert!(
            app.blueprint_member_submission.is_none(),
            "confirmed receipt lost across projection delay"
        );
        let form = if page == FUNCTIONS {
            app.blueprint_functions.as_ref().unwrap()
        } else {
            app.blueprint_variables.as_ref().unwrap()
        };
        assert!(!form.has_draft(app.declarative.runtime().scene()));
        assert_eq!(author_state(&app), accepted);
        assert_eq!(author_cursor(&source).seq, cursor.seq + 1);
        let dropdown = declaration_source(&mut app, page, "member-existing");
        assert!(app.declarative.runtime().scene().with_widget(dropdown, |widget| {
            let options = widget.as_any().downcast_ref::<eui::Select>().unwrap().options();
            eprintln!("delayed confirmation page={page} name={name} options={options:?} accepted={accepted:?}");
            options.iter().any(|option| option.label() == name)
        }).unwrap(), "delayed confirmation dropdown missing page={page} member={name}");
    }
}

#[cfg(feature = "memory-first-authoring")]
#[test]
fn sidebar_memory_rejected_receipt_waits_for_projection_and_preserves_draft() {
    use std::sync::atomic::Ordering;
    let (_temporary, mut app, _) = fixture();
    open_from_menu(&mut app, VARIABLES);
    declaration_action(
        &mut app,
        VARIABLES,
        "member-name",
        UiActionKind::ValueChanged,
        UiActionValue::Text("DelayedCollision".into()),
    );
    declaration_action(
        &mut app,
        VARIABLES,
        "member-apply",
        UiActionKind::Activated,
        UiActionValue::None,
    );
    await_accepted_declaration(&mut app);
    declaration_action(
        &mut app,
        VARIABLES,
        "member-existing",
        UiActionKind::SelectionChanged,
        UiActionValue::Selection {
            index: 0,
            key: Some(UiSelectionKey::Text("0".into())),
        },
    );
    declaration_action(
        &mut app,
        VARIABLES,
        "member-name",
        UiActionKind::ValueChanged,
        UiActionValue::Text("DelayedCollision".into()),
    );
    let before = author_state(&app);
    let source = app.project_controller.automation_session().unwrap();
    let cursor = author_cursor(&source);
    let release_writer = app.project_controller.pause_writer_for_test();
    let confirm = declaration_source(&mut app, VARIABLES, "member-apply");
    let mut frame = UiFrame::default();
    frame
        .actions
        .push(UiAction::new(confirm, UiActionKind::Activated));
    app.process_frame(frame, SIZE);
    let projection = app.pause_blueprint_member_projection_for_test();
    release_writer.send(()).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut rejected = false;
    loop {
        if let Some(outcome) = app.project_controller.poll_async_without_publication() {
            eprintln!("delayed duplicate actual outcome={outcome:?}");
            rejected |= outcome.error_code.is_some() && outcome.discard_submitted_edit;
            app.apply_project_outcome(outcome);
        }
        if rejected
            && !app.project_controller.has_pending_author_operation()
            && !app.project_controller.background_read_in_flight_for_test()
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "real duplicate rejection did not arrive"
        );
        std::thread::yield_now();
    }
    assert!(app.blueprint_member_submission.is_some());
    assert_eq!(author_state(&app), before);
    assert_eq!(author_cursor(&source), cursor);
    projection.store(true, Ordering::SeqCst);
    let frame = app.update(&Default::default(), SIZE);
    app.process_frame(frame, SIZE);
    assert!(app.blueprint_member_submission.is_none());
    assert!(
        app.blueprint_variables
            .as_ref()
            .unwrap()
            .has_draft(app.declarative.runtime().scene())
    );
    assert_eq!(author_state(&app), before);
    assert_eq!(author_cursor(&source), cursor);
}

#[cfg(feature = "memory-first-authoring")]
#[test]
fn sidebar_memory_accepted_command_survives_failed_first_delivery_without_replay() {
    for page in [FUNCTIONS, VARIABLES] {
        let (_temporary, mut app, _) = fixture();
        open_from_menu(&mut app, page);
        declaration_action(
            &mut app,
            page,
            "member-name",
            UiActionKind::ValueChanged,
            UiActionValue::Text("RecoveredDeclaration".into()),
        );
        let source = app.project_controller.automation_session().unwrap();
        let before = author_state(&app);
        let cursor = author_cursor(&source);
        app.project_controller
            .fail_next_blueprint_submission_delivery_for_test();
        let release = app.project_controller.pause_writer_for_test();
        let confirm = declaration_source(&mut app, page, "member-apply");
        let mut frame = UiFrame::default();
        frame
            .actions
            .push(UiAction::new(confirm, UiActionKind::Activated));
        app.process_frame(frame, SIZE);
        let request = app.blueprint_member_pending_request_for_test().unwrap();
        release.send(()).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut accepted = false;
        loop {
            if let Some(outcome) = app.project_controller.poll_async_without_publication() {
                if let Some(receipt) = &outcome.blueprint_submission {
                    assert_eq!(receipt.request, request);
                    assert!(matches!(
                        receipt.result,
                        crate::project_controller::BlueprintSubmissionResult::Accepted { .. }
                    ));
                    assert!(!accepted);
                    accepted = true;
                }
                let failed_delivery = outcome.error_code.is_some();
                if failed_delivery {
                    assert!(accepted);
                    assert!(
                        matches!(
                            outcome.error_code,
                            Some(
                                crate::project_controller::ProjectControllerErrorCode::Session(
                                    cell_project::ProjectSessionErrorCode::Busy
                                )
                            )
                        ),
                        "{outcome:?}"
                    );
                    assert!(
                        outcome
                            .status
                            .contains("deterministic first presentation read failure"),
                        "{outcome:?}"
                    );
                    assert!(!outcome.model_changed && !outcome.discard_submitted_edit);
                }
                app.apply_project_outcome(outcome);
                if failed_delivery {
                    break;
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "missing real accepted write with failed delivery"
            );
            std::thread::yield_now();
        }
        assert_eq!(
            app.blueprint_member_pending_request_for_test(),
            Some(request)
        );
        assert_eq!(author_cursor(&source).seq, cursor.seq + 1);
        await_accepted_declaration(&mut app);
        settle(&mut app, None);
        let after = author_state(&app);
        assert_eq!(after.document_revision, before.document_revision + 1);
        assert_eq!(
            after.project_revision.value(),
            before.project_revision.value() + 1
        );
        assert_eq!(
            after.document_history.unwrap().undo_len,
            before.document_history.unwrap().undo_len + 1
        );
        assert_eq!(after.history, before.history);
        assert_eq!(author_cursor(&source).seq, cursor.seq + 1);
        assert!(app.blueprint_member_submission.is_none());
        let dropdown = declaration_source(&mut app, page, "member-existing");
        assert!(
            app.declarative
                .runtime()
                .scene()
                .with_widget(dropdown, |widget| widget
                    .as_any()
                    .downcast_ref::<eui::Select>()
                    .unwrap()
                    .options()
                    .iter()
                    .any(|option| option.label() == "RecoveredDeclaration"))
                .unwrap()
        );
    }
}

#[cfg(feature = "memory-first-authoring")]
#[test]
fn sidebar_memory_variable_is_selectable_before_save_and_partial_save_keeps_other_dirty() {
    declaration_acceptance_case(VARIABLES);
}

#[test]
fn hidden_declaration_pages_defer_projection_and_restore_the_existing_draft_on_show() {
    for page in [FUNCTIONS, VARIABLES] {
        let (_temporary, mut app, _) = fixture();
        open_from_menu(&mut app, page);
        let before = author_state(&app);
        declaration_action(
            &mut app,
            page,
            "member-name",
            UiActionKind::ValueChanged,
            UiActionValue::Text("Unsubmitted".into()),
        );
        let input = declaration_source(&mut app, page, "member-name");
        app.with_workbench_mut(|workbench| {
            workbench.set_region_visible(WorkbenchRegion::SecondarySideBar, false)
        });
        // A deliberately stale retained widget proves that the hidden projection
        // was deferred, independently of Scene's collapsed-subtree optimizations.
        app.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(input, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::TextInput>()
                    .unwrap()
                    .set_text_silent("deferred projection");
            });
        for _ in 0..2 {
            app.declarative
                .runtime_mut()
                .scene_mut()
                .update(SIZE, Default::default());
        }
        for _ in 0..3 {
            app.poll_blueprint_declarations();
            let frame = app
                .declarative
                .runtime_mut()
                .scene_mut()
                .update(SIZE, Default::default());
            assert_eq!(frame.timings.layout_passes, 0);
            assert!(!frame.mesh_changed);
            app.declarative
                .runtime()
                .scene()
                .with_widget(input, |widget| {
                    assert_eq!(
                        widget
                            .as_any()
                            .downcast_ref::<eui::TextInput>()
                            .unwrap()
                            .text(),
                        "deferred projection"
                    );
                })
                .unwrap();
        }
        app.with_workbench_mut(|workbench| {
            workbench.set_region_visible(WorkbenchRegion::SecondarySideBar, true)
        });
        app.poll_blueprint_declarations();
        assert_eq!(
            declaration_source(&mut app, page, "member-name"),
            input,
            "show must preserve the existing form and its Draft"
        );
        app.declarative
            .runtime()
            .scene()
            .with_widget(input, |widget| {
                assert_eq!(
                    widget
                        .as_any()
                        .downcast_ref::<eui::TextInput>()
                        .unwrap()
                        .text(),
                    "Unsubmitted"
                );
            })
            .unwrap();
        assert_eq!(author_state(&app), before);
    }
}

#[cfg(feature = "memory-first-authoring")]
#[path = "p1_functions_dirty_qa_tests.rs"]
mod p1_functions_dirty_qa_tests;
