use super::*;
use crate::command::{
    CellEditorCommand, CellEditorCommandContext, CellEditorCommandExecution,
    CellEditorCommandRegistry,
};

#[test]
fn gui_main_entrypoint_uses_current_project_state_and_shared_history() {
    let (_temp, mut controller) = controller_fixture("MainEntrypointGui");
    let registry = CellEditorCommandRegistry::new();
    assert_eq!(
        registry.resolve("file.set-main-entrypoint"),
        Some(CellEditorCommand::SetMainEntrypoint)
    );
    for kind in [
        ProjectAssetTemplate::Blueprint,
        ProjectAssetTemplate::Ui,
        ProjectAssetTemplate::Scene,
    ] {
        let asset: AssetId = create_asset_for_test(&mut controller, None, kind)
            .parse()
            .unwrap();
        let context = CellEditorCommandContext {
            selected_entries: vec![browser_entry(PROJECT_BROWSER_SOURCE_ID, asset.to_string())],
            ..Default::default()
        };
        assert!(registry.is_enabled(CellEditorCommand::SetMainEntrypoint, &context, &controller));
        let session = controller.session.as_ref().unwrap().clone();
        let project = session.manifest().project_id;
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
        assert_eq!(current, before + 1);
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
    }
    let initial = controller.clear_main_entrypoint();
    let completed = complete_task(&mut controller, initial);
    assert!(completed.error_code.is_none(), "{completed:?}");
    let session = controller.session.as_ref().unwrap().clone();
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
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    let completed = complete_task(&mut controller, initial);
    assert!(completed.error_code.is_none());
    assert!(
        pollster::block_on(session.query_entrypoint(query()))
            .unwrap()
            .entry
            .is_some()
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
