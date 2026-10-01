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
    // These cases cover already-authored legacy multi-graph documents.
    app.project_controller.use_legacy_ui_authoring_for_test();
    for event in ["ui.mount", "ui.unmount"] {
        let outcome = app
            .project_controller
            .ui_ensure_event_handler(&event_intent(app, event));
        settle(app, Some(outcome));
    }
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
        app.project_controller.history_state_for_test(),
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
    let GraphTarget::Definition { graph, .. } = target else {
        panic!("inline graph required")
    };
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
    assert_eq!(app.project_controller.blueprint_graph_target(), graph);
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

fn main_target(definition: &BlueprintDefinition) -> GraphTarget {
    let graph = definition
        .graphs
        .iter()
        .find(|graph| graph.name == "main")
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
fn legacy_event_canvas_conversion_is_one_command_with_undo_redo_and_save_reopen() {
    let (temp, mut app, _) = fixture();
    let asset = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, asset);
    create_handlers(&mut app);
    let legacy = definition(&app);
    logic(&mut app);
    choose(&mut app, main_target(&legacy));
    let before = author_state(&app);
    let key = directory(&app)
        .1
        .into_iter()
        .find(|option| option.value().starts_with("normalize:"))
        .unwrap()
        .value()
        .to_owned();
    choose_key(&mut app, key);
    let normalized = definition(&app);
    assert_eq!(normalized.graphs.len(), 1);
    assert_eq!(normalized.main_event_graph, Some(normalized.graphs[0].id));
    let old_nodes: std::collections::BTreeSet<_> = legacy
        .graphs
        .iter()
        .flat_map(|graph| graph.data.nodes.iter().map(|node| node.id))
        .collect();
    assert_eq!(
        normalized.graphs[0]
            .data
            .nodes
            .iter()
            .map(|node| node.id)
            .collect::<std::collections::BTreeSet<_>>(),
        old_nodes
    );
    assert_eq!(
        app.project_controller.history_state_for_test().undo_len,
        before.4.undo_len + 1
    );
    let outcome = app
        .project_controller
        .handle("project", ProjectExplorerAction::Undo);
    settle(&mut app, Some(outcome));
    assert_eq!(definition(&app), legacy);
    let outcome = app
        .project_controller
        .handle("project", ProjectExplorerAction::Redo);
    settle(&mut app, Some(outcome));
    assert_eq!(definition(&app), normalized);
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
    assert_eq!(definition(&app), normalized);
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
        app.project_controller.blueprint_graph_target(),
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
            app.project_controller.blueprint_graph_target()
        ))
    );
    assert!(!hint(&app).contains("当前图为空"));
    choose(&mut app, main_target(&definition));
    assert!(hint(&app).contains("当前图为空"));
    assert!(hint(&app).contains("图目录"));
    app.refresh_scene_ui();
    settle(&mut app, None);
    assert_eq!(
        app.project_controller.blueprint_graph_target(),
        main_target(&definition),
        "explicit empty-main selection survives refresh"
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
    let old_main = graph_option(&app, main_target(&first_definition));
    let unmount = app
        .project_controller
        .ui_behavior_graph("ui.unmount", None)
        .unwrap();
    choose(&mut app, unmount);
    let before = author_state(&app);
    choose_key(&mut app, old_main.clone());
    assert_eq!(
        app.project_controller.blueprint_graph_target(),
        unmount,
        "a directory option from the previous graph lease must be rejected"
    );
    assert_eq!(author_state(&app), before);
    open(&mut app, second);
    create_handlers(&mut app);
    let second_definition = definition(&app);
    logic(&mut app);
    let second_main = main_target(&second_definition);
    choose(&mut app, second_main);
    let second_before = author_state(&app);
    choose_key(&mut app, old_main);
    assert_eq!(
        app.project_controller.blueprint_graph_target(),
        second_main,
        "a foreign document directory lease cannot select another asset's graph"
    );
    assert_eq!(author_state(&app), second_before);
    open(&mut app, first);
    logic(&mut app);
    assert_eq!(app.project_controller.blueprint_graph_target(), unmount);
    open(&mut app, second);
    logic(&mut app);
    assert_eq!(app.project_controller.blueprint_graph_target(), second_main);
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
    assert_eq!(app.project_controller.blueprint_graph_target(), expected);
    assert_eq!(author_state(&app), before);
}

