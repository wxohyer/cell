use super::*;
use crate::ProjectCommandStatus;
use cell_id::SequenceIdGenerator;
use cell_permission::{Effect, PolicyRule, SubjectSelector};

async fn fixture() -> (tempfile::TempDir, DesktopProjectSession, Vec<db::AssetId>) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("AuthorizeViews.cell");
    let seed = 98_900_000;
    let project = SequenceIdGenerator::new(seed).generate();
    let _workspace =
        ProjectWorkspace::create(&root, ProjectManifest::new(project, "AuthorizeViews")).unwrap();
    let storage = DesktopFsStorage::builder()
        .mount(StorageScheme::Project, &root)
        .build()
        .unwrap();
    let catalog = ResourceCatalog::new(project, "AuthorizeViews");
    let state = crate::ProjectResourceState::new(catalog, Default::default()).unwrap();
    drop(
        crate::ProjectResourceSession::create_with_system_ids(
            storage,
            state,
            ProjectAccessMode::Writable,
        )
        .await
        .unwrap(),
    );
    let session = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
        .await
        .unwrap();
    let mut assets = Vec::new();
    for name in ["one.bin", "two.bin"] {
        let plan = ProjectSessionCommandPort::prepare_command(
            &session,
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project { id: project },
                name: name.into(),
                kind: db::AssetKind::Binary,
            },
            "授权测试".into(),
            session.revision(),
        )
        .await
        .unwrap();
        assets.push(plan.affected_assets()[0]);
        assert_eq!(
            ProjectSessionCommandPort::apply_prepared(&session, plan)
                .await
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
    }
    (temp, session, assets)
}
fn baseline(
    session: &DesktopProjectSession,
) -> (
    ResourceCatalog,
    ProjectRevision,
    ProjectHistoryState,
    Vec<u8>,
) {
    (
        session.current_catalog(),
        session.revision(),
        session.history_state(),
        std::fs::read(session.root.join(crate::publication::PROJECT_HEAD_PATH)).unwrap(),
    )
}

#[test]
fn desktop_bound_authorization_reports_busy_conflict_revocation_and_readonly_with_no_author_changes()
 {
    pollster::block_on(async {
        let (temp, session, assets) = fixture().await;
        let project = session.manifest.project_id;
        let revision = session.revision();
        let before = baseline(&session);
        ProjectSessionQueryPort::authorize_asset_views(&session, project, &assets, revision)
            .unwrap();
        assert_eq!(baseline(&session), before);
        {
            let _guard = session.resource.as_ref().unwrap().lock().unwrap();
            assert_eq!(
                ProjectSessionQueryPort::authorize_asset_views(
                    &session, project, &assets, revision
                )
                .unwrap_err()
                .code(),
                ProjectSessionErrorCode::Busy
            );
        }
        assert_eq!(baseline(&session), before);
        {
            let mut core = session.resource.as_ref().unwrap().lock().unwrap();
            let mut policies = core.state().catalog.policies.clone();
            policies
                .insert(PolicyRule::new(
                    SystemIdGenerator.generate(),
                    SubjectSelector::Principal(session.principal.principal()),
                    "asset.view".parse().unwrap(),
                    db::asset_scope(&core.state().catalog, assets[1]).unwrap(),
                    Effect::Deny,
                ))
                .unwrap();
            core.replace_policies_from_trusted_host(policies)
                .await
                .unwrap();
        }
        let before = baseline(&session);
        assert_eq!(
            ProjectSessionQueryPort::authorize_asset_views(&session, project, &assets, revision)
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::RevisionConflict
        );
        assert_eq!(
            ProjectSessionQueryPort::authorize_asset_views(
                &session,
                project,
                &assets,
                session.revision()
            )
            .unwrap_err()
            .code(),
            ProjectSessionErrorCode::PermissionDenied
        );
        assert_eq!(baseline(&session), before);
        drop(session);
        let reopened = DesktopProjectSession::open(
            temp.path().join("AuthorizeViews.cell"),
            ProjectAccessMode::ReadOnly,
        )
        .await
        .unwrap();
        let before = baseline(&reopened);
        ProjectSessionQueryPort::authorize_asset_views(
            &reopened,
            project,
            &assets[..1],
            reopened.revision(),
        )
        .unwrap();
        assert_eq!(
            ProjectSessionQueryPort::authorize_asset_views(
                &reopened,
                project,
                &assets,
                reopened.revision()
            )
            .unwrap_err()
            .code(),
            ProjectSessionErrorCode::PermissionDenied
        );
        assert_eq!(baseline(&reopened), before);
    });
}

#[test]
fn missing_authority_explicitly_rejects_synchronous_authorization() {
    pollster::block_on(async {
        let (_temp, mut session, assets) = fixture().await;
        let project = session.manifest.project_id;
        session.resource = None;
        assert_eq!(
            ProjectSessionQueryPort::authorize_asset_views(
                &session,
                project,
                &assets,
                session.revision()
            )
            .unwrap_err()
            .code(),
            ProjectSessionErrorCode::Unsupported
        );
    });
}

#[test]
fn desktop_asset_query_queues_behind_snapshot_lock_and_keeps_frozen_revision() {
    pollster::block_on(async {
        let (_temp, session, assets) = fixture().await;
        let session = std::sync::Arc::new(session);
        let before = baseline(&session);
        let mut query = crate::ProjectAssetQuery::new(session.manifest.project_id);
        query.expected_revision = Some(session.revision());
        let guard = session.resource.as_ref().unwrap().lock().unwrap();
        let worker_session = session.clone();
        let worker_query = query.clone();
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            started_tx.send(()).unwrap();
            let result = pollster::block_on(ProjectSessionQueryPort::query_assets(
                worker_session.as_ref(),
                worker_query,
            ));
            tx.send(result).unwrap();
        });
        started_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert!(
            matches!(
                rx.recv_timeout(std::time::Duration::from_millis(50)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            ),
            "instant snapshot contention must queue rather than complete Busy"
        );
        drop(guard);
        let page = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap()
            .unwrap();
        worker.join().unwrap();
        assert_eq!(page.assets.len(), assets.len());
        assert_eq!(baseline(&session), before);
        let result = session
            .execute_command(
                ProjectCommand::CreateFolder {
                    parent: ProjectEntryRef::Project {
                        id: session.manifest.project_id,
                    },
                    name: "changed".into(),
                },
                "改变冻结版本",
            )
            .unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied);
        assert_eq!(
            ProjectSessionQueryPort::query_assets(session.as_ref(), query)
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::RevisionConflict
        );
    });
}
