//! Foreground queries must not compete with the real frozen Recipe worker.
use super::*;
use cell_project::*;
use std::sync::atomic::{AtomicBool, AtomicUsize};
struct WorkerGate {
    inner: ProjectSessionHandle,
    hold: AtomicBool,
    entered: AtomicBool,
    foreground: std::thread::ThreadId,
    foreground_queries: AtomicUsize,
}
impl WorkerGate {
    fn count(&self) {
        if std::thread::current().id() == self.foreground {
            self.foreground_queries.fetch_add(1, Ordering::SeqCst);
        }
    }
}
impl ProjectSessionQueryPort for WorkerGate {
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
impl ProjectSessionAdapterPort for WorkerGate {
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
impl ProjectSessionCommandPort for WorkerGate {
    fn execute_command<'a>(
        &'a self,
        c: ProjectCommand,
        l: String,
    ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
        self.inner.execute_command(c, l)
    }
}
impl ProjectSessionExternalPort for WorkerGate {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        self.inner.reload_external_changes()
    }
}
#[test]
fn recipe_worker_pending_baseline32_queries_zero_then_fresh_ready_actual_input() {
    let (_dir, mut controller, asset) =
        super::super::tests::render_recipe_author_tests::fixture("RecipeWorkerBaselineGuard");
    // Freeze the worker test's setup publication before capturing its baseline.
    // Independent autosave must not invalidate that baseline during this window.
    super::super::tests::render_recipe_author_tests::publish_fixture(&mut controller, asset);
    let req = super::super::tests::render_recipe_author_tests::request(&controller, asset, -2.);
    let baseline = controller.recipe_preview_baseline(asset).unwrap();
    let gate = Arc::new(WorkerGate {
        inner: controller.session.clone().unwrap(),
        hold: AtomicBool::new(true),
        entered: AtomicBool::new(false),
        foreground: std::thread::current().id(),
        foreground_queries: AtomicUsize::new(0),
    });
    controller.session = Some(gate.clone());
    controller.set_recipe_preview_candidate(
        Some(RecipePreviewCandidate {
            version: req.version,
            lease: req.lease,
            generation: 19,
            kind: RecipeCandidateKind::Draft,
            definition: &req.definition,
        }),
        req.options_generation,
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    while !gate.entered.load(Ordering::Acquire) {
        assert!(
            Instant::now() < deadline,
            "real Recipe worker did not enter actual author transport"
        );
        std::thread::yield_now();
    }
    assert!(controller.previews.recipe_previews.worker_pending());
    gate.foreground_queries.store(0, Ordering::SeqCst);
    for _ in 0..32 {
        assert_eq!(
            controller.recipe_preview_baseline_state(asset),
            RecipePreviewBaselineState::PendingBusy
        );
        assert!(controller.recipe_preview_data(asset).is_none());
        assert_eq!(
            controller
                .previews.recipe_previews
                .wanted
                .as_ref()
                .unwrap()
                .key
                .generation,
            19
        );
    }
    assert_eq!(
        gate.foreground_queries.load(Ordering::SeqCst),
        0,
        "foreground baseline must not acquire own worker's session gate"
    );
    gate.hold.store(false, Ordering::Release);
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut outcomes = Vec::new();
    loop {
        if let Some(outcome) = controller.poll_async() {
            outcomes.push(outcome);
        }
        if controller.recipe_preview_data(asset).is_some() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "actual frozen input failed: {:?}; {}; expected_baseline={baseline:?}; fresh_baseline={:?}; outcomes={outcomes:?}",
            controller.recipe_preview_error(asset),
            controller.recipe_preview_diagnostic(),
            controller.recipe_preview_baseline_state(asset),
        );
        std::thread::yield_now();
    }
    assert_eq!(
        controller.recipe_preview_baseline_state(asset),
        RecipePreviewBaselineState::Ready(baseline)
    );
    let data = controller.recipe_preview_data(asset).unwrap();
    assert_eq!(data.key().candidate_generation, 19);
    assert_eq!(data.key().kind, RecipeCandidateKind::Draft);
    assert_eq!(data.definition().settings.output.exposure_ev, -2.);
    assert!(
        gate.foreground_queries.load(Ordering::SeqCst) > 0,
        "completed worker still requires fresh authority"
    );
}
