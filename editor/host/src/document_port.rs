//! Headless document-project session port adapter shared by GUI and CLI Hosts.
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    AuthorizedAssetEntry, ProjectAccessMode, ProjectAuthorDocument, ProjectAuthorDocumentRequest,
    ProjectCommand, ProjectCommandResult, ProjectCommandStatus, ProjectDocumentBaseline,
    ProjectDocumentList, ProjectDocumentProjectHandle, ProjectDocumentSessionPort,
    ProjectDocumentSnapshot, ProjectDocumentSource, ProjectDomainAdapter,
    ProjectDomainProjectedView, ProjectDomainProjection, ProjectDomainQuery, ProjectDomainView,
    ProjectEditCursor, ProjectEntryKind, ProjectEntryRef, ProjectEntrySnapshot,
    ProjectEntrypointQuery, ProjectEntrypointView, ProjectExplorerSnapshot, ProjectHistoryState,
    ProjectPreparedCommand, ProjectResourceBlobRequest, ProjectRevision, ProjectSessionAdapterPort,
    ProjectSessionCommandPort, ProjectSessionErrorCode, ProjectSessionExternalPort,
    ProjectSessionFuture, ProjectSessionHandle, ProjectSessionPortError, ProjectSessionQueryPort,
};
use cell_storage::OperationContext;
use db::{
    AssetId, AssetKind, AssetPath, AssetRecord, AssetRevisionId, ProjectId, ProjectManifest,
    ResourceCatalog,
};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::Ordering;
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};
use web_time::Instant;

pub mod preview_directory;
pub use preview_directory::{DirectoryBasis, DirectoryPage, directory_basis, read_directory_page};

pub type DirectoryCache = Arc<Mutex<DirectoryRecords>>;

#[derive(Default)]
pub struct DirectoryRecords {
    pub assets: BTreeMap<AssetId, AssetRecord>,
    pub revisions: BTreeMap<AssetRevisionId, db::AssetRevision>,
    pub import_outputs: BTreeMap<AssetRevisionId, Vec<db::DependencyEdge>>,
    pub catalog_error: Option<ProjectSessionPortError>,
    package_basis: Option<(DirectoryBasis, ProjectDocumentSource)>,
    package_complete: bool,
    package_has_inaccessible_assets: bool,
}

impl DirectoryRecords {
    fn apply_entry_changes(&mut self, changes: &[cell_project::ProjectChange]) {
        use cell_project::ProjectChange::{EntryMoved, EntryRemoved, EntryRenamed};
        for change in changes {
            match change {
                EntryRenamed { target, after, .. } => {
                    let (old, asset) = match target {
                        ProjectEntryRef::Folder { path } => (path.clone(), None),
                        ProjectEntryRef::Asset { id } => {
                            let Some(record) = self.assets.get(id) else { continue };
                            (record.path.clone(), Some(*id))
                        }
                        ProjectEntryRef::Project { .. } => continue,
                    };
                    let new = old.as_str().rsplit_once('/').map_or_else(|| after.clone(), |(parent,_)| format!("{parent}/{after}"));
                    if let Some(id) = asset {
                        if let Some(record) = self.assets.get_mut(&id) && let Ok(path) = AssetPath::new(new) {
                            record.path = path;
                            record.display_name = after.clone();
                        }
                    } else {
                        let prefix = format!("{}/", old.as_str());
                        for record in self.assets.values_mut() {
                            if let Some(suffix) = record.path.as_str().strip_prefix(&prefix)
                                && let Ok(path) = AssetPath::new(format!("{new}/{suffix}")) {
                                record.path = path;
                            }
                        }
                    }
                }
                EntryMoved {
                    target,
                    before_parent,
                    after_parent: Some(destination),
                } => {
                    let parent = match destination {
                        ProjectEntryRef::Project { .. } => None,
                        ProjectEntryRef::Folder { path } => Some(path.as_str()),
                        ProjectEntryRef::Asset { .. } => continue,
                    };
                    let join = |leaf: &str| {
                        parent.map_or_else(|| leaf.to_owned(), |path| format!("{path}/{leaf}"))
                    };
                    match target {
                        ProjectEntryRef::Asset { id } => {
                            let Some(record) = self.assets.get_mut(id) else { continue };
                            let (old_parent, leaf) = record
                                .path
                                .as_str()
                                .rsplit_once('/')
                                .map_or((None, record.path.as_str()), |(path, leaf)| {
                                    (Some(path), leaf)
                                });
                            let matches_old_parent = match before_parent {
                                Some(ProjectEntryRef::Project { .. }) => old_parent.is_none(),
                                Some(ProjectEntryRef::Folder { path }) => {
                                    old_parent == Some(path.as_str())
                                }
                                _ => false,
                            };
                            if matches_old_parent && let Ok(path) = AssetPath::new(join(leaf)) {
                                record.path = path;
                            }
                        }
                        ProjectEntryRef::Folder { path } => {
                            let old = path.as_str();
                            let leaf = old.rsplit_once('/').map_or(old, |(_, leaf)| leaf);
                            let new_root = join(leaf);
                            // One folder move describes the whole active subtree. Match a
                            // path-component prefix, not a sibling such as "Folder Backup".
                            let prefix = format!("{old}/");
                            for record in self.assets.values_mut() {
                                if let Some(suffix) = record.path.as_str().strip_prefix(&prefix)
                                    && let Ok(path) = AssetPath::new(format!("{new_root}/{suffix}"))
                                {
                                    record.path = path;
                                }
                            }
                        }
                        ProjectEntryRef::Project { .. } => {}
                    }
                }
                EntryRemoved { target: ProjectEntryRef::Asset { id } } => { self.assets.remove(id); }
                EntryRemoved { target: ProjectEntryRef::Folder { path } } => {
                    let prefix = format!("{}/", path.as_str());
                    self.assets.retain(|_, record| !record.path.as_str().starts_with(&prefix));
                }
                _ => {}
            }
        }
        self.retain_current_revisions();
    }

