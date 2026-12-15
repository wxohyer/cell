//! Reference navigation exercises formal authorship and stable breadcrumb identity.
use super::super::blueprint_tests::{create_asset, fixture, open, settle};
use super::*;
#[cfg(feature = "memory-authoring-test")]
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use crate::project_controller::ProjectAssetTemplate;
use blueprint_editor::{BindingDeclaration, BindingKind, NodeData, NodeId, NodeTemplate};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    ProjectSessionErrorCode, ProjectSessionFuture, ProjectSessionPortError, ProjectSessionQueryPort,
};
#[cfg(feature = "memory-authoring-test")]
use cell_semantics::SemanticValue as V;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

const SIZE: Vec2 = Vec2::new(1440., 1000.);

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn navigation_read_retries_only_busy_and_keeps_the_successful_result() {
    let mut attempts = 0;
    let result = pollster::block_on(crate::run_input::read_with_backoff(
        &Default::default(),
        || {
            attempts += 1;
            std::future::ready(if attempts < 3 {
                Err(cell_project::ProjectSessionPortError::new(
                    cell_project::ProjectSessionErrorCode::Busy,
                    "navigation metadata",
                    "recovery owns the session",
                ))
            } else {
                Ok(42)
            })
        },
    ));
    assert_eq!(result.unwrap(), 42);
    assert_eq!(attempts, 3);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn navigation_read_has_a_finite_busy_budget_and_never_retries_denied_reads() {
    for (code, expected_attempts) in [
        (cell_project::ProjectSessionErrorCode::Busy, 9),
        (cell_project::ProjectSessionErrorCode::PermissionDenied, 1),
        (cell_project::ProjectSessionErrorCode::RevisionConflict, 1),
    ] {
        let mut attempts = 0;
        let result = pollster::block_on(crate::run_input::read_with_backoff::<(), _, _>(
            &Default::default(),
            || {
                attempts += 1;
                std::future::ready(Err(cell_project::ProjectSessionPortError::new(
                    code,
                    "navigation metadata",
                    "read refused",
                )))
            },
        ));
        assert!(result.is_err());
        assert_eq!(attempts, expected_attempts, "{code:?}");
    }
}

#[test]
fn navigation_source_lease_requires_the_original_handle_and_generation() {
    let (_temporary, app, _parent) = fixture();
    let (_foreign_temporary, foreign, _foreign_parent) = fixture();
    let (source, _, generation) = app.project_controller.application_run_source().unwrap();
    let (foreign_source, _, _) = foreign.project_controller.application_run_source().unwrap();
    assert!(
        app.project_controller
            .application_source_is_current(&source, generation)
    );
    assert!(
        !app.project_controller
            .application_source_is_current(&source, generation + 1)
    );
    assert!(
        !app.project_controller
            .application_source_is_current(&foreign_source, generation)
    );
}

/// Delegate all successful reads to the bound Project authority, but make the
/// target document contend after the owner and metadata have already been read.
struct ContendedReferencePort<'a> {
    inner: &'a dyn ProjectSessionQueryPort,
    target: db::AssetId,
    fault: ProjectSessionErrorCode,
    remaining: Cell<usize>,
    requests: RefCell<Vec<ProjectAuthorDocumentRequest>>,
    completed: RefCell<Vec<db::AssetId>>,
    metadata_completed: Cell<usize>,
}

impl ProjectSessionQueryPort for ContendedReferencePort<'_> {
    fn manifest(&self) -> &db::ProjectManifest {
        self.inner.manifest()
    }

    fn current_explorer_snapshot(
        &self,
    ) -> Result<cell_project::ProjectExplorerSnapshot, ProjectSessionPortError> {
        self.inner.current_explorer_snapshot()
    }

    fn history_state(&self) -> Result<cell_project::ProjectHistoryState, ProjectSessionPortError> {
        self.inner.history_state()
    }

    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        self.inner.current_catalog()
    }

    fn read_asset_metadata(
        &self,
        project: db::ProjectId,
        asset: db::AssetId,
        expected_revision: cell_project::ProjectRevision,
    ) -> ProjectSessionFuture<'_, cell_project::AuthorizedAssetEntry> {
        Box::pin(async move {
            let entry = self
                .inner
                .read_asset_metadata(project, asset, expected_revision)
                .await?;
            self.metadata_completed
                .set(self.metadata_completed.get() + 1);
            Ok(entry)
        })
    }

    fn read_author_document(
        &self,
        request: ProjectAuthorDocumentRequest,
        context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectAuthorDocument> {
        Box::pin(async move {
            self.requests.borrow_mut().push(request.clone());
            if request.asset == self.target && self.remaining.get() > 0 {
                self.remaining.set(self.remaining.get() - 1);
                return Err(ProjectSessionPortError::new(
                    self.fault,
                    "read navigation target",
                    "target read fault after completed owner and metadata",
                ));
            }
            let document = self.inner.read_author_document(request, context).await?;
            self.completed.borrow_mut().push(document.asset);
            Ok(document)
        })
    }
}
fn author(app: &CellEditor) -> (BlueprintDefinition, u64, bool) {
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    (
        snapshot
            .author_definition
            .as_ref()
            .unwrap()
            .as_ref()
            .clone(),
        snapshot.document_revision,
        snapshot.dirty,
    )
}

