use super::*;
#[cfg(feature = "memory-authoring-test")]
#[test]
fn recent_project_open_preserves_unsaved_assets_head_session_and_history() {
    let (temp, mut controller) = session_controller_fixture("RecentGuard");
    let ui: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
        .parse()
        .unwrap();
    let other: AssetId =
        create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
            .parse()
            .unwrap();
    save_fixture_before_durable_operation(&mut controller);
    let root = temp.path().join("RecentGuard.cell");
    let before_head = std::fs::read(root.join(".cell/HEAD.json")).unwrap();
    let old = controller.session.clone().unwrap();
    let project = old.manifest().project_id;
    controller.enable_ui_session_edits_for_test();
    let opened = controller.open_document(project, ui);
    drain_scene_tasks(&mut controller, opened);
    let node = controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .root;
    let edited = controller.ui_create_widget("Button", Some(node));
    assert!(
        drain_scene_tasks(&mut controller, edited)
            .iter()
            .all(|o| o.error_code.is_none())
    );
    let opened = controller.open_document(project, other);
    drain_scene_tasks(&mut controller, opened);
    let history = old.history_state().unwrap();
    assert!(old.has_unsaved_author_changes().unwrap());
    let before = controller.application_session_generation();
    let result = controller.open_project(ProjectSelection::NativePath(
        temp.path()
            .join("Nonexistent.cell")
            .to_str()
            .unwrap()
            .into(),
    ));
    let outcomes = drain_scene_tasks(&mut controller, result);
    assert!(
        outcomes.iter().any(|o| matches!(
            o.project_open,
            Some(super::super::ProjectOpenFeedback::NeedsSave(_))
        )),
        "{outcomes:?}"
    );
    assert!(ProjectSessionHandle::ptr_eq(
        controller.session.as_ref().unwrap(),
        &old
    ));
    assert_eq!(before, controller.application_session_generation());
    assert_eq!(old.history_state().unwrap(), history);
    assert_eq!(
        std::fs::read(root.join(".cell/HEAD.json")).unwrap(),
        before_head
    );
}

