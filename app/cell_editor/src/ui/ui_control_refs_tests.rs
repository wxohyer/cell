use super::super::application_run_tests::project_notice;
use super::super::blueprint_tests::{create_asset, fixture, open, settle};
use super::*;
use crate::project_controller::ProjectAssetTemplate;
use ui_editor_frontend::author_view::{UiEventHandlerAction, UiEventHandlerIntent};

fn author_cursor(app: &CellEditor) -> Option<cell_project::ProjectEditCursor> {
    let source = app.project_controller.automation_session().unwrap();
    let context = cell_storage::OperationContext::default();
    pollster::block_on(crate::run_input::read_with_backoff(&context, || async {
        source.author_cursor()
    }))
    .unwrap()
}

fn setup() -> (
    tempfile::TempDir,
    CellEditor,
    db::AssetId,
    ui_editor::UiNodeId,
) {
    let (temporary, mut app, _) = fixture();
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
        .ui_create_widget("Button", Some(root));
    settle(&mut app, Some(outcome));
    let widget = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .values()
        .find(|node| node.tag == "Button")
        .unwrap()
        .id;
    let snapshot = app.project_controller.ui_snapshot().unwrap();
    let intent = UiEventHandlerIntent {
        project: snapshot.project,
        asset,
        project_revision: snapshot.project_revision,
        root,
        revision: snapshot.document_revision,
        target: Some(widget),
        host_event: "ui.activate".into(),
        action: UiEventHandlerAction::Ensure,
    };
    let outcome = app.project_controller.ui_ensure_event_handler(&intent);
    settle(&mut app, Some(outcome));
    app.set_ui_author_surface(UiAuthorSurface::Logic).unwrap();
    settle(&mut app, None);
    (temporary, app, asset, widget)
}
fn document(app: &CellEditor) -> ui_editor::layout_document::LayoutDocument {
    app.project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .clone()
}
fn add(app: &mut CellEditor, widget: ui_editor::UiNodeId, operation: UiControlReferenceOperation) {
    let source = app
        .hierarchy_context(crate::hierarchy_views::HierarchyKind::Ui)
        .unwrap();
    let target = reference_target(app.current_ui_reference_geometry().unwrap());
    app.apply_ui_control_reference(source, widget.to_string(), target, None, operation);
    settle(app, None);
}

#[test]
fn control_reference_three_replacement_entries_are_one_command_and_undo_restores_exact_author() {
    for operation in [
        UiControlReferenceOperation::Reference,
        UiControlReferenceOperation::GetValue,
        UiControlReferenceOperation::GetText,
    ] {
        let (_temporary, mut app, _asset, widget) = setup();
        let before = document(&app);
        let snapshot = app.project_controller.blueprint_snapshot().unwrap().clone();
        let (before_cursor, before_history) = {
            let session = app.project_controller.automation_session().unwrap();
            (author_cursor(&app), session.history_state().unwrap())
        };
        app.sync_ui_control_reference_tools();
        assert_eq!(
            document(&app),
            before,
            "capability/menu projection is read-only"
        );
        add(&mut app, widget, operation);
        let after = app.project_controller.blueprint_snapshot().unwrap();
        let after_history = {
            let session = app.project_controller.automation_session().unwrap();
            let cursor = author_cursor(&app);
            if let Some(before_cursor) = before_cursor {
                let cursor = cursor.expect("formal Session author cursor must remain available");
                assert_eq!(cursor.session, before_cursor.session);
                assert_eq!(
                    cursor.seq,
                    before_cursor.seq + 1,
                    "exactly one accepted command"
                );
                assert_eq!(
                    after.project_revision, snapshot.project_revision,
                    "creating a reference must not publish or save pending Root"
                );
            } else {
                assert_eq!(
                    after.project_revision.value(),
                    snapshot.project_revision.value() + 1
                );
            }
            session.history_state().unwrap()
        };
        assert_eq!(after.document_revision, snapshot.document_revision + 1);
        assert_eq!(
            after_history.undo_len,
            before_history.undo_len + 1,
            "one atomic history step"
        );
        let count = if operation == UiControlReferenceOperation::Reference {
            1
        } else {
            2
        };
        assert_eq!(
            after.document.nodes.len(),
            snapshot.document.nodes.len() + count
        );
        assert_eq!(
            after.document.connections.len(),
            snapshot.document.connections.len() + count - 1
        );
        let undo = app
            .project_controller
            .handle("project", ProjectExplorerAction::Undo);
        settle(&mut app, Some(undo));
        assert_eq!(document(&app), before);
        if let Some(before_cursor) = before_cursor {
            let session = app.project_controller.automation_session().unwrap();
            let cursor = author_cursor(&app).unwrap();
            assert_eq!(cursor.session, before_cursor.session);
            assert_eq!(
                cursor.seq,
                before_cursor.seq + 2,
                "Undo is one formal accepted command"
            );
            assert_eq!(
                session.current_explorer_snapshot().unwrap().generation,
                snapshot.project_revision.value()
            );
            let history = session.history_state().unwrap();
            assert_eq!(history.undo_len, before_history.undo_len);
            assert_eq!(history.redo_len, after_history.redo_len + 1);
        }
    }
}

