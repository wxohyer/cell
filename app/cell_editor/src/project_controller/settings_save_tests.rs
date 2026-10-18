use super::*;
use cell_project::ProjectAccessMode;
use std::time::{Duration, Instant};

fn fixture(name: &str) -> (tempfile::TempDir, ProjectController) {
    let temp = tempfile::tempdir().unwrap();
    let mut controller = ProjectController::new();
    // Keep storage isolated without scheduling unrelated recent-project reads
    // across the Session activation and scoped-save receipts under test.
    controller.set_isolated_user_state_provider_for_test(temp.path().join("user-state"));
    let initial = controller.create_project(crate::command::ProjectSelection::NativePath(
        temp.path()
            .join(format!("{name}.cell"))
            .to_string_lossy()
            .into_owned(),
    ));
    assert!(initial.error_code.is_none(), "{initial:?}");
    let deadline = Instant::now() + Duration::from_secs(20);
    while controller.has_pending_operation() || controller.has_pending_publication() {
        if let Some(outcome) = controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
        }
        assert!(Instant::now() < deadline, "fixture did not finish");
        std::thread::sleep(Duration::from_millis(1));
    }
    (temp, controller)
}

fn operation(controller: &mut ProjectController, name: &str) -> Arc<SettingsSave> {
    let (source, generation) = controller.project_settings_source().unwrap();
    let revision =
        cell_project::ProjectRevision::new(source.current_explorer_snapshot().unwrap().generation);
    let view = pollster::block_on(source.query_project_settings(
        cell_project::ProjectSettingsQuery {
            project: source.manifest().project_id,
            expected_revision: revision,
        },
    ))
    .unwrap();
    let mut settings = view.settings;
    settings.name = name.into();
    let cursor = source.author_cursor().unwrap().unwrap();
    controller
        .start_settings_scope_save(
            source,
            generation,
            revision,
            cursor,
            ProjectCommand::UpdateProjectSettings {
                settings,
                expected_manifest: view.manifest_hash,
            },
        )
        .unwrap()
}

