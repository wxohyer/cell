#![cfg(not(target_arch = "wasm32"))]
#[path = "current_project_fixture.rs"]
mod current_project_fixture;

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use cell_storage::{DesktopFsStorage, StorageScheme};
use db::{AssetKind, ProjectManifest, ProjectWorkspace, ResourceRepository};

#[test]
fn desktop_current_entrypoint_uses_the_existing_authority_and_survives_reopen() {
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Entrypoint.cell");
        let mut ids = SequenceIdGenerator::new(13_500_000);
        let project = ids.generate();
        let workspace =
            ProjectWorkspace::create(&root, ProjectManifest::new(project, "Entrypoint")).unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(
                StorageScheme::Project,
                workspace.layout().resource_storage_root(),
            )
            .build()
            .unwrap();
        drop(
            ResourceRepository::create(storage, SequenceIdGenerator::new(13_500_000), "Entrypoint")
                .await
                .unwrap(),
        );
        crate::current_project_fixture::initialize(&root);
        let session = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        let policy = ProjectEntrypointPolicy {
            role: "main".into(),
            allowed_kinds: vec![
                AssetKind::Blueprint,
                AssetKind::Scene,
                AssetKind::Custom("ui".into()),
            ],
        };
        ProjectSessionAdapterPort::register_entrypoint_policy(&session, policy.clone()).unwrap();
        let plan = ProjectSessionCommandPort::prepare_command(
            &session,
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project { id: project },
                name: "main.blueprint".into(),
                kind: AssetKind::Blueprint,
            },
            "创建入口".into(),
            session.revision(),
        )
        .await
        .unwrap();
        let asset = plan.affected_assets()[0];
        assert_eq!(
            ProjectSessionCommandPort::apply_prepared(&session, plan)
                .await
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let plan = ProjectSessionCommandPort::prepare_command(
            &session,
            ProjectCommand::SetEntrypoint {
                role: "main".into(),
                asset: Some(asset),
            },
            "设置入口".into(),
            session.revision(),
        )
        .await
        .unwrap();
        assert!(
            plan.authorization_requirements()
                .unwrap()
                .iter()
                .any(|r| r.capability.as_str() == "project.resource.set_entrypoint")
        );
        let before = session.revision();
        assert_eq!(
            ProjectSessionCommandPort::apply_prepared(&session, plan)
                .await
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let query = |revision| ProjectEntrypointQuery {
            project,
            expected_revision: revision,
            role: "main".into(),
        };
        assert_eq!(
            ProjectSessionQueryPort::query_entrypoint(&session, query(before))
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::RevisionConflict
        );
        let revision = session.revision();
        let history = session.history_state();
        let catalog = session.current_catalog();
        let view = ProjectSessionQueryPort::query_entrypoint(&session, query(revision))
            .await
            .unwrap();
        assert_eq!(view.entry.unwrap().asset, asset);
        assert_eq!(view.policy_generation, 1);
        assert!(!session.manifest().entrypoints.contains_key("main")); // Opening cache is intentionally stale.
        assert_eq!(session.revision(), revision);
        assert_eq!(session.history_state(), history);
        assert_eq!(session.current_catalog(), catalog);
        assert_eq!(
            ProjectSessionCommandPort::execute_command_at_revision(
                &session,
                ProjectCommand::Undo,
                "撤销入口".into(),
                revision
            )
            .await
            .unwrap()
            .status,
            ProjectCommandStatus::Applied
        );
        assert!(
            ProjectSessionQueryPort::query_entrypoint(&session, query(session.revision()))
                .await
                .unwrap()
                .entry
                .is_none()
        );
        assert_eq!(
            ProjectSessionCommandPort::execute_command_at_revision(
                &session,
                ProjectCommand::Redo,
                "重做入口".into(),
                session.revision()
            )
            .await
            .unwrap()
            .status,
            ProjectCommandStatus::Applied
        );
        drop(session);
        let reopened = DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        ProjectSessionAdapterPort::register_entrypoint_policy(&reopened, policy).unwrap();
        let view = ProjectSessionQueryPort::query_entrypoint(&reopened, query(reopened.revision()))
            .await
            .unwrap();
        assert_eq!(view.entry.unwrap().asset, asset);
        assert_eq!(view.policy_generation, 1);
    });
}
