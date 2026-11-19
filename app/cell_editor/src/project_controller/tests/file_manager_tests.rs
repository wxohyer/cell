use super::*;
use crate::project_controller::file_manager::{LocalRevealTarget, resolve_local_entry};

#[test]
fn file_manager_resolves_current_authorized_asset_and_root_without_writes() {
    let (temp, mut controller) = controller_fixture("资源定位 空格");
    let project = controller.current_project_id().unwrap();
    let initial = controller.handle(
        PROJECT_BROWSER_SOURCE_ID,
        ProjectExplorerAction::ImportFiles {
            destination_key: project.to_string(),
            files: vec![eui_components::ProjectExplorerImportFile {
                name: "资源, name.bin".into(),
                bytes: vec![1, 2, 3],
            }],
        },
    );
    let imported = drain_scene_tasks(&mut controller, initial);
    assert!(
        imported.iter().all(|result| result.error_code.is_none()),
        "{imported:?}"
    );
    save_fixture_before_durable_operation(&mut controller);
    let session = controller.session.clone().unwrap();
    let catalog = session.current_catalog().unwrap();
    let record = catalog
        .assets
        .values()
        .find(|asset| asset.path.as_str() == "资源, name.bin")
        .unwrap();
    let root = temp.path().join("资源定位 空格.cell");
    let local_file = root.join("Content/资源, name.bin");
    // Supply the optional physical projection in a fixture for current projects.
    if !local_file.exists() {
        std::fs::write(&local_file, [1, 2, 3]).unwrap();
    }
    let before = std::fs::read(root.join(".cell/HEAD.json")).unwrap();
    let history = session.history_state().unwrap();
    let dirty = session.has_unsaved_author_changes().unwrap();
    let generation = controller.model.generation;
    let target = ProjectBrowserEntryRef {
        source_id: "project".into(),
        entry_key: record.id.to_string(),
    };
    let (path, _) =
        pollster::block_on(resolve_local_entry(session.as_ref(), &target, generation)).unwrap();
    assert_eq!(
        path,
        LocalRevealTarget::Entry(local_file.canonicalize().unwrap())
    );
    let target = ProjectBrowserEntryRef {
        source_id: "project".into(),
        entry_key: project.to_string(),
    };
    assert_eq!(
        pollster::block_on(resolve_local_entry(session.as_ref(), &target, generation))
            .unwrap()
            .0,
        LocalRevealTarget::Entry(root.canonicalize().unwrap())
    );
    let reader = cell_project::DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly);
    let reader = pollster::block_on(reader).unwrap();
    assert!(pollster::block_on(resolve_local_entry(&reader, &target, generation)).is_ok());
    assert_eq!(std::fs::read(root.join(".cell/HEAD.json")).unwrap(), before);
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.has_unsaved_author_changes().unwrap(), dirty);
    assert!(
        pollster::block_on(resolve_local_entry(
            session.as_ref(),
            &target,
            generation + 1
        ))
        .is_err()
    );
    let stale = ProjectBrowserEntryRef {
        source_id: "library".into(),
        entry_key: project.to_string(),
    };
    assert!(pollster::block_on(resolve_local_entry(session.as_ref(), &stale, generation)).is_err());
}

#[test]
fn file_manager_reveals_project_for_saved_logical_asset_without_creating_a_file() {
    let (temp, mut controller) = controller_fixture("逻辑资源 空格");
    let project = controller.current_project_id().unwrap();
    let initial = controller.execute(
        ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Project { id: project },
            name: "Main.eui".into(),
            kind: AssetKind::Custom("ui".into()),
        },
        "创建逻辑 UI 资源",
        CommandCompletionEffects::default(),
    );
    let created = complete_task(&mut controller, initial);
    assert!(created.error_code.is_none(), "{created:?}");
    save_fixture_before_durable_operation(&mut controller);
    let root = temp.path().join("逻辑资源 空格.cell");
    let content = root.join("Content/Main.eui");
    assert!(
        !content.exists(),
        "fixture has only the project-backed asset"
    );
    let head = root.join(".cell/HEAD.json");
    let before = std::fs::read(&head).unwrap();
    let provider = controller.provider.clone().unwrap();
    let source = controller.session.clone().unwrap();
    retire_controller_for_reopen(controller, source);
    let reader = pollster::block_on(provider.open_project(
        ProjectLocator::DesktopPath(root.clone()),
        ProjectAccessMode::ReadOnly,
    ))
    .unwrap();
    let reader = reader.as_ref();
    let snapshot = reader.current_explorer_snapshot().unwrap();
    let asset = snapshot
        .entries
        .iter()
        .find(|entry| {
            entry
                .relative_path
                .as_ref()
                .is_some_and(|path| path.as_str() == "Main.eui")
        })
        .unwrap();
    let target = ProjectBrowserEntryRef {
        source_id: PROJECT_BROWSER_SOURCE_ID.into(),
        entry_key: entry_key(&asset.key),
    };
    let history = reader.history_state().unwrap();
    let dirty = reader.has_unsaved_author_changes().unwrap();
    let (location, name) =
        pollster::block_on(resolve_local_entry(reader, &target, snapshot.generation)).unwrap();
    assert_eq!(
        location,
        LocalRevealTarget::ContainingProject(root.canonicalize().unwrap())
    );
    let status = location
        .reveal_with(&name, |path| {
            assert_eq!(path, root.canonicalize().unwrap());
            Ok("已定位".into())
        })
        .unwrap();
    assert!(status.contains("Main.eui 存储在工程内"));
    assert!(status.contains("逻辑资源 空格.cell"));
    assert!(!content.exists());
    assert_eq!(std::fs::read(head).unwrap(), before);
    assert_eq!(reader.history_state().unwrap(), history);
    assert_eq!(reader.has_unsaved_author_changes().unwrap(), dirty);
}

#[test]
fn file_manager_handler_rejects_stale_host_root_and_generation_without_dispatch() {
    let (_temp, mut controller) = controller_fixture("RevealHost");
    let project = controller.current_project_id().unwrap();
    let target = ProjectBrowserEntryRef {
        source_id: "project".into(),
        entry_key: project.to_string(),
    };
    let host = controller.application_session_generation();
    let generation = controller.model.generation;
    assert!(controller.file_manager_label().is_some());
    #[cfg(target_os = "macos")]
    assert_eq!(
        controller.file_manager_label(),
        Some("Show Location in Finder")
    );
    for (root, version, epoch) in [
        (project.to_string(), generation, host + 1),
        ("another project".into(), generation, host),
        (project.to_string(), generation + 1, host),
    ] {
        let outcome = controller.reveal_in_file_manager(target.clone(), root, version, epoch);
        assert_eq!(
            outcome.error_code,
            Some(ProjectControllerErrorCode::StaleEntry)
        );
        assert!(!controller.tasks.is_pending());
    }
    let late = controller.apply_task_event(ProjectTaskEvent::FileManagerRevealed {
        host_generation: host + 1,
        result: Ok("wrong session success".into()),
    });
    assert_ne!(late.status, "wrong session success");
    assert!(!late.model_changed);
}