fn finish(controller: &mut ProjectController, op: &Arc<SettingsSave>) -> Progress {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let (_, progress) = controller.poll_settings_scope_save(op);
        if !matches!(progress, Progress::Pending) {
            return progress;
        }
        assert!(Instant::now() < deadline, "settings receipt did not finish");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn settings_scope_readonly_port_rejects_without_author_or_disk_mutation() {
    let (temp, mut controller) = fixture("ReadonlySettings");
    let root = temp.path().join("ReadonlySettings.cell");
    let bytes = std::fs::read(root.join("project.json")).unwrap();
    let readonly: ProjectSessionHandle = Arc::new(
        pollster::block_on(cell_project::DesktopProjectSession::open(
            &root,
            ProjectAccessMode::ReadOnly,
        ))
        .unwrap(),
    );
    let revision = cell_project::ProjectRevision::new(
        readonly.current_explorer_snapshot().unwrap().generation,
    );
    let view = pollster::block_on(readonly.query_project_settings(
        cell_project::ProjectSettingsQuery {
            project: readonly.manifest().project_id,
            expected_revision: revision,
        },
    ))
    .unwrap();
    assert!(view.read_only);
    let before = readonly.author_cursor().unwrap().unwrap();
    let mut settings = view.settings;
    settings.name = "Forbidden".into();
    let op = SettingsSave::new(
        readonly.clone(),
        0,
        revision,
        before,
        ProjectCommand::UpdateProjectSettings {
            settings,
            expected_manifest: view.manifest_hash,
        },
    );
    op.start_author().unwrap();
    assert!(matches!(
        finish(&mut controller, &op),
        Progress::Rejected(_)
    ));
    assert_eq!(readonly.author_cursor().unwrap(), Some(before));
    assert_eq!(std::fs::read(root.join("project.json")).unwrap(), bytes);
}

#[test]
fn settings_scope_late_applied_consumes_original_source_not_new_project() {
    let (temp, mut controller) = fixture("OriginalSettings");
    let (_other_temp, other) = fixture("CurrentSettings");
    let op = operation(&mut controller, "Published to original only");
    controller.session = other.session.clone();
    controller.session_binding_generation += 1;
    let current = controller.current_project_id().unwrap();
    let before = controller
        .session
        .as_ref()
        .unwrap()
        .current_explorer_snapshot()
        .unwrap();
    assert!(matches!(finish(&mut controller, &op), Progress::Saved(_)));
    assert_eq!(controller.current_project_id(), Some(current));
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .current_explorer_snapshot()
            .unwrap(),
        before
    );
    let manifest: db::ProjectManifest = serde_json::from_slice(
        &std::fs::read(temp.path().join("OriginalSettings.cell/project.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(manifest.name, "Published to original only");
}

#[test]
fn settings_scope_unknown_publication_retains_original_nonces_without_republishing() {
    let (temp, mut controller) = fixture("UnknownSettings");
    let op = operation(&mut controller, "Original unknown request");
    let deadline = Instant::now() + Duration::from_secs(20);
    // Deliver author acceptance normally; then lose the actual publication reply at
    // the transport boundary. Core's real publication has already completed.
    loop {
        controller.poll_settings_scope_save(&op);
        if matches!(*op.phase.lock().unwrap(), Phase::Publishing(_)) {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    let cursor = match *op.phase.lock().unwrap() {
        Phase::Publishing(c) => c,
        _ => unreachable!(),
    };
    let completed = loop {
        if let Some(completed) = op.tasks.poll() {
            break completed.unwrap();
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    };
    let Completion::Publish(Ok(saved)) = completed else {
        panic!("expected actual publication");
    };
    assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
    let revision = saved.command.revision;
    let nonces = (op.author_nonce, op.save_nonce);
    let bytes = std::fs::read(temp.path().join("UnknownSettings.cell/project.json")).unwrap();
    *op.phase.lock().unwrap() =
        Phase::UnknownPublication(cursor, "reply lost after actual publish".into());
    controller.reconcile_settings_scope_save(&op).unwrap();
    let progress = finish(&mut controller, &op);
    assert!(matches!(
        progress,
        Progress::Unknown(_) | Progress::Saved(_)
    ));
    assert_eq!((op.author_nonce, op.save_nonce), nonces);
    assert_eq!(op.source.author_cursor().unwrap(), Some(cursor));
    assert_eq!(
        op.source.current_explorer_snapshot().unwrap().generation,
        revision.value()
    );
    assert_eq!(
        std::fs::read(temp.path().join("UnknownSettings.cell/project.json")).unwrap(),
        bytes
    );
}

#[test]
fn settings_scope_saved_settings_undo_is_author_only_until_explicit_scope_save() {
    let (temp, mut controller) = fixture("UndoSettings");
    let op = operation(&mut controller, "Saved settings");
    assert!(matches!(finish(&mut controller, &op), Progress::Saved(_)));
    let source = op.source.clone();
    let revision =
        cell_project::ProjectRevision::new(source.current_explorer_snapshot().unwrap().generation);
    let bytes = std::fs::read(temp.path().join("UndoSettings.cell/project.json")).unwrap();
    let cursor = source.author_cursor().unwrap().unwrap();
    let plan = pollster::block_on(source.prepare_session_edit(
        cell_id::SystemIdGenerator.generate(),
        ProjectCommand::Undo,
        "Undo settings".into(),
        revision,
        cursor,
    ))
    .unwrap();
    let undone = pollster::block_on(source.apply_prepared_session_edit(plan)).unwrap();
    assert_eq!(undone.status, ProjectSessionEditStatus::AcceptedInSession);
    assert_eq!(
        std::fs::read(temp.path().join("UndoSettings.cell/project.json")).unwrap(),
        bytes
    );
    let view = pollster::block_on(source.query_project_settings(
        cell_project::ProjectSettingsQuery {
            project: source.manifest().project_id,
            expected_revision: revision,
        },
    ))
    .unwrap();
    assert_eq!(view.settings.name, "UndoSettings");
    let plan = pollster::block_on(source.prepare_session_save_scoped(
        cell_id::SystemIdGenerator.generate(),
        ProjectSessionSaveScope::Settings,
        "Save undone settings only".into(),
        revision,
        undone.to,
    ))
    .unwrap();
    let saved = pollster::block_on(source.apply_prepared_session_save(plan)).unwrap();
    assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
    let manifest: db::ProjectManifest = serde_json::from_slice(
        &std::fs::read(temp.path().join("UndoSettings.cell/project.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(manifest.name, "UndoSettings");
}
