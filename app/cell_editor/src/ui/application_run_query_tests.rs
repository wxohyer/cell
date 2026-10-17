//! Actual UI frame query admission, temporary Busy suspension, and frozen-source identity.
use super::*;
use cell_project::*;
use cell_storage::OperationContext;
use db::{AssetId, ProjectId};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};
struct FrameGate {
    inner: ProjectSessionHandle,
    hold: AtomicBool,
    entered: AtomicBool,
    foreground: std::thread::ThreadId,
    foreground_queries: AtomicUsize,
    source_failure: AtomicUsize,
    cursor_failure: AtomicUsize,
    asset_failure: AtomicUsize,
    foreground_asset_checks: AtomicUsize,
}
impl FrameGate {
    fn new(inner: ProjectSessionHandle) -> Self {
        Self {
            inner,
            hold: AtomicBool::new(false),
            entered: AtomicBool::new(false),
            foreground: std::thread::current().id(),
            foreground_queries: AtomicUsize::new(0),
            source_failure: AtomicUsize::new(0),
            cursor_failure: AtomicUsize::new(0),
            asset_failure: AtomicUsize::new(0),
            foreground_asset_checks: AtomicUsize::new(0),
        }
    }
    fn probe(&self, failure: &AtomicUsize) -> Result<(), ProjectSessionPortError> {
        match failure.load(Ordering::Acquire) {
            0 => Ok(()),
            1 => Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "controlled runtime probe",
                "another operation owns session",
            )),
            _ => Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::PermissionDenied,
                "controlled runtime probe",
                "source permission revoked",
            )),
        }
    }
    fn count(&self) {
        if std::thread::current().id() == self.foreground {
            self.foreground_queries.fetch_add(1, Ordering::SeqCst);
        }
    }
}
impl ProjectSessionQueryPort for FrameGate {
    fn query_entrypoint(
        &self,
        query: ProjectEntrypointQuery,
    ) -> ProjectSessionFuture<'_, ProjectEntrypointView> {
        self.inner.query_entrypoint(query)
    }
    fn manifest(&self) -> &db::ProjectManifest {
        self.inner.manifest()
    }
    fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError> {
        self.count();
        self.inner.access_mode()
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        self.count();
        self.probe(&self.source_failure)?;
        self.inner.current_explorer_snapshot()
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        self.count();
        self.inner.current_catalog()
    }
    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        self.inner.history_state()
    }
    fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError> {
        self.count();
        self.probe(&self.cursor_failure)?;
        self.inner.author_cursor()
    }
    #[cfg(feature = "memory-authoring-test")]
    fn edit_cursor(&self) -> Result<ProjectEditCursor, ProjectSessionPortError> {
        self.count();
        self.inner.edit_cursor()
    }
    fn has_unsaved_author_changes(&self) -> Result<bool, ProjectSessionPortError> {
        self.count();
        self.inner.has_unsaved_author_changes()
    }
    #[cfg(feature = "memory-authoring-test")]
    fn session_is_fully_published(
        &self,
        project: ProjectId,
        cursor: ProjectEditCursor,
    ) -> Result<bool, ProjectSessionPortError> {
        self.count();
        self.inner.session_is_fully_published(project, cursor)
    }
    #[cfg(feature = "memory-authoring-test")]
    fn session_author_image(
        &self,
        project: ProjectId,
        asset: AssetId,
        published: ProjectRevision,
        cursor: ProjectEditCursor,
        max_bytes: u64,
    ) -> Result<ProjectSessionAuthorImage, ProjectSessionPortError> {
        self.count();
        self.inner
            .session_author_image(project, asset, published, cursor, max_bytes)
    }
    fn authorize_asset_views(
        &self,
        p: ProjectId,
        a: &[AssetId],
        r: ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        self.count();
        if std::thread::current().id() == self.foreground {
            self.foreground_asset_checks.fetch_add(1, Ordering::SeqCst);
        }
        self.probe(&self.asset_failure)?;
        self.inner.authorize_asset_views(p, a, r)
    }
    fn read_author_document(
        &self,
        r: ProjectAuthorDocumentRequest,
        c: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
        Box::pin(async move {
            self.entered.store(true, Ordering::Release);
            let deadline = Instant::now() + Duration::from_secs(10);
            while self.hold.load(Ordering::Acquire) && !c.cancellation.is_cancelled() {
                assert!(Instant::now() < deadline, "controlled worker gate exceeded");
                std::thread::yield_now();
            }
            self.inner.read_author_document(r, c).await
        })
    }
    fn read_saved_author_document(
        &self,
        r: ProjectSavedAuthorDocumentRequest,
        c: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectSavedAuthorDocument> {
        self.inner.read_saved_author_document(r, c)
    }
    fn read_resource_blob(
        &self,
        r: ProjectResourceBlobRequest,
        c: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        self.inner.read_resource_blob(r, c)
    }
    fn read_asset_metadata(
        &self,
        p: ProjectId,
        a: AssetId,
        r: ProjectRevision,
    ) -> ProjectSessionFuture<'_, AuthorizedAssetEntry> {
        self.inner.read_asset_metadata(p, a, r)
    }
}
impl ProjectSessionAdapterPort for FrameGate {
    fn register_domain_adapter(
        &self,
        a: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        self.inner.register_domain_adapter(a)
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        self.inner.registered_domain_adapter_count()
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        self.inner.registered_domain_names()
    }
}
impl ProjectSessionCommandPort for FrameGate {
    #[cfg(feature = "memory-authoring-test")]
    fn accept_session_edit(
        &self,
        command_id: ProjectCommandId,
        command: ProjectCommand,
        label: String,
        published: ProjectRevision,
        cursor: ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, ProjectSessionEditResult> {
        self.inner
            .accept_session_edit(command_id, command, label, published, cursor)
    }
    #[cfg(feature = "memory-authoring-test")]
    fn prepare_session_edit(
        &self,
        command_id: ProjectCommandId,
        command: ProjectCommand,
        label: String,
        published: ProjectRevision,
        cursor: ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, ProjectPreparedSessionEdit> {
        self.inner
            .prepare_session_edit(command_id, command, label, published, cursor)
    }
    #[cfg(feature = "memory-authoring-test")]
    fn apply_prepared_session_edit(
        &self,
        plan: ProjectPreparedSessionEdit,
    ) -> ProjectSessionFuture<'_, ProjectSessionEditResult> {
        self.inner.apply_prepared_session_edit(plan)
    }
    #[cfg(feature = "memory-authoring-test")]
    fn flush_session_recovery(&self) -> ProjectSessionFuture<'_, u64> {
        self.inner.flush_session_recovery()
    }
    fn execute_command<'a>(
        &'a self,
        c: ProjectCommand,
        l: String,
    ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
        self.inner.execute_command(c, l)
    }
}
impl ProjectSessionExternalPort for FrameGate {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        self.inner.reload_external_changes()
    }
}