    pub fn merge(&mut self, page: DirectoryPage) {
        let basis = (page.basis, page.source);
        if self.package_basis != Some(basis) {
            self.package_basis = Some(basis);
            self.package_has_inaccessible_assets = false;
        }
        self.package_complete = page.list.next_after.is_none();
        self.package_has_inaccessible_assets |= page.list.has_inaccessible_assets;
        for asset in page.list.assets {
            self.assets.insert(asset.id, asset);
        }
        self.import_outputs.extend(page.import_outputs);
        self.revisions
            .extend(page.revisions.into_iter().map(|record| (record.id, record)));
    }
    pub fn retain_current_revisions(&mut self) {
        self.revisions.retain(|id, revision| {
            self.assets
                .get(&revision.asset_id)
                .is_some_and(|asset| asset.current_revision == Some(*id))
        });
        self.import_outputs
            .retain(|id, _| self.revisions.contains_key(id));
    }
}

pub fn error(code: ProjectSessionErrorCode, message: impl Into<String>) -> ProjectSessionPortError {
    ProjectSessionPortError::new(code, "selected document", message)
}

pub fn unavailable() -> ProjectSessionPortError {
    error(
        ProjectSessionErrorCode::Unsupported,
        "此命令未接入当前文档工程",
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn trace_stage(started: Instant, stage: &str) {
    log::debug!(
        target: "cell_document_open",
        "{stage} elapsed_ms={:.3}",
        started.elapsed().as_secs_f64() * 1000.0
    );
}

pub async fn mount_headless_document_port(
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

pub fn mount_selected_document_port(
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

pub struct SelectedDocumentPort {
    session: ProjectDocumentProjectHandle,
    directory: DirectoryCache,
    path: Option<PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    selected_at: Instant,
    #[cfg(not(target_arch = "wasm32"))]
    first_edit_accepted: std::sync::atomic::AtomicBool,
}

impl SelectedDocumentPort {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new(
        session: ProjectDocumentProjectHandle,
        snapshot: &ProjectDocumentSnapshot,
        path: PathBuf,
        selected_at: Instant,
    ) -> Result<Self, ProjectSessionPortError> {
        Self::mount(session, Some(snapshot), Some(path), selected_at)
    }

    pub fn mount(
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

    pub fn into_handle(self) -> (ProjectSessionHandle, DirectoryCache) {
        let directory = self.directory.clone();
        #[cfg(not(target_arch = "wasm32"))]
        let session = Arc::new(self);
        #[cfg(target_arch = "wasm32")]
        let session = std::rc::Rc::new(self);
        (session, directory)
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

    async fn resolve_command_baseline(
        &self,
        command: &ProjectCommand,
        revision: ProjectRevision,
    ) -> Result<ProjectDocumentBaseline, ProjectSessionPortError> {
        let asset = match command {
            ProjectCommand::ApplySemanticAction { asset, .. } => *asset,
            _ => return Err(unavailable()),
        };
        self.exact_project(self.manifest().project_id, revision)?;
        let snapshot = match self.current(asset) {
            Ok(snapshot) if snapshot.baseline.project_revision() == revision => snapshot,
            _ => self.session.open_document(asset).await?,
        };
        if snapshot.baseline.project_revision() != revision {
            return Err(error(
                ProjectSessionErrorCode::RevisionConflict,
                "工程版本已变化",
            ));
        }
        self.session.authorize_document_view(snapshot.baseline)?;
        Ok(snapshot.baseline)
    }

    async fn query_assets_for_source(
        &self,
        source: ProjectDocumentSource,
        request: cell_project::ProjectAssetQuery,
    ) -> Result<cell_project::ProjectAssetPage, ProjectSessionPortError> {
        if request.schema_version != cell_project::ASSET_QUERY_SCHEMA_VERSION {
            return Err(error(
                ProjectSessionErrorCode::Unsupported,
                "asset query protocol is unsupported",
            ));
        }
        let current_revision = self.session.current_revision()?;
        let revision = request.expected_revision.unwrap_or(current_revision);
        self.exact_project(request.project, revision)?;
        if request.limit == 0 || request.limit > cell_project::ASSET_QUERY_MAX_LIMIT {
            return Err(error(
                ProjectSessionErrorCode::BudgetExceeded,
                "asset query limit out of range",
            ));
        }
        let mut after: Option<AssetId> = match request.cursor.as_deref() {
            None => None,
            Some(raw) => Some(raw.parse::<AssetId>().map_err(|_| {
                error(
                    ProjectSessionErrorCode::InvalidRequest,
                    "invalid asset query cursor",
                )
            })?),
        };
        let target_limit = request.limit as usize;
        let mut assets = Vec::new();
        let mut next_cursor = None;
        loop {
            // list_project_documents accepts at most 128 entries per read.
            // A larger asset page can span several reads, including the lookahead.
            let batch_limit = (target_limit.saturating_sub(assets.len()) + 1).min(128);
            let list = self
                .session
                .list_project_documents(source, after, batch_limit)
                .await?;
            for record in list.assets {
                if !request.kinds.is_empty() && !request.kinds.contains(&record.kind) {
                    continue;
                }
                if assets.len() == target_limit {
                    next_cursor = assets
                        .last()
                        .map(|entry: &AuthorizedAssetEntry| entry.asset.to_string());
                    break;
                }
                assets.push(asset_entry(record));
            }
            if next_cursor.is_some() {
                break;
            }
            match list.next_after {
                Some(next) => after = Some(next),
                None => break,
            }
        }
        self.exact_project(request.project, revision)?;
        Ok(cell_project::ProjectAssetPage {
            schema_version: cell_project::ASSET_QUERY_SCHEMA_VERSION,
            project: request.project,
            project_revision: revision,
            assets,
            next_cursor,
        })
    }

    fn records(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, DirectoryRecords>, ProjectSessionPortError> {
        self.directory
            .lock()
            .map_err(|_| error(ProjectSessionErrorCode::Internal, "项目目录读取失败"))
    }

    fn exact_package_catalog_records(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, DirectoryRecords>, ProjectSessionPortError> {
        self.session.authorize_project_view()?;
        let state = self.session.state()?;
        let expected = (ProjectRevision::new(state.author), state.saved_through);
        let records = self.records()?;
        if let Some(cause) = &records.catalog_error {
            return Err(cause.clone());
        }
        if !records.package_complete
            || !records.package_basis.is_some_and(|(basis, source)| {
                basis == expected && (source == ProjectDocumentSource::Author || !state.dirty)
            })
        {
            return Err(error(ProjectSessionErrorCode::Busy, "资源包目录索引尚未到达当前版本"));
        }
        Ok(records)
    }

    async fn project_entry_changes(&self, result: &ProjectCommandResult) {
        if !matches!(
            result.status,
            ProjectCommandStatus::AcceptedInSession | ProjectCommandStatus::Applied
        ) {
            return;
        }
        if result.diff.changes.iter().any(|change| matches!(change,
            cell_project::ProjectChange::EntryRemoved { .. }
                | cell_project::ProjectChange::EntryRenamed { .. }
                | cell_project::ProjectChange::EntryMoved { .. }))
            && let Ok(mut records) = self.records()
            && self.exact_project(self.manifest().project_id, result.revision).is_ok()
        {
            records.apply_entry_changes(&result.diff.changes);
        }
        for change in &result.diff.changes {
            let asset_id = match change {
                cell_project::ProjectChange::EntryCreated { entry } => match entry.key {
                    ProjectEntryRef::Asset { id } => Some(id),
                    _ => None,
                },
                // Display labels of imported assets need not equal path basenames.
                cell_project::ProjectChange::EntryRenamed {
                    target: ProjectEntryRef::Asset { id },
                    ..
                } => Some(*id),
                cell_project::ProjectChange::AssetRevisionChanged { asset, .. } => Some(*asset),
                _ => None,
            };
            if let Some(id) = asset_id {
                // Seed or refresh this entry so browser refresh can show it immediately.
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
        if self.access_mode()? == ProjectAccessMode::ReadOnly { return Ok(Default::default()); }
        Ok(self.current_explorer_snapshot()?.entries.into_iter().filter_map(|entry| match entry.key {
            ProjectEntryRef::Folder { path } => Some(path.as_str().to_owned()),
            _ => None,
        }).collect())
    }

    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        self.session.authorize_project_view()?;
        Ok(self.session.project_resource_history()?.state)
    }

    fn current_catalog(&self) -> Result<ResourceCatalog, ProjectSessionPortError> {
        let manifest = self
            .session
            .project_manifest(ProjectDocumentSource::Author)?;
        let mut catalog = ResourceCatalog::new(manifest.project_id, manifest.name);
        // Reading a projection must not advance the author's timestamps.
        catalog.created_at = manifest.created_at;
        catalog.updated_at = manifest.updated_at;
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
            // The document port uses the product's fixed policy. A missing
            // main document does not mean that the role itself is unknown.
            let main = crate::session_api::main_entrypoint_policy();
            Ok(ProjectEntrypointView {
                project: query.project,
                project_revision: query.expected_revision,
                policy_generation: 0,
                entry,
                policy: (query.role == main.role).then_some(main),
                role: query.role,
            })
        })
    }

    fn capture_resource_package_source(
        &self,
        project: ProjectId,
        revision: ProjectRevision,
        cursor: Option<ProjectEditCursor>,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, cell_project::ResourcePackageSourceHead> {
        self.session
            .capture_portable_package_source(project, revision, cursor, context)
    }

    fn verify_resource_package_source(
        &self,
        source: &cell_project::ResourcePackageSourceEvidence,
    ) -> Result<(), ProjectSessionPortError> {
        self.session.verify_portable_package_source(source)
    }

    fn resource_package_catalog(
        &self,
        selection: &[ProjectEntryRef],
    ) -> Result<ResourceCatalog, ProjectSessionPortError> {
        let records = self.exact_package_catalog_records()?;
        if records.package_has_inaccessible_assets
            && selection.iter().any(|entry| !matches!(entry, ProjectEntryRef::Asset { .. }))
        {
            return Err(error(
                ProjectSessionErrorCode::PermissionDenied,
                "当前权限无法核实完整目录，未导出资源包",
            ));
        }
        drop(records);
        self.current_catalog()
    }

    fn resource_package_companions(
        &self,
        assets: &[AssetId],
        revision: ProjectRevision,
    ) -> Result<Vec<AssetId>, ProjectSessionPortError> {
        use std::collections::BTreeSet;
        use cell_project::IMPORT_GRAPH_ASSETS;
        self.exact_project(self.manifest().project_id, revision)?;
        if assets.len() > IMPORT_GRAPH_ASSETS {
            return Err(error(ProjectSessionErrorCode::BudgetExceeded, "资源包对象过多"));
        }
        for asset in assets {
            self.session.authorize_asset_view(*asset)?;
        }
        let records = self.exact_package_catalog_records()?;
        let selected = assets.iter().copied().collect::<BTreeSet<_>>();
        let models = assets.iter().filter_map(|asset| {
            records.assets.get(asset).filter(|record| record.kind == AssetKind::Model)
                .map(|_| *asset)
        }).collect::<BTreeSet<_>>();
        if models.is_empty() {
            return Ok(Vec::new());
        }
        if records.package_has_inaccessible_assets {
            return Err(error(
                ProjectSessionErrorCode::PermissionDenied,
                "当前权限无法核实模型的全部导入记录，未导出资源包",
            ));
        }
        let mut companions = BTreeSet::new();
        let mut scanned = 0usize;
        for record in records.assets.values().filter(|record| {
            matches!(&record.kind, AssetKind::Custom(kind) if kind == cell_3d::import_record::IMPORT_RECORD_KIND)
        }) {
            if selected.contains(&record.id) {
                continue;
            }
            let edges = record.current_revision.and_then(|revision| records.import_outputs.get(&revision))
                .ok_or_else(|| error(ProjectSessionErrorCode::InvalidTarget, "无法核实模型导入记录的完整引用"))?;
            scanned = scanned.saturating_add(edges.len());
            if scanned > 1_000_000 {
                return Err(error(ProjectSessionErrorCode::BudgetExceeded, "资源包依赖过多"));
            }
            if edges.iter().any(|edge| models.contains(&edge.target)) {
                self.session.authorize_asset_view(record.id)?;
                companions.insert(record.id);
                if selected.len() + companions.len() > IMPORT_GRAPH_ASSETS {
                    return Err(error(ProjectSessionErrorCode::BudgetExceeded, "资源包依赖过多"));
                }
            }
        }
        Ok(companions.into_iter().collect())
    }

    fn read_resource_package_blob(
        &self,
        request: cell_project::ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectResourceBlob> {
        Box::pin(async move {
            let failed_raw = match self.session.read_document_blob(request.clone(), context.clone()).await {
                Ok(blob) => return Ok(blob),
                Err(cause) if cause.code() == ProjectSessionErrorCode::NotFound
                    && request.role == "content" => cause,
                Err(cause) => return Err(cause),
            };
            let revision = request.expected_project_revision.ok_or_else(|| {
                error(ProjectSessionErrorCode::InvalidTarget, "资源包读取缺少确切工程版本")
            })?;
            // Initialization can store the sole Saved content in a role-0
            // group without a raw manifest. Never fall back for a real raw
            // inventory whose payload is missing or for a secondary role.
            if self.session.raw_document_blob_manifest(
                request.project, request.asset, request.revision, revision, context.clone(),
            ).await?.is_some() {
                return Err(failed_raw);
            }
            let saved = self.read_saved_author_document(
                cell_project::ProjectSavedAuthorDocumentRequest {
                    project: request.project,
                    asset: request.asset,
                    revision: request.revision,
                    expected_project_revision: revision,
                    max_bytes: request.max_bytes,
                },
                context,
            ).await?;
            Ok(cell_project::ProjectResourceBlob {
                project: saved.project,
                project_revision: saved.project_revision,
                asset: saved.asset,
                revision: saved.revision,
                role: request.role,
                blob: saved.hash,
                bytes: saved.bytes,
            })
        })
    }

    fn read_resource_package_revision(
        &self,
        project: ProjectId,
        asset: AssetId,
        revision: AssetRevisionId,
        expected_project_revision: ProjectRevision,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, db::AssetRevision> {
        Box::pin(async move {
            self.exact_project(project, expected_project_revision)?;
            self.session.authorize_asset_view(asset)?;
            let blobs = match self.session.raw_document_blob_manifest(
                project, asset, revision, expected_project_revision, context.clone(),
            ).await? {
                Some(blobs) => blobs,
                None => {
                    let saved = self.read_saved_author_document(
                        cell_project::ProjectSavedAuthorDocumentRequest {
                            project, asset, revision, expected_project_revision,
                            max_bytes: cell_project::IMPORT_DESCRIPTOR_BYTES as u64,
                        }, context,
                    ).await?;
                    vec![db::BlobReference {
                        role: "content".into(), blob: saved.hash, len: saved.bytes.len() as u64,
                    }]
                }
            };
            let asset_record = self.session
                .read_project_document_metadata(ProjectDocumentSource::Author, asset)
                .await?;
            self.exact_project(project, expected_project_revision)?;
            Ok(db::AssetRevision {
                id: revision,
                asset_id: asset,
                parent: None,
                // The package only uses this identity and its authenticated roles.
                author: cell_permission::PrincipalId::from_raw(project.into_raw()),
                created_at: asset_record.updated_at,
                message: String::new(),
                blobs,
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

    fn read_saved_author_document(
        &self,
        request: cell_project::ProjectSavedAuthorDocumentRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectSavedAuthorDocument> {
        Box::pin(async move {
            let cell_project::ProjectSavedAuthorDocumentRequest {
                project,
                asset,
                revision,
                expected_project_revision,
                max_bytes,
            } = request;
            // Metadata also seeds the entry for the synchronous authorization
            // recheck. Only a pinned read can supply the immutable body.
            let metadata = self
                .read_asset_metadata(project, asset, expected_project_revision)
                .await?;
            let source = self
                .session
                .read_execution_document(
                    ProjectAuthorDocumentRequest {
                        project,
                        asset,
                        expected_project_revision,
                        max_bytes,
                    },
                    Some(revision),
                    context,
                )
                .await?;
            if source.asset != asset
                || source.project != project
                || source.project_revision != expected_project_revision
                || source.saved_revision != Some(revision)
                || source.document.dirty
            {
                return Err(error(
                    ProjectSessionErrorCode::RevisionConflict,
                    "保存版本与请求不匹配",
                ));
            }
            let bytes = source.document.bytes.to_vec();
            Ok(cell_project::ProjectSavedAuthorDocument {
                project,
                asset,
                revision,
                project_revision: source.project_revision,
                kind: metadata.kind,
                hash: db::BlobId::for_bytes(&bytes),
                bytes,
                references: source.references,
            })
        })
    }

    fn read_resource_blob(
        &self,
        request: cell_project::ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectResourceBlob> {
        self.session.read_document_blob(request, context)
    }

    fn query_assets(
        &self,
        request: cell_project::ProjectAssetQuery,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectAssetPage> {
        Box::pin(async move {
            self.query_assets_for_source(ProjectDocumentSource::Author, request)
                .await
        })
    }

    fn query_saved_assets(
        &self,
        request: cell_project::ProjectAssetQuery,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectAssetPage> {
        Box::pin(async move {
            self.query_assets_for_source(ProjectDocumentSource::Saved, request)
                .await
        })
    }

    fn read_saved_publication_blob(
        &self,
        request: cell_project::ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectResourceBlob> {
        self.session.read_document_blob(request, context)
    }

    fn query_project_settings(
        &self,
        query: cell_project::ProjectSettingsQuery,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectSettingsView> {
        Box::pin(async move {
            self.exact_project(query.project, query.expected_revision)?;
            let manifest = self
                .session
                .project_manifest(ProjectDocumentSource::Author)?;
            let settings = manifest.settings();
            let manifest_bytes = serde_json::to_vec(&settings)
                .map_err(|cause| error(ProjectSessionErrorCode::Internal, cause.to_string()))?;
            self.exact_project(query.project, query.expected_revision)?;
            Ok(cell_project::ProjectSettingsView {
                project: query.project,
                revision: query.expected_revision,
                settings,
                read_only: self.session.access_mode() != ProjectAccessMode::Writable,
                manifest_hash: db::BlobId::for_bytes(&manifest_bytes),
                external_settings: None,
            })
        })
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
                let document = match self.exact(query.project, author, asset) {
                    Ok(document) => document,
                    Err(_) => {
                        let opened = self.session.open_document(asset).await?;
                        self.session.authorize_document_view(opened.baseline)?;
                        opened
                    }
                };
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
                commands.extend(["apply_semantic_action", "undo", "redo"].map(|tag| {
                    ProjectEffectiveCommandCapability {
                        tag: tag.into(),
                        implemented: true,
                        authorized: failure.is_none(),
                        supported: failure.is_none(),
                        reason: reason.map(str::to_owned),
                    }
                }));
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
            } else {
                let writable = self.session.access_mode() == ProjectAccessMode::Writable;
                let reason = (!writable).then(|| "read_only".to_owned());
                commands.extend(
                    [
                        "save_all",
                        "create_asset",
                        "create_folder",
                        "rename_entry",
                        "move_entries",
                        "duplicate_assets",
                        "undo",
                        "redo",
                        "delete_entries",
                        "restore_entries",
                        "restore_resource_batch",
                        "purge_resource_batch",
                        "set_entrypoint",
                        "update_project_settings",
                        "replace_asset_content",
                        "apply_semantic_action",
                    ]
                    .map(|tag| ProjectEffectiveCommandCapability {
                        tag: tag.into(),
                        implemented: true,
                        authorized: writable,
                        supported: writable,
                        reason: reason.clone(),
                    }),
                );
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
                normal_project_ready: true,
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
            let current = match self.current(request.asset) {
                Ok(snapshot) => snapshot,
                Err(_) => self.session.open_document(request.asset).await?,
            };
            let state = self.session.state()?;
            let mut view = self
                .session
                .query_document(current.baseline, request)
                .await?;
            view.project_revision = ProjectRevision::new(state.author);
            Ok(view)
        })
    }

    fn query_saved_domain(
        &self,
        request: ProjectDomainQuery,
    ) -> ProjectSessionFuture<'_, ProjectDomainView> {
        Box::pin(async move {
            let saved = self.session.open_saved_document(request.asset).await?;
            self.session.recheck_saved_document(saved.baseline).await?;
            let state = self.session.state()?;
            let mut view = self.session.query_document(saved.baseline, request).await?;
            view.project_revision = ProjectRevision::new(state.author);
            Ok(view)
        })
    }

    fn query_projected_domain(
        &self,
        request: ProjectDomainQuery,
        projection: ProjectDomainProjection,
    ) -> ProjectSessionFuture<'_, ProjectDomainProjectedView> {
        Box::pin(async move {
            let current = match self.current(request.asset) {
                Ok(snapshot) => snapshot,
                Err(_) => self.session.open_document(request.asset).await?,
            };
            let state = self.session.state()?;
            let mut view = self
                .session
                .query_projected_document(current.baseline, request, projection)
                .await?;
            view.project_revision = ProjectRevision::new(state.author);
            Ok(view)
        })
    }

    fn query_saved_projected_domain(
        &self,
        request: ProjectDomainQuery,
        projection: ProjectDomainProjection,
    ) -> ProjectSessionFuture<'_, ProjectDomainProjectedView> {
        Box::pin(async move {
            let saved = self.session.open_saved_document(request.asset).await?;
            self.session.recheck_saved_document(saved.baseline).await?;
            let state = self.session.state()?;
            let mut view = self
                .session
                .query_projected_document(saved.baseline, request, projection)
                .await?;
            view.project_revision = ProjectRevision::new(state.author);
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
            | ProjectCommand::RenameEntry { .. }
            | ProjectCommand::Undo
            | ProjectCommand::Redo
            | ProjectCommand::MoveEntries { .. }
            | ProjectCommand::DeleteEntries { .. }
            | ProjectCommand::RestoreEntries { .. }
            | ProjectCommand::RestoreResourceBatch { .. }
            | ProjectCommand::PurgeResourceBatch { .. }
            | ProjectCommand::SetEntrypoint { .. }
            | ProjectCommand::UpdateProjectSettings { .. }
            | ProjectCommand::ReplaceAssetContent { .. }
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
            if let ProjectCommand::DuplicateAssets {
                assets,
                destination,
            } = command
            {
                return self
                    .session
                    .prepare_asset_copy(self, assets, destination, expected_revision, command_id)
                    .await;
            }
            if is_project_command(&command) {
                return self
                    .session
                    .prepare_project_command(expected_revision, command_id, command)
                    .await;
            }
            let baseline = self
                .resolve_command_baseline(&command, expected_revision)
                .await?;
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
            if let Some(ticket) = plan.document_project_result_ticket() {
                // Before dispatch a stale plan is a definite conflict. Once apply
                // starts, use its original ticket even if the revision has moved.
                self.exact_project(ticket.project, ticket.expected_revision)?;
                let result = self.session.apply_prepared_project_command(plan).await;
                let result = crate::session_api::resolve_document_result(
                    self.session.as_ref(),
                    &ticket,
                    result,
                )
                .await
                .map_err(|failure| match failure.ticket {
                    None => failure.error,
                    Some(ticket) => ProjectSessionPortError::new(
                        ProjectSessionErrorCode::RecoveryRequired,
                        "apply document project command",
                        format!(
                            "{}；请按原票据查询结果：{}",
                            failure.error,
                            serde_json::to_string(&ticket).expect("typed result ticket")
                        ),
                    ),
                })?;
                self.project_entry_changes(&result).await;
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
                trace_stage(self.selected_at, "document_first_edit_accepted");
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
                self.project_entry_changes(&result).await;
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

#[cfg(test)]
mod directory_move_tests {
    use super::*;
    use cell_project::ProjectChange;

    fn folder(path: &str) -> ProjectEntryRef {
        ProjectEntryRef::Folder {
            path: AssetPath::new(path).unwrap(),
        }
    }

    fn record(directory: &mut DirectoryRecords, path: &str) -> AssetId {
        let id = SystemIdGenerator.generate();
        let timestamp = std::time::SystemTime::UNIX_EPOCH.into();
        directory.assets.insert(
            id,
            AssetRecord {
                id,
                kind: AssetKind::Model,
                path: AssetPath::new(path).unwrap(),
                display_name: "User-visible title".into(),
                tags: Default::default(),
                current_revision: Some(SystemIdGenerator.generate()),
                created_at: timestamp,
                updated_at: timestamp,
            },
        );
        id
    }

    #[test]
    fn moving_a_resource_to_root_keeps_its_identity_and_rejects_a_stale_projection() {
        let mut directory = DirectoryRecords::default();
        let id = record(&mut directory, "old/engine.model");
        let before = directory.assets[&id].clone();
        let root = ProjectEntryRef::Project {
            id: SystemIdGenerator.generate(),
        };
        let change = |source| ProjectChange::EntryMoved {
            target: ProjectEntryRef::Asset { id },
            before_parent: Some(source),
            after_parent: Some(root.clone()),
        };
        directory.apply_entry_changes(&[change(folder("unrelated"))]);
        assert_eq!(directory.assets[&id], before);
        directory.apply_entry_changes(&[change(folder("old")), change(folder("old"))]);
        let mut expected = before;
        expected.path = AssetPath::new("engine.model").unwrap();
        assert_eq!(directory.assets[&id], expected);
    }

    #[test]
    fn moving_a_folder_rewrites_exact_descendant_paths_without_affecting_a_sibling() {
        let mut directory = DirectoryRecords::default();
        let child = record(&mut directory, "before/Group/nested/engine.model");
        let sibling = record(&mut directory, "before/Group backup/nested/light.model");
        let sibling_before = directory.assets[&sibling].clone();
        directory.apply_entry_changes(&[ProjectChange::EntryMoved {
            target: folder("before/Group"),
            before_parent: Some(folder("before")),
            after_parent: Some(folder("after")),
        }]);
        assert_eq!(
            directory.assets[&child].path.as_str(),
            "after/Group/nested/engine.model"
        );
        assert_eq!(directory.assets[&sibling], sibling_before);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod portable_package_tests {
    use super::*;
    use cell_project::{
        DesktopProjectStoreProvider, ProjectCreateRequest, ProjectDocumentInitialState,
        ProjectLifecycleCommands, ProjectLocator, ProjectStoreProvider,
        export_resource_package, validate_resource_package,
    };

    #[test]
    fn v3_exports_resource_folder_and_root_with_exact_session_evidence() {
        pollster::block_on(async {
            let temp = tempfile::tempdir().unwrap();
            let path = temp.path().join("Portable.cell");
            let locator = ProjectLocator::DesktopPath(path.clone());
            let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
            let asset = SystemIdGenerator.generate();
            let document = ProjectLifecycleCommands::trusted_local(&provider)
                .create_document_project(
                    ProjectCreateRequest {
                        name: "Portable".into(),
                        locator: Some(locator.clone()),
                    },
                    ProjectDocumentInitialState {
                        main: None,
                        assets: vec![db::AssetImport {
                            id: asset,
                            kind: AssetKind::Binary,
                            path: AssetPath::new("Sub/Probe.bin").unwrap(),
                            display_name: "Probe.bin".into(),
                            tags: Default::default(),
                            message: "portable test fixture".into(),
                            bytes: vec![0, 1, 2, 3],
                        }],
                    },
                )
                .await
                .unwrap();
            let root = ProjectEntryRef::Project { id: document.manifest().project_id };
            let cold_projection = mount_selected_document_port(document.clone(), None, Some(path.clone())).unwrap();
            assert_eq!(
                cold_projection.resource_package_catalog(&[root.clone()]).unwrap_err().code(),
                ProjectSessionErrorCode::Busy
            );
            drop(cold_projection);

            let port = mount_headless_document_port(document, Some(path.clone()), ProjectDocumentSource::Author)
                .await
                .unwrap();
            let context = OperationContext::default();
            let revision = port.current_project_revision().unwrap();
            let mut last_source = None;
            for selected in [
                ProjectEntryRef::Asset { id: asset },
                ProjectEntryRef::Folder { path: AssetPath::new("Sub").unwrap() },
                root,
            ] {
                let package = export_resource_package(port.as_ref(), &[selected], context.clone())
                    .await
                    .unwrap();
                assert_eq!(package.asset_count, 1);
                assert_eq!(package.source.assets(), &[asset]);
                assert_eq!(package.source.project_revision(), revision);
                validate_resource_package(&package.bytes).unwrap();
                package.source.verify_fresh(port.as_ref(), &context).await.unwrap();
                last_source = Some(package.source);
            }
            drop(port);
            let document = provider.open_document_project(locator, ProjectAccessMode::ReadOnly).await.unwrap();
            let reopened = mount_headless_document_port(document, Some(path), ProjectDocumentSource::Author)
                .await
                .unwrap();
            assert!(last_source.unwrap().verify_current(reopened.as_ref()).is_err());
        });
    }
}
