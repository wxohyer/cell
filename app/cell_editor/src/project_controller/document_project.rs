//! Workbench adapter over the selected document's real Project authority.
//! Directory metadata and Saved raw-role inventories are disposable read projections.
use super::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    AuthorizedAssetEntry, ProjectAuthorDocument, ProjectAuthorDocumentRequest,
    ProjectCommandResult, ProjectDocumentBaseline, ProjectDocumentBytes, ProjectDocumentList,
    ProjectDocumentProjectHandle, ProjectDocumentSessionPort, ProjectDocumentSnapshot,
    ProjectDocumentSource, ProjectDomainAdapter, ProjectDomainProjectedView,
    ProjectDomainProjection, ProjectDomainQuery, ProjectDomainView, ProjectEditCursor,
    ProjectEntrypointQuery, ProjectEntrypointView, ProjectHistoryState, ProjectPreparedCommand,
    ProjectRevision, ProjectSessionAdapterPort, ProjectSessionCommandPort,
    ProjectSessionExternalPort, ProjectSessionFuture, ProjectSessionQueryPort,
};
use db::{AssetPath, AssetRecord, ProjectManifest, ResourceCatalog};
use std::{path::PathBuf, sync::Mutex};
use ui_editor::layout_document::LayoutDocument;

pub(super) struct PendingDocumentHistory {
    source: ProjectSessionHandle,
    baseline: ProjectDocumentBaseline,
    command: ProjectCommand,
    label: String,
    effects: CommandCompletionEffects,
}

impl ProjectController {
    pub(super) fn open_recovered_main(
        &mut self,
        mut result: ProjectControllerOutcome,
        main: Option<AssetId>,
    ) -> ProjectControllerOutcome {
        if result.error_code.is_none()
            && let (Some(project), Some(asset)) = (self.current_project_id(), main)
        {
            let document = self.open_document(project, asset);
            if document.error_code.is_some() {
                result.error_code = document.error_code;
                result.status = document.status;
            }
        }
        result
    }

    pub(crate) fn document_close_handle(
        &self,
        asset: AssetId,
        kind: EditorKind,
    ) -> Result<Option<cell_project::ProjectDocumentBaseline>, ProjectSessionPortError> {
        if !owns_document_view(kind) {
            return Ok(None);
        }
        self.session
            .as_ref()
            .and_then(|s| s.document_session())
            .map(|session| {
                session
                    .current_open_document(asset)
                    .map(|snapshot| snapshot.baseline)
            })
            .transpose()
    }

    pub(crate) fn release_document_view(
        &mut self,
        baseline: ProjectDocumentBaseline,
        request_flush: bool,
    ) -> Result<(), ProjectSessionPortError> {
        let source = self.session.clone().ok_or_else(unavailable)?;
        let session = source.document_session().ok_or_else(unavailable)?;
        let result = session.try_close_document_view(baseline);
        if request_flush
            && result
                .as_ref()
                .is_err_and(|e| e.code() == ProjectSessionErrorCode::Busy)
        {
            let through = session.state()?.author;
            self.request_document_recovery(source, through);
        }
        result
    }

    pub(crate) fn report_document_close_error(&mut self, error: ProjectSessionPortError) {
        self.browser_state_warnings
            .push_back(scene_port_outcome(error));
    }

    pub(super) fn active_document_history(&self) -> Option<ProjectHistoryState> {
        let session = self.session.as_ref()?.document_session()?;
        let history = self
            .active_document
            .and_then(|(asset, _)| session.current_open_document(asset).ok())
            .and_then(|snapshot| session.document_history(snapshot.baseline).ok())
            .unwrap_or_default();
        Some(history)
    }

    pub(super) fn execute_active_document_history(
        &mut self,
        command: ProjectCommand,
        label: &str,
        effects: CommandCompletionEffects,
    ) -> ProjectControllerOutcome {
        let Some(source) = self.session.clone() else {
            return outcome("请先打开文档");
        };
        let Some((asset, _)) = self.active_document else {
            return outcome("请选择要撤销或重做的文档");
        };
        let session = source.document_session().expect("document project");
        let baseline = match session.current_open_document(asset) {
            Ok(snapshot) => snapshot.baseline,
            Err(cause) => return scene_port_outcome(cause),
        };
        let state = match session.state() {
            Ok(state) => state,
            Err(cause) => return scene_port_outcome(cause),
        };
        let request = PendingDocumentHistory {
            source: source.clone(),
            baseline,
            command,
            label: label.to_owned(),
            effects,
        };
        if state.recovery_synced < baseline.project_revision().value() || state.save_in_flight {
            self.pending_document_history = Some(request);
            self.request_document_recovery(source, state.author);
            return outcome(format!("{label}…"));
        }
        self.dispatch_document_history(request)
    }

    pub(super) fn poll_pending_document_history(&mut self) -> Option<ProjectControllerOutcome> {
        if self.document_recovery.needs_poll() {
            return None;
        }
        let request = self.pending_document_history.take()?;
        if self
            .session
            .as_ref()
            .is_none_or(|source| !ProjectSessionHandle::ptr_eq(source, &request.source))
        {
            return Some(outcome("项目已切换，撤销或重做请求已结束"));
        }
        let session = request.source.document_session().expect("document project");
        let state = match session.state() {
            Ok(state) => state,
            Err(cause) => return Some(scene_port_outcome(cause)),
        };
        if state.recovery_synced < request.baseline.project_revision().value()
            || state.save_in_flight
            || state.publication_uncertain
        {
            return Some(scene_controller_error(
                ProjectSessionErrorCode::RecoveryRequired,
                "文档恢复仍待确认，未执行撤销或重做",
            ));
        }
        Some(self.dispatch_document_history(request))
    }

