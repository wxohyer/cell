//! Actual Desktop session read authorization remains mandatory for saved export.
use crate::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator, SystemIdGenerator};
use cell_permission::{Effect, PolicyRule, SubjectSelector};
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::AssetKind;
#[test]
fn saved_export_reauthorizes_each_raw_asset_and_denial_does_not_change_project() {
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("SavedAuthorization.cell");
        let project = SequenceIdGenerator::new(8_400_000).generate();
        let _workspace = db::ProjectWorkspace::create(
            &root,
            db::ProjectManifest::new(project, "Saved authorization"),
        )
        .unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, &root)
            .build()
            .unwrap();
        let state = ProjectResourceState::new(
            db::ResourceCatalog::new(project, "Saved authorization"),
            Default::default(),
        )
        .unwrap();
        drop(
            ProjectResourceSession::create_with_system_ids(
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
        let plan = ProjectSessionCommandPort::prepare_command(
            &session,
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project { id: project },
                name: "private.bin".into(),
                kind: AssetKind::Binary,
            },
            "Create asset".into(),
            session.revision(),
        )
        .await
        .unwrap();
        let asset = plan.affected_assets()[0];
        ProjectSessionCommandPort::apply_prepared(&session, plan)
            .await
            .unwrap();
        let written = session
            .execute_command(
                ProjectCommand::ReplaceAssetContent {
                    asset,
                    role: "content".into(),
                    bytes: vec![1, 2, 3],
                },
                "Save raw fixture",
            )
            .unwrap();
        assert_eq!(written.status, ProjectCommandStatus::Applied);
        assert!(
            session.current_catalog().assets[&asset]
                .current_revision
                .is_some()
        );
        export_saved_resource_package(
            &session,
            &[ProjectEntryRef::Project { id: project }],
            session.revision(),
            OperationContext::default(),
        )
        .await
        .unwrap();

        {
            let mut core = session.resource.lock().unwrap();
            let mut policies = core.state().catalog.policies.clone();
            policies
                .insert(PolicyRule::new(
                    SystemIdGenerator.generate(),
                    SubjectSelector::Principal(session.principal.principal()),
                    "asset.view".parse().unwrap(),
                    db::asset_scope(&core.state().catalog, asset).unwrap(),
                    Effect::Deny,
                ))
                .unwrap();
            core.replace_policies_from_trusted_host(policies)
                .await
                .unwrap();
        }
        let catalog = session.current_catalog();
        let history = session.history_state();
        let revision = session.revision();
        let head = std::fs::read(root.join(crate::publication::PROJECT_HEAD_PATH)).unwrap();
        let result = export_saved_resource_package(
            &session,
            &[ProjectEntryRef::Project { id: project }],
            revision,
            OperationContext::default(),
        )
        .await
        .unwrap_err();
        assert_eq!(
            result.code(),
            ProjectSessionErrorCode::PermissionDenied,
            "{result:?}"
        );
        assert_eq!(session.current_catalog(), catalog);
        assert_eq!(session.revision(), revision);
        assert_eq!(session.history_state(), history);
        assert_eq!(
            std::fs::read(root.join(crate::publication::PROJECT_HEAD_PATH)).unwrap(),
            head
        );
    });
}
