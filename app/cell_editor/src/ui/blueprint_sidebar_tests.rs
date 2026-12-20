//! Sidebar initialization exercises real pointer actions and the production menu route.
use super::blueprint_tests::{fixture, settle};
use super::*;
use blueprint_editor_frontend::author_members::DeclarationContext;
use eui::{OverlayPanel, UiAction, Widget};
use eui_components::SideBarHost;
use input::UiInputCollector;
use std::sync::Arc;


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

