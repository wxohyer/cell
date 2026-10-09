use super::*;
use crate::command::{
    CellEditorCommand, CellEditorCommandContext, CellEditorCommandExecution,
    CellEditorCommandRegistry,
};

#[test]
fn gui_main_entrypoint_uses_current_project_state_and_shared_history() {
    let (temporary, mut controller) = controller_fixture("MainEntrypointGui");
    let registry = CellEditorCommandRegistry::new();
    let session = controller.session.as_ref().unwrap().clone();
    let project = session.manifest().project_id;
    #[cfg(feature = "memory-authoring-test")]
    let published = session.current_explorer_snapshot().unwrap().generation;
    #[cfg(feature = "memory-authoring-test")]
    let assert_accepted = |before: cell_project::ProjectEditCursor| {
        assert_eq!(
            session.edit_cursor().unwrap(),
            cell_project::ProjectEditCursor {
                session: before.session,
                seq: before.seq + 1,
            }
        );
        assert_eq!(
            session.current_explorer_snapshot().unwrap().generation,
            published,
            "Accepted commands must not publish Head"
        );
    };
    let assert_history = |undo_len: usize, redo_len: usize| {
        assert_eq!(
            session.history_state().unwrap(),
            cell_project::ProjectHistoryState {
                can_undo: undo_len != 0,
                can_redo: redo_len != 0,
                undo_len,
                redo_len,
            }
        );
    };
    let mut last_entrypoint = None;
    assert_eq!(
        registry.resolve("file.set-main-entrypoint"),
        Some(CellEditorCommand::SetMainEntrypoint)
    );
    for kind in [
        ProjectAssetTemplate::Blueprint,
        ProjectAssetTemplate::Ui,
        ProjectAssetTemplate::Scene,
    ] {
        let before_create_history = session.history_state().unwrap();
        #[cfg(feature = "memory-authoring-test")]
        let before_create_cursor = session.edit_cursor().unwrap();
        let asset: AssetId = create_asset_for_test(&mut controller, None, kind)
            .parse()
            .unwrap();
        assert_history(before_create_history.undo_len + 1, 0);
        #[cfg(feature = "memory-authoring-test")]
        assert_accepted(before_create_cursor);
        let context = CellEditorCommandContext {
            selected_entries: vec![browser_entry(PROJECT_BROWSER_SOURCE_ID, asset.to_string())],
            ..Default::default()
        };
        assert!(registry.is_enabled(CellEditorCommand::SetMainEntrypoint, &context, &controller));
        let before_history = session.history_state().unwrap();
        #[cfg(feature = "memory-authoring-test")]
        let before_cursor = session.edit_cursor().unwrap();
        #[cfg(not(feature = "memory-authoring-test"))]
        let before = session.current_explorer_snapshot().unwrap().generation;
        let CellEditorCommandExecution::Completed(started) = registry.execute(
            CellEditorCommand::SetMainEntrypoint,
            context,
            &mut controller,
        ) else {
            panic!("entrypoint must use a Project command")
        };
        let completed = complete_task(&mut controller, started);
        assert!(completed.error_code.is_none(), "{completed:?}");
        let current = session.current_explorer_snapshot().unwrap().generation;
        #[cfg(not(feature = "memory-authoring-test"))]
        assert_eq!(current, before + 1);
        #[cfg(feature = "memory-authoring-test")]
        assert_accepted(before_cursor);
        assert_history(before_history.undo_len + 1, 0);
        let view = pollster::block_on(session.query_entrypoint(
            cell_project::ProjectEntrypointQuery {
                project,
                role: "main".into(),
                expected_revision: cell_project::ProjectRevision::new(current),
            },
        ))
        .unwrap();
        assert_eq!(view.entry.unwrap().asset, asset);
        // The original open-time manifest is deliberately not the query authority.
        assert_ne!(session.manifest().entrypoints.get("main"), Some(&asset));
        last_entrypoint = Some(asset);
    }
    let before_clear_history = session.history_state().unwrap();
    #[cfg(feature = "memory-authoring-test")]
    let before_clear_cursor = session.edit_cursor().unwrap();
    let initial = controller.clear_main_entrypoint();
    let completed = complete_task(&mut controller, initial);
    assert!(completed.error_code.is_none(), "{completed:?}");
    assert_history(before_clear_history.undo_len + 1, 0);
    #[cfg(feature = "memory-authoring-test")]
    assert_accepted(before_clear_cursor);
    let query = || cell_project::ProjectEntrypointQuery {
        project: session.manifest().project_id,
        role: "main".into(),
        expected_revision: cell_project::ProjectRevision::new(
            session.current_explorer_snapshot().unwrap().generation,
        ),
    };
    assert!(
        pollster::block_on(session.query_entrypoint(query()))
            .unwrap()
            .entry
            .is_none()
    );
    let before_undo_history = session.history_state().unwrap();
    #[cfg(feature = "memory-authoring-test")]
    let before_undo_cursor = session.edit_cursor().unwrap();
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    let completed = complete_task(&mut controller, initial);
    assert!(completed.error_code.is_none());
    assert_history(
        before_undo_history.undo_len - 1,
        before_undo_history.redo_len + 1,
    );
    #[cfg(feature = "memory-authoring-test")]
    assert_accepted(before_undo_cursor);
    assert!(
        pollster::block_on(session.query_entrypoint(query()))
            .unwrap()
            .entry
            .is_some()
    );
    assert_eq!(
        pollster::block_on(session.query_entrypoint(query()))
            .unwrap()
            .entry
            .map(|entry| entry.asset),
        last_entrypoint
    );

    let before_redo_history = session.history_state().unwrap();
    #[cfg(feature = "memory-authoring-test")]
    let before_redo_cursor = session.edit_cursor().unwrap();
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Redo);
    let completed = complete_task(&mut controller, initial);
    assert!(completed.error_code.is_none(), "{completed:?}");
    assert_history(
        before_redo_history.undo_len + 1,
        before_redo_history.redo_len - 1,
    );
    #[cfg(feature = "memory-authoring-test")]
    assert_accepted(before_redo_cursor);
    assert!(
        pollster::block_on(session.query_entrypoint(query()))
            .unwrap()
            .entry
            .is_none()
    );

    let before_final_undo_history = session.history_state().unwrap();
    #[cfg(feature = "memory-authoring-test")]
    let before_final_undo_cursor = session.edit_cursor().unwrap();
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    let completed = complete_task(&mut controller, initial);
    assert!(completed.error_code.is_none(), "{completed:?}");
    assert_history(
        before_final_undo_history.undo_len - 1,
        before_final_undo_history.redo_len + 1,
    );
    #[cfg(feature = "memory-authoring-test")]
    assert_accepted(before_final_undo_cursor);
    assert_eq!(
        pollster::block_on(session.query_entrypoint(query()))
            .unwrap()
            .entry
            .map(|entry| entry.asset),
        last_entrypoint
    );

    let started = controller.save_project();
    let saved = complete_task(&mut controller, started);
    assert!(saved.error_code.is_none(), "{saved:?}");
    let saved_revision = session.current_explorer_snapshot().unwrap().generation;
    #[cfg(feature = "memory-authoring-test")]
    assert_eq!(saved_revision, published + 1);
    assert_eq!(
        pollster::block_on(session.query_entrypoint(query()))
            .unwrap()
            .entry
            .map(|entry| entry.asset),
        last_entrypoint
    );
    drop(controller);
    drop(session);

    let mut reopened = ProjectController::new();
    let opened = reopened.open_project(ProjectSelection::NativePath(
        temporary
            .path()
            .join("MainEntrypointGui.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    let completed = complete_task(&mut reopened, opened);
    assert!(completed.error_code.is_none(), "{completed:?}");
    let reopened_session = reopened.session.as_ref().unwrap();
    assert_eq!(reopened.current_project_id(), Some(project));
    assert_eq!(
        reopened_session
            .current_explorer_snapshot()
            .unwrap()
            .generation,
        saved_revision
    );
    assert_eq!(
        pollster::block_on(reopened_session.query_entrypoint(
            cell_project::ProjectEntrypointQuery {
                project,
                role: "main".into(),
                expected_revision: cell_project::ProjectRevision::new(saved_revision),
            },
        ))
        .unwrap()
        .entry
        .map(|entry| entry.asset),
        last_entrypoint
    );
}

#[test]
fn main_entrypoint_menu_requires_one_current_project_resource() {
    let (_temp, mut controller) = controller_fixture("MainEntrypointSelection");
    let asset = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui);
    assert!(!controller.can_set_main_entrypoint(&[]));
    assert!(!controller.can_set_main_entrypoint(&[browser_entry("library", &asset)]));
    assert!(!controller.can_set_main_entrypoint(&[
        browser_entry("project", &asset),
        browser_entry("project", &asset)
    ]));
    assert!(!controller.can_set_main_entrypoint(&[browser_entry(
        "project",
        controller.current_project_id().unwrap().to_string()
    )]));
    assert!(controller.can_set_main_entrypoint(&[browser_entry("project", &asset)]));
}

/// Explicit native acceptance fixture; every write uses the production lifecycle/commands.
#[test]
#[ignore = "set CELL_EMBEDDED_M0_FIXTURE to a fresh .cell path for native acceptance"]
fn native_entrypoint_acceptance_fixture() {
    let root = std::env::var("CELL_EMBEDDED_M0_FIXTURE").expect("explicit fixture destination");
    assert!(
        !std::path::Path::new(&root).exists(),
        "fixture must be fresh"
    );
    let mut controller = ProjectController::new();
    let initial = controller.create_project(ProjectSelection::NativePath(root));
    let opened = complete_task(&mut controller, initial);
    assert!(opened.error_code.is_none(), "{opened:?}");
    for kind in [
        ProjectAssetTemplate::Blueprint,
        ProjectAssetTemplate::Ui,
        ProjectAssetTemplate::Scene,
    ] {
        create_asset_for_test(&mut controller, None, kind);
    }
    let started = controller.save_project();
    let saved = complete_task(&mut controller, started);
    assert!(saved.error_code.is_none(), "{saved:?}");
}