    fn dispatch_document_history(
        &mut self,
        request: PendingDocumentHistory,
    ) -> ProjectControllerOutcome {
        let PendingDocumentHistory {
            source,
            baseline,
            command,
            label,
            effects,
        } = request;
        let pending = format!("{label}…");
        // The frozen baseline keeps a queued click bound to its original view.
        self.dispatch_task(
            move || async move {
                match source
                    .document_session()
                    .expect("document project")
                    .execute_document_command(baseline, command)
                    .await
                {
                    Ok(receipt) => ProjectTaskEvent::CommandCompleted {
                        result: receipt.result,
                        label,
                        effects,
                    },
                    Err(cause) => ProjectTaskEvent::Failed(ProjectTaskFailure::Session(cause)),
                }
            },
            pending,
        )
    }
}

pub(super) async fn open_author_main(
    source: &dyn ProjectDocumentSessionPort,
) -> Result<Option<ProjectDocumentSnapshot>, ProjectSessionPortError> {
    match main_asset(source, ProjectDocumentSource::Author)? {
        Some(main) => source.open_document(main).await.map(Some),
        None => Ok(None),
    }
}

pub(super) fn main_asset(
    session: &dyn ProjectDocumentSessionPort,
    source: ProjectDocumentSource,
) -> Result<Option<AssetId>, ProjectSessionPortError> {
    Ok(session
        .project_manifest(source)?
        .entrypoints
        .get("main")
        .copied())
}

fn error(code: ProjectSessionErrorCode, message: impl Into<String>) -> ProjectSessionPortError {
    ProjectSessionPortError::new(code, "selected document", message)
}

fn unavailable() -> ProjectSessionPortError {
    error(
        ProjectSessionErrorCode::Unsupported,
        "此命令未接入当前文档工程",
    )
}

pub(super) fn ui_layout(
    document: &ProjectDocumentSnapshot,
) -> Result<LayoutDocument, ProjectSessionPortError> {
    if document.asset.kind != AssetKind::Custom("ui".into()) {
        return Err(unavailable());
    }
    let body = ProjectDocumentBytes::from_working_state(document.working.clone());
    ui_editor::owning_working::project_working_layout(&body)
        .map(|layout| layout.layout_projection())
        .ok_or_else(|| {
            error(
                ProjectSessionErrorCode::InvalidTarget,
                "UI 工作集与领域不一致",
            )
        })
}

pub(super) fn scene_projection(
    source: &ProjectDocumentSnapshot,
    demand: cell_3d::display::ResourceDemand,
    preview: bool,
    cancelled: &dyn Fn() -> bool,
) -> Result<SceneResourceSnapshot, ProjectSessionPortError> {
    use cell_3d::projection::{ProjectionError, ProjectionLimits, project_static_scene};
    use scene_editor::{
        SceneRootKind, SceneRuntimeSnapshot, SceneSnapshotProvenance, SceneSourceProvenance,
    };

    let fail = |message: String| error(ProjectSessionErrorCode::InvalidTarget, message);
    let scene = source
        .working
        .component(source.working.schema())
        .and_then(|root| root.downcast_ref::<cell_3d::document::SceneDocument>())
        .ok_or_else(|| fail("场景工作集与领域不一致".into()))?
        .clone();
    let baseline = source.baseline;
    let (root_kind, domain) = match source.asset.kind {
        AssetKind::Scene => (SceneRootKind::Scene, "cell.scene"),
        AssetKind::Prefab => (SceneRootKind::Prefab, "cell.prefab"),
        _ => return Err(fail("空间工作集类型不匹配".into())),
    };
    let mut runtime = SceneRuntimeSnapshot::from_scene_document(
        baseline.project(),
        source.asset.id,
        root_kind,
        scene,
    )
    .map_err(|cause| fail(cause.to_string()))?;
    runtime.demand = demand;
    let limits = if preview {
        ProjectionLimits {
            max_document_entities: 1024,
            max_document_components: 4096,
            max_expanded_entities: 1024,
            max_depth: 128,
            max_draws: 2048,
            ..ProjectionLimits::default()
        }
    } else {
        ProjectionLimits::default()
    };
    match project_static_scene(&runtime.scene, &runtime.resources, limits, cancelled) {
        Ok(projection) => {
            runtime.projection = projection;
            runtime.resources.generated = runtime.projection.generated.clone();
            runtime
                .prepared
                .prepare_generated(&runtime.projection)
                .map_err(|cause| fail(cause.to_string()))?;
        }
        Err(ProjectionError::Cancelled) => {
            return Err(error(ProjectSessionErrorCode::Cancelled, "场景读取已取消"));
        }
        Err(cause) => return Err(fail(cause.to_string())),
    }
    let provenance = (!preview).then(|| SceneSnapshotProvenance {
        root_domain: domain.into(),
        author: SceneSourceProvenance::Author {
            project_revision: baseline.project_revision(),
            document_revision: baseline.document_revision(),
            fingerprint: db::BlobId::for_bytes(&source.working.encode()),
            dirty: source.dirty,
            saved_revision: source.asset.current_revision,
            author_cursor: Some(ProjectEditCursor {
                session: baseline.session(),
                seq: baseline.project_revision().value(),
            }),
        },
        resources: BTreeMap::new(),
    });
    Ok(SceneResourceSnapshot {
        runtime: Arc::new(runtime),
        project_revision: baseline.project_revision(),
        author_revision: baseline.document_revision(),
        author_dirty: source.dirty,
        provenance,
        stats: Default::default(),
    })
}

