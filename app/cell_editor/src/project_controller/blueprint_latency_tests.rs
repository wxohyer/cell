//! Guards the GUI thread and the one-command/one-delivery contract with a real Session.
use super::*;
use cell_project::{
    ProjectSessionAdapterPort, ProjectSessionCommandPort, ProjectSessionExternalPort,
    ProjectSessionFuture, ProjectSessionQueryPort,
};
use math::Vec2;
use std::sync::atomic::{AtomicBool, AtomicUsize};

struct Probe {
    inner: ProjectSessionHandle,
    ui: std::thread::ThreadId,
    foreground_queries: Arc<AtomicUsize>,
    writes: Arc<AtomicUsize>,
    fail_read: Arc<AtomicBool>,
}
impl Probe {
    fn query(&self) {
        if std::thread::current().id() == self.ui {
            self.foreground_queries.fetch_add(1, Ordering::SeqCst);
        }
    }
}
impl ProjectSessionQueryPort for Probe {
    fn manifest(&self) -> &db::ProjectManifest {
        self.inner.manifest()
    }
    fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError> {
        self.inner.access_mode()
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        self.query();
        self.inner.current_explorer_snapshot()
    }
    fn current_browser_snapshot(
        &self,
        location: Option<&ProjectEntryRef>,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        self.query();
        self.inner.current_browser_snapshot(location)
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        self.query();
        self.inner.current_catalog()
    }
    fn history_state(&self) -> Result<cell_project::ProjectHistoryState, ProjectSessionPortError> {
        self.query();
        self.inner.history_state()
    }
    fn read_author_document(
        &self,
        request: ProjectAuthorDocumentRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectAuthorDocument> {
        if self.fail_read.swap(false, Ordering::SeqCst) {
            Box::pin(async {
                Err(blueprint_failure(
                    ProjectSessionErrorCode::Busy,
                    "injected delivery read failure",
                ))
            })
        } else {
            self.inner.read_author_document(request, context)
        }
    }
}
impl ProjectSessionAdapterPort for Probe {
    fn register_domain_adapter(
        &self,
        adapter: Arc<dyn cell_project::ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        self.inner.register_domain_adapter(adapter)
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        self.inner.registered_domain_adapter_count()
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        self.inner.registered_domain_names()
    }
}
impl ProjectSessionCommandPort for Probe {
    fn prepare_command(
        &self,
        command: ProjectCommand,
        label: String,
        revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectPreparedCommand> {
        self.inner.prepare_command(command, label, revision)
    }
    fn apply_prepared(
        &self,
        plan: cell_project::ProjectPreparedCommand,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectCommandResult> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        self.inner.apply_prepared(plan)
    }
    fn execute_command<'a>(
        &'a self,
        command: ProjectCommand,
        label: String,
    ) -> ProjectSessionFuture<'a, cell_project::ProjectCommandResult> {
        self.inner.execute_command(command, label)
    }
}
impl ProjectSessionExternalPort for Probe {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        self.inner.reload_external_changes()
    }
}
fn install_probe(
    controller: &mut ProjectController,
) -> (Arc<AtomicUsize>, Arc<AtomicUsize>, Arc<AtomicBool>) {
    let queries = Arc::new(AtomicUsize::new(0));
    let writes = Arc::new(AtomicUsize::new(0));
    let fail = Arc::new(AtomicBool::new(false));
    controller.session = Some(Arc::new(Probe {
        inner: controller.session.take().unwrap(),
        ui: std::thread::current().id(),
        foreground_queries: queries.clone(),
        writes: writes.clone(),
        fail_read: fail.clone(),
    }));
    (queries, writes, fail)
}
#[test]
fn property_submission_has_no_foreground_project_queries_and_one_worker_delivery() {
    let (_tmp, mut controller, _) = fixture();
    let node = create(&mut controller, blueprint_editor::NodeTemplate::Float);
    let before = controller.blueprint_edit_context().unwrap();
    let (queries, writes, _) = install_probe(&mut controller);
    let jobs = Arc::new(AtomicUsize::new(0));
    let spawned = jobs.clone();
    controller.tasks = ProjectTaskHost::with_spawner(Arc::new(move |_, task| {
        spawned.fetch_add(1, Ordering::SeqCst);
        std::thread::spawn(task);
        Ok(())
    }));
    let start = Instant::now();
    let result = controller.apply_blueprint_edit(BlueprintEditAction {
        context: before,
        kind: BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.value".into(),
            value: SemanticValue::Number(25.),
        },
    });
    let admission = start.elapsed();
    assert!(result.error_code.is_none(), "{result:?}");
    assert_eq!(
        queries.load(Ordering::SeqCst),
        0,
        "input thread must not wait on metadata/IO locks"
    );
    settle(&mut controller);
    assert_eq!(
        queries.load(Ordering::SeqCst),
        0,
        "completion must install already-built projections"
    );
    assert_eq!(
        jobs.load(Ordering::SeqCst),
        1,
        "no second author-read task or input-disabled gap"
    );
    assert_eq!(writes.load(Ordering::SeqCst), 1);
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .property,
        blueprint_editor::NodeProperty::Float(25.)
    );
    assert_eq!(
        controller.blueprint_snapshot().unwrap().document_revision,
        before.document_revision + 1
    );
    assert!(controller.can_undo());
    eprintln!(
        "blueprint property: foreground={admission:?}, complete={:?}, foreground_queries=0, worker_jobs=1",
        start.elapsed()
    );
}
#[test]
fn unavailable_read_does_not_replay_or_lose_locally_confirmed_property() {
    let (_tmp, mut controller, _) = fixture();
    let node = create(&mut controller, blueprint_editor::NodeTemplate::Float);
    let before = controller.blueprint_edit_context().unwrap();
    let (_, writes, fail) = install_probe(&mut controller);
    fail.store(true, Ordering::SeqCst);
    edit(
        &mut controller,
        BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.value".into(),
            value: SemanticValue::Number(71.),
        },
    );
    assert!(fail.load(Ordering::SeqCst));
    assert_eq!(writes.load(Ordering::SeqCst), 1);
    assert_eq!(
        controller.blueprint_snapshot().unwrap().document_revision,
        before.document_revision + 1
    );
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .property,
        blueprint_editor::NodeProperty::Float(71.)
    );
}

