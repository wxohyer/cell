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

mod menu_projection_tests {
    use super::*;
    use crate::project_controller::entrypoints::main_entrypoint_policy;
    use cell_project::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    /// Presentation reads are observed separately from the original Session authority.
    struct MenuReadProbe {
        inner: ProjectSessionHandle,
        deny_source_reads: bool,
        read_only: AtomicBool,
        explorer_reads: AtomicUsize,
        metadata_reads: AtomicUsize,
        catalog_reads: AtomicUsize,
    }
    fn forbidden_read() -> ProjectSessionPortError {
        ProjectSessionPortError::new(
            ProjectSessionErrorCode::Busy,
            "menu source read probe",
            "menu presentation must use the retained projection",
        )
    }
    impl ProjectSessionQueryPort for MenuReadProbe {
        fn manifest(&self) -> &db::ProjectManifest {
            self.inner.manifest()
        }
        fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError> {
            if self.read_only.load(Ordering::SeqCst) {
                Ok(ProjectAccessMode::ReadOnly)
            } else {
                self.inner.access_mode()
            }
        }
        fn current_explorer_snapshot(
            &self,
        ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
            self.explorer_reads.fetch_add(1, Ordering::SeqCst);
            if self.deny_source_reads {
                Err(forbidden_read())
            } else {
                self.inner.current_explorer_snapshot()
            }
        }
        fn read_asset_metadata(
            &self,
            project: db::ProjectId,
            asset: db::AssetId,
            revision: ProjectRevision,
        ) -> ProjectSessionFuture<'_, AuthorizedAssetEntry> {
            self.metadata_reads.fetch_add(1, Ordering::SeqCst);
            if self.deny_source_reads {
                Box::pin(async { Err(forbidden_read()) })
            } else {
                self.inner.read_asset_metadata(project, asset, revision)
            }
        }
        fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
            self.catalog_reads.fetch_add(1, Ordering::SeqCst);
            if self.deny_source_reads {
                Err(forbidden_read())
            } else {
                self.inner.current_catalog()
            }
        }
        fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
            self.inner.history_state()
        }
    }
    impl ProjectSessionAdapterPort for MenuReadProbe {
        fn register_domain_adapter(
            &self,
            adapter: Arc<dyn ProjectDomainAdapter>,
        ) -> Result<(), ProjectSessionPortError> {
            self.inner.register_domain_adapter(adapter)
        }
        fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
            self.inner.registered_domain_adapter_count()
        }
        fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
            self.inner.registered_domain_names()
        }
    }
    impl ProjectSessionCommandPort for MenuReadProbe {
        fn execute_command<'a>(
            &'a self,
            command: ProjectCommand,
            label: String,
        ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
            self.inner.execute_command(command, label)
        }
    }
    impl ProjectSessionExternalPort for MenuReadProbe {
        fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
            self.inner.reload_external_changes()
        }
    }
    impl MenuReadProbe {
        fn assert_no_source_reads(&self) {
            assert_eq!(self.explorer_reads.load(Ordering::SeqCst), 0);
            assert_eq!(self.metadata_reads.load(Ordering::SeqCst), 0);
            assert_eq!(self.catalog_reads.load(Ordering::SeqCst), 0);
        }
    }
    fn install_probe(
        controller: &mut ProjectController,
        deny_source_reads: bool,
    ) -> Arc<MenuReadProbe> {
        let probe = Arc::new(MenuReadProbe {
            inner: controller.session.as_ref().unwrap().clone(),
            deny_source_reads,
            read_only: AtomicBool::new(false),
            explorer_reads: AtomicUsize::new(0),
            metadata_reads: AtomicUsize::new(0),
            catalog_reads: AtomicUsize::new(0),
        });
        controller.session = Some(probe.clone());
        // Refresh only the existing access-mode presentation binding. No resource query.
        assert!(controller.has_project_write_access());
        probe
    }

    #[test]
    fn main_entrypoint_menu_reuses_projection_without_session_explorer_or_metadata_reads() {
        let (_dir, mut controller) = controller_fixture("EntrypointMenuProjection");
        let asset = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui);
        let probe = install_probe(&mut controller, true);
        let context = CellEditorCommandContext {
            selected_entries: vec![browser_entry(PROJECT_BROWSER_SOURCE_ID, &asset)],
            ..Default::default()
        };
        let registry = CellEditorCommandRegistry::new();
        for _ in 0..100 {
            assert!(registry.is_enabled(
                CellEditorCommand::SetMainEntrypoint,
                &context,
                &controller
            ));
        }
        probe.assert_no_source_reads();
    }

    #[test]
    fn main_entrypoint_menu_projection_fails_closed_for_unavailable_or_foreign_selection() {
        let (_dir, mut controller) = controller_fixture("EntrypointMenuProjectionGates");
        let asset = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui);
        let original_model = controller.model.clone();
        let probe = install_probe(&mut controller, true);
        let entry = browser_entry(PROJECT_BROWSER_SOURCE_ID, &asset);
        let selected = [entry.clone()];
        for kind in main_entrypoint_policy().allowed_kinds {
            controller
                .model
                .items
                .iter_mut()
                .find(|item| item.key == asset)
                .unwrap()
                .kind = eui_project::item_kind(&ProjectEntryKind::Asset { asset_kind: kind });
            assert!(controller.can_set_main_entrypoint(&selected));
        }
        for kind in [
            eui_components::ProjectExplorerItemKind::Folder,
            eui_components::ProjectExplorerItemKind::ProjectRoot,
            eui_components::ProjectExplorerItemKind::Material,
            eui_components::ProjectExplorerItemKind::Model,
            eui_components::ProjectExplorerItemKind::Document,
        ] {
            controller
                .model
                .items
                .iter_mut()
                .find(|item| item.key == asset)
                .unwrap()
                .kind = kind;
            assert!(!controller.can_set_main_entrypoint(&selected));
        }
        controller.model = original_model.clone();
        assert!(!controller.can_set_main_entrypoint(&[]));
        assert!(!controller.can_set_main_entrypoint(&[entry.clone(), entry.clone()]));
        assert!(!controller.can_set_main_entrypoint(&[browser_entry("library", &asset)]));
        assert!(!controller.can_set_main_entrypoint(&[browser_entry("project", "folder:Assets")]));
        assert!(!controller.can_set_main_entrypoint(&[browser_entry(
            "project",
            cell_id::SystemIdGenerator.generate::<AssetId>().to_string()
        )]));
        // Directory projections may omit an earlier selection; never query a full-tree fallback.
        controller.model.items.retain(|item| item.key != asset);
        assert!(!controller.can_set_main_entrypoint(&selected));
        controller.model = original_model.clone();
        assert!(controller.can_set_main_entrypoint(&selected));
        for state in [
            ProjectExplorerState::NoProject,
            ProjectExplorerState::Loading,
            ProjectExplorerState::ReadOnly,
            ProjectExplorerState::Error,
            ProjectExplorerState::Conflict,
        ] {
            controller.model.state = state;
            assert!(!controller.can_set_main_entrypoint(&selected));
        }
        controller.model = original_model;
        controller.external_command_pending = true;
        assert!(!controller.can_set_main_entrypoint(&selected));
        controller.external_command_pending = false;
        probe.read_only.store(true, Ordering::SeqCst);
        assert!(!controller.has_project_write_access());
        assert!(!controller.can_set_main_entrypoint(&selected));
        probe.assert_no_source_reads();
    }

    #[test]
    fn main_entrypoint_execution_rejects_deleted_identity_despite_stale_enabled_projection() {
        let (_dir, mut controller) = controller_fixture("EntrypointMenuStaleExecution");
        let asset = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui);
        let stale_model = controller.model.clone();
        let deletion = controller.handle(
            PROJECT_BROWSER_SOURCE_ID,
            ProjectExplorerAction::DeleteConfirmed { key: asset.clone() },
        );
        let deleted = complete_task(&mut controller, deletion);
        assert!(deleted.error_code.is_none(), "{deleted:?}");
        let source = controller.session.as_ref().unwrap().clone();
        let history = source.history_state().unwrap();
        #[cfg(feature = "memory-first-authoring")]
        let cursor = source.edit_cursor().unwrap();
        controller.model = stale_model;
        let probe = install_probe(&mut controller, false);
        let selected = [browser_entry(PROJECT_BROWSER_SOURCE_ID, &asset)];
        assert!(controller.can_set_main_entrypoint(&selected));
        probe.assert_no_source_reads();
        let rejected = controller.set_selected_main_entrypoint(&selected);
        assert_eq!(
            rejected.error_code,
            // The existing command maps a failed selection resolution to its
            // public InvalidTarget outcome; keep that execution contract.
            Some(ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::InvalidTarget
            ))
        );
        assert!(probe.explorer_reads.load(Ordering::SeqCst) > 0);
        assert_eq!(source.history_state().unwrap(), history);
        #[cfg(feature = "memory-first-authoring")]
        assert_eq!(source.edit_cursor().unwrap(), cursor);
    }
}