pub(super) type DirectoryCache = Arc<Mutex<DirectoryRecords>>;

#[derive(Default)]
pub(super) struct DirectoryRecords {
    assets: BTreeMap<AssetId, AssetRecord>,
    revisions: BTreeMap<AssetRevisionId, db::AssetRevision>,
    import_outputs: BTreeMap<AssetRevisionId, Vec<db::DependencyEdge>>,
    catalog_error: Option<ProjectSessionPortError>,
}

mod preview_directory;
use preview_directory::{DirectoryBasis, DirectoryPage, directory_basis, read_directory_page};

impl DirectoryRecords {
    fn merge(&mut self, page: DirectoryPage) {
        for asset in page.list.assets {
            self.assets.insert(asset.id, asset);
        }
        self.import_outputs.extend(page.import_outputs);
        self.revisions
            .extend(page.revisions.into_iter().map(|record| (record.id, record)));
    }
    fn retain_current_revisions(&mut self) {
        self.revisions.retain(|id, revision| {
            self.assets
                .get(&revision.asset_id)
                .is_some_and(|asset| asset.current_revision == Some(*id))
        });
        self.import_outputs
            .retain(|id, _| self.revisions.contains_key(id));
    }
}

#[cfg(not(target_arch = "wasm32"))]
type WeakSession = std::sync::Weak<dyn ProjectSessionPort + Send + Sync>;
#[cfg(target_arch = "wasm32")]
type WeakSession = std::rc::Weak<dyn ProjectSessionPort>;

type DirectoryReply = (
    ProjectSessionHandle,
    u64,
    Result<DirectoryPage, ProjectSessionPortError>,
);

#[derive(Default)]
pub(super) struct DocumentDirectory {
    source: Option<WeakSession>,
    cache: Option<DirectoryCache>,
    read: ProjectTaskHost<DirectoryReply>,
    after: Option<AssetId>,
    epoch: u64,
    basis: Option<DirectoryBasis>,
    complete: bool,
    seen: std::collections::BTreeSet<AssetId>,
}

impl DocumentDirectory {
    fn mount(&mut self, source: &ProjectSessionHandle, cache: DirectoryCache) {
        self.source = Some(ProjectSessionHandle::downgrade(source));
        self.cache = Some(cache);
        self.invalidate();
    }

    pub(super) fn needs_poll(&self) -> bool {
        self.read.is_pending()
            || (!self.complete
                && self
                    .source
                    .as_ref()
                    .is_some_and(|source| source.strong_count() != 0))
    }

    fn fail(&mut self, cause: ProjectSessionPortError) {
        self.complete = true;
        if let Some(cache) = self.cache.as_ref()
            && let Ok(mut records) = cache.lock()
        {
            records.catalog_error = Some(cause);
        }
    }

    pub(super) fn invalidate(&mut self) {
        self.seen.clear();
        if let Some(cache) = self.cache.as_ref()
            && let Ok(mut records) = cache.lock()
        {
            records.catalog_error =
                Some(error(ProjectSessionErrorCode::Busy, "正在读取资源预览索引"));
        }
        self.epoch = self.epoch.wrapping_add(1);
        self.basis = None;
        self.after = None;
        self.complete = false;
    }
}

impl ProjectController {
    pub(super) fn mount_document_directory(&mut self, cache: DirectoryCache) {
        if let Some(source) = self.session.as_ref() {
            self.document_directory.mount(source, cache);
        }
    }

