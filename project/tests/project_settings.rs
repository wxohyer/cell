#![cfg(not(target_arch = "wasm32"))]
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use cell_storage::{DesktopFsStorage, StorageScheme};
use db::{ProjectManifest, ProjectWorkspace, ResourceCatalog};

#[test]
fn desktop_settings_save_reopen_external_refresh_and_read_only_are_consistent() {
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Settings.cell");
        let mut ids = SequenceIdGenerator::new(86_000_000);
        let project = ids.generate();
        ProjectWorkspace::create(&root, ProjectManifest::new(project, "Settings")).unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, &root)
            .build()
            .unwrap();
        drop(
            ProjectResourceSession::create_with_system_ids(
                storage,
                ProjectResourceState::new(
                    ResourceCatalog::new(project, "Settings"),
                    Default::default(),
                )
                .unwrap(),
                ProjectAccessMode::Writable,
            )
            .await
            .unwrap(),
        );
        let session = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        let query = |revision| ProjectSettingsQuery {
            project,
            expected_revision: revision,
        };
        let view = session
            .query_project_settings(query(session.revision()))
            .await
            .unwrap();
        assert!(!view.requires_upgrade);
        let mut settings = view.settings;
        settings.name = "Renamed".into();
        settings.author = "Author".into();
        settings.description = "Description".into();
        settings.version = "0.1".into();
        settings.icon = "book".into();
        let result = session
            .execute_command_at_revision(
                ProjectCommand::UpdateProjectSettings {
                    settings: settings.clone(),
                    expected_manifest: view.manifest_hash,
                },
                "保存项目设置",
                view.revision,
            )
            .unwrap();
        assert_eq!(
            result.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.diagnostics
        );
        assert_eq!(
            session.poll_external_changes().unwrap(),
            ProjectExternalChangeState::Unchanged
        );
        assert_eq!(session.current_catalog().project_name, "Renamed");
        drop(session);
        let mut manifest: ProjectManifest =
            serde_json::from_slice(&std::fs::read(root.join("project.json")).unwrap()).unwrap();
        assert_eq!(manifest.settings(), settings);
        manifest.description = "Edited while closed".into();
        std::fs::write(
            root.join("project.json"),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();
        let session = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert!(matches!(
            session.poll_external_changes().unwrap(),
            ProjectExternalChangeState::ReloadAvailable { .. }
        ));
        let view = session
            .query_project_settings(query(session.revision()))
            .await
            .unwrap();
        assert_eq!(view.settings.description, "Description");
        assert_eq!(
            view.external_settings.unwrap().description,
            "Edited while closed"
        );
        session.reload_external_changes().unwrap();
        let view = session
            .query_project_settings(query(session.revision()))
            .await
            .unwrap();
        assert_eq!(view.settings.description, "Edited while closed");
        assert!(view.external_settings.is_none());
        assert_eq!(
            session.poll_external_changes().unwrap(),
            ProjectExternalChangeState::Unchanged
        );
        drop(session);
        let session = DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        let view = session
            .query_project_settings(query(session.revision()))
            .await
            .unwrap();
        assert!(view.read_only);
        assert_eq!(view.settings.description, "Edited while closed");
        assert!(
            session
                .execute_command(
                    ProjectCommand::UpdateProjectSettings {
                        settings,
                        expected_manifest: view.manifest_hash
                    },
                    "拒绝只读保存"
                )
                .is_err()
        );
    });
}
