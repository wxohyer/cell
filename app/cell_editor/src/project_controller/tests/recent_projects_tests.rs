use super::*;
#[cfg(feature = "memory-authoring-test")]
#[test]
fn recent_project_open_preserves_unsaved_assets_head_session_and_history() {
    let (temp, mut controller) = controller_fixture("RecentGuard");
    let ui: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
        .parse()
        .unwrap();
    let other: AssetId =
        create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
            .parse()
            .unwrap();
    save_fixture_before_durable_operation(&mut controller);
    let root = temp.path().join("RecentGuard.cell");
    // Recovery can advance the author checkpoint while a switch is blocked.
    // Verify the published state independently of that background progress.
    let saved_head = || {
        let bytes = std::fs::read(root.join(".cell/HEAD.json")).unwrap();
        let head: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        ["saved_through", "saved_directory", "saved_project_metadata"]
            .map(|field| head.get(field).unwrap().clone())
    };
    let before_head = saved_head();
    let old = controller.session.clone().unwrap();
    let project = old.manifest().project_id;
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
    let state = controller.document_state_for_test();
    let history = controller.document_history_for_test();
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
    assert_eq!(controller.document_state_for_test().author, state.author);
    assert_eq!(controller.document_history_for_test(), history);
    assert_eq!(saved_head(), before_head);
    assert!(controller.document_state_for_test().dirty);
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
    let (temporary, mut first) = controller_fixture(name);
    let root = temporary.path().join(format!("{name}.cell"));
    let asset: AssetId = create_asset_for_test(&mut first, None, ProjectAssetTemplate::Blueprint)
        .parse()
        .unwrap();
    let original = first.session.as_ref().unwrap().clone();
    let project = original.manifest().project_id;
    let initial = read_initial(&original, asset);
    let state = first.document_state_for_test();
    assert!(state.dirty);
    assert!(original.has_unsaved_author_changes().unwrap());
    assert!(
        pollster::block_on(super::super::lifecycle_guard::guard_author_state(Some(
            original.as_ref(),
        )))
        .is_err(),
        "an unsaved creation must prevent a project switch"
    );
    assert_eq!(first.document_state_for_test().author, state.author);
    assert_eq!(read_initial(&original, asset), initial);

    save_fixture_before_durable_operation(&mut first);
    let saved = read_initial(&original, asset);
    assert!(!first.document_state_for_test().dirty);
    assert!(!saved.document.dirty);
    assert_eq!(saved.document.bytes, initial.document.bytes);
    assert_eq!(saved.document.revision, initial.document.revision);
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
    let opened = cold.open_project(ProjectSelection::NativePath(
        root.to_string_lossy().into_owned(),
    ));
    let outcomes = drain_scene_tasks(&mut cold, opened);
    assert!(
        outcomes.iter().all(|o| o.error_code.is_none()),
        "{outcomes:?}"
    );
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
        ProjectAuthoringMode::Document
    );
    assert!(!cold.authoring_activation_retry_pending());
    let source = cold.session.as_ref().unwrap().clone();
    let before_document = read_initial(&source, asset);
    assert_eq!(before_document.saved_revision, saved.saved_revision);
    assert_eq!(before_document.document, saved.document);
    let docs = source.document_session().unwrap();
    let state = docs.state().unwrap();
    assert!(!state.dirty);
    let snapshot = pollster::block_on(docs.open_document(asset)).unwrap();
    let history = docs.document_history(snapshot.baseline).unwrap();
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
    assert_eq!(docs.state().unwrap().author, state.author);
    assert_eq!(docs.document_history(snapshot.baseline).unwrap(), history);
    assert_eq!(std::fs::read(root.join(".cell/HEAD.json")).unwrap(), head);
    assert_eq!(
        serde_json::to_value(source.current_catalog().unwrap()).unwrap(),
        catalog
    );
    assert_eq!(read_initial(&source, asset), before_document);
}
