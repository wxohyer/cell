//! Production activation tests deliberately never call the legacy test setters.
use super::*;

#[path = "production_authoring_lease_tests.rs"]
mod lease_tests;
use cell_project::{
    ProjectSessionAdapterPort, ProjectSessionCommandPort, ProjectSessionExternalPort,
    ProjectSessionQueryPort,
};

struct PublishedOnlyPort {
    inner: ProjectSessionHandle,
    advertised_author: bool,
    access_error: Option<ProjectSessionErrorCode>,
    transient_busy: Option<Arc<std::sync::atomic::AtomicBool>>,
}
impl ProjectSessionQueryPort for PublishedOnlyPort {
    fn history_state(&self) -> Result<cell_project::ProjectHistoryState, ProjectSessionPortError> {
        self.inner.history_state()
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        self.inner.current_catalog()
    }
    fn manifest(&self) -> &db::ProjectManifest {
        self.inner.manifest()
    }
    fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError> {
        if self
            .transient_busy
            .as_ref()
            .is_some_and(|busy| busy.load(Ordering::SeqCst))
        {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "test provider capability",
                "transient busy",
            ));
        }
        if let Some(code) = self.access_error {
            return Err(ProjectSessionPortError::new(
                code,
                "test provider capability",
                "injected capability failure",
            ));
        }
        self.inner.access_mode()
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        self.inner.current_explorer_snapshot()
    }
    fn author_cursor(
        &self,
    ) -> Result<Option<cell_project::ProjectEditCursor>, ProjectSessionPortError> {
        if self.advertised_author {
            self.inner.author_cursor()
        } else {
            Ok(None)
        }
    }
}
impl ProjectSessionCommandPort for PublishedOnlyPort {
    fn execute_command<'a>(
        &'a self,
        command: ProjectCommand,
        label: String,
    ) -> cell_project::ProjectSessionFuture<'a, cell_project::ProjectCommandResult> {
        self.inner.execute_command(command, label)
    }
}
impl ProjectSessionAdapterPort for PublishedOnlyPort {
    fn register_domain_adapter(
        &self,
        adapter: Arc<dyn cell_project::ProjectDomainAdapter>,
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
impl ProjectSessionExternalPort for PublishedOnlyPort {
    fn reload_external_changes(&self) -> cell_project::ProjectSessionFuture<'_, ()> {
        self.inner.reload_external_changes()
    }
}

#[test]
fn direct_bound_local_port_activates_on_formal_document_entry() {
    let (_temporary, mut controller) = session_controller_fixture("DirectBoundProduction");
    let asset: AssetId =
        create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
            .parse()
            .unwrap();
    let project = controller.current_project_id().unwrap();
    // Direct non-GUI clients can install an existing Session into fresh view state.
    // No test-only activation setter is used, and the authority is not changed.
    controller.reset_scene_state();
    assert!(!controller.blueprint_author.session_edits);
    let opened = controller.open_document(project, asset);
    assert!(controller.blueprint_author.session_edits);
    assert!(
        drain_scene_tasks(&mut controller, opened)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    assert!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .edit_cursor
            .is_some()
    );
}

#[test]
fn rebinding_explicit_published_only_port_replaces_all_stale_mode_flags() {
    let (_temporary, mut controller) = session_controller_fixture("PublishedCapabilityRebind");
    let inner = controller.session.take().unwrap();
    controller.session = Some(Arc::new(PublishedOnlyPort {
        inner,
        advertised_author: false,
        access_error: None,
        transient_busy: None,
    }));
    controller.ensure_bound_authoring().unwrap();
    assert_eq!(
        controller.production_authoring_mode().unwrap(),
        ProjectAuthoringMode::PublishedOnly
    );
    assert!(!controller.blueprint_author.session_edits);
    assert!(!controller.ui_author.session_edits);
    assert!(!controller.scene.session_edits);
}

#[test]
fn partial_or_busy_capability_never_silently_downgrades_to_published() {
    for (author, access_error, expected) in [
        (true, None, ProjectSessionErrorCode::Unsupported),
        (
            false,
            Some(ProjectSessionErrorCode::Busy),
            ProjectSessionErrorCode::Busy,
        ),
    ] {
        let (_temporary, mut controller) = session_controller_fixture("FailClosedCapabilityRebind");
        let inner = controller.session.take().unwrap();
        controller.session = Some(Arc::new(PublishedOnlyPort {
            inner,
            advertised_author: author,
            access_error,
            transient_busy: None,
        }));
        assert_eq!(
            controller.ensure_bound_authoring().unwrap_err().code(),
            expected
        );
        assert_eq!(
            controller.production_authoring_mode().unwrap_err().code(),
            expected
        );
        assert!(controller.has_pending_author_operation());
    }
}

#[test]
fn project_open_activates_local_session_authoring_without_test_switches() {
    let (_temporary, controller) = session_controller_fixture("ProductionAuthoringActivation");
    assert_eq!(
        controller.production_authoring_mode().unwrap(),
        ProjectAuthoringMode::Session
    );
    assert!(controller.blueprint_author.session_edits);
    assert!(controller.ui_author.session_edits);
    assert!(controller.scene.session_edits);
    assert_eq!(
        controller.scene.session_cursor,
        Some(controller.session.as_ref().unwrap().edit_cursor().unwrap())
    );
}

#[test]
fn blueprint_undo_is_global_even_without_an_active_author_tab() {
    use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
    let (_temporary, mut controller) = session_controller_fixture("ProductionGlobalUndo");
    let asset: AssetId =
        create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
            .parse()
            .unwrap();
    let project = controller.current_project_id().unwrap();
    let opened = controller.open_document(project, asset);
    drain_scene_tasks(&mut controller, opened);
    let created = controller.apply_blueprint_edit(BlueprintEditAction {
        context: controller.blueprint_edit_context().unwrap(),
        kind: BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Text,
            position: math::Vec2::ZERO,
        },
    });
    assert!(
        drain_scene_tasks(&mut controller, created)
            .iter()
            .all(|result| result.error_code.is_none())
    );
    let session = controller.session.as_ref().unwrap().clone();
    let revision = session.current_explorer_snapshot().unwrap().generation;
    let cursor = session.edit_cursor().unwrap();
    controller.active_document = None;
    let undo = controller.execute(ProjectCommand::Undo, "撤销", Default::default());
    assert!(
        drain_scene_tasks(&mut controller, undo)
            .iter()
            .all(|result| result.error_code.is_none())
    );
    assert_eq!(
        session.current_explorer_snapshot().unwrap().generation,
        revision,
        "global author Undo must not publish an unrelated durable command"
    );
    assert_eq!(session.edit_cursor().unwrap().seq, cursor.seq + 1);
    assert!(controller.model.can_redo);
}