    pub(super) fn poll_document_directory(&mut self) -> Option<ProjectControllerOutcome> {
        if let Some(result) = self.document_directory.read.poll() {
            match result {
                Ok((source, epoch, result))
                    if self.document_directory.epoch == epoch
                        && self.session.as_ref().is_some_and(|current| {
                            ProjectSessionHandle::ptr_eq(current, &source)
                        }) =>
                {
                    match result {
                        Ok(page) => {
                            let state = &mut self.document_directory;
                            if directory_basis(source.document_session().expect("document project"))
                                .ok()
                                != Some(page.basis)
                                || state.basis.is_some_and(|basis| basis != page.basis)
                            {
                                state.invalidate();
                                return None;
                            }
                            let Some(cache) = state.cache.as_ref() else {
                                return None;
                            };
                            let Ok(mut records) = cache.lock() else {
                                state.complete = true;
                                return Some(scene_port_outcome(unavailable()));
                            };
                            state.after = page.list.next_after;
                            state.basis = Some(page.basis);
                            state.complete = state.after.is_none();
                            state
                                .seen
                                .extend(page.list.assets.iter().map(|asset| asset.id));
                            if let Some(message) = &page.warning {
                                self.browser_state_warnings
                                    .push_back(outcome(message.clone()));
                            }
                            records.merge(page);
                            if state.complete {
                                records.assets.retain(|id, _| state.seen.contains(id));
                                records.retain_current_revisions();
                                records.catalog_error = None;
                            }
                            drop(records);
                            self.images.invalidate_catalog_projection();
                            self.refresh();
                            return Some(ProjectControllerOutcome {
                                model_changed: true,
                                ..Default::default()
                            });
                        }
                        Err(error)
                            if matches!(
                                error.code(),
                                ProjectSessionErrorCode::RevisionConflict
                                    | ProjectSessionErrorCode::Busy
                            ) =>
                        {
                            self.document_directory.invalidate();
                            return None;
                        }
                        Err(error) => {
                            self.document_directory.fail(error.clone());
                            return Some(scene_port_outcome(error));
                        }
                    }
                }
                Ok(_) => {}
                Err(cause) => {
                    let error = error(
                        ProjectSessionErrorCode::Internal,
                        format!("项目目录读取失败：{cause}"),
                    );
                    self.document_directory.fail(error.clone());
                    return Some(scene_port_outcome(error));
                }
            }
        }
        let state = &mut self.document_directory;
        if state.complete || state.read.is_pending() || self.tasks.is_pending() {
            return None;
        }
        let source = state.source.as_ref()?.upgrade()?;
        if self
            .session
            .as_ref()
            .is_none_or(|current| !ProjectSessionHandle::ptr_eq(current, &source))
        {
            state.complete = true;
            return None;
        }
        let after = state.after;
        let epoch = state.epoch;
        let cache = state.cache.clone()?;
        if let Err(cause) = state.read.dispatch(move || async move {
            let result = read_directory_page(
                source.document_session().expect("document project"),
                ProjectDocumentSource::Author,
                after,
                &cache,
            )
            .await;
            (source, epoch, result)
        }) {
            let error = error(
                ProjectSessionErrorCode::Internal,
                format!("项目目录读取失败：{cause}"),
            );
            state.fail(error.clone());
            return Some(scene_port_outcome(error));
        }
        None
    }
}

pub(crate) async fn mount_headless_document_port(
    session: ProjectDocumentProjectHandle,
    path: Option<PathBuf>,
    source: ProjectDocumentSource,
) -> Result<ProjectSessionHandle, ProjectSessionPortError> {
    session.authorize_project_view()?;
    let directory = DirectoryCache::default();
    let mut after = None;
    let basis = directory_basis(session.as_ref())?;
    loop {
        let page = read_directory_page(session.as_ref(), source, after, &directory).await?;
        if page.basis != basis {
            return Err(error(
                ProjectSessionErrorCode::RevisionConflict,
                "工程目录已改变",
            ));
        }
        let next = page.list.next_after;
        directory.lock().map_err(|_| unavailable())?.merge(page);
        match next {
            Some(next) => after = Some(next),
            None => break,
        }
    }
    let port = SelectedDocumentPort {
        session,
        directory,
        path,
        #[cfg(not(target_arch = "wasm32"))]
        selected_at: Instant::now(),
        #[cfg(not(target_arch = "wasm32"))]
        first_edit_accepted: std::sync::atomic::AtomicBool::new(false),
    };
    #[cfg(not(target_arch = "wasm32"))]
    return Ok(Arc::new(port));
    #[cfg(target_arch = "wasm32")]
    return Ok(std::rc::Rc::new(port));
}

pub(crate) fn mount_selected_document_port(
    session: ProjectDocumentProjectHandle,
    snapshot: Option<&ProjectDocumentSnapshot>,
    path: Option<PathBuf>,
) -> Result<ProjectSessionHandle, ProjectSessionPortError> {
    let port = SelectedDocumentPort::mount(session, snapshot, path, Instant::now())?;
    #[cfg(not(target_arch = "wasm32"))]
    return Ok(Arc::new(port));
    #[cfg(target_arch = "wasm32")]
    return Ok(std::rc::Rc::new(port));
}

pub(super) struct SelectedDocumentPort {
    session: ProjectDocumentProjectHandle,
    directory: DirectoryCache,
    path: Option<PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    selected_at: Instant,
    #[cfg(not(target_arch = "wasm32"))]
    first_edit_accepted: std::sync::atomic::AtomicBool,
}

impl SelectedDocumentPort {
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(super) fn new(
        session: ProjectDocumentProjectHandle,
        snapshot: &ProjectDocumentSnapshot,
        path: PathBuf,
        selected_at: Instant,
    ) -> Result<Self, ProjectSessionPortError> {
        Self::mount(session, Some(snapshot), Some(path), selected_at)
    }

    pub(super) fn mount(
        session: ProjectDocumentProjectHandle,
        snapshot: Option<&ProjectDocumentSnapshot>,
        path: Option<PathBuf>,
        _selected_at: Instant,
    ) -> Result<Self, ProjectSessionPortError> {
        session.authorize_project_view()?;
        let mut records = BTreeMap::new();
        if let Some(snapshot) = snapshot {
            session.authorize_document_view(snapshot.baseline)?;
            records.insert(snapshot.asset.id, snapshot.asset.clone());
        }
        Ok(Self {
            session,
            directory: Arc::new(Mutex::new(DirectoryRecords {
                assets: records,
                ..Default::default()
            })),
            path,
            #[cfg(not(target_arch = "wasm32"))]
            selected_at: _selected_at,
            #[cfg(not(target_arch = "wasm32"))]
            first_edit_accepted: std::sync::atomic::AtomicBool::new(false),
        })
    }

