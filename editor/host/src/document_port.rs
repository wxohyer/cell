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
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex, atomic::Ordering},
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
}

impl DirectoryRecords {
    pub fn merge(&mut self, page: DirectoryPage) {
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