#[cfg(feature = "memory-authoring-test")]
fn edit(app: &mut CellEditor, kind: BlueprintEditKind) {
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction { context, kind });
    settle(app, None);
}

// Both project ports reject standalone binding_create. Import a complete
// owner through the document command, keeping the reference and all reads real.
fn bind_reference<L>(
    attachment: &mut blueprint_editor::BehaviorAttachment<
        cell_project::ProjectDomainAssetReference,
        L,
    >,
    target: db::AssetId,
) -> NodeId {
    let binding = SystemIdGenerator.generate();
    attachment.slot.resources.insert(
        binding,
        cell_project::ProjectDomainAssetReference {
            asset: target,
            expected_kind: Some(db::AssetKind::Blueprint),
            pinned_revision: None,
        },
    );
    let definition = attachment.inline_definition_mut().unwrap();
    definition.bindings.push(BindingDeclaration {
        id: binding,
        kind: BindingKind::Resource,
        name: "Child".into(),
    });
    let graph = definition.main_event_graph.unwrap();
    let node = SystemIdGenerator.generate();
    let mut data = NodeData::new(node, NodeTemplate::GetBinding);
    data.property = NodeProperty::Binding(Some(binding));
    definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data
        .push_node(data, [200., 100.]);
    blueprint_editor::author_signature::configure_node(
        definition,
        graph,
        node,
        NodeProperty::Binding(Some(binding)),
        &::blueprint::builtin_operation_specs(),
    )
    .unwrap();
    node
}

fn import_reference(
    app: &mut CellEditor,
    target: db::AssetId,
    path: &str,
    kind: EditorKind,
) -> (db::AssetId, NodeId) {
    use cell_project::{ProjectCommand, ProjectCommandStatus, ProjectDocumentResourceImport};
    let asset = SystemIdGenerator.generate();
    let (kind, node, bytes) = match kind {
        EditorKind::Blueprint => {
            let bytes = crate::session_api::blueprint_scalar_pair_template()
                .unwrap()
                .create_document(0, asset)
                .unwrap();
            let mut program = blueprint_editor::decode_program(&bytes).unwrap();
            let node = bind_reference(&mut program.attachment, target);
            (
                db::AssetKind::Blueprint,
                node,
                blueprint_editor::encode_program(&program).unwrap(),
            )
        }
        EditorKind::Ui => {
            let adapter = ui_editor::UiProjectAdapter::new();
            let mut layout = adapter
                .decode_layout(&adapter.create_layout_document(asset).unwrap())
                .unwrap();
            let node = bind_reference(layout.attachment.as_mut().unwrap(), target);
            (
                db::AssetKind::Custom("ui".into()),
                node,
                adapter.encode_layout(&layout).unwrap(),
            )
        }
        _ => unreachable!("navigation fixture owner"),
    };
    // Imported references resolve against Saved, including the leaf created
    // through the normal authoring workflow.
    if app.project_controller.document_state_for_test().dirty {
        let publish = app.project_controller.save_project();
        settle(app, Some(publish));
    }
    let source = app.project_controller.automation_session().unwrap();
    let session = source.document_session().unwrap();
    let generation = app.project_controller.automation_generation();
    let command = ProjectCommand::ImportDocumentResources {
        resources: vec![ProjectDocumentResourceImport {
            asset: db::AssetImport {
                id: asset,
                kind,
                path: db::AssetPath::new(path).unwrap(),
                display_name: path.into(),
                tags: Default::default(),
                message: "Reference navigation fixture".into(),
                bytes,
            },
            revision: SystemIdGenerator.generate(),
            blobs: vec![],
        }],
    };
    let receipt = pollster::block_on(session.execute_project_command(
        session.current_revision().unwrap(),
        SystemIdGenerator.generate(),
        command,
    ))
    .unwrap();
    assert_eq!(receipt.status, ProjectCommandStatus::Applied);
    let outcome = app.project_controller.consume_automation_result(
        source.manifest().project_id,
        generation,
        receipt,
    );
    settle(app, Some(outcome));
    open(app, asset);
    (asset, node)
}