    pub(super) fn into_open_event(
        self,
        main: Option<AssetId>,
        opened: impl FnOnce(ProjectSessionHandle) -> ProjectTaskEvent,
    ) -> ProjectTaskEvent {
        self.into_open_event_with_ui(main, None, opened)
    }

    pub(super) fn into_open_event_with_ui(
        self,
        main: Option<AssetId>,
        preloaded_ui: Option<(
            cell_project::ProjectDocumentBaseline,
            Box<ui_editor::layout_document::LayoutDocument>,
        )>,
        opened: impl FnOnce(ProjectSessionHandle) -> ProjectTaskEvent,
    ) -> ProjectTaskEvent {
        let directory = self.directory.clone();
        #[cfg(not(target_arch = "wasm32"))]
        let session = Arc::new(self);
        #[cfg(target_arch = "wasm32")]
        let session = std::rc::Rc::new(self);
        ProjectTaskEvent::DocumentProjectMounted {
            event: Box::new(opened(session)),
            directory,
            main,
            preloaded_ui,
        }
    }

    fn current(&self, asset: AssetId) -> Result<ProjectDocumentSnapshot, ProjectSessionPortError> {
        self.session.current_open_document(asset)
    }

    fn exact_project(
        &self,
        project: ProjectId,
        revision: ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        self.session.authorize_project_view()?;
        if project != self.manifest().project_id {
            return Err(error(
                ProjectSessionErrorCode::InvalidTarget,
                "工程身份已变化",
            ));
        }
        if self.session.current_revision()? != revision {
            return Err(error(
                ProjectSessionErrorCode::RevisionConflict,
                "工程版本已变化",
            ));
        }
        Ok(())
    }

    fn exact(
        &self,
        project: ProjectId,
        revision: ProjectRevision,
        asset: AssetId,
    ) -> Result<ProjectDocumentSnapshot, ProjectSessionPortError> {
        self.exact_project(project, revision)?;
        let snapshot = self.current(asset)?;
        if snapshot.baseline.project_revision() != revision {
            return Err(error(
                ProjectSessionErrorCode::RevisionConflict,
                "工程版本已变化",
            ));
        }
        self.session.authorize_document_view(snapshot.baseline)?;
        Ok(snapshot)
    }

    fn command_baseline(
        &self,
        command: &ProjectCommand,
        revision: ProjectRevision,
    ) -> Result<ProjectDocumentBaseline, ProjectSessionPortError> {
        let asset = match command {
            ProjectCommand::ApplySemanticAction { asset, .. } => *asset,
            _ => return Err(unavailable()),
        };
        Ok(self
            .exact(self.manifest().project_id, revision, asset)?
            .baseline)
    }

    fn records(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, DirectoryRecords>, ProjectSessionPortError> {
        self.directory
            .lock()
            .map_err(|_| error(ProjectSessionErrorCode::Internal, "项目目录读取失败"))
    }

    async fn project_created_entries(&self, result: &ProjectCommandResult) {
        if result.status != ProjectCommandStatus::AcceptedInSession {
            return;
        }
        for change in &result.diff.changes {
            if let cell_project::ProjectChange::EntryCreated { entry } = change
                && let ProjectEntryRef::Asset { id } = entry.key
            {
                // The accepted author record is resident while publication is pending.
                // Seed only this entry so browser refresh can show it immediately.
                // Projection failure leaves the accepted receipt and page refresh intact.
                let _ = self
                    .read_asset_metadata(self.manifest().project_id, id, result.revision)
                    .await;
            }
        }
    }
}

fn asset_entry(asset: AssetRecord) -> AuthorizedAssetEntry {
    AuthorizedAssetEntry {
        asset: asset.id,
        kind: asset.kind,
        display_name: asset.display_name,
        relative_path: asset.path,
        saved_revision: asset.current_revision,
    }
}

impl ProjectSessionQueryPort for SelectedDocumentPort {
    fn document_session(&self) -> Option<&dyn ProjectDocumentSessionPort> {
        Some(self.session.as_ref())
    }

    fn manifest(&self) -> &ProjectManifest {
        self.session.manifest()
    }

    fn supports_local_paths(&self) -> bool {
        self.path.is_some()
    }

