use super::*;
use crate::ProjectCommandStatus;
use cell_id::SequenceIdGenerator;
use cell_permission::{Effect, PolicyRule, SubjectSelector};

async fn fixture() -> (tempfile::TempDir, DesktopProjectSession, Vec<db::AssetId>) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("AuthorizeViews.cell");
    let seed = 98_900_000;
    let project = SequenceIdGenerator::new(seed).generate();
    let workspace =
        ProjectWorkspace::create(&root, ProjectManifest::new(project, "AuthorizeViews")).unwrap();
    let storage = DesktopFsStorage::builder()
        .mount(
            StorageScheme::Project,
            workspace.layout().resource_storage_root(),
        )
        .build()
        .unwrap();
    drop(
        ResourceRepository::create(storage, SequenceIdGenerator::new(seed), "AuthorizeViews")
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
fn legacy_unmanaged_desktop_explicitly_rejects_synchronous_authorization() {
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