fn select(app: &mut CellEditor, node: NodeId) {
    let outcome = app.project_controller.blueprint_select_node(Some(node));
    settle(app, Some(outcome));
    assert_eq!(app.project_controller.blueprint_selected_node(), Some(node));
}

fn pump(app: &mut CellEditor) {
    let frame = app.update(&Default::default(), SIZE);
    app.process_frame(frame, SIZE);
}

fn wait_navigation(app: &mut CellEditor) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        pump(app);
        if app.project_controller.has_pending_operation() {
            settle(app, None);
        }
        if !app.blueprint_navigation.tasks.is_pending()
            && app.blueprint_navigation.origin.is_none()
            && app.blueprint_navigation.selecting.is_none()
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "navigation did not settle: {:?}",
            app.blueprint_navigation.levels
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    settle(app, None);
}

fn breadcrumbs(app: &CellEditor) -> Vec<eui::BreadcrumbItem> {
    let (id, _) = app
        .editor_documents
        .blueprint_navigation_ids(&app.declarative)
        .unwrap();
    app.declarative
        .runtime()
        .scene()
        .with_widget(id, |w| {
            w.as_any()
                .downcast_ref::<eui::Breadcrumb>()
                .unwrap()
                .items()
                .to_vec()
        })
        .unwrap()
}

fn activate_breadcrumb(app: &mut CellEditor, key: eui::UiSelectionKey, misleading_index: usize) {
    let (id, _) = app
        .editor_documents
        .blueprint_navigation_ids(&app.declarative)
        .unwrap();
    assert!(app.process_blueprint_breadcrumb_action(
        &eui::UiAction::new(id, eui::UiActionKind::Activated).with_value(
            eui::UiActionValue::Selection {
                key: Some(key),
                index: misleading_index,
            }
        )
    ));
    wait_navigation(app);
}

#[test]
fn blueprint_reference_navigation_three_levels_return_and_stale_keys_are_view_only() {
    let (_temporary, mut app, leaf) = fixture();
    let (child, child_ref) = import_reference(&mut app, leaf, "Child.bp", EditorKind::Blueprint);
    let (parent, parent_ref) =
        import_reference(&mut app, child, "Parent.bp", EditorKind::Blueprint);
    // Compare view-only navigation against a published setup, so the ordinary
    // autosave clock cannot change the dirty flag or project revision mid-case.
    let saved = app.project_controller.save_project();
    settle(&mut app, Some(saved));
    let mut before = BTreeMap::new();
    for asset in [parent, child, leaf] {
        open(&mut app, asset);
        before.insert(asset, author(&app));
    }
    open(&mut app, parent);
    let revision = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .project_revision;
    let history = app.project_controller.document_history_for_test();
    select(&mut app, parent_ref);
    let (_, open_button) = app
        .editor_documents
        .blueprint_navigation_ids(&app.declarative)
        .unwrap();
    assert!(app.process_blueprint_breadcrumb_action(&eui::UiAction::new(
        open_button,
        eui::UiActionKind::Activated
    )));
    wait_navigation(&mut app);
    assert_eq!(
        app.project_controller.active_document(),
        Some((child, EditorKind::Blueprint)),
        "navigation status: {:?}",
        app.declarative
            .runtime()
            .scene()
            .with_widget(app.ids.workbench, |w| w
                .as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .chrome()
                .status_left
                .clone())
    );
    select(&mut app, child_ref);
    app.open_selected_blueprint_reference().unwrap();
    wait_navigation(&mut app);
    assert_eq!(
        app.project_controller.active_document(),
        Some((leaf, EditorKind::Blueprint))
    );
    assert_eq!(
        app.blueprint_navigation
            .levels
            .iter()
            .map(|l| l.asset)
            .collect::<Vec<_>>(),
        vec![parent, child, leaf]
    );
    let items = breadcrumbs(&app);
    assert_eq!(items.len(), 3);
    assert!(!items[2].enabled);
    let stale_leaf_path_root = items[0].key.clone();
    // The key, rather than the supplied row index, chooses the ancestor.
    activate_breadcrumb(&mut app, items[1].key.clone(), 0);
    assert_eq!(
        app.project_controller.active_document(),
        Some((child, EditorKind::Blueprint))
    );
    assert_eq!(app.blueprint_navigation.levels.len(), 2);
    activate_breadcrumb(&mut app, stale_leaf_path_root, 0);
    assert_eq!(
        app.project_controller.active_document(),
        Some((child, EditorKind::Blueprint)),
        "old path keys must not navigate a new path"
    );
    let root = breadcrumbs(&app)[0].key.clone();
    activate_breadcrumb(&mut app, root, 99);
    assert_eq!(
        app.project_controller.active_document(),
        Some((parent, EditorKind::Blueprint))
    );
    assert_eq!(app.blueprint_navigation.levels.len(), 1);
    assert_eq!(app.project_controller.document_history_for_test(), history);
    for asset in [parent, child, leaf] {
        open(&mut app, asset);
        assert_eq!(author(&app), before[&asset]);
        assert_eq!(
            app.project_controller
                .blueprint_snapshot()
                .unwrap()
                .project_revision,
            revision
        );
    }
}