    fn query_local_project_root(
        &self,
        project: ProjectId,
        expected_revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, PathBuf> {
        Box::pin(async move {
            self.exact_project(project, expected_revision)?;
            self.path.clone().ok_or_else(unavailable)
        })
    }

    fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError> {
        self.session.authorize_project_view()?;
        Ok(self.session.access_mode())
    }

    fn has_unsaved_author_changes(&self) -> Result<bool, ProjectSessionPortError> {
        self.session.authorize_project_view()?;
        Ok(self.session.state()?.dirty)
    }

    fn current_project_revision(&self) -> Result<ProjectRevision, ProjectSessionPortError> {
        self.session.authorize_project_view()?;
        self.session.current_revision()
    }

    fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError> {
        self.session.authorize_project_view()?;
        Ok(Some(ProjectEditCursor {
            session: self.session.edit_session_id(),
            seq: self.session.current_revision()?.value(),
        }))
    }

    #[cfg(feature = "memory-authoring-test")]
    fn query_session_lifecycle(
        &self,
        project: ProjectId,
        expected_revision: ProjectRevision,
        expected_cursor: ProjectEditCursor,
    ) -> Result<cell_project::ProjectSessionLifecycleStatus, ProjectSessionPortError> {
        self.exact_project(project, ProjectRevision::new(expected_cursor.seq))?;
        let state = self.session.state()?;
        if self.session.edit_session_id() != expected_cursor.session
            || state.author != expected_cursor.seq
            || state.saved_through != expected_revision.value()
        {
            return Err(error(
                ProjectSessionErrorCode::RevisionConflict,
                "原文档会话已变化",
            ));
        }
        let cursor = |seq| ProjectEditCursor {
            session: self.session.edit_session_id(),
            seq,
        };
        Ok(cell_project::ProjectSessionLifecycleStatus {
            project,
            published_revision: expected_revision,
            cursor: cursor(state.author),
            saved_through: cursor(state.saved_through),
            recovery_synced: cursor(state.recovery_synced),
            unpublished: state.dirty,
            fully_published: !state.dirty && !state.publication_uncertain && !state.save_in_flight,
            save_in_flight: state.save_in_flight,
            publication_uncertain: state.publication_uncertain,
            recovery_required: state.publication_uncertain,
        })
    }

    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        self.session.authorize_project_view()?;
        let manifest = self
            .session
            .project_manifest(ProjectDocumentSource::Author)?;
        let project_id = manifest.project_id;
        let state = self.session.state()?;
        let root_state = match (self.session.access_mode(), state.dirty) {
            (ProjectAccessMode::ReadOnly, _) => cell_project::ProjectEntryState::ReadOnly,
            (_, true) => cell_project::ProjectEntryState::Dirty,
            (_, false) => cell_project::ProjectEntryState::Clean,
        };
        let root = ProjectEntryRef::Project { id: project_id };
        let mut entries = vec![ProjectEntrySnapshot {
            key: root.clone(),
            parent: None,
            display_name: manifest.name.clone(),
            relative_path: None,
            kind: ProjectEntryKind::ProjectRoot,
            state: root_state,
        }];
        let explicit = manifest
            .document_folder_paths()
            .map_err(|cause| error(ProjectSessionErrorCode::InvalidTarget, cause))?;
        let mut folders = std::collections::BTreeSet::new();
        let mut add_folders = |ancestors: &str, entries: &mut Vec<ProjectEntrySnapshot>| {
            let mut parent = root.clone();
            let mut prefix = String::new();
            for segment in ancestors.split('/') {
                if !prefix.is_empty() {
                    prefix.push('/');
                }
                prefix.push_str(segment);
                let folder = AssetPath::new(&prefix).map_err(|cause| {
                    error(ProjectSessionErrorCode::InvalidTarget, cause.to_string())
                })?;
                let key = ProjectEntryRef::Folder {
                    path: folder.clone(),
                };
                if folders.insert(folder.clone()) {
                    entries.push(ProjectEntrySnapshot {
                        key: key.clone(),
                        parent: Some(parent),
                        display_name: segment.to_owned(),
                        relative_path: Some(folder),
                        kind: ProjectEntryKind::Folder,
                        state: root_state,
                    });
                }
                parent = key;
            }
            Ok::<_, ProjectSessionPortError>(parent)
        };
        for folder in explicit {
            add_folders(folder.as_str(), &mut entries)?;
        }
        for record in self.records()?.assets.values() {
            let path = &record.path;
            let parent = match path.as_str().rsplit_once('/') {
                Some((ancestors, _)) => add_folders(ancestors, &mut entries)?,
                None => root.clone(),
            };
            let entry_state = if self.session.access_mode() == ProjectAccessMode::ReadOnly {
                cell_project::ProjectEntryState::ReadOnly
            } else if self.current(record.id).is_ok_and(|doc| doc.dirty) {
                cell_project::ProjectEntryState::Dirty
            } else {
                cell_project::ProjectEntryState::Clean
            };
            entries.push(ProjectEntrySnapshot {
                key: ProjectEntryRef::Asset { id: record.id },
                parent: Some(parent),
                display_name: record.display_name.clone(),
                relative_path: Some(path.clone()),
                kind: ProjectEntryKind::Asset {
                    asset_kind: record.kind.clone(),
                },
                state: entry_state,
            });
        }
        Ok(ProjectExplorerSnapshot {
            project_id,
            generation: state.author,
            entries,
        })
    }

    fn renamable_document_folders(
        &self,
    ) -> Result<std::collections::BTreeSet<String>, ProjectSessionPortError> {
        let mut folders = self
            .session
            .project_manifest(ProjectDocumentSource::Author)?
            .document_folder_paths()
            .map_err(|cause| error(ProjectSessionErrorCode::InvalidTarget, cause))?
            .into_iter()
            .map(|path| path.as_str().to_owned())
            .collect::<std::collections::BTreeSet<_>>();
        if !folders.is_empty() {
            for record in self.records()?.assets.values() {
                let path = record.path.as_str();
                for (separator, _) in path.match_indices('/') {
                    folders.remove(&path[..separator]);
                }
                if folders.is_empty() {
                    break;
                }
            }
        }
        Ok(folders)
    }

    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        self.session.authorize_project_view()?;
        Ok(ProjectHistoryState::default())
    }