#[test]
fn no_live_run_ui32_frames_do_not_query_recipe_worker_session_and_release_fresh_input() {
    let (_dir, mut controller, asset) =
        crate::project_controller::tests::render_recipe_author_tests::fixture("NoLiveRunUiQueries");
    let request = crate::project_controller::tests::render_recipe_author_tests::request(
        &controller,
        asset,
        0.,
    );
    let initial = controller.apply_render_recipe_author(request);
    crate::project_controller::tests::drain_scene_tasks(&mut controller, initial);
    // This case observes one fixed author basis while the disposable reader is
    // held. Publish setup edits through the real save path before entering it;
    // the ordinary autosave clock must not introduce an unrelated new revision.
    let saved = controller.save_project();
    crate::project_controller::tests::drain_scene_tasks(&mut controller, saved);
    crate::project_controller::tests::render_recipe_author_tests::read(&mut controller, asset);
    // This test holds a resource reader, not an unrelated save already dispatched
    // before the Draft began. A real PR advance must still retire the old Draft.
    crate::project_controller::tests::render_recipe_author_tests::publish_fixture(
        &mut controller,
        asset,
    );
    assert!(!controller.has_pending_publication());
    assert!(
        !controller
            .cached_render_recipe_author(asset)
            .unwrap()
            .document
            .dirty
    );
    let gate = Arc::new(FrameGate::new(
        controller.application_run_source().unwrap().0,
    ));
    // One wrapper identity from the beginning; all resource/author reads remain real.
    crate::project_controller::tests::install_query_transport_for_ui_test(
        &mut controller,
        gate.clone(),
    );
    let mut app = CellEditor::new();
    app.project_controller = controller;
    app.inspector_owner = InspectorOwner::Editor;
    app.apply_project_outcome(crate::scene_ui::status("Recipe frame query acceptance"));
    let deadline = Instant::now() + Duration::from_secs(20);
    while app.project_controller.recipe_preview_data(asset).is_none() {
        app.update(&eui::UiInputFrame::default(), Vec2::new(1440., 900.));
        assert!(
            Instant::now() < deadline,
            "initial source not ready: {:?}",
            app.project_controller.recipe_preview_error(asset)
        );
        std::thread::yield_now();
    }
    assert!(app.application_run_ui.shared.borrow().is_none());
    gate.entered.store(false, Ordering::Release);
    gate.hold.store(true, Ordering::Release);
    let env = app.recipe_inspector.control_id("rr-environment").unwrap();
    assert!(app.handle_recipe_author_action(
        &eui::UiAction::new(env, eui::UiActionKind::SelectionChanged).with_value(
            eui::UiActionValue::Selection {
                index: 0,
                key: Some(eui::UiSelectionKey::Text("none".into()))
            }
        )
    ));
    let deadline = Instant::now() + Duration::from_secs(10);
    while !gate.entered.load(Ordering::Acquire) {
        assert!(
            Instant::now() < deadline,
            "real changed-reference worker did not enter"
        );
        std::thread::yield_now();
    }
    gate.foreground_queries.store(0, Ordering::SeqCst);
    let draft_generation = app.recipe_inspector.preview_candidate().unwrap().generation;
    let author_state = |app: &CellEditor| {
        app.project_controller
            .render_recipe_author_frame(asset)
            .map(|frame| {
                (
                    frame.project_revision,
                    frame.lease,
                    frame.options_generation,
                    frame.writable,
                    frame.pending,
                    frame.author.map(|author| {
                        (
                            author.project_revision,
                            author.document.revision,
                            author.saved_revision,
                            author.document.dirty,
                            db::BlobId::for_bytes(&author.document.bytes),
                        )
                    }),
                )
            })
    };
    let before_author = author_state(&app);
    let before_candidate = app.recipe_inspector.preview_candidate().map(|candidate| {
        (
            candidate.version,
            candidate.lease,
            candidate.generation,
            candidate.kind,
        )
    });
    let before_history = gate.inner.history_state().unwrap();
    assert!(
        !app.project_controller.has_pending_publication(),
        "published fixture must not begin the reader test with an already dispatched save"
    );

    let draft_version = app.recipe_inspector.preview_candidate().unwrap().version;
    for _ in 0..32 {
        app.update(&eui::UiInputFrame::default(), Vec2::new(1440., 900.));
        assert!(app.project_controller.recipe_preview_data(asset).is_none());
        assert!(app.application_run_ui.shared.borrow().is_none());
        assert!(
            app.project_controller
                .project_write_access_for_presentation()
        );
        let draft = app
            .recipe_inspector
            .preview_candidate()
            .expect("temporary reader must not retire the author Draft");
        assert_eq!(
            draft.kind,
            asset_preview::render_recipe_inspector::RecipeCandidateKind::Draft
        );
        assert_eq!(draft.generation, draft_generation);
        assert_eq!(draft.version, draft_version);
    }
    assert_eq!(
        gate.foreground_queries.load(Ordering::SeqCst),
        0,
        "no runtime source should acquire foreground revision while Recipe worker pending"
    );
    gate.hold.store(false, Ordering::Release);
    let deadline = Instant::now() + Duration::from_secs(20);
    while app.project_controller.recipe_preview_data(asset).is_none() {
        app.update(&eui::UiInputFrame::default(), Vec2::new(1440., 900.));
        assert!(
            Instant::now() < deadline,
            "released source did not install: {:?}",
            app.project_controller.recipe_preview_error(asset)
        );
        std::thread::yield_now();
    }
    let data = app.project_controller.recipe_preview_data(asset).unwrap();
    assert_eq!(
        app.recipe_inspector.preview_candidate().unwrap().version,
        draft_version
    );
    assert_eq!(
        data.key().kind,
        asset_preview::render_recipe_inspector::RecipeCandidateKind::Draft,
        "before author={before_author:?}; after author={:?}; before candidate={before_candidate:?}; after candidate={:?}; before history={before_history:?}; after history={:?}; inspector={}; preview={}",
        author_state(&app),
        app.recipe_inspector.preview_candidate().map(|candidate| (
            candidate.version,
            candidate.lease,
            candidate.generation,
            candidate.kind
        )),
        gate.inner.history_state(),
        app.recipe_inspector.status_text(),
        app.project_controller.recipe_preview_diagnostic(),
    );
    assert!(matches!(
        data.key().environment,
        asset_preview::render_recipe_data::RecipePreviewEnvironmentKey::Black
    ));
    assert!(
        gate.foreground_queries.load(Ordering::SeqCst) > 0,
        "completed worker still checks real fresh authority"
    );
}

#[path = "application_run_live_query_tests.rs"]
mod live;