#[test]
fn ui_graph_navigation_keeps_one_command_history_and_all_graphs_on_save_reopen() {
    let (temp, mut app, _) = fixture();
    let asset = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, asset);
    create_handlers(&mut app);
    let complete = definition(&app);
    let last_created = app
        .project_controller
        .ui_behavior_graph("ui.unmount", None)
        .unwrap();
    let history = app.project_controller.history_state_for_test();
    logic(&mut app);
    choose(&mut app, main_target(&complete));
    choose(&mut app, last_created);
    assert_eq!(app.project_controller.history_state_for_test(), history);
    let outcome = app
        .project_controller
        .handle("project", ProjectExplorerAction::Undo);
    settle(&mut app, Some(outcome));
    assert!(
        app.project_controller
            .ui_behavior_graph("ui.unmount", None)
            .is_none(),
        "one Undo removes the last ensure Command, never a graph-navigation step"
    );
    assert_eq!(
        app.project_controller.history_state_for_test().undo_len,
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

#[test]
fn ui_host_getter_picker_is_view_only_and_confirms_one_author_transaction() {
    let (_temp, mut app, _) = fixture();
    let asset = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, asset);
    let root = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .root;
    let outcome = app
        .project_controller
        .ui_create_widget("Slider", Some(root));
    settle(&mut app, Some(outcome));
    let slider = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .values()
        .find(|node| node.tag == "Slider")
        .unwrap()
        .id;
    let outcome = app
        .project_controller
        .ui_ensure_event_handler(&event_intent(&app, "ui.mount"));
    settle(&mut app, Some(outcome));
    logic(&mut app);
    let snapshot = app.project_controller.blueprint_snapshot().unwrap().clone();
    let index = snapshot
        .spatial_local_choices
        .iter()
        .position(|choice| choice.reference == ui_editor::widget_ref(asset, slider))
        .unwrap();
    let before = author_state(&app);
    let (select, _add, operation, confirm) =
        app.editor_documents.ui_local_controls(&app.declarative);
    app.declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(select, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<Select>()
                .unwrap()
                .set_selected(Some(index))
        });
    app.declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(operation, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<Select>()
                .unwrap()
                .set_selected(Some(0))
        });
    assert_eq!(author_state(&app), before);
    for id in [select, operation] {
        assert!(!app.editor_documents.is_navigation_action(
            &app.declarative,
            &UiAction::new(id, UiActionKind::SelectionChanged)
        ));
        let result = app
            .editor_documents
            .action(
                &mut app.declarative,
                &mut app.project_controller,
                &UiAction::new(id, UiActionKind::SelectionChanged),
            )
            .unwrap();
        assert!(result.status.contains("已选择"));
    }
    assert_eq!(author_state(&app), before);
    assert_eq!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(confirm, |widget| widget.is_enabled()),
        Some(true)
    );
    let result = app
        .editor_documents
        .action(
            &mut app.declarative,
            &mut app.project_controller,
            &UiAction::new(confirm, UiActionKind::Activated),
        )
        .unwrap();
    settle(&mut app, Some(result));
    let after = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(
        after.project_revision.value(),
        snapshot.project_revision.value() + 1
    );
    assert_eq!(
        after.document.nodes.len(),
        snapshot.document.nodes.len() + 2
    );
    assert_eq!(
        after.document.connections.len(),
        snapshot.document.connections.len() + 1
    );
    let undo = app
        .project_controller
        .handle("project", ProjectExplorerAction::Undo);
    settle(&mut app, Some(undo));
    assert_eq!(author_state(&app).0, before.0);
}
