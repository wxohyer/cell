use super::*;
use crate::project_controller::file_manager::{LocalRevealTarget, resolve_local_entry};

#[test]
fn file_manager_resolves_saved_asset_with_and_without_an_independent_file() {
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
    let reader = pollster::block_on(
        crate::project_controller::document_project::open_v3_session(
            provider.as_ref(),
            ProjectLocator::DesktopPath(root.clone()),
            ProjectAccessMode::ReadOnly,
        ),
    )
    .unwrap();
    let reader = reader.as_ref();
    let snapshot = reader.current_explorer_snapshot().unwrap();
    let generation = snapshot.generation;
    let entry = snapshot
        .entries
        .iter()
        .find(|entry| {
            entry
                .relative_path
                .as_ref()
                .is_some_and(|path| path.as_str() == "Main.eui")
        })
        .unwrap();
    let ProjectEntryRef::Asset { id: asset } = entry.key else {
        panic!("UI fixture entry must be an asset");
    };
    let target = ProjectBrowserEntryRef {
        source_id: PROJECT_BROWSER_SOURCE_ID.into(),
        entry_key: entry_key(&entry.key),
    };
    let history = reader.history_state().unwrap();
    let dirty = reader.has_unsaved_author_changes().unwrap();
    let (location, name) =
        pollster::block_on(resolve_local_entry(reader, &target, generation)).unwrap();
    let canonical_root = root.canonicalize().unwrap();
    assert_eq!(
        location,
        LocalRevealTarget::ContainingProject(canonical_root.clone())
    );
    let status = location
        .reveal_with(&name, |path| {
            assert_eq!(path, canonical_root);
            Ok("已定位".into())
        })
        .unwrap();
    assert!(status.contains("Main.eui 存储在工程内"));
    assert!(status.contains("逻辑资源 空格.cell"));
    assert!(!content.exists());

    // Give the same asset an actual local copy so both cases use the same
    // persisted project, entry identity and authorized reader.
    let author = pollster::block_on(reader.read_author_document(
        cell_project::ProjectAuthorDocumentRequest {
            project,
            asset,
            expected_project_revision: cell_project::ProjectRevision::new(generation),
            max_bytes: 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap();
    assert!(author.saved_revision.is_some());
    std::fs::write(&content, author.document.bytes.as_slice()).unwrap();
    assert_eq!(
        pollster::block_on(resolve_local_entry(reader, &target, generation))
            .unwrap()
            .0,
        LocalRevealTarget::Entry(content.canonicalize().unwrap())
    );
    let project_root = ProjectBrowserEntryRef {
        source_id: PROJECT_BROWSER_SOURCE_ID.into(),
        entry_key: project.to_string(),
    };
    assert_eq!(
        pollster::block_on(resolve_local_entry(reader, &project_root, generation))
            .unwrap()
            .0,
        LocalRevealTarget::Entry(canonical_root)
    );
    assert!(pollster::block_on(resolve_local_entry(reader, &target, generation + 1)).is_err());
    let wrong_source = ProjectBrowserEntryRef {
        source_id: "library".into(),
        entry_key: target.entry_key,
    };
    assert!(pollster::block_on(resolve_local_entry(reader, &wrong_source, generation)).is_err());
    assert_eq!(std::fs::read(content).unwrap(), *author.document.bytes);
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