#[cfg(feature = "memory-first-authoring")]
#[test]
fn recent_project_open_accepts_published_initial_document_but_rejects_unsaved_creation() {
    fn read_initial(
        session: &ProjectSessionHandle,
        asset: AssetId,
    ) -> cell_project::ProjectAuthorDocument {
        pollster::block_on(session.read_author_document(
            cell_project::ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                expected_project_revision: cell_project::ProjectRevision::new(
                    session.current_explorer_snapshot().unwrap().generation,
                ),
                max_bytes: 32 * 1024 * 1024,
            },
            cell_storage::OperationContext::default(),
        ))
        .unwrap()
    }

    let name = "PublishedInitialDocument";
    let (temporary, mut first) = session_controller_fixture(name);
    let root = temporary.path().join(format!("{name}.cell"));
    let asset: AssetId = create_asset_for_test(&mut first, None, ProjectAssetTemplate::Blueprint)
        .parse()
        .unwrap();
    let original = first.session.as_ref().unwrap().clone();
    let project = original.manifest().project_id;
    let initial = read_initial(&original, asset);
    assert_eq!(initial.saved_revision, None);
    assert_eq!(initial.document.revision, 0);
    assert!(initial.document.dirty);
    assert!(original.has_unsaved_author_changes().unwrap());
    assert!(
        !original
            .session_is_fully_published(project, original.edit_cursor().unwrap())
            .unwrap(),
        "the accepted initial document has not been published"
    );
    let history = original.history_state().unwrap();
    let cursor = original.edit_cursor().unwrap();
    assert!(
        pollster::block_on(super::super::lifecycle_guard::guard_author_state(Some(
            original.as_ref(),
        )))
        .is_err(),
        "an unsaved creation must prevent a project switch"
    );
    assert_eq!(original.edit_cursor().unwrap(), cursor);
    assert_eq!(original.history_state().unwrap(), history);

    // The Session publishes the initial body without creating an author edit.
    save_fixture_before_durable_operation(&mut first);
    let saved = read_initial(&original, asset);
    assert!(saved.saved_revision.is_some());
    let mut clean = initial.document.clone();
    clean.dirty = false;
    assert_eq!(saved.document, clean);
    let path = original.current_catalog().unwrap().assets[&asset]
        .path
        .as_str()
        .to_owned();
    assert!(!root.join("Content").join(&path).exists());
    let original_weak = Arc::downgrade(&original);
    drop(original);
    let closed = first.close_project();
    let outcomes = drain_scene_tasks(&mut first, closed);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "first close after published catalog creation: {outcomes:?}"
    );
    drop(first);
    assert_eq!(
        original_weak.strong_count(),
        0,
        "the following opener must acquire a cold session, not reuse the old writer"
    );

    let mut cold = ProjectController::new();
    cold.set_user_state_root_for_test(temporary.path().join("cold-user-state"));
    let generation = cold.application_session_generation();
    let opened = cold.open_session_project_for_test(&root, ProjectAccessMode::Writable);
    let outcomes = drain_scene_tasks(&mut cold, opened);
    // ProjectOpened may defer its read-only activation probe while an original
    // reader owns the session. Natural polling resumes that same open's tail;
    // do not resend Open or treat the intermediate Busy as terminal success.
    for outcome in &outcomes {
        if outcome.error_code.is_some() {
            assert_eq!(
                outcome.error_code,
                Some(ProjectControllerErrorCode::Session(
                    ProjectSessionErrorCode::Busy
                )),
                "cold open has a non-observer error: {outcomes:?}"
            );
            assert_eq!(
                outcome.status,
                "project session edit cursor failed (Busy): resource session is busy",
                "only the original read-only activation probe may defer: {outcomes:?}"
            );
            eprintln!("cold initial-document activation observer deferred: {outcome:?}");
        }
    }
    assert!(
        outcomes.iter().any(|outcome| {
            outcome.error_code.is_none()
                && outcome.model_changed
                && outcome.restore_browser_state
                && outcome.status == format!("打开项目 · {name}")
        }),
        "the original cold Open must complete its initialization: {outcomes:?}"
    );
    assert_eq!(cold.current_project_id(), Some(project));
    assert_eq!(cold.application_session_generation(), generation + 1);
    assert_eq!(
        cold.production_authoring_mode().unwrap(),
        ProjectAuthoringMode::Session
    );
    assert!(!cold.authoring_activation_retry_pending());
    let source = cold.session.as_ref().unwrap().clone();
    let before_document = read_initial(&source, asset);
    assert_eq!(before_document.saved_revision, saved.saved_revision);
    assert_eq!(before_document.document, clean);
    let cursor = source.edit_cursor().unwrap();
    assert!(source.session_is_fully_published(project, cursor).unwrap());
    let history = source.history_state().unwrap();
    let head = std::fs::read(root.join(".cell/HEAD.json")).unwrap();
    let catalog = serde_json::to_value(source.current_catalog().unwrap()).unwrap();

    let (other_temporary, mut other) = controller_fixture("PublishedInitialTarget");
    let target = other.current_project_id().unwrap();
    let target_root = other_temporary.path().join("PublishedInitialTarget.cell");
    let closed = other.close_project();
    let outcomes = drain_scene_tasks(&mut other, closed);
    assert!(outcomes.iter().all(|outcome| outcome.error_code.is_none()));
    drop(other);
    assert!(
        cold.browser_state_writer
            .flush_blocking(Duration::from_secs(2))
    );
    let target_generation = cold.application_session_generation();
    let opened = cold.begin_automation_lifecycle(
        8101,
        crate::automation::ProjectIntent::Open {
            locator: ProjectLocator::DesktopPath(target_root),
            access: ProjectAccessMode::Writable,
            expected_session_generation: cold.application_session_generation(),
        },
    );
    let outcomes = drain_scene_tasks(&mut cold, opened);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "published initial document must pass formal lifecycle: {outcomes:?}"
    );
    assert_eq!(cold.current_project_id(), Some(target));
    assert_eq!(cold.application_session_generation(), target_generation + 1);
    assert_eq!(
        cold.production_authoring_mode().unwrap(),
        ProjectAuthoringMode::Document
    );
    assert!(!cold.authoring_activation_retry_pending());
    let completion = cold
        .take_automation_lifecycle_completion(8101)
        .expect("the original Open B lifecycle must publish its own terminal receipt");
    assert_eq!(completion.sequence, 8101);
    assert_eq!(completion.project, Some(target));
    assert_eq!(completion.generation, target_generation + 1);
    assert_eq!(
        completion.error, None,
        "the original Open B receipt must be successful: {}",
        completion.status
    );
    assert_eq!(completion.status, "打开项目 · PublishedInitialTarget");
    assert_eq!(source.edit_cursor().unwrap(), cursor);
    assert_eq!(source.history_state().unwrap(), history);
    assert_eq!(std::fs::read(root.join(".cell/HEAD.json")).unwrap(), head);
    assert_eq!(
        serde_json::to_value(source.current_catalog().unwrap()).unwrap(),
        catalog
    );
    assert_eq!(read_initial(&source, asset), before_document);
    assert!(!root.join("Content").join(path).exists());
}
