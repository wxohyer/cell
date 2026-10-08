//! Actual UI frame query admission without a live project run.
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
}
impl FrameGate {
    fn count(&self) {
        if std::thread::current().id() == self.foreground {
            self.foreground_queries.fetch_add(1, Ordering::SeqCst);
        }
    }
}
impl ProjectSessionQueryPort for FrameGate {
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
        self.inner.author_cursor()
    }
    fn authorize_asset_views(
        &self,
        p: ProjectId,
        a: &[AssetId],
        r: ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        self.count();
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
    crate::project_controller::tests::render_recipe_author_tests::read(&mut controller, asset);
    let gate = Arc::new(FrameGate {
        inner: controller.application_run_source().unwrap().0,
        hold: AtomicBool::new(false),
        entered: AtomicBool::new(false),
        foreground: std::thread::current().id(),
        foreground_queries: AtomicUsize::new(0),
    });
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
    for _ in 0..32 {
        app.update(&eui::UiInputFrame::default(), Vec2::new(1440., 900.));
        assert!(app.project_controller.recipe_preview_data(asset).is_none());
        assert!(app.application_run_ui.shared.borrow().is_none());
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
        data.key().kind,
        asset_preview::render_recipe_inspector::RecipeCandidateKind::Draft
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
