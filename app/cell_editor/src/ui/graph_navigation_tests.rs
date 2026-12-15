//! Graph discovery and navigation keep the complete UI owner in ProjectSession.
use super::blueprint_tests::{create_asset, fixture, open, settle};
use super::*;
use crate::project_controller::ProjectAssetTemplate;
use blueprint_editor::{BlueprintDefinition, GraphTarget};
use eui::{Select, SelectOption, UiAction, UiActionValue, UiSelectionKey};
use ui_editor_frontend::author_view::{UiAuthorSurface, UiEventHandlerIntent};

fn event_intent(app: &CellEditor, event: &str) -> UiEventHandlerIntent {
    let snapshot = app.project_controller.ui_snapshot().unwrap();
    UiEventHandlerIntent {
        project: snapshot.project,
        asset: snapshot.asset,
        project_revision: snapshot.project_revision,
        root: snapshot.document.as_ref().unwrap().root,
        revision: snapshot.document_revision,
        target: None,
        host_event: event.into(),
        action: ui_editor_frontend::author_view::UiEventHandlerAction::Ensure,
    }
}

fn create_handlers(app: &mut CellEditor) {
    for event in ["ui.mount", "ui.unmount"] {
        let outcome = app
            .project_controller
            .ui_ensure_event_handler(&event_intent(app, event));
        settle(app, Some(outcome));
    }
    create_empty_graph(app);
}

pub(super) fn create_empty_graph(app: &mut CellEditor) -> GraphTarget {
    let original_surface = app.ui_author_surface().unwrap();
    app.set_ui_author_surface(UiAuthorSurface::Logic).unwrap();
    settle(app, None);
    let context = app.project_controller.blueprint_edit_context().unwrap();
    let before = definition(app);
    let request = cell_semantics::SemanticActionRequest {
        request_id: cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator),
        target: blueprint_editor::behavior::definition_ref(context.asset.into_raw(), before.id),
        operation: "behavior.graph_create".parse().unwrap(),
        arguments: std::collections::BTreeMap::from([(
            "behavior.name".parse().unwrap(),
            cell_semantics::SemanticValue::Text("Scratch".into()),
        )]),
        expected_revision: Some(context.document_revision),
        dry_run: false,
    };
    let outcome =
        app.project_controller
            .apply_behavior_author_request(context, request, "添加空图");
    settle(app, Some(outcome));
    let definition = definition(app);
    let graph = definition
        .graphs
        .iter()
        .find(|g| g.name == "Scratch")
        .unwrap();
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph: graph.id,
    };
    app.set_ui_author_surface(original_surface).unwrap();
    settle(app, None);
    target
}

fn definition(app: &CellEditor) -> BlueprintDefinition {
    let snapshot = app.project_controller.ui_snapshot().unwrap();
    let document = snapshot.document.as_ref().unwrap();
    document
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap()
        .clone()
}

fn author_state(
    app: &CellEditor,
) -> (
    ui_editor::layout_document::LayoutDocument,
    u64,
    cell_project::ProjectRevision,
    bool,
    cell_project::ProjectHistoryState,
) {
    let snapshot = app.project_controller.ui_snapshot().unwrap();
    (
        snapshot.document.as_ref().unwrap().clone(),
        snapshot.document_revision,
        snapshot.project_revision,
        snapshot.dirty,
        app.project_controller.document_history_for_test(),
    )
}

fn directory(app: &CellEditor) -> (WidgetId, Vec<SelectOption>, Option<String>) {
    let id = app
        .declarative
        .output()
        .id("blueprint-graph-select")
        .unwrap();
    app.declarative
        .runtime()
        .scene()
        .with_widget(id, |widget| {
            let select = widget.as_any().downcast_ref::<Select>().unwrap();
            (
                id,
                select.options().to_vec(),
                select.value().map(str::to_owned),
            )
        })
        .unwrap()
}

fn graph_option(app: &CellEditor, target: GraphTarget) -> String {
    let GraphTarget::Definition { graph, .. } = target;
    let suffix = format!(":{graph}");
    directory(app)
        .1
        .iter()
        .find(|option| option.value().ends_with(&suffix))
        .unwrap()
        .value()
        .to_owned()
}