    fn current_catalog(&self) -> Result<ResourceCatalog, ProjectSessionPortError> {
        let manifest = self
            .session
            .project_manifest(ProjectDocumentSource::Author)?;
        let mut catalog = ResourceCatalog::new(manifest.project_id, manifest.name);
        let records = self.records()?;
        if let Some(cause) = &records.catalog_error {
            return Err(cause.clone());
        }
        catalog.assets = records.assets.clone();
        catalog.revisions = records.revisions.clone();
        catalog.dependencies = records
            .import_outputs
            .values()
            .flatten()
            .filter(|edge| records.assets.contains_key(&edge.target))
            .cloned()
            .collect();
        Ok(catalog)
    }

    fn authorize_asset_views(
        &self,
        project: ProjectId,
        assets: &[AssetId],
        expected_revision: ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        self.exact_project(project, expected_revision)?;
        for asset in assets {
            self.session.authorize_asset_view(*asset)?;
        }
        let records = self.records()?;
        if assets
            .iter()
            .any(|asset| !records.assets.contains_key(asset))
        {
            return Err(error(ProjectSessionErrorCode::NotFound, "目录没有此资源"));
        }
        Ok(())
    }

    fn read_asset_metadata(
        &self,
        project: ProjectId,
        asset: AssetId,
        expected_revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, AuthorizedAssetEntry> {
        Box::pin(async move {
            self.exact_project(project, expected_revision)?;
            let asset = self
                .session
                .read_project_document_metadata(ProjectDocumentSource::Author, asset)
                .await?;
            self.exact_project(project, expected_revision)?;
            self.records()?.assets.insert(asset.id, asset.clone());
            Ok(asset_entry(asset))
        })
    }

    fn query_entrypoint(
        &self,
        query: ProjectEntrypointQuery,
    ) -> ProjectSessionFuture<'_, ProjectEntrypointView> {
        Box::pin(async move {
            self.exact_project(query.project, query.expected_revision)?;
            let manifest = self
                .session
                .project_manifest(ProjectDocumentSource::Author)?;
            let entry = if let Some(asset) = manifest.entrypoints.get(&query.role) {
                Some(asset_entry(
                    self.session
                        .read_project_document_metadata(ProjectDocumentSource::Author, *asset)
                        .await?,
                ))
            } else {
                None
            };
            self.exact_project(query.project, query.expected_revision)?;
            Ok(ProjectEntrypointView {
                project: query.project,
                project_revision: query.expected_revision,
                policy_generation: 0,
                entry,
                role: query.role,
                policy: None,
            })
        })
    }

    fn read_author_document(
        &self,
        request: ProjectAuthorDocumentRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
        self.session.read_execution_document(request, None, context)
    }

    fn read_resource_blob(
        &self,
        request: cell_project::ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectResourceBlob> {
        self.session.read_document_blob(request, context)
    }

    fn query_effective_capabilities(
        &self,
        query: cell_project::ProjectEffectiveCapabilitiesQuery,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectEffectiveCapabilities> {
        Box::pin(async move {
            use cell_project::{
                ProjectEffectiveAssetCreationCapability, ProjectEffectiveCapabilities,
                ProjectEffectiveCommandCapability, ProjectEffectiveOperationCapability,
            };
            let current = self.session.state()?;
            let author = ProjectRevision::new(current.author);
            let saved = ProjectRevision::new(current.saved_through);
            self.exact_project(query.project, author)?;
            if self.author_cursor()? != Some(query.expected_cursor)
                || (query.expected_revision != author && query.expected_revision != saved)
            {
                return Err(error(
                    ProjectSessionErrorCode::RevisionConflict,
                    "工程作者游标已变化",
                ));
            }

            let mut asset_creation = Vec::new();
            for kind in query.create_kinds {
                let failure = self.session.authorize_document_creation(&kind).err();
                let reason = match failure.as_ref().map(ProjectSessionPortError::code) {
                    None => None,
                    Some(ProjectSessionErrorCode::Unsupported) => Some("unsupported"),
                    Some(ProjectSessionErrorCode::ReadOnly) => Some("read_only"),
                    Some(ProjectSessionErrorCode::PermissionDenied) => Some("permission_denied"),
                    _ => return Err(failure.expect("failed capability")),
                };
                asset_creation.push(ProjectEffectiveAssetCreationCapability {
                    kind,
                    implemented: reason != Some("unsupported"),
                    authorized: failure.is_none(),
                    supported: failure.is_none(),
                    reason: reason.map(str::to_owned),
                });
            }
            let mut commands = Vec::new();
            let mut domain_operations = Vec::new();
            if let Some(asset) = query.asset {
                let document = self.exact(query.project, author, asset)?;
                let failure = self
                    .session
                    .authorize_document_edit(document.baseline)
                    .err();
                let reason = match failure.as_ref().map(ProjectSessionPortError::code) {
                    None => None,
                    Some(ProjectSessionErrorCode::ReadOnly) => Some("read_only"),
                    Some(ProjectSessionErrorCode::PermissionDenied) => Some("permission_denied"),
                    _ => return Err(failure.expect("failed capability")),
                };
                // Undo and Redo are document commands. History availability is
                // checked separately against the active document's live stacks.
                commands.extend(
                    ["undo", "redo"].map(|tag| ProjectEffectiveCommandCapability {
                        tag: tag.into(),
                        implemented: true,
                        authorized: failure.is_none(),
                        supported: failure.is_none(),
                        reason: reason.map(str::to_owned),
                    }),
                );
                let schema = self
                    .session
                    .query_projected_document(
                        document.baseline,
                        ProjectDomainQuery::new(asset),
                        ProjectDomainProjection {
                            include_schema: true,
                            schema_only: true,
                            max_bytes: 512 << 10,
                            ..Default::default()
                        },
                    )
                    .await?
                    .schema
                    .ok_or_else(unavailable)?;
                domain_operations.extend(schema.operations.into_iter().map(|operation| {
                    ProjectEffectiveOperationCapability {
                        operation: operation.action.operation.to_string(),
                        implemented: true,
                        authorized: failure.is_none(),
                        supported: failure.is_none(),
                        reason: reason.map(str::to_owned),
                    }
                }));
            }
            self.exact_project(query.project, author)?;
            Ok(ProjectEffectiveCapabilities {
                project: query.project,
                revision: query.expected_revision,
                cursor: query.expected_cursor,
                authority_profile: "document_project".into(),
                query_scope: if query.asset.is_some() {
                    "document"
                } else {
                    "project"
                }
                .into(),
                asset: query.asset,
                normal_project_ready: false,
                commands,
                domain_operations,
                asset_creation,
                settings_fields: Vec::new(),
                unchanged_settings_fields: Vec::new(),
                limitations: Vec::new(),
            })
        })
    }

    fn query_domain(
        &self,
        request: ProjectDomainQuery,
    ) -> ProjectSessionFuture<'_, ProjectDomainView> {
        Box::pin(async move {
            let current = self.current(request.asset)?;
            let state = self.session.state()?;
            let mut view = self
                .session
                .query_document(current.baseline, request)
                .await?;
            view.project_revision = ProjectRevision::new(state.saved_through);
            Ok(view)
        })
    }

    fn query_projected_domain(
        &self,
        request: ProjectDomainQuery,
        projection: ProjectDomainProjection,
    ) -> ProjectSessionFuture<'_, ProjectDomainProjectedView> {
        Box::pin(async move {
            let current = self.current(request.asset)?;
            let state = self.session.state()?;
            let mut view = self
                .session
                .query_projected_document(current.baseline, request, projection)
                .await?;
            view.project_revision = ProjectRevision::new(state.saved_through);
            Ok(view)
        })
    }
}

