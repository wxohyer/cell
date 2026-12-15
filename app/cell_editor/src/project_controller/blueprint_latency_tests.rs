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
    fn document_session(&self) -> Option<&dyn cell_project::ProjectDocumentSessionPort> {
        self.inner.document_session()
    }
    fn current_project_revision(
        &self,
    ) -> Result<cell_project::ProjectRevision, ProjectSessionPortError> {
        self.inner.current_project_revision()
    }
    fn has_unsaved_author_changes(&self) -> Result<bool, ProjectSessionPortError> {
        self.inner.has_unsaved_author_changes()
    }
    fn author_cursor(
        &self,
    ) -> Result<Option<cell_project::ProjectEditCursor>, ProjectSessionPortError> {
        self.inner.author_cursor()
    }
    fn authorize_asset_views(
        &self,
        project: ProjectId,
        assets: &[AssetId],
        revision: cell_project::ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        self.inner.authorize_asset_views(project, assets, revision)
    }
    #[cfg(feature = "memory-authoring-test")]
    fn edit_cursor(&self) -> Result<cell_project::ProjectEditCursor, ProjectSessionPortError> {
        self.inner.edit_cursor()
    }
    #[cfg(feature = "memory-authoring-test")]
    fn session_author_image(
        &self,
        project: ProjectId,
        asset: AssetId,
        revision: cell_project::ProjectRevision,
        cursor: cell_project::ProjectEditCursor,
        max_bytes: u64,
    ) -> Result<cell_project::ProjectSessionAuthorImage, ProjectSessionPortError> {
        self.inner
            .session_author_image(project, asset, revision, cursor, max_bytes)
    }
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
    #[cfg(feature = "memory-authoring-test")]
    fn accept_session_edit(
        &self,
        id: cell_project::ProjectCommandId,
        command: ProjectCommand,
        label: String,
        revision: cell_project::ProjectRevision,
        cursor: cell_project::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectSessionEditResult> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        self.inner
            .accept_session_edit(id, command, label, revision, cursor)
    }
    #[cfg(feature = "memory-authoring-test")]
    fn save_all_session_edits(
        &self,
        id: cell_project::ProjectCommandId,
        label: String,
        revision: cell_project::ProjectRevision,
        cursor: cell_project::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectSessionSaveResult> {
        self.inner
            .save_all_session_edits(id, label, revision, cursor)
    }
    #[cfg(feature = "memory-authoring-test")]
    fn flush_session_recovery(&self) -> ProjectSessionFuture<'_, u64> {
        self.inner.flush_session_recovery()
    }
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
    // Projection must match a full refresh, including the dirty flags and
    // revision used by the next browser action.
    let projected = controller.model.clone();
    controller.refresh();
    assert_eq!(projected, controller.model);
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

#[test]
fn attachment_receipt_rejects_changed_slot_other_graph_and_owner_before_local_replay() {
    use cell_id::{IdGenerator, IdGeneratorExt};
    use cell_project::ProjectDomainAdapter;
    let (_tmp, mut controller, asset) = fixture();
    let node = create(&mut controller, blueprint_editor::NodeTemplate::Float);
    let baseline = controller.blueprint_snapshot().unwrap().clone();
    let session = controller.session.as_ref().unwrap();
    let source = pollster::block_on(session.read_author_document(
        ProjectAuthorDocumentRequest {
            project: baseline.project,
            asset,
            expected_project_revision: baseline.project_revision,
            max_bytes: 8 * 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap();
    let mut ids = cell_id::SequenceIdGenerator::new(107_410_000);
    let plan = blueprint_editor::author_commands::BlueprintAuthorPlan::from_kind_for_graph(
        asset,
        baseline.graph,
        baseline.document.as_ref(),
        BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.value".into(),
            value: SemanticValue::Number(52.),
        },
    )
    .unwrap()
    .unwrap();
    let request = SemanticActionRequest {
        request_id: ids.generate(),
        target: plan.target,
        operation: plan.operation.parse().unwrap(),
        arguments: plan.arguments,
        expected_revision: Some(baseline.document_revision),
        dry_run: false,
    };
    let applied = crate::project_controller::tests::prepared_blueprint_adapter()
        .apply_action(
            asset,
            &source.document.bytes,
            baseline.document_revision,
            &request,
        )
        .unwrap();
    let (_, after) = graph_attachment_receipt(&baseline, &applied.diff).unwrap();
    assert!(after.is_some());
    for mutation in ["slot", "other_graph", "owner"] {
        let mut forged = applied.diff.clone();
        let change=forged.changes.iter_mut().find(|c|matches!(c,SemanticChange::PropertyChanged{property,..} if property.as_str()=="behavior.attachment_record")).unwrap();
        let SemanticChange::PropertyChanged {
            target,
            after: Some(SemanticValue::Text(record)),
            ..
        } = change
        else {
            unreachable!()
        };
        if mutation == "owner" {
            let mut other = target.clone();
            if let cell_semantics::SemanticIdentity::DocumentPath { document, .. } =
                &mut other.identity
            {
                *document = ids.next_raw();
            }
            *target = other;
        } else {
            let mut value: serde_json::Value = serde_json::from_str(record).unwrap();
            if mutation == "slot" {
                value["slot"]["initial_values"] = serde_json::json!({"unexpected":1});
            } else {
                value["source"]["definition"]["graphs"][0]["name"] =
                    "unrelated renamed graph".into();
            }
            *record = serde_json::to_string(&value).unwrap();
        }
        assert!(
            graph_attachment_receipt(&baseline, &forged).is_none(),
            "{mutation} must use a complete author delivery"
        );
    }
    assert_eq!(
        controller.blueprint_snapshot().unwrap().document_revision,
        baseline.document_revision
    );
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .property,
        baseline.document.node(node).unwrap().property
    );
}