fn choose_key(app: &mut CellEditor, key: String) {
    let (id, _, _) = directory(app);
    assert!(app.process_graph_directory_action(
        &UiAction::new(id, UiActionKind::SelectionChanged).with_value(UiActionValue::Selection {
            key: Some(UiSelectionKey::Text(key)),
            index: 0
        })
    ));
    settle(app, None);
}

fn choose(app: &mut CellEditor, graph: GraphTarget) {
    let key = graph_option(app, graph);
    choose_key(app, key);
    assert_eq!(
        app.project_controller.blueprint_graph_target().unwrap(),
        graph
    );
    assert_eq!(
        app.project_controller.blueprint_snapshot().unwrap().graph,
        graph
    );
}

fn logic(app: &mut CellEditor) {
    app.set_ui_author_surface(UiAuthorSurface::Logic).unwrap();
    settle(app, None);
}

fn hint(app: &CellEditor) -> String {
    let id = app.declarative.output().id("blueprint-graph-hint").unwrap();
    app.declarative
        .runtime()
        .scene()
        .with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::Label>()
                .unwrap()
                .text()
                .to_owned()
        })
        .unwrap()
}

fn scratch_target(definition: &BlueprintDefinition) -> GraphTarget {
    let graph = definition
        .graphs
        .iter()
        .find(|graph| graph.name == "Scratch")
        .unwrap();
    assert!(graph.data.nodes.is_empty());
    GraphTarget::Definition {
        definition: definition.id,
        graph: graph.id,
    }
}

#[test]
fn main_event_canvas_opens_the_requested_event_entry_without_author_changes() {
    let (_temp, mut app, _) = fixture();
    let asset = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, asset);
    for event in ["ui.mount", "ui.unmount"] {
        let intent = event_intent(&app, event);
        let outcome = app.project_controller.ui_ensure_event_handler(&intent);
        settle(&mut app, Some(outcome));
    }
    let complete = definition(&app);
    assert_eq!(complete.graphs.len(), 1);
    let expected = complete
        .handlers
        .iter()
        .find(|handler| handler.host_event == "ui.unmount")
        .unwrap()
        .entry;
    let intent = event_intent(&app, "ui.unmount");
    let root = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .root;
    let outcome = app.project_controller.ui_select_node(root);
    settle(&mut app, Some(outcome));
    let before = author_state(&app);
    assert!(app.author_views.request_event_handler(intent).unwrap());
    app.process_author_actions();
    settle(&mut app, None);
    assert_eq!(app.ui_author_surface(), Some(UiAuthorSurface::Logic));
    assert_eq!(
        app.project_controller.blueprint_selected_node(),
        Some(expected)
    );
    assert_eq!(author_state(&app), before);
    assert!(app.pending_ui_entry_focus.is_none());
}

#[test]
fn current_graph_creation_is_one_command_with_undo_redo_and_save_reopen() {
    let (temp, mut app, _) = fixture();
    let asset = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, asset);
    let outcome = app
        .project_controller
        .ui_ensure_event_handler(&event_intent(&app, "ui.mount"));
    settle(&mut app, Some(outcome));
    let before = definition(&app);
    let history = app.project_controller.document_history_for_test().undo_len;
    create_empty_graph(&mut app);
    let after = definition(&app);
    assert_eq!(after.graphs.len(), before.graphs.len() + 1);
    assert_eq!(after.main_event_graph, before.main_event_graph);
    assert_eq!(
        app.project_controller.document_history_for_test().undo_len,
        history + 1
    );
    let outcome = app
        .project_controller
        .handle("project", ProjectExplorerAction::Undo);
    settle(&mut app, Some(outcome));
    assert_eq!(definition(&app), before);
    let outcome = app
        .project_controller
        .handle("project", ProjectExplorerAction::Redo);
    settle(&mut app, Some(outcome));
    assert_eq!(definition(&app), after);
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    let outcome = app.project_controller.close_project();
    settle(&mut app, Some(outcome));
    let outcome =
        app.project_controller
            .open_project(crate::command::ProjectSelection::NativePath(
                temp.path()
                    .join("blueprint.cell")
                    .to_string_lossy()
                    .into_owned(),
            ));
    settle(&mut app, Some(outcome));
    open(&mut app, asset);
    assert_eq!(definition(&app), after);
}

