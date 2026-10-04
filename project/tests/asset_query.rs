#![cfg(not(target_arch = "wasm32"))]
#[path = "current_project_fixture.rs"]
mod current_project_fixture;

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use cell_storage::{DesktopFsStorage, StorageScheme};
use db::{AssetKind, ProjectManifest, ProjectWorkspace, ResourceRepository};

#[test]
fn desktop_asset_query_and_revision_bound_history_share_the_existing_session() {
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("AssetQuery.cell");
        let mut ids = SequenceIdGenerator::new(9_950_000);
        let project = ids.generate();
        let workspace =
            ProjectWorkspace::create(&root, ProjectManifest::new(project, "Asset query")).unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(
                StorageScheme::Project,
                workspace.layout().resource_storage_root(),
            )
            .build()
            .unwrap();
        drop(
            ResourceRepository::create(storage, SequenceIdGenerator::new(9_950_000), "Asset query")
                .await
                .unwrap(),
        );
        crate::current_project_fixture::initialize(&root);
        let session = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        let mut assets = vec![];
        for name in ["one.bin", "two.bin"] {
            let plan = ProjectSessionCommandPort::prepare_command(
                &session,
                ProjectCommand::CreateAsset {
                    parent: ProjectEntryRef::Project { id: project },
                    name: name.into(),
                    kind: AssetKind::Binary,
                },
                "Create".into(),
                session.revision(),
            )
            .await
            .unwrap();
            assert!(!plan.authorization_requirements().unwrap().is_empty());
            assert!(
                plan.authorization_requirements()
                    .unwrap()
                    .iter()
                    .any(|r| r.capability.as_str() == "project.resource.create")
            );
            assert_eq!(plan.affected_assets(), plan.preview().affected_assets);
            assets.extend_from_slice(plan.affected_assets());
            assert_eq!(
                ProjectSessionCommandPort::apply_prepared(&session, plan)
                    .await
                    .unwrap()
                    .status,
                ProjectCommandStatus::Applied
            );
        }
        let before = session.current_catalog();
        let history = session.history_state();
        let revision = session.revision();
        let metadata =
            ProjectSessionQueryPort::read_asset_metadata(&session, project, assets[0], revision)
                .await
                .unwrap();
        assert_eq!(metadata.asset, assets[0]);
        let mut query = ProjectAssetQuery::new(project);
        query.limit = 1;
        let page = ProjectSessionQueryPort::query_assets(&session, query.clone())
            .await
            .unwrap();
        assert_eq!(page.assets.len(), 1);
        assert!(page.next_cursor.is_some());
        query.cursor = page.next_cursor;
        let next = ProjectSessionQueryPort::query_assets(&session, query.clone())
            .await
            .unwrap();
        assert_eq!(next.assets.len(), 1);
        assert!(next.next_cursor.is_none());
        assert_eq!(session.current_catalog(), before);
        assert_eq!(session.history_state(), history);
        assert_eq!(session.revision(), revision);
        let changed = session
            .execute_command(
                ProjectCommand::RenameEntry {
                    target: ProjectEntryRef::Asset { id: assets[0] },
                    name: "changed.bin".into(),
                },
                "Rename",
            )
            .unwrap();
        assert_eq!(changed.status, ProjectCommandStatus::Applied);
        assert_eq!(
            ProjectSessionQueryPort::query_assets(&session, query)
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::RevisionConflict
        );
        let before = session.current_catalog();
        let history = session.history_state();
        let current = session.revision();
        assert_eq!(
            ProjectSessionQueryPort::read_asset_metadata(&session, project, assets[0], revision)
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::RevisionConflict
        );
        let rejected = ProjectSessionCommandPort::execute_command_at_revision(
            &session,
            ProjectCommand::Undo,
            "Stale undo".into(),
            revision,
        )
        .await
        .unwrap();
        assert_eq!(rejected.status, ProjectCommandStatus::Conflict);
        assert_eq!(session.current_catalog(), before);
        assert_eq!(session.history_state(), history);
        assert_eq!(session.revision(), current);
        assert_eq!(
            ProjectSessionCommandPort::execute_command_at_revision(
                &session,
                ProjectCommand::Undo,
                "Undo".into(),
                current
            )
            .await
            .unwrap()
            .status,
            ProjectCommandStatus::Applied
        );
        let current = session.revision();
        assert_eq!(
            ProjectSessionCommandPort::execute_command_at_revision(
                &session,
                ProjectCommand::Redo,
                "Redo".into(),
                current
            )
            .await
            .unwrap()
            .status,
            ProjectCommandStatus::Applied
        );
        drop(session);
        let session = DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        let page = ProjectSessionQueryPort::query_assets(&session, ProjectAssetQuery::new(project))
            .await
            .unwrap();
        assert_eq!(page.assets.len(), 2);
        assert_eq!(
            ProjectSessionCommandPort::execute_command_at_revision(
                &session,
                ProjectCommand::Undo,
                "Read-only undo".into(),
                session.revision()
            )
            .await
            .unwrap_err()
            .code(),
            ProjectSessionErrorCode::ReadOnly
        );
    });
}