#[test]
fn blueprint_reference_navigation_rejects_a_read_completed_after_owner_changed() {
    let (_temporary, mut app, target) = fixture();
    let foreign = create_asset(&mut app, ProjectAssetTemplate::Blueprint);
    let (parent, selected) = import_reference(&mut app, target, "Parent.bp", EditorKind::Blueprint);
    let original = app.project_controller.blueprint_snapshot().unwrap().clone();
    let (source, published, generation) = app.project_controller.application_run_source().unwrap();
    open(&mut app, target);
    let target_snapshot = app.project_controller.blueprint_snapshot().unwrap().clone();
    let loaded = Loaded {
        level: Level {
            project: original.project,
            asset: target,
            graph: target_snapshot.graph,
            label: "same-name".into(),
        },
        pin: None,
        definition: target_snapshot
            .author_definition
            .as_ref()
            .unwrap()
            .as_ref()
            .clone(),
    };
    open(&mut app, foreign);
    let before = author(&app);
    let serial = app.blueprint_navigation.serial;
    app.blueprint_navigation.origin = Some((
        original.project,
        parent,
        original.document_revision,
        selected,
    ));
    app.blueprint_navigation.read_source = Some((source, published, original.graph));
    app.blueprint_navigation
        .tasks
        .dispatch(move || async move { (serial, generation, Ok(loaded)) })
        .unwrap();
    assert!(
        app.needs_continuous_redraw(),
        "an asynchronous navigation read must request frames until delivered"
    );
    wait_navigation(&mut app);
    assert_eq!(
        app.project_controller.active_document(),
        Some((foreign, EditorKind::Blueprint))
    );
    assert_eq!(author(&app), before);
    assert_eq!(
        app.blueprint_navigation.levels.last().unwrap().asset,
        foreign
    );
}

#[test]
fn blueprint_breadcrumb_same_labels_keep_complete_resource_and_graph_identity() {
    let (_temporary, mut app, first) = fixture();
    let second = create_asset(&mut app, ProjectAssetTemplate::Blueprint);
    open(&mut app, first);
    let first_snapshot = app.project_controller.blueprint_snapshot().unwrap().clone();
    open(&mut app, second);
    let second_snapshot = app.project_controller.blueprint_snapshot().unwrap().clone();
    let first_level = Level {
        project: first_snapshot.project,
        asset: first,
        graph: first_snapshot.graph,
        label: "同名蓝图 · main".into(),
    };
    let second_level = Level {
        project: second_snapshot.project,
        asset: second,
        graph: second_snapshot.graph,
        label: first_level.label.clone(),
    };
    assert_ne!(key(&first_level, 7), key(&second_level, 7));
    app.blueprint_navigation.levels = vec![first_level, second_level];
    app.blueprint_navigation.serial = 7;
    let old_key = eui::UiSelectionKey::Text(key(&app.blueprint_navigation.levels[0], 7));
    // Publish the actual stable keys without consulting labels or callback indices.
    let items = app
        .blueprint_navigation
        .levels
        .iter()
        .map(|l| eui::BreadcrumbItem::new(eui::UiSelectionKey::Text(key(l, 7)), &l.label))
        .collect();
    app.editor_documents
        .sync_blueprint_navigation(&mut app.declarative, items, true);
    activate_breadcrumb(&mut app, old_key, 1);
    assert_eq!(
        app.project_controller.active_document(),
        Some((first, EditorKind::Blueprint))
    );
    assert_eq!(
        app.project_controller.blueprint_snapshot().unwrap().graph,
        first_snapshot.graph
    );
}