#[test]
fn confirmed_node_move_skips_full_delivery_and_matches_author_read() {
    let (_tmp, mut controller, asset) = fixture();
    let node = create(&mut controller, blueprint_editor::NodeTemplate::Float);
    let before = controller.blueprint_edit_context().unwrap();
    let (_, writes, fail_read) = install_probe(&mut controller);
    fail_read.store(true, Ordering::SeqCst);
    edit(
        &mut controller,
        BlueprintEditKind::Move {
            node,
            position: Vec2::new(248., 119.),
        },
    );
    assert_eq!(writes.load(Ordering::SeqCst), 1);
    assert!(
        fail_read.load(Ordering::SeqCst),
        "normal move must not request a full author read"
    );
    let projected = controller.blueprint_snapshot().unwrap();
    assert_eq!(
        projected.document.node(node).unwrap().position,
        Vec2::new(248., 119.)
    );
    assert_eq!(projected.document_revision, before.document_revision + 1);
    assert!(controller.can_undo());
    assert_eq!(
        controller.model.generation,
        projected.project_revision.value()
    );
    assert_eq!(
        controller
            .model
            .items
            .iter()
            .find(|item| item.key == asset.to_string())
            .unwrap()
            .state,
        eui_components::ProjectExplorerItemState::Dirty
    );
    // A fresh authorized read remains the oracle for the optimized projection.
    fail_read.store(false, Ordering::SeqCst);
    let session = controller.session.as_ref().unwrap().clone();
    let actual = pollster::block_on(session.read_author_document(
        ProjectAuthorDocumentRequest {
            project: before.project,
            asset,
            expected_project_revision: projected.project_revision,
            max_bytes: 8 * 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap();
    let decoded = BlueprintProjectAdapter::new()
        .decode_graph(&actual.document.bytes, Some(before.graph))
        .unwrap()
        .1;
    assert_eq!(decoded.node(node).unwrap().position, Vec2::new(248., 119.));
    // A second, one-axis move starts from the receipt-derived revision and
    // keeps the same no-read contract for a continuous editing session.
    fail_read.store(true, Ordering::SeqCst);
    edit(
        &mut controller,
        BlueprintEditKind::Move {
            node,
            position: Vec2::new(249., 119.),
        },
    );
    assert!(fail_read.load(Ordering::SeqCst));
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .position,
        Vec2::new(249., 119.)
    );
}

#[test]
fn confirmed_property_skips_full_delivery_and_matches_author_read() {
    let (_tmp, mut controller, asset) = fixture();
    let node = create(&mut controller, blueprint_editor::NodeTemplate::Text);
    let before = controller.blueprint_edit_context().unwrap();
    let (_, writes, fail_read) = install_probe(&mut controller);
    fail_read.store(true, Ordering::SeqCst);
    edit(
        &mut controller,
        BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.value".into(),
            value: SemanticValue::Text("native and web".into()),
        },
    );
    edit(
        &mut controller,
        BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.title".into(),
            value: SemanticValue::Text("Fast feedback".into()),
        },
    );
    edit(
        &mut controller,
        BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.enabled".into(),
            value: SemanticValue::Bool(false),
        },
    );
    assert_eq!(writes.load(Ordering::SeqCst), 3);
    assert!(
        fail_read.load(Ordering::SeqCst),
        "property should use the confirmed diff"
    );
    let projected = controller.blueprint_snapshot().unwrap();
    assert_eq!(projected.document_revision, before.document_revision + 3);
    assert_eq!(
        projected.document.node(node).unwrap().property,
        blueprint_editor::NodeProperty::Text("native and web".into())
    );
    assert_eq!(
        projected.document.node(node).unwrap().title,
        "Fast feedback"
    );
    assert!(!projected.document.node(node).unwrap().enabled);
    fail_read.store(false, Ordering::SeqCst);
    let session = controller.session.as_ref().unwrap().clone();
    let actual = pollster::block_on(session.read_author_document(
        ProjectAuthorDocumentRequest {
            project: before.project,
            asset,
            expected_project_revision: projected.project_revision,
            max_bytes: 8 * 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap();
    let decoded = BlueprintProjectAdapter::new()
        .decode_graph(&actual.document.bytes, Some(before.graph))
        .unwrap()
        .1;
    let saved = decoded.node(node).unwrap();
    let displayed = projected.document.node(node).unwrap();
    assert_eq!(saved.property, displayed.property);
    assert_eq!(saved.title, displayed.title);
    assert_eq!(saved.enabled, displayed.enabled);
}