#[test]
fn control_reference_rejects_foreign_owner_and_stale_geometry_without_author_mutation() {
    let (_temporary, mut app, _asset, widget) = setup();
    let before = document(&app);
    let revision = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .project_revision;
    let source = app
        .hierarchy_context(crate::hierarchy_views::HierarchyKind::Ui)
        .unwrap();
    let target = reference_target(app.current_ui_reference_geometry().unwrap());
    let mut foreign = source;
    foreign.asset = cell_id::SystemIdGenerator.generate();
    app.apply_ui_control_reference(
        foreign,
        widget.to_string(),
        target,
        None,
        UiControlReferenceOperation::Reference,
    );
    let (id, kind, text) = project_notice(&app, "editor-operation").unwrap();
    assert_eq!(kind, eui::MessageKind::Warning);
    assert_eq!(text, "控件来源已过期，请从当前界面重新添加");
    let mut stale = target;
    stale.lease += 1;
    app.apply_ui_control_reference(
        source,
        widget.to_string(),
        stale,
        None,
        UiControlReferenceOperation::GetText,
    );
    assert_eq!(
        project_notice(&app, "editor-operation"),
        Some((
            id,
            eui::MessageKind::Warning,
            "控件和蓝图不属于同一界面，或落点视图已变化".into()
        ))
    );
    assert!(!app.project_controller.has_pending_operation());
    assert_eq!(document(&app), before);
    assert_eq!(
        app.project_controller
            .ui_snapshot()
            .unwrap()
            .project_revision,
        revision
    );
}

#[test]
fn deleting_referenced_control_preserves_graph_and_handler_undo_redo_and_saved_reopen() {
    let (temporary, mut app, asset, widget) = setup();
    add(&mut app, widget, UiControlReferenceOperation::GetText);
    let bound = document(&app);
    let bound_definition = bound
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap()
        .clone();
    let original_targets = bound.attachment.as_ref().unwrap().slot.targets.clone();
    let outcome = app.project_controller.ui_delete_nodes(vec![widget]);
    settle(&mut app, Some(outcome));
    let unbound = document(&app);
    assert!(!unbound.nodes.contains_key(&widget));
    assert_eq!(
        unbound
            .attachment
            .as_ref()
            .unwrap()
            .inline_definition()
            .unwrap(),
        &bound_definition
    );
    assert!(
        unbound
            .attachment
            .as_ref()
            .unwrap()
            .slot
            .targets
            .values()
            .all(|target| target.node() != widget)
    );
    let error = {
        // This read lease must end before closing the editor and opening a new writer.
        let session = app.project_controller.automation_session().unwrap();
        let revision = app
            .project_controller
            .ui_snapshot()
            .unwrap()
            .project_revision;
        let frozen = pollster::block_on(crate::run_input::resolve_asset(
            session.as_ref(),
            asset,
            revision,
            crate::run_input::RunReadPolicy::ConfirmedAuthor,
            Default::default(),
            cell_storage::OperationContext::default(),
        ))
        .unwrap();
        crate::run_compile::prepare_run(
            std::sync::Arc::new(frozen),
            &::blueprint::builtin_operation_specs(),
        )
        .err()
        .expect("unbound references must reject run preparation")
    };
    assert!(
        !error.is_empty(),
        "unbound references must not run with a guessed replacement"
    );
    assert_eq!(document(&app), unbound);
    let undo = app
        .project_controller
        .handle("project", ProjectExplorerAction::Undo);
    settle(&mut app, Some(undo));
    assert_eq!(document(&app), bound);
    assert_eq!(
        document(&app).attachment.unwrap().slot.targets,
        original_targets
    );
    let redo = app
        .project_controller
        .handle("project", ProjectExplorerAction::Redo);
    settle(&mut app, Some(redo));
    assert_eq!(document(&app), unbound);
    let save = app.project_controller.ui_save();
    settle(&mut app, Some(save));
    drop(app);
    let mut reopened = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
        eui_winit::PlatformKind::Windows,
    ));
    reopened
        .project_controller
        .set_user_state_root_for_test(temporary.path().join("user-state"));
    let outcome =
        reopened
            .project_controller
            .open_project(crate::command::ProjectSelection::NativePath(
                temporary
                    .path()
                    .join("blueprint.cell")
                    .to_string_lossy()
                    .into_owned(),
            ));
    settle(&mut reopened, Some(outcome));
    open(&mut reopened, asset);
    assert_eq!(document(&reopened), unbound);
}