impl ProjectSessionAdapterPort for SelectedDocumentPort {
    fn register_domain_adapter(
        &self,
        _adapter: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        Err(unavailable())
    }

    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        Ok(self.session.registered_domain_names().len())
    }

    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        Ok(self.session.registered_domain_names())
    }
}

fn is_project_command(command: &ProjectCommand) -> bool {
    matches!(
        command,
        ProjectCommand::SaveAll
            | ProjectCommand::CreateAsset { .. }
            | ProjectCommand::CreateFolder { .. }
            | ProjectCommand::RenameEntry {
                target: ProjectEntryRef::Folder { .. },
                ..
            }
            | ProjectCommand::SetEntrypoint { .. }
    )
}

impl ProjectSessionCommandPort for SelectedDocumentPort {
    fn prepare_command(
        &self,
        command: ProjectCommand,
        _label: String,
        expected_revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, ProjectPreparedCommand> {
        Box::pin(async move {
            let command_id = SystemIdGenerator.generate();
            if is_project_command(&command) {
                return self
                    .session
                    .prepare_project_command(expected_revision, command_id, command)
                    .await;
            }
            let baseline = self.command_baseline(&command, expected_revision)?;
            self.session
                .prepare_document_command(baseline, command_id, command)
                .await
                .map(ProjectPreparedCommand::document)
        })
    }

    fn apply_prepared(
        &self,
        plan: ProjectPreparedCommand,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        Box::pin(async move {
            if plan.is_document_project_command() {
                let result = self.session.apply_prepared_project_command(plan).await?;
                self.project_created_entries(&result).await;
                return Ok(result);
            }
            let plan = plan.into_document().ok_or_else(|| {
                error(
                    ProjectSessionErrorCode::InvalidTarget,
                    "命令计划属于其他会话",
                )
            })?;
            let result = self
                .session
                .apply_prepared_document_command(plan)
                .await?
                .result;
            #[cfg(not(target_arch = "wasm32"))]
            if result.status == ProjectCommandStatus::AcceptedInSession
                && !self.first_edit_accepted.swap(true, Ordering::AcqRel)
            {
                super::saved_open::trace_stage(self.selected_at, "document_first_edit_accepted");
            }
            Ok(result)
        })
    }

    fn execute_command(
        &self,
        command: ProjectCommand,
        label: String,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        Box::pin(async move {
            self.execute_command_at_revision(command, label, self.current_project_revision()?)
                .await
        })
    }

    fn execute_command_at_revision(
        &self,
        command: ProjectCommand,
        label: String,
        revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        Box::pin(async move {
            if is_project_command(&command) {
                let result = self
                    .session
                    .execute_project_command(revision, SystemIdGenerator.generate(), command)
                    .await?;
                self.project_created_entries(&result).await;
                return Ok(result);
            }
            let plan = self.prepare_command(command, label, revision).await?;
            self.apply_prepared(plan).await
        })
    }
}

impl ProjectSessionExternalPort for SelectedDocumentPort {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        Box::pin(async { Err(unavailable()) })
    }
}
