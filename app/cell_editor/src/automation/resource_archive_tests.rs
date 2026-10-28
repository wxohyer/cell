//! Integrated real Archive metadata Host delivery. Core edits seed the test; no GUI claims.
#![cfg(feature = "memory-authoring-test")]
use super::*;
use crate::automation::authorization;
use cell_project::*;
const ROOT: &str = "/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r4-normal-project/p3-r4c-asset-lifecycle/r4c2-c5-integrated/tests-source/runtime";
fn fixture() -> (
    DesktopProjectStoreProvider,
    ProjectSessionHandle,
    Automation,
) {
    let root = std::path::Path::new(ROOT).join(format!("host-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let provider = DesktopProjectStoreProvider::with_user_state_root(root.join("state"));
    crate::session_api::configure_product_provider(&provider).unwrap();
    let created = pollster::block_on(ProjectLifecycleCommands::trusted_local(&provider).execute(
        ProjectLifecycleRequest::create_with_profile(
            ProjectCreateRequest {
                name: "Asset paths".into(),
                locator: Some(ProjectLocator::DesktopPath(root.join("asset-paths.cell"))),
            },
            crate::session_api::BLUEPRINT_SCALAR_PAIR_PROFILE.into(),
        ),
    ));
    let ProjectLifecycleOutcome::Created(session) = created.outcome else {
        panic!("formal Blueprint scalar-pair create required")
    };
    (
        provider,
        session,
        Automation::start(Arc::new(|| {})).unwrap(),
    )
}
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
/// A narrow current-policy Port gate over the real registered Native session.
/// Core policy-rule semantics are checked in the integrated Core suite; this gate
/// records Host calls and independently revokes each capability during delivery.
struct PolicyGate {
    inner: ProjectSessionHandle,
    project_view: AtomicBool,
    asset_view: AtomicBool,
    reads: AtomicUsize,
    checks: AtomicUsize,
    archived: db::AssetId,
}
impl PolicyGate {
    fn current(&self) -> Result<(), ProjectSessionPortError> {
        if !self.project_view.load(Ordering::SeqCst) {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::PermissionDenied,
                "archive project.view",
                "current project.view denied",
            ));
        }
        if !self.asset_view.load(Ordering::SeqCst) {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::PermissionDenied,
                "archive asset.view",
                "current asset.view denied",
            ));
        }
        Ok(())
    }
}
impl ProjectSessionQueryPort for PolicyGate {
    fn manifest(&self) -> &db::ProjectManifest {
        self.inner.manifest()
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        self.inner.current_explorer_snapshot()
    }
    fn current_project_revision(&self) -> Result<ProjectRevision, ProjectSessionPortError> {
        self.inner.current_project_revision()
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        self.inner.current_catalog()
    }
    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        self.inner.history_state()
    }
    fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError> {
        self.inner.author_cursor()
    }
    fn edit_cursor(&self) -> Result<ProjectEditCursor, ProjectSessionPortError> {
        self.inner.edit_cursor()
    }
    fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError> {
        self.inner.access_mode()
    }
    fn authorize_resource_archive_asset_views(
        &self,
        project: db::ProjectId,
        assets: &[db::AssetId],
        revision: ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        self.checks.fetch_add(1, Ordering::SeqCst);
        assert_eq!(assets, &[self.archived]);
        assert_eq!(project, self.inner.manifest().project_id);
        assert_eq!(revision, self.inner.current_project_revision()?);
        self.current()?;
        self.inner
            .authorize_resource_archive_asset_views(project, assets, revision)
    }
    fn query_project_resource_archive_source(
        &self,
        query: ProjectResourceArchiveSourceQuery,
    ) -> ProjectSessionFuture<'_, ProjectResourceArchiveSourceView> {
        Box::pin(async move {
            self.reads.fetch_add(1, Ordering::SeqCst);
            self.current()?;
            self.inner
                .query_project_resource_archive_source(query)
                .await
        })
    }
}
impl ProjectSessionAdapterPort for PolicyGate {
    fn register_domain_adapter(
        &self,
        adapter: Arc<dyn ProjectDomainAdapter>,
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
impl ProjectSessionCommandPort for PolicyGate {
    fn execute_command<'a>(
        &'a self,
        command: ProjectCommand,
        label: String,
    ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
        self.inner.execute_command(command, label)
    }
}
impl ProjectSessionExternalPort for PolicyGate {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        self.inner.reload_external_changes()
    }
}
fn context(session: &ProjectSessionHandle, deny_read: bool) -> HostContext<'static> {
    HostContext {
        session: Some(session.clone()),
        session_generation: 0,
        state: json!({}),
        busy: false,
        admission: HostAdmission::default(),
        runtime_access: None,
        authorize: if deny_read {
            &|operation, _| operation != "project.resource_archive_source"
        } else {
            &|_, _| true
        },
    }
}
fn dispatch(app: &mut Automation, request: Request, ctx: &HostContext<'_>) -> Reply {
    let e = Envelope {
        schema_id: REQUEST_SCHEMA_ID.into(),
        version: PROTOCOL_VERSION,
        instance: app.instance().instance.clone(),
        request_id: uuid::Uuid::new_v4().to_string(),
        grant: Some(app.grant.clone()),
        request,
    };
    app.dispatch(e, ctx, &mut |_| Ok(json!({})))
}
fn query(session: &ProjectSessionHandle) -> ProjectResourceArchiveSourceQuery {
    ProjectResourceArchiveSourceQuery {
        project: session.manifest().project_id,
        expected_revision: session.current_project_revision().unwrap(),
        expected_cursor: session.edit_cursor().unwrap(),
        source: ProjectResourceArchiveSource::Author,
    }
}
fn start(app: &mut Automation, session: &ProjectSessionHandle) -> (String, Completion) {
    let started = dispatch(
        app,
        Request::ProjectResourceArchiveSource {
            query: query(session),
        },
        &context(session, false),
    )
    .unwrap();
    let id = started["operation"].as_str().unwrap().to_string();
    let done = app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(done.id, id);
    (id, done)
}
fn get(app: &mut Automation, id: &str, session: &ProjectSessionHandle, deny: bool) -> Reply {
    dispatch(
        app,
        Request::Operation {
            operation: id.into(),
        },
        &context(session, deny),
    )
}
#[test]
fn integrated_archive_worker_delivery_cached_get_policy_ack_and_expiry() {
    let (_provider, inner, mut app) = fixture();
    let a = *inner
        .current_catalog()
        .unwrap()
        .assets
        .keys()
        .next()
        .unwrap();
    let plan = pollster::block_on(inner.prepare_session_edit(
        cell_id::SystemIdGenerator.generate(),
        ProjectCommand::DeleteEntries {
            targets: vec![ProjectEntryRef::Asset { id: a }],
        },
        "real archived BP".into(),
        inner.current_project_revision().unwrap(),
        inner.edit_cursor().unwrap(),
    ))
    .unwrap();
    let fact_query = plan.result_query(1 << 20).unwrap();
    assert_eq!(
        pollster::block_on(inner.apply_prepared_session_edit(plan))
            .unwrap()
            .status,
        ProjectSessionEditStatus::AcceptedInSession
    );
    let original_fact = inner
        .query_command_result(&fact_query, &cell_storage::OperationContext::default())
        .unwrap();
    let gate = Arc::new(PolicyGate {
        inner: inner.clone(),
        project_view: AtomicBool::new(true),
        asset_view: AtomicBool::new(true),
        reads: AtomicUsize::new(0),
        checks: AtomicUsize::new(0),
        archived: a,
    });
    let session: ProjectSessionHandle = gate.clone();
    let before_cursor = session.edit_cursor().unwrap();
    let before_history = session.history_state().unwrap();
    let encoded = serde_json::to_value(Request::ProjectResourceArchiveSource {
        query: query(&session),
    })
    .unwrap();
    assert!(serde_json::from_value::<Request>(encoded.clone()).is_ok());
    for field in ["project", "expected_revision", "expected_cursor", "source"] {
        let mut missing = encoded.clone();
        missing["query"].as_object_mut().unwrap().remove(field);
        assert!(serde_json::from_value::<Request>(missing).is_err());
    }
    let mut unknown = encoded;
    unknown["query"]["unknown"] = json!(true);
    assert!(serde_json::from_value::<Request>(unknown).is_err());
    // Worker-side current policy rejection is a precise failed receipt.
    for capability in ["project.view", "asset.view"] {
        gate.project_view
            .store(capability != "project.view", Ordering::SeqCst);
        gate.asset_view
            .store(capability != "asset.view", Ordering::SeqCst);
        let (id, done) = start(&mut app, &session);
        assert!(
            matches!(&done.result,Finished::ContextValue{result:Err(error),..} if error.code=="permission_denied")
        );
        gate.project_view.store(true, Ordering::SeqCst);
        gate.asset_view.store(true, Ordering::SeqCst);
        app.tx.send(done).unwrap();
        app.pump(context(&session, false), &mut |_| Ok(json!({})));
        assert!(
            matches!(&app.receipts[&id].state,OperationState::Failed{error} if error.code=="permission_denied")
        );
    }
    // The original worker succeeds, then each delivery-time grant can be revoked.
    for capability in ["read_grant", "project.view", "asset.view"] {
        let (id, done) = start(&mut app, &session);
        assert!(matches!(
            &done.result,
            Finished::ContextValue { result: Ok(_), .. }
        ));
        gate.project_view
            .store(capability != "project.view", Ordering::SeqCst);
        gate.asset_view
            .store(capability != "asset.view", Ordering::SeqCst);
        app.tx.send(done).unwrap();
        app.pump(context(&session, capability == "read_grant"), &mut |_| {
            Ok(json!({}))
        });
        assert!(
            matches!(&app.receipts[&id].state,OperationState::Failed{error} if error.code=="permission_denied")
        );
        gate.project_view.store(true, Ordering::SeqCst);
        gate.asset_view.store(true, Ordering::SeqCst);
    }
    let (id, done) = start(&mut app, &session);
    app.tx.send(done).unwrap();
    app.pump(context(&session, false), &mut |_| Ok(json!({})));
    let OperationState::Completed {
        result: original_body,
    } = &app.receipts[&id].state
    else {
        panic!("real Archive read completes")
    };
    let original_body = original_body.clone();
    assert_eq!(original_body["coverage"], "metadata_only");
    assert_eq!(
        original_body["entries"][0]["assets"][0]["asset"],
        serde_json::to_value(a).unwrap()
    );
    assert!(original_body.get("document").is_none());
    let retained = serde_json::to_value(&app.receipts[&id].state).unwrap();
    let reads = gate.reads.load(Ordering::SeqCst);
    for capability in ["read_grant", "project.view", "asset.view"] {
        gate.project_view
            .store(capability != "project.view", Ordering::SeqCst);
        gate.asset_view
            .store(capability != "asset.view", Ordering::SeqCst);
        let error = get(&mut app, &id, &session, capability == "read_grant").unwrap_err();
        assert_eq!(error.code, "permission_denied");
        assert_eq!(
            serde_json::to_value(&app.receipts[&id].state).unwrap(),
            retained
        );
        assert_eq!(gate.reads.load(Ordering::SeqCst), reads);
        gate.project_view.store(true, Ordering::SeqCst);
        gate.asset_view.store(true, Ordering::SeqCst);
    }
    // Advance the real author cursor; cached GET must retain the original body/context.
    let result = pollster::block_on(inner.accept_session_edit(
        cell_id::SystemIdGenerator.generate(),
        ProjectCommand::CreateFolder {
            parent: ProjectEntryRef::Project {
                id: inner.manifest().project_id,
            },
            name: "LaterCursor".into(),
        },
        "later cursor".into(),
        inner.current_project_revision().unwrap(),
        inner.edit_cursor().unwrap(),
    ))
    .unwrap();
    assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
    assert_ne!(inner.edit_cursor().unwrap(), before_cursor);
    let reread = get(&mut app, &id, &session, false).unwrap();
    assert_eq!(reread["receipt"]["result"], original_body);
    assert_eq!(gate.reads.load(Ordering::SeqCst), reads);
    assert_eq!(
        inner
            .query_command_result(&fact_query, &cell_storage::OperationContext::default())
            .unwrap(),
        original_fact
    );
    let ack = dispatch(
        &mut app,
        Request::OperationAck {
            operation: id.clone(),
        },
        &context(&session, false),
    )
    .unwrap();
    assert_eq!(ack["acknowledged"], true);
    let acknowledged = get(&mut app, &id, &session, true).unwrap();
    assert_eq!(acknowledged["receipt"]["state"], "acknowledged");
    assert_eq!(acknowledged["retry_safe"], false);
    assert!(acknowledged["receipt"]["summary"].get("entries").is_none());
    assert_eq!(gate.reads.load(Ordering::SeqCst), reads);
    let (expired_id, done) = start(&mut app, &session);
    app.tx.send(done).unwrap();
    app.pump(context(&session, false), &mut |_| Ok(json!({})));
    let expired_reads = gate.reads.load(Ordering::SeqCst);
    app.receipts.get_mut(&expired_id).unwrap().changed =
        Instant::now() - Duration::from_secs(TOMBSTONE_TTL_SECONDS + 1);
    app.expire_result_bodies();
    let expired = get(&mut app, &expired_id, &session, true).unwrap();
    assert_eq!(expired["receipt"]["state"], "payload_expired");
    assert_eq!(expired["retry_safe"], false);
    assert_eq!(
        expired["receipt"]["summary"]["wire_error"],
        "result_body_unavailable"
    );
    assert!(expired["receipt"]["summary"].get("entries").is_none());
    assert_eq!(get(&mut app, &expired_id, &session, true).unwrap(), expired);
    assert_eq!(gate.reads.load(Ordering::SeqCst), expired_reads);
    assert_eq!(
        inner
            .query_command_result(&fact_query, &cell_storage::OperationContext::default())
            .unwrap(),
        original_fact
    );
    assert_ne!(inner.history_state().unwrap(), before_history);
    assert!(gate.checks.load(Ordering::SeqCst) > 0);
}