#[test]
fn control_reference_three_entries_keep_the_original_formal_command_mapping() {
    for operation in [
        UiControlReferenceOperation::Reference,
        UiControlReferenceOperation::GetValue,
        UiControlReferenceOperation::GetText,
    ] {
        let (_temporary, mut app, _asset, widget) = setup();
        let before = document(&app);
        let before_nodes = app
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .len();
        add(&mut app, widget, operation);
        let after = document(&app);
        assert_eq!(
            after.nodes, before.nodes,
            "reference commands must not alter UI author widgets"
        );
        let graph = app.project_controller.blueprint_snapshot().unwrap();
        let added = &graph.document.nodes[before_nodes..];
        assert_eq!(
            added[0].template,
            blueprint_editor::NodeTemplate::GetBinding
        );
        let blueprint_editor::NodeProperty::Binding(Some(binding)) = added[0].property else {
            panic!("formal GetBinding reference required")
        };
        assert_eq!(
            after.attachment.as_ref().unwrap().slot.targets[&binding].node(),
            widget
        );
        assert!(
            after
                .attachment
                .as_ref()
                .unwrap()
                .inline_definition()
                .unwrap()
                .bindings
                .iter()
                .any(|declaration| declaration.id == binding
                    && declaration.kind == blueprint_editor::BindingKind::LocalTarget)
        );
        if operation == UiControlReferenceOperation::Reference {
            assert_eq!(added.len(), 1);
        } else {
            assert_eq!(added.len(), 2);
            assert_eq!(added[1].template, blueprint_editor::NodeTemplate::HostQuery);
            let expected = if operation == UiControlReferenceOperation::GetValue {
                ::blueprint::HostOperation::UiGetValue
            } else {
                ::blueprint::HostOperation::UiGetText
            };
            let blueprint_editor::NodeProperty::HostCall(call) = &added[1].property else {
                panic!("formal HostQuery required")
            };
            assert_eq!(call.operation, Some(expected));
            assert_eq!(
                call.version,
                ::blueprint::builtin_operation_specs()
                    .iter()
                    .find(|spec| spec.operation == expected)
                    .unwrap()
                    .version
            );
            assert!(
                graph
                    .document
                    .connections
                    .iter()
                    .any(|edge| edge.from_node == added[0].id && edge.to_node == added[1].id)
            );
        }
        // This is a product regression: the retired picker is not a second visible entry point.
        let mut old_form = false;
        fn visit(widget: &dyn eui::Widget, found: &mut bool) {
            *found |= widget
                .as_any()
                .is::<crate::spatial_author_document::LocalReferenceForm>();
            widget.visit_all_children(&mut |child| visit(child, found));
        }
        app.declarative
            .runtime()
            .scene()
            .with_widget(app.ids.editor_focus_target, |widget| {
                visit(widget, &mut old_form)
            });
        assert!(!old_form, "UI Logic must mount the graph directly");
    }
}