#[test]
fn explicit_save_rebases_blueprint_lease_without_replacing_its_graph() {
    use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
    let (_temporary, mut controller) = controller_fixture("ProductionSaveLease");
    let asset: AssetId =
        create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
            .parse()
            .unwrap();
    let project = controller.current_project_id().unwrap();
    let opened = controller.open_document(project, asset);
    drain_scene_tasks(&mut controller, opened);
    let created = controller.apply_blueprint_edit(BlueprintEditAction {
        context: controller.blueprint_edit_context().unwrap(),
        kind: BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Text,
            position: math::Vec2::ZERO,
        },
    });
    let outcomes = drain_scene_tasks(&mut controller, created);
    assert!(
        outcomes.iter().all(|o| o.error_code.is_none()),
        "{outcomes:?}"
    );
    let history = controller.document_history_for_test();
    let before = controller.blueprint_snapshot().unwrap().clone();
    assert!(before.dirty);
    let saved = controller.save_project();
    assert!(
        drain_scene_tasks(&mut controller, saved)
            .iter()
            .all(|result| result.error_code.is_none())
    );
    let after = controller.blueprint_snapshot().unwrap();
    assert!(Arc::ptr_eq(&before.document, &after.document));
    assert_eq!(before.document_revision, after.document_revision);
    // Publishing advances the document project's sequence, not the graph revision.
    let previous = before.edit_cursor.unwrap();
    let current = after.edit_cursor.unwrap();
    assert_eq!(current.session, previous.session);
    assert_eq!(previous.seq, before.project_revision.value());
    assert_eq!(current.seq, after.project_revision.value());
    assert_eq!(controller.document_history_for_test(), history);
    assert!(!after.dirty);
    assert!(after.project_revision.value() > before.project_revision.value());
}
