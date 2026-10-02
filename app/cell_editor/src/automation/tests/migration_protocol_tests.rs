use super::*;
use cell_project::{ProjectCommandError, ProjectDomainAdapter, ProjectDomainMigration};
struct MigratingAdapter;
impl ProjectDomainAdapter for MigratingAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        "test.bridge_migration".parse().unwrap()
    }
    fn supports(&self, kind: &db::AssetKind) -> bool {
        *kind == db::AssetKind::Binary
    }
    fn minimum_project_epoch(&self) -> u32 {
        8
    }
    fn create_document(&self, _: db::AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(b"v1 author".to_vec())
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        if bytes == b"v1 author" || bytes == b"v2 author" {
            Ok(())
        } else {
            Err(ProjectCommandError::new(
                cell_project::ProjectErrorCode::InvalidRequest,
                "invalid fixture author",
            ))
        }
    }
    fn apply_action(
        &self,
        _: db::AssetId,
        _: &[u8],
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<cell_project::ProjectDomainApplyResult, ProjectCommandError> {
        Err(ProjectCommandError::new(
            cell_project::ProjectErrorCode::Unsupported,
            "fixture has no ordinary writer",
        ))
    }
    fn migrate_document(
        &self,
        _: db::AssetId,
        bytes: &[u8],
    ) -> Result<Option<ProjectDomainMigration>, ProjectCommandError> {
        Ok((bytes == b"v1 author").then(|| ProjectDomainMigration {
            from_schema: 1,
            to_schema: 2,
            bytes: b"v2 author".to_vec(),
            identity_map: Default::default(),
        }))
    }
}
fn context(session: &ProjectSessionHandle, generation: u64) -> HostContext<'_> {
    HostContext {
        session: Some(session.clone()),
        session_generation: generation,
        state: json!({}),
        busy: false,
        runtime_access: None,
        authorize: &|_, _| true,
    }
}
fn dispatch(app: &mut Automation, session: &ProjectSessionHandle, request: Request) -> Reply {
    app.dispatch(
        Envelope {
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request,
        },
        &context(session, 0),
        &mut |_| Ok(json!({})),
    )
}
fn finish(app: &mut Automation, session: &ProjectSessionHandle, start: Value) -> Value {
    let id = start["operation"].as_str().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        app.pump(context(session, 0), &mut |_| Ok(json!({})));
        let state = dispatch(
            app,
            session,
            Request::Operation {
                operation: id.into(),
            },
        )
        .unwrap();
        if state["receipt"]["state"] != "pending" {
            return state;
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
}
#[test]
fn opaque_migration_review_apply_backup_barrier_and_single_use_share_real_session() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("MigrationBridge.cell");
    // This test exercises the old-format -> epoch 8 barrier. Product creation now starts
    // at the current epoch, so assemble a legacy Workspace/Catalog and let the normal
    // legacy opener establish its epoch 4 authority instead of downgrading a live Head.
    let mut ids = cell_id::SequenceIdGenerator::new(92_700_000);
    let project = cell_id::IdGeneratorExt::generate::<db::ProjectId>(&mut ids);
    let workspace =
        db::ProjectWorkspace::create(&root, db::ProjectManifest::new(project, "MigrationBridge"))
            .unwrap();
    let storage = cell_storage::DesktopFsStorage::builder()
        .mount(
            cell_storage::StorageScheme::Project,
            workspace.layout().resource_storage_root(),
        )
        .build()
        .unwrap();
    drop(
        pollster::block_on(db::ResourceRepository::create(
            storage,
            cell_id::SequenceIdGenerator::new(92_700_000),
            "MigrationBridge",
        ))
        .unwrap(),
    );
    let session: ProjectSessionHandle = Arc::new(
        pollster::block_on(cell_project::DesktopProjectSession::open(
            &root,
            cell_project::ProjectAccessMode::Writable,
        ))
        .unwrap(),
    );
    let legacy_head: Value =
        serde_json::from_slice(&std::fs::read(root.join(".cell/HEAD.json")).unwrap()).unwrap();
    assert_eq!(
        legacy_head["schema_version"], 4,
        "fixture must exercise the explicit old-format migration barrier"
    );
    session
        .register_domain_adapter(Arc::new(MigratingAdapter))
        .unwrap();
    let mut app = Automation::start(Arc::new(|| {})).unwrap();
    let initial_revision = pollster::block_on(session.query_assets(
        cell_project::ProjectAssetQuery::new(session.manifest().project_id),
    ))
    .unwrap()
    .project_revision;
    let start = dispatch(
        &mut app,
        &session,
        Request::MigrationPrepare {
            assets: vec![],
            label: "明确升级空项目到注册epoch".into(),
            expected_revision: initial_revision,
        },
    )
    .unwrap();
    let initial = finish(&mut app, &session, start);
    assert_eq!(initial["receipt"]["state"], "completed", "{initial}");
    let start = dispatch(
        &mut app,
        &session,
        Request::MigrationApply {
            migration: initial["receipt"]["result"]["migration"]
                .as_str()
                .unwrap()
                .into(),
        },
    )
    .unwrap();
    let upgraded = finish(&mut app, &session, start);
    assert_eq!(upgraded["receipt"]["state"], "completed", "{upgraded}");
    app.take_completed_results();
    let page = pollster::block_on(session.query_assets(cell_project::ProjectAssetQuery::new(
        session.manifest().project_id,
    )))
    .unwrap();
    let created = pollster::block_on(session.execute_command_at_revision(
        cell_project::ProjectCommand::CreateAsset {
            parent: cell_project::ProjectEntryRef::Project {
                id: session.manifest().project_id,
            },
            name: "Legacy".into(),
            kind: db::AssetKind::Binary,
        },
        "准备旧作者数据".into(),
        page.project_revision,
    ))
    .unwrap();
    assert_eq!(
        created.status,
        cell_project::ProjectCommandStatus::Applied,
        "{created:?}"
    );
    let asset = pollster::block_on(session.query_assets(cell_project::ProjectAssetQuery::new(
        session.manifest().project_id,
    )))
    .unwrap()
    .assets[0]
        .asset;
    let start = dispatch(
        &mut app,
        &session,
        Request::MigrationPrepare {
            assets: vec![asset],
            label: "审阅正式迁移".into(),
            expected_revision: created.revision,
        },
    )
    .unwrap();
    assert!(!app.is_mutating());
    let review = finish(&mut app, &session, start.clone());
    assert_eq!(review["receipt"]["state"], "completed", "{review}");
    let result = &review["receipt"]["result"];
    assert_eq!(result["ordinary_undo"], false);
    assert_eq!(result["review"]["target_epoch"], 8);
    assert_eq!(result["review"]["needs_migration"], true);
    assert_eq!(
        result["review"]["expected_revision"],
        serde_json::to_value(created.revision).unwrap()
    );
    assert!(!result["review"]["entries"].as_array().unwrap().is_empty());
    let handle = result["migration"].as_str().unwrap().to_owned();
    dispatch(
        &mut app,
        &session,
        Request::OperationAck {
            operation: start["operation"].as_str().unwrap().into(),
        },
    )
    .unwrap();
    assert_eq!(app.migrations.len(), 1);
    let denied_context = HostContext {
        authorize: &|operation, requirements| {
            operation != "domain.migration.apply" || requirements.is_empty()
        },
        ..context(&session, 0)
    };
    let rejected = app
        .dispatch(
            Envelope {
                version: PROTOCOL_VERSION,
                request_id: uuid::Uuid::new_v4().to_string(),
                instance: app.instance().instance.clone(),
                grant: Some(app.grant.clone()),
                request: Request::MigrationApply {
                    migration: handle.clone(),
                },
            },
            &denied_context,
            &mut |_| Ok(json!({})),
        )
        .unwrap_err();
    assert_eq!(rejected.code, "permission_denied");
    assert!(
        app.migrations.contains_key(&handle),
        "delegation rejection must not consume the opaque plan"
    );
    let start = dispatch(
        &mut app,
        &session,
        Request::MigrationApply {
            migration: handle.clone(),
        },
    )
    .unwrap();
    assert!(app.is_mutating());
    let applied = finish(&mut app, &session, start);
    assert_eq!(
        applied["receipt"]["result"]["status"], "applied",
        "{applied}"
    );
    assert_eq!(app.take_completed_results().len(), 1);
    assert!(app.migrations.is_empty());
    assert_eq!(
        dispatch(
            &mut app,
            &session,
            Request::MigrationApply { migration: handle }
        )
        .unwrap_err()
        .code,
        "unknown"
    );
    assert!(!session.history_state().unwrap().can_undo);
}
