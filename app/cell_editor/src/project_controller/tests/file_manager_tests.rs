use super::*;
use crate::project_controller::file_manager::resolve_local_entry;

#[test]
fn file_manager_resolves_current_authorized_asset_and_root_without_writes() {
    let (temp, mut controller) = controller_fixture("资源定位 空格");
    let session = controller.session.clone().unwrap();
    let project = session.manifest().project_id;
    pollster::block_on(session.execute_command(
        ProjectCommand::ImportFiles {
            destination: ProjectEntryRef::Project { id: project },
            files: vec![cell_project::ProjectImportFile {
                name: "资源, name.bin".into(),
                bytes: vec![1, 2, 3],
            }],
        },
        "Create reveal fixture".into(),
    ))
    .unwrap();
    controller.refresh();
    let catalog = session.current_catalog().unwrap();
    let record = catalog
        .assets
        .values()
        .find(|asset| asset.path.as_str() == "资源, name.bin")
        .unwrap();
    let root = temp.path().join("资源定位 空格.cell");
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
        root.join("Content/资源, name.bin").canonicalize().unwrap()
    );
    let target = ProjectBrowserEntryRef {
        source_id: "project".into(),
        entry_key: project.to_string(),
    };
    assert_eq!(
        pollster::block_on(resolve_local_entry(session.as_ref(), &target, generation))
            .unwrap()
            .0,
        root.canonicalize().unwrap()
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