#[test]
fn ui_graph_directory_initial_selection_counts_and_empty_main_are_view_only() {
    let (_temp, mut app, _) = fixture();
    let asset = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, asset);
    create_handlers(&mut app);
    let definition = definition(&app);
    let before = author_state(&app);
    let initial = definition
        .graphs
        .iter()
        .find(|graph| !graph.data.nodes.is_empty())
        .unwrap();
    logic(&mut app);
    assert_eq!(
        app.project_controller.blueprint_graph_target().unwrap(),
        GraphTarget::Definition {
            definition: definition.id,
            graph: initial.id,
        }
    );
    let (_, options, selected) = directory(&app);
    assert_eq!(
        options
            .iter()
            .filter(|option| !option.value().starts_with("normalize:"))
            .count(),
        definition.graphs.len()
    );
    for graph in &definition.graphs {
        assert!(options.iter().any(|option| option.label()
            == format!(
                "{} · {} 节点 / {} 连线",
                graph.name,
                graph.data.nodes.len(),
                graph.data.connections.len()
            )));
    }
    assert_eq!(
        selected,
        Some(graph_option(
            &app,
            app.project_controller.blueprint_graph_target().unwrap()
        ))
    );
    assert!(!hint(&app).contains("当前图为空"));
    choose(&mut app, scratch_target(&definition));
    assert!(hint(&app).contains("当前图为空"));
    assert!(hint(&app).contains("图目录"));
    app.refresh_scene_ui();
    settle(&mut app, None);
    assert_eq!(
        app.project_controller.blueprint_graph_target().unwrap(),
        scratch_target(&definition),
        "explicit empty Scratch selection survives refresh"
    );
    assert_eq!(
        author_state(&app),
        before,
        "opening and switching graphs creates no author/history change"
    );
}

#[test]
fn ui_graph_directory_rejects_old_selection_lease_and_keeps_each_document_selection() {
    let (_temp, mut app, _) = fixture();
    let first = create_asset(&mut app, ProjectAssetTemplate::Ui);
    let second = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, first);
    create_handlers(&mut app);
    let first_definition = definition(&app);
    logic(&mut app);
    let unmount_graph = app
        .project_controller
        .ui_behavior_graph("ui.unmount", None)
        .unwrap();
    let old_option = graph_option(&app, unmount_graph);
    let first_scratch = scratch_target(&first_definition);
    choose(&mut app, first_scratch);
    let before = author_state(&app);
    choose_key(&mut app, old_option.clone());
    assert_eq!(
        app.project_controller.blueprint_graph_target().unwrap(),
        first_scratch,
        "a directory option from the previous graph lease must be rejected"
    );
    assert_eq!(author_state(&app), before);
    open(&mut app, second);
    create_handlers(&mut app);
    let second_definition = definition(&app);
    logic(&mut app);
    let second_scratch = scratch_target(&second_definition);
    choose(&mut app, second_scratch);
    let second_before = author_state(&app);
    choose_key(&mut app, old_option);
    assert_eq!(
        app.project_controller.blueprint_graph_target().unwrap(),
        second_scratch,
        "a foreign document directory lease cannot select another asset's graph"
    );
    assert_eq!(author_state(&app), second_before);
    open(&mut app, first);
    logic(&mut app);
    assert_eq!(
        app.project_controller.blueprint_graph_target().unwrap(),
        first_scratch
    );
    assert_eq!(
        app.project_controller.blueprint_snapshot().unwrap().graph,
        first_scratch
    );
    assert_eq!(app.project_controller.document_history_for_test(), before.4);
    open(&mut app, second);
    logic(&mut app);
    assert_eq!(
        app.project_controller.blueprint_graph_target().unwrap(),
        second_scratch
    );
    assert_eq!(
        app.project_controller.blueprint_snapshot().unwrap().graph,
        second_scratch
    );
    assert_eq!(author_state(&app), second_before);
}