#[test]
fn blueprint_reference_navigation_repeated_request_preserves_the_first_read_lease() {
    let (_temporary, mut app, child) = fixture();
    let (parent, selected) = import_reference(&mut app, child, "Parent.bp", EditorKind::Blueprint);
    select(&mut app, selected);
    let before = author(&app);
    app.open_selected_blueprint_reference().unwrap();
    let serial = app.blueprint_navigation.serial;
    let origin = app.blueprint_navigation.origin;
    assert!(app.open_selected_blueprint_reference().is_err());
    assert_eq!(
        app.blueprint_navigation.serial, serial,
        "a rejected repeat must not retire the accepted read"
    );
    assert_eq!(app.blueprint_navigation.origin, origin);
    wait_navigation(&mut app);
    assert_eq!(
        app.project_controller.active_document(),
        Some((child, EditorKind::Blueprint))
    );
    assert!(app.blueprint_navigation.origin.is_none());
    open(&mut app, parent);
    assert_eq!(author(&app), before);
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn navigation_late_result_rejects_new_author_revision_without_publishing_or_navigating() {
    let (_temporary, mut app, target) = fixture();
    let (parent, selected) = import_reference(&mut app, target, "Parent.bp", EditorKind::Blueprint);
    open(&mut app, target);
    let target_snapshot = app.project_controller.blueprint_snapshot().unwrap().clone();
    open(&mut app, parent);
    let saved_through = app
        .project_controller
        .document_state_for_test()
        .saved_through;
    select(&mut app, selected);
    let original = app.project_controller.blueprint_snapshot().unwrap().clone();
    let (source, published, generation) = app.project_controller.application_run_source().unwrap();
    edit(
        &mut app,
        BlueprintEditKind::SetProperty {
            node: selected,
            name: "blueprint.title".into(),
            value: V::Text("Changed while navigation was reading".into()),
        },
    );
    let updated = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(updated.project_revision.value(), published.value() + 1);
    assert_eq!(
        app.project_controller
            .document_state_for_test()
            .saved_through,
        saved_through
    );
    assert_eq!(updated.graph, original.graph);
    assert_eq!(updated.document_revision, original.document_revision + 1);
    let before = author(&app);
    let history = app.project_controller.document_history_for_test();
    let serial = app.blueprint_navigation.serial;
    app.blueprint_navigation.origin = Some((
        original.project,
        parent,
        original.document_revision,
        selected,
    ));
    app.blueprint_navigation.read_source = Some((source, published, original.graph));
    let loaded = Loaded {
        level: Level {
            project: original.project,
            asset: target,
            graph: target_snapshot.graph,
            label: "Target".into(),
        },
        pin: None,
        definition: target_snapshot
            .author_definition
            .as_ref()
            .unwrap()
            .as_ref()
            .clone(),
    };
    app.blueprint_navigation
        .tasks
        .dispatch(move || async move { (serial, generation, Ok(loaded)) })
        .unwrap();
    wait_navigation(&mut app);
    assert_eq!(
        app.project_controller.active_document(),
        Some((parent, EditorKind::Blueprint))
    );
    assert_eq!(author(&app), before);
    assert_eq!(app.project_controller.document_history_for_test(), history);
    assert!(app.blueprint_navigation.read_source.is_none());
}

#[test]
fn blueprint_reference_navigation_late_busy_retries_only_the_original_read_stage() {
    let (_temporary, mut app, child) = fixture();
    let (parent, selected) = import_reference(&mut app, child, "Parent.bp", EditorKind::Blueprint);
    select(&mut app, selected);
    let before = author(&app);
    let history = app.project_controller.document_history_for_test();
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    let NodeProperty::Binding(Some(binding)) = snapshot.document.node(selected).unwrap().property
    else {
        panic!("the formal reference command must create a binding node");
    };
    let project = snapshot.project;
    let owner_revision = snapshot.document_revision;
    let (session, revision, _) = app.project_controller.application_run_source().unwrap();
    for (fault, failures, recovered) in [
        (ProjectSessionErrorCode::Busy, 2, true),
        (ProjectSessionErrorCode::Busy, 9, false),
        (ProjectSessionErrorCode::RevisionConflict, 1, false),
        (ProjectSessionErrorCode::PermissionDenied, 1, false),
    ] {
        let port = ContendedReferencePort {
            inner: session.as_ref(),
            target: child,
            fault,
            remaining: Cell::new(failures),
            requests: RefCell::default(),
            completed: RefCell::default(),
            metadata_completed: Cell::new(0),
        };
        let result = pollster::block_on(read_blueprint_reference(
            &port,
            ReferenceRead {
                project,
                owner: parent,
                owner_kind: EditorKind::Blueprint,
                owner_revision,
                revision,
                binding,
                qualified: None,
            },
            &Default::default(),
        ));
        assert_eq!(port.remaining.get(), 0);
        assert_eq!(port.metadata_completed.get(), 1);
        let completed = port.completed.borrow();
        assert_eq!(
            completed.iter().filter(|asset| **asset == parent).count(),
            1,
            "a later failure must not replay the completed owner read"
        );
        if recovered {
            let loaded = result.unwrap_or_else(|error| panic!("{error}"));
            assert_eq!(loaded.level.project, project);
            assert_eq!(loaded.level.asset, child);
            assert_eq!(loaded.pin, None);
            assert_eq!(completed.as_slice(), &[parent, child]);
            assert!(loaded.definition.graphs.iter().any(|graph| {
                loaded.level.graph
                    == GraphTarget::Definition {
                        definition: loaded.definition.id,
                        graph: graph.id,
                    }
            }));
        } else {
            let Err(error) = result else {
                panic!("{fault:?} must remain an explicit navigation failure");
            };
            assert!(error.contains(&format!("({fault:?})")), "{error}");
            assert_eq!(completed.as_slice(), &[parent]);
            assert_eq!(
                port.requests
                    .borrow()
                    .iter()
                    .filter(|request| request.asset == child)
                    .count(),
                failures,
                "only Busy is retried, and its retry count is bounded"
            );
        }
        for request in port.requests.borrow().iter() {
            assert_eq!(request.project, project);
            assert_eq!(request.expected_project_revision, revision);
            assert_eq!(request.max_bytes, 32 * 1024 * 1024);
            assert!([parent, child].contains(&request.asset));
        }
        assert_eq!(author(&app), before);
        assert_eq!(app.project_controller.document_history_for_test(), history);
        assert_eq!(
            app.project_controller
                .blueprint_snapshot()
                .unwrap()
                .project_revision,
            revision,
            "retrying a view read must not change the Project baseline"
        );
    }
}

#[test]
fn embedded_ui_blueprint_reference_navigation_and_breadcrumb_parity() {
    use ui_editor_frontend::author_view::UiAuthorSurface;

    let (_temporary, mut app, target) = fixture();
    let (ui, node) = import_reference(&mut app, target, "Owner.eui", EditorKind::Ui);
    let snapshot = app.project_controller.ui_snapshot().unwrap();
    let intent = ui_editor_frontend::author_view::UiEventHandlerIntent {
        project: snapshot.project,
        asset: ui,
        project_revision: snapshot.project_revision,
        root: snapshot.document.as_ref().unwrap().root,
        revision: snapshot.document_revision,
        target: None,
        host_event: "ui.mount".into(),
        action: ui_editor_frontend::author_view::UiEventHandlerAction::Ensure,
    };
    let outcome = app.project_controller.ui_ensure_event_handler(&intent);
    settle(&mut app, Some(outcome));

    app.set_ui_author_surface(UiAuthorSurface::Logic).unwrap();
    settle(&mut app, None);
    app.sync_blueprint_breadcrumb();
    assert_eq!(
        app.blueprint_navigation
            .levels
            .iter()
            .map(|level| level.asset)
            .collect::<Vec<_>>(),
        vec![ui],
        "UI 内嵌蓝图应同步面包屑根层级"
    );

    select(&mut app, node);
    app.open_selected_blueprint_reference().unwrap();
    wait_navigation(&mut app);
    assert_eq!(
        app.project_controller.active_document(),
        Some((target, EditorKind::Blueprint)),
        "UI 内嵌蓝图应能导航到引用的蓝图资源"
    );
    assert_eq!(
        app.blueprint_navigation
            .levels
            .iter()
            .map(|level| level.asset)
            .collect::<Vec<_>>(),
        vec![ui, target]
    );
}
