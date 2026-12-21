//! Workbench adapter over the selected document's real Project authority.
//! Directory metadata and Saved raw-role inventories are disposable read projections.
use super::*;
use cell_project::{
    ProjectDocumentBaseline, ProjectDocumentBytes, ProjectDocumentSessionPort,
    ProjectDocumentSnapshot, ProjectDocumentSource, ProjectEditCursor, ProjectHistoryState,
};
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
        self.browser_state.browser_state_warnings
            .push_back(scene_port_outcome(error));
    }

    pub(crate) fn resource_trash(&self) -> Vec<cell_project::ProjectTrashItem> {
        self.session
            .as_ref()
            .and_then(|s| s.document_session())
            .and_then(|s| s.project_trash().ok())
            .unwrap_or_default()
    }

    pub(crate) fn resource_history(&self) -> Option<cell_project::ProjectResourceHistory> {
        let documents = self.session.as_ref()?.document_session()?;
        // A missing history must never fall through to the active document.
        Some(documents.project_resource_history().unwrap_or_default())
    }

    pub(crate) fn execute_resource_action(
        &mut self,
        command: ProjectCommand,
        label: String,
    ) -> ProjectControllerOutcome {
        let Some(session) = self.session.clone() else {
            return outcome("请先打开工程");
        };
        let Some(documents) = session.document_session() else {
            return outcome("当前工程不支持资源历史");
        };
        if !self.can_modify_project() {
            return outcome("资源操作暂不可用");
        }
        let expected = match documents.current_revision() {
            Ok(revision) => revision,
            Err(error) => return scene_port_outcome(error),
        };
        let pending = format!("{label}…");
        self.dispatch_task(
            move || async move {
                match session
                    .execute_command_at_revision(command, label.clone(), expected)
                    .await
                {
                    Ok(result) => ProjectTaskEvent::CommandCompleted {
                        result,
                        label,
                        effects: CommandCompletionEffects::default(),
                    },
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error)),
                }
            },
            pending,
        )
    }

    pub(super) fn active_document_history(&self) -> Option<ProjectHistoryState> {
        let session = self.session.as_ref()?.document_session()?;
        let history = self
            .workbench.active_document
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
        let Some((asset, _)) = self.workbench.active_document else {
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
        if self.document_recovery.publishing_for(&source)
            || state.recovery_synced < baseline.project_revision().value()
            || state.save_in_flight
        {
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

/// Saved previews use the same versioned Scene/Prefab closure as a published run.
/// The open directory can be empty or paged and cannot prove dependency versions.
pub(super) async fn saved_scene_projection(
    session: &dyn ProjectSessionPort,
    root: cell_3d::projection::ResourceVersion,
    kind: AssetKind,
    request: scene_editor::SceneSnapshotRequest,
    cache: Option<Arc<editor_resources::resource_cache::ResourceCache>>,
) -> Result<SceneResourceSnapshot, ProjectSessionPortError> {
    use crate::run_input::{RunReadPolicy, read_with_backoff, resolve_asset};
    use scene_editor::{SceneLoadPlan, SceneLoadStepBudget};

    let input = resolve_asset(
        session,
        root.asset,
        request.revision,
        RunReadPolicy::SavedPublished,
        Default::default(),
        request.context.clone(),
    )
    .await?;
    if input.project != request.project
        || input.project_revision != request.revision
        || input.root.asset != root.asset
        || input.root.pinned != Some(root.revision)
        || input
            .assets
            .get(&input.root)
            .is_none_or(|source| source.kind != kind || source.saved_revision != input.root.pinned)
    {
        return Err(error(
            ProjectSessionErrorCode::RevisionConflict,
            "场景或预设件的已保存版本已变化",
        ));
    }
    // SelectedDocumentPort rechecks view permissions against its directory. Seed
    // only these IDs. All content and floating resolutions remain pinned to Saved.
    for key in input.assets.keys() {
        read_with_backoff(&request.context, || {
            session.read_asset_metadata(request.project, key.asset, request.revision)
        })
        .await?;
    }
    let reader = crate::frozen_resource_input::FrozenResourceReader::build(
        &input, session, input.root, true,
    )?;
    let reader = RetryingSceneReadPort::new(&reader);
    let budget = SceneLoadStepBudget {
        max_payload_bytes: request.limits.max_resource_bytes,
        max_objects: scene_loading::DEFAULT_SCENE_LOAD_OBJECTS,
    };
    let mut plan = SceneLoadPlan::describe_with_reader(
        &reader,
        root.asset,
        request,
        cell_3d::display::ResourceDemand::FULL,
        cache,
    )
    .await?;
    while !plan.is_complete() {
        plan.step_with_reader_yield(&reader, budget, None, scene_loading::yield_scene_batch)
            .await?;
    }
    plan.into_complete_snapshot()
}

/// Saved asset snapshots (e.g. Model, Material) use the same versioned closure as
/// a published run. In document sessions, paged documents (such as Material) have
/// no raw-blob entry in the browser directory's `revisions` table, so direct
/// `AssetResourceSnapshot::load_with_cache` fails when resolving their owners.
pub(crate) async fn saved_asset_snapshot_with_hashes(
    session: &dyn ProjectSessionPort,
    root: cell_3d::projection::ResourceVersion,
    kind: AssetKind,
    request: scene_editor::SceneSnapshotRequest,
    previous: Option<&scene_editor::AssetResourceSnapshot>,
    demand: cell_3d::display::ResourceDemand,
    cache: Option<Arc<editor_resources::resource_cache::ResourceCache>>,
) -> Result<
    (
        scene_editor::AssetResourceSnapshot,
        BTreeMap<cell_3d::projection::ResourceVersion, db::BlobId>,
    ),
    ProjectSessionPortError,
> {
    use crate::run_input::{RunInputLimits, RunReadPolicy, read_with_backoff, resolve_asset};

    let run_limits = RunInputLimits {
        assets: request.limits.max_resources.clamp(1, 4096),
        document_bytes: request.limits.max_descriptor_bytes.clamp(1, 32 * 1024 * 1024),
        opaque_bytes: request.limits.max_resource_bytes.clamp(1, 128 * 1024 * 1024),
        total_bytes: request
            .limits
            .max_descriptor_bytes
            .saturating_add(request.limits.max_resource_bytes)
            .clamp(1, 128 * 1024 * 1024),
        ..Default::default()
    };
    let mut input = resolve_asset(
        session,
        root.asset,
        request.revision,
        RunReadPolicy::SavedPublished,
        run_limits,
        request.context.clone(),
    )
    .await?;
    if input.project != request.project
        || input.project_revision != request.revision
        || input.root.asset != root.asset
        || input.root.pinned != Some(root.revision)
        || input
            .assets
            .get(&input.root)
            .is_none_or(|source| source.kind != kind || source.saved_revision != input.root.pinned)
    {
        return Err(error(
            ProjectSessionErrorCode::RevisionConflict,
            "资源的已保存版本已变化",
        ));
    }
    // SelectedDocumentPort rechecks view permissions against its directory. Seed
    // only these IDs. All content and floating resolutions remain pinned to Saved.
    for key in input.assets.keys() {
        read_with_backoff(&request.context, || {
            session.read_asset_metadata(request.project, key.asset, request.revision)
        })
        .await?;
    }
    input.payload_bytes_limit = request.limits.max_resource_bytes;
    let reader = crate::frozen_resource_input::FrozenResourceReader::build(
        &input, session, input.root, true,
    )?;
    let hashes = reader
        .versions
        .iter()
        .map(|(&version, key)| (version, input.assets[key].fingerprint))
        .collect();
    let reader = RetryingSceneReadPort::new(&reader);
    let snapshot = scene_editor::AssetResourceSnapshot::load_with_reader(
        &reader, root, kind, request, previous, demand, cache,
    )
    .await?;
    Ok((snapshot, hashes))
}

pub(super) async fn saved_asset_snapshot(
    session: &dyn ProjectSessionPort,
    root: cell_3d::projection::ResourceVersion,
    kind: AssetKind,
    request: scene_editor::SceneSnapshotRequest,
    previous: Option<&scene_editor::AssetResourceSnapshot>,
    demand: cell_3d::display::ResourceDemand,
    cache: Option<Arc<editor_resources::resource_cache::ResourceCache>>,
) -> Result<scene_editor::AssetResourceSnapshot, ProjectSessionPortError> {
    saved_asset_snapshot_with_hashes(session, root, kind, request, previous, demand, cache)
        .await
        .map(|(snapshot, _)| snapshot)
}

pub(super) fn preview_projection_limits() -> cell_3d::projection::ProjectionLimits {
    cell_3d::projection::ProjectionLimits {
        max_document_entities: 1024,
        max_document_components: 4096,
        max_expanded_entities: 1024,
        max_depth: 128,
        max_draws: 2048,
        ..Default::default()
    }
}

/// Fast path for self-contained working documents only.
pub(super) fn standalone_scene_projection(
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
    if !source.working.referenced_assets().is_empty() {
        return Err(fail("带资源引用的场景或预设件需要完整依赖快照".into()));
    }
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
        preview_projection_limits()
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

pub(super) use cell_editor_host::document_port::{
    DirectoryBasis, DirectoryCache, DirectoryPage, SelectedDocumentPort, directory_basis,
    read_directory_page,
};

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn into_open_event(
    port: SelectedDocumentPort,
    main: Option<AssetId>,
    opened: impl FnOnce(ProjectSessionHandle) -> ProjectTaskEvent,
) -> ProjectTaskEvent {
    into_open_event_with_ui(port, main, None, opened)
}

pub(super) fn into_open_event_with_ui(
    port: SelectedDocumentPort,
    main: Option<AssetId>,
    preloaded_ui: Option<(
        cell_project::ProjectDocumentBaseline,
        Box<ui_editor::layout_document::LayoutDocument>,
    )>,
    opened: impl FnOnce(ProjectSessionHandle) -> ProjectTaskEvent,
) -> ProjectTaskEvent {
    let (session, directory) = port.into_handle();
    ProjectTaskEvent::DocumentProjectMounted {
        event: Box::new(opened(session)),
        directory,
        main,
        preloaded_ui,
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
                                self.browser_state.browser_state_warnings
                                    .push_back(outcome(message.clone()));
                            }
                            records.merge(page);
                            if state.complete {
                                records.assets.retain(|id, _| state.seen.contains(id));
                                records.retain_current_revisions();
                                records.catalog_error = None;
                            }
                            drop(records);
                            self.previews.images.invalidate_catalog_projection();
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

#[cfg(not(target_arch = "wasm32"))]
#[allow(dead_code)]
async fn mount_hydrated_v3_session(
    doc: cell_project::ProjectDocumentProjectHandle,
    path: Option<std::path::PathBuf>,
) -> Result<ProjectSessionHandle, cell_project::ProjectStoreError> {
    let port = SelectedDocumentPort::mount(doc.clone(), None, path, std::time::Instant::now())
        .map_err(|e| {
            cell_project::ProjectStoreError::provider_with_code(
                cell_project::ProjectStoreErrorCode::Internal,
                "mount v3 project",
                e,
            )
        })?;
    let (session, directory) = port.into_handle();
    let mut after = None;
    loop {
        let page = read_directory_page(
            doc.as_ref(),
            ProjectDocumentSource::Author,
            after,
            &directory,
        )
        .await
        .map_err(|e| {
            cell_project::ProjectStoreError::provider_with_code(
                cell_project::ProjectStoreErrorCode::Internal,
                "read v3 directory",
                e,
            )
        })?;
        after = page.list.next_after;
        if let Ok(mut records) = directory.lock() {
            records.merge(page);
            if after.is_none() {
                records.retain_current_revisions();
                records.catalog_error = None;
            }
        }
        if after.is_none() {
            break;
        }
    }
    Ok(session)
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(dead_code)]
pub(crate) async fn create_v3_session(
    provider: &dyn cell_project::ProjectStoreProvider,
    request: cell_project::ProjectCreateRequest,
) -> Result<ProjectSessionHandle, cell_project::ProjectStoreError> {
    let _ = crate::session_api::configure_product_provider(provider);
    let path = match &request.locator {
        Some(cell_project::ProjectLocator::DesktopPath(path)) => Some(path.clone()),
        _ => None,
    };
    let doc = cell_project::ProjectLifecycleCommands::trusted_local(provider)
        .create_document_project(
            request,
            cell_project::ProjectDocumentInitialState {
                main: None,
                assets: Vec::new(),
            },
        )
        .await?;
    mount_hydrated_v3_session(doc, path).await
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(dead_code)]
pub(crate) async fn open_v3_session(
    provider: &dyn cell_project::ProjectStoreProvider,
    locator: cell_project::ProjectLocator,
    access: cell_project::ProjectAccessMode,
) -> Result<ProjectSessionHandle, cell_project::ProjectStoreError> {
    let _ = crate::session_api::configure_product_provider(provider);
    let path = match &locator {
        cell_project::ProjectLocator::DesktopPath(path) => Some(path.clone()),
        _ => None,
    };
    let doc = provider.open_document_project(locator, access).await?;
    mount_hydrated_v3_session(doc, path).await
}