#[test]
fn ui_existing_event_handler_opens_without_pending_write_or_identity_history_change() {
    let (_temp, mut app, _) = fixture();
    let asset = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, asset);
    create_handlers(&mut app);
    let expected = app
        .project_controller
        .ui_behavior_graph("ui.mount", None)
        .unwrap();
    let intent = event_intent(&app, "ui.mount");
    let before = author_state(&app);
    let outcome = app.project_controller.ui_ensure_event_handler(&intent);
    assert!(outcome.error_code.is_none(), "{outcome:?}");
    assert!(
        !app.project_controller.has_pending_operation(),
        "existing handler must bypass prepare/apply"
    );
    assert_eq!(author_state(&app), before);
    let root = intent.root;
    app.set_ui_author_surface(UiAuthorSurface::Layout).unwrap();
    settle(&mut app, None);
    let outcome = app.project_controller.ui_select_node(root);
    settle(&mut app, Some(outcome));
    assert!(
        app.author_views
            .inspector_snapshot()
            .unwrap()
            .events
            .iter()
            .any(|event| event.host_event == "ui.mount" && event.has_handler)
    );
    assert!(app.author_views.request_event_handler(intent).unwrap());
    app.process_author_actions();
    // Navigation can queue an authorized Blueprint snapshot read. The Host's
    // generic pending flag includes reads, so it cannot identify an author write.
    assert_eq!(
        app.project_controller
            .ui_snapshot()
            .unwrap()
            .document_revision,
        before.1,
        "opening an existing handler does not change the owner revision"
    );
    settle(&mut app, None);
    assert_eq!(app.ui_author_surface(), Some(UiAuthorSurface::Logic));
    assert_eq!(
        app.project_controller.blueprint_graph_target().unwrap(),
        expected
    );
    assert_eq!(author_state(&app), before);
}

#[test]
fn ui_graph_navigation_keeps_one_command_history_and_all_graphs_on_save_reopen() {
    let (temp, mut app, _) = fixture();
    let asset = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, asset);
    create_handlers(&mut app);
    let complete = definition(&app);
    let unmount_graph = app
        .project_controller
        .ui_behavior_graph("ui.unmount", None)
        .unwrap();
    let history = app.project_controller.document_history_for_test();
    logic(&mut app);
    choose(&mut app, scratch_target(&complete));
    choose(&mut app, unmount_graph);
    assert_eq!(app.project_controller.document_history_for_test(), history);
    let outcome = app
        .project_controller
        .handle("project", ProjectExplorerAction::Undo);
    settle(&mut app, Some(outcome));
    let undone = definition(&app);
    assert_eq!(undone.graphs.len(), complete.graphs.len() - 1);
    assert!(!undone.graphs.iter().any(|graph| graph.name == "Scratch"));
    assert_eq!(
        app.project_controller.ui_behavior_graph("ui.unmount", None),
        Some(unmount_graph),
        "one Undo removes the last graph-create Command, never navigation or a different event"
    );
    assert_eq!(
        app.project_controller.document_history_for_test().undo_len,
        history.undo_len - 1
    );
    let outcome = app
        .project_controller
        .handle("project", ProjectExplorerAction::Redo);
    settle(&mut app, Some(outcome));
    assert_eq!(
        definition(&app),
        complete,
        "Redo restores all graph, node, pin and connection identities"
    );
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    let saved = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .clone();
    assert!(!app.project_controller.ui_snapshot().unwrap().dirty);
    let outcome = app.project_controller.close_project();
    settle(&mut app, Some(outcome));
    let outcome =
        app.project_controller
            .open_project(crate::command::ProjectSelection::NativePath(
                temp.path()
                    .join("blueprint.cell")
                    .to_string_lossy()
                    .into_owned(),
            ));
    settle(&mut app, Some(outcome));
    open(&mut app, asset);
    assert_eq!(
        app.project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap(),
        &saved
    );
    assert_eq!(definition(&app), complete);
    logic(&mut app);
    assert_eq!(
        directory(&app)
            .1
            .iter()
            .filter(|option| !option.value().starts_with("normalize:"))
            .count(),
        complete.graphs.len()
    );
    for graph in &complete.graphs {
        choose(
            &mut app,
            GraphTarget::Definition {
                definition: complete.id,
                graph: graph.id,
            },
        );
        let snapshot = app.project_controller.blueprint_snapshot().unwrap();
        assert_eq!(snapshot.document.nodes.len(), graph.data.nodes.len());
        assert_eq!(
            snapshot.document.connections.len(),
            graph.data.connections.len()
        );
        assert_eq!(
            snapshot.author_definition.as_ref().unwrap().as_ref(),
            &complete
        );
    }
}
