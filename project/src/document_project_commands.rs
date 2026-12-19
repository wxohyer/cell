//! Project-scoped document container commands. The publication lane and
//! author roots are shared with ordinary document edits.
use super::*;
use crate::document_storage::DIRECTORY_MAX_ASSETS;
use crate::prepared::PreparedCommandBody;
use crate::{ProjectCommandResult, ProjectCommandStatus, ProjectEntryRef, ProjectEntryState};

const LIST_LIMIT: usize = 128;
const PROJECT_DIRECTORY_BYTES: u64 = 64 << 20;
const PROJECT_DIRECTORY_RANGES: u32 = 8192;

#[path = "document_entry_edits.rs"]
mod entry_edits;
#[path = "document_resource_history.rs"]
mod resource_history;
#[path = "document_resource_trash.rs"]
mod resource_trash;
pub(super) use resource_history::ResourceHistory;
use resource_history::*;
use resource_trash::*;
pub(super) use resource_trash::{TrashBatch, validate_trash};
pub(super) type EntryUpdates = BTreeMap<AssetId, Option<(Record, AssetRecord)>>;

pub(crate) struct PreparedProjectDocumentCommand {
    session: ProjectEditSessionId,
    image: BlobId,
    pub(crate) ticket: ProjectDocumentCommandTicket,
    pub(crate) requirements: Vec<AuthorizationRequirement>,
    result: ProjectCommandResult,
    publication: Option<Arc<Publication>>,
    manifest_update: Option<Arc<ProjectManifest>>,
    entries: EntryUpdates,
    history_update: ResourceHistory,
}

impl<S: AsyncStorage> Session<S> {
    pub(super) fn selected_manifest(
        &self,
        source: ProjectDocumentSource,
    ) -> PortResult<ProjectManifest> {
        self.authorize_project_view()?;
        let state = self.lock()?;
        let selected = match source {
            ProjectDocumentSource::Author => &state.author_manifest,
            ProjectDocumentSource::Saved => &state.saved_manifest,
        };
        let mut selected = (**selected).clone();
        selected
            .entrypoints
            .retain(|_, asset| self.check_asset(*asset, "asset.view").is_ok());
        Ok(selected)
    }

    pub(super) async fn list_documents(
        &self,
        source: ProjectDocumentSource,
        after: Option<AssetId>,
        limit: usize,
    ) -> PortResult<ProjectDocumentList> {
        let _generation = self.read_generation()?;
        self.authorize_project_view()?;
        if !(1..=LIST_LIMIT).contains(&limit) {
            return Err(port(
                "list project documents",
                invalid("invalid directory page limit"),
            ));
        }
        let (head, image, expected, created, updates) = {
            let state = self.lock()?;
            let created = state.pending.as_ref().and_then(|plan| plan.created.clone());
            (
                state.durable.clone(),
                state.durable_image,
                state.author.sequence,
                created,
                Arc::clone(&state.pending_entries),
            )
        };
        let context = OperationContext::default();
        self.verify_view_image(image, &context).await?;
        let reader = Reader::new(self.publisher.storage(), self.project(), &context);
        let mut budget = DocumentStorageReadBudget::new(OPEN_BYTES, OPEN_RANGES);
        let root = selected_directory(&head, source);
        let mut visible = Vec::new();
        let mut has_inaccessible_assets = false;
        let mut scan_after = after;
        loop {
            let mut rows = reader
                .directory_entries(root, scan_after, LIST_LIMIT, &mut budget)
                .await
                .map_err(|error| port("list project documents", error))?;
            let exhausted = rows.len() < LIST_LIMIT;
            let last = rows.last().map(|row| row.asset);
            if source == ProjectDocumentSource::Author
                && let Some(created) = &created
                && scan_after.is_none_or(|after| created.asset.id > after)
                && (exhausted || last.is_some_and(|last| created.asset.id <= last))
            {
                let index = rows.partition_point(|entry| entry.asset < created.asset.id);
                rows.insert(index, created.source);
            }
            for row in rows {
                if source == ProjectDocumentSource::Author && matches!(updates.get(&row.asset), Some(None)) {
                    continue;
                }
                match self.check_asset(row.asset, "asset.view") {
                    Ok(()) => visible.push(row),
                    Err(error) if error.code() == ProjectSessionErrorCode::PermissionDenied => {
                        has_inaccessible_assets = true;
                        continue;
                    }
                    Err(error) => return Err(error),
                }
                if visible.len() > limit {
                    break;
                }
            }
            if exhausted || visible.len() > limit {
                break;
            }
            scan_after = last;
        }
        let next_after = (visible.len() > limit).then(|| visible[limit - 1].asset);
        let selected_rows: Vec<_> = visible.into_iter().take(limit).collect();
        let disk_refs: Vec<_> = selected_rows
            .iter()
            .filter(|row| !created.as_ref().is_some_and(|c| c.source == **row))
            .map(|row| row.metadata)
            .collect();
        let mut disk_metadata = reader
            .read_records(&disk_refs, PAGE_LIMIT, &mut budget)
            .await
            .map_err(|error| port("read document metadata", error))?
            .into_iter();
        let mut assets = Vec::with_capacity(selected_rows.len());
        for row in selected_rows {
            if let Some(created) = &created
                && created.source == row
            {
                assets.push(created.asset.clone());
                continue;
            }
            let bytes = disk_metadata
                .next()
                .expect("coalesced metadata record count matches");
            let mut asset = decode_asset(self.project(), row.asset, &bytes)
                .map_err(|error| port("read document metadata", error))?;
            if source == ProjectDocumentSource::Author && let Some(Some((_, renamed))) = updates.get(&row.asset) {
                asset = renamed.clone();
            }
            asset.current_revision = if source == ProjectDocumentSource::Saved
                || head.author_directory == head.saved_directory
            {
                row.saved_revision
            } else {
                reader
                    .lookup(
                        DocumentDirectorySource::Saved(head.saved_directory),
                        row.asset,
                        &mut budget,
                    )
                    .await
                    .map_err(|error| port("read document metadata", error))?
                    .and_then(|row| row.saved_revision)
            };
            assets.push(asset);
        }
        self.verify_view_image(image, &context).await?;
        let state = self.lock()?;
        if state.durable_image != image
            || (source == ProjectDocumentSource::Author && state.author.sequence != expected)
        {
            return Err(conflict("document directory changed while reading"));
        }
        Ok(ProjectDocumentList {
            assets,
            has_inaccessible_assets,
            next_after,
            revision: ProjectRevision::new(match source {
                ProjectDocumentSource::Author => expected,
                ProjectDocumentSource::Saved => head.saved_through,
            }),
        })
    }

    pub(super) async fn read_document_metadata(
        &self,
        source: ProjectDocumentSource,
        asset: AssetId,
    ) -> PortResult<AssetRecord> {
        let _generation = self.read_generation()?;
        self.authorize_project_view()?;
        self.check_asset(asset, "asset.view")?;
        let operation = "read document metadata";
        let (head, image, expected, update) = {
            let state = self.lock()?;
            if source == ProjectDocumentSource::Author
                && let Some(created) = pending_created(&state, asset)
            {
                return Ok(created.asset.clone());
            }
            (
                state.durable.clone(),
                state.durable_image,
                state.author.sequence,
                state.pending_entries.get(&asset).cloned(),
            )
        };
        let context = OperationContext::default();
        self.verify_view_image(image, &context).await?;
        let reader = Reader::new(self.publisher.storage(), self.project(), &context);
        let mut budget = DocumentStorageReadBudget::new(OPEN_BYTES, OPEN_RANGES);
        let row = reader
            .lookup(selected_directory(&head, source), asset, &mut budget)
            .await
            .map_err(|error| port(operation, error))?
            .ok_or_else(|| {
                port(
                    operation,
                    ProjectCommandError::new(
                        ProjectErrorCode::TargetNotFound,
                        "document is absent from the selected directory",
                    ),
                )
            })?;
        let mut record = self
            .read_directory_record(&reader, &head, source, row, &mut budget)
            .await
            .map_err(|error| port(operation, error))?;
        self.verify_view_image(image, &context).await?;
        let state = self.lock()?;
        if state.durable_image != image
            || (source == ProjectDocumentSource::Author && state.author.sequence != expected)
        {
            return Err(conflict("document directory changed while reading"));
        }
        if source == ProjectDocumentSource::Author && let Some(update) = update {
            let (_, mut renamed) = update.ok_or_else(|| port(operation, ProjectCommandError::new(ProjectErrorCode::TargetNotFound, "资源已删除")))?;
            renamed.current_revision = record.current_revision;
            record = renamed;
        }
        Ok(record)
    }

    async fn read_directory_record(
        &self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        source: ProjectDocumentSource,
        row: DocumentDirectoryEntry,
        budget: &mut DocumentStorageReadBudget,
    ) -> Result<AssetRecord> {
        let bytes = reader.read_record(row.metadata, PAGE_LIMIT, budget).await?;
        let mut asset = decode_asset(self.project(), row.asset, &bytes)?;
        asset.current_revision = if source == ProjectDocumentSource::Saved
            || head.author_directory == head.saved_directory
        {
            row.saved_revision
        } else {
            reader
                .lookup(
                    DocumentDirectorySource::Saved(head.saved_directory),
                    row.asset,
                    budget,
                )
                .await?
                .and_then(|row| row.saved_revision)
        };
        Ok(asset)
    }

    pub(super) fn check_document_creation(&self, kind: &AssetKind) -> PortResult<()> {
        self.writer()?;
        self.authorize_project_view()?;
        let operation = "authorize document creation";
        let required = requirement(self.project(), None, "project.resource.create")
            .map_err(|error| port(operation, error))?;
        self.check(&required)?;
        self.creation_adapter(kind)
            .map(|_| ())
            .map_err(|error| port(operation, error))
    }

    fn creation_adapter(
        &self,
        kind: &AssetKind,
    ) -> Result<(&Arc<dyn ProjectDomainAdapter>, usize)> {
        let mut matching = self.domains.iter().filter(|adapter| adapter.supports(kind));
        let adapter = matching
            .next()
            .filter(|adapter| adapter.supports_document_pages_for_kind(kind))
            .ok_or_else(|| {
                unsupported("creation domain adapter is not registered or lacks a paged factory")
            })?;
        if matching.next().is_some() {
            return Err(unsupported("creation domain adapter is ambiguous"));
        }
        let upper = adapter.initial_document_size_upper_bound().ok_or_else(|| {
            unsupported("creation adapter has no bounded initial document factory")
        })?;
        if upper == 0 || upper > 8 << 20 {
            return Err(super::budget("initial document factory size"));
        }
        Ok((adapter, upper))
    }

    pub(super) async fn prepare_project(
        &self,
        expected: ProjectRevision,
        command_id: ProjectCommandId,
        command: ProjectCommand,
    ) -> PortResult<ProjectPreparedCommand> {
        self.prepare_project_with_copy(expected, command_id, command, &[])
            .await
    }

    pub(super) async fn prepare_project_with_copy(
        &self,
        expected: ProjectRevision,
        command_id: ProjectCommandId,
        command: ProjectCommand,
        copy_sources: &[AssetId],
    ) -> PortResult<ProjectPreparedCommand> {
        let _generation = self.read_generation()?;
        self.writer()?;
        let operation = "prepare document project command";
        let mut requirements = BTreeSet::new();
        let capability =
            match command {
                ProjectCommand::CreateAsset { .. } | ProjectCommand::CreateFolder { .. } => {
                    "project.resource.create"
                }
                ProjectCommand::RenameEntry { .. } => "project.resource.rename",
                ProjectCommand::MoveEntries { .. } => "project.resource.move",
                ProjectCommand::DeleteEntries { .. }
                | ProjectCommand::PurgeResourceBatch { .. } => "project.resource.delete",
                ProjectCommand::RestoreEntries { .. }
                | ProjectCommand::RestoreResourceBatch { .. } => "project.resource.restore",
                ProjectCommand::ImportDocumentResources { .. } => "project.resource.import",
                ProjectCommand::SetEntrypoint { .. } => "project.resource.set_entrypoint",
                ProjectCommand::UpdateProjectSettings { .. } => "project.settings.edit",
                ProjectCommand::ReplaceAssetContent { .. } => "project.domain.edit",
                ProjectCommand::SaveAll => "project.domain.commit",
                // Re-authorize the actual effect at project and asset scope during replay.
                ProjectCommand::Undo | ProjectCommand::Redo => "project.view",
                _ => {
                    return Err(port(
                        operation,
                        unsupported("no project-scoped document command producer"),
                    ));
                }
            };
        for capability in ["project.view", capability] {
            let required = requirement(self.project(), None, capability)
                .map_err(|error| port(operation, error))?;
            self.check(&required)?;
            requirements.insert(required);
        }
        if !copy_sources.is_empty() {
            for cap in ["project.resource.duplicate", "project.resource.create"] {
                requirements.insert(
                    requirement(self.project(), None, cap).map_err(|e| port(operation, e))?,
                );
            }
            for &id in copy_sources {
                for cap in ["asset.view", "project.resource.duplicate"] {
                    requirements.insert(
                        requirement(self.project(), Some(id), cap)
                            .map_err(|e| port(operation, e))?,
                    );
                }
            }
        }
        let (head, image, manifest, result_index, mut history_update) = {
            let state = self.lock()?;
            check_project_command(&state, expected, command_id)?;
            (
                state.author.clone(),
                state.durable_image,
                Arc::clone(&state.author_manifest),
                Arc::clone(&state.result_index),
                state.resource_history.clone(),
            )
        };
        let context = OperationContext::default();
        self.verify_image(image, &context).await?;
        let ticket = self.make_result_ticket(expected, None, command_id, &command)?;
        let reader = Reader::new(self.publisher.storage(), self.project(), &context);
        let mut budget =
            DocumentStorageReadBudget::new(PROJECT_DIRECTORY_BYTES, PROJECT_DIRECTORY_RANGES);
        let mut next = Checkpoint::selected(&head);
        let segment_namespace = SystemIdGenerator.generate();
        let mut segment = DocumentSegment::new(self.project(), segment_namespace, 0);
        let mut resource_segments = Vec::new();
        let mut manifest_update = None;
        let mut entries = EntryUpdates::new();
        let mut created = None;
        let mut push = None;
        let mut saving = matches!(
            command,
            ProjectCommand::SaveAll
                | ProjectCommand::ImportDocumentResources { .. }
                | ProjectCommand::ReplaceAssetContent { .. }
        );
        let changes = match command {
            ProjectCommand::CreateAsset { parent, name, kind } => {
                let (doc, directory) = self
                    .prepare_creation(
                        &reader,
                        &head,
                        command_id,
                        &parent,
                        &manifest,
                        name,
                        kind,
                        &mut segment,
                        &mut budget,
                    )
                    .await
                    .map_err(|error| port(operation, error))?;
                next.author = directory;
                requirements.extend(doc.dependencies.iter().cloned());
                let mut entry = crate::transaction::asset_snapshot(self.project(), &doc.asset);
                entry.state = ProjectEntryState::Dirty;
                let asset = doc.asset.id;
                history_update
                    .reserve_ids(&reader, &[doc.source], &mut budget)
                    .await
                    .map_err(|e| port(operation, e))?;
                push = Some(
                    ResourceStep::inserted(
                        self.project(),
                        command_id,
                        TransferMode::Create,
                        vec![doc.asset.path.clone()],
                        vec![doc.source],
                        &mut segment,
                    )
                    .map_err(|e| port(operation, e))?,
                );
                created = Some(Arc::new(doc));
                vec![
                    ProjectChange::EntryCreated {
                        entry: Box::new(entry),
                    },
                    ProjectChange::WorkingCopyChanged { asset, dirty: true },
                ]
            }
            ProjectCommand::CreateFolder { parent, name } => {
                let mut manifest = (*manifest).clone();
                let mut folders = manifest
                    .document_folder_paths()
                    .map_err(|error| port(operation, invalid(error)))?;
                let path = self
                    .check_creation_path(
                        &reader,
                        &head,
                        &parent,
                        &name,
                        &folders,
                        &mut budget,
                    )
                    .await
                    .map_err(|error| port(operation, error))?;
                folders.insert(path.clone());
                manifest
                    .set_document_folder_paths(folders)
                    .map_err(|error| port(operation, invalid(error)))?;
                let metadata = ProjectMetadata {
                    manifest,
                    trash: history_update.trash.clone(),
                    policies: self.metadata.policies.clone(),
                };
                next.metadata = segment
                    .append_page(&metadata.encode().map_err(|error| port(operation, error))?)
                    .map_err(|error| port(operation, error))?;
                manifest_update = Some(Arc::new(metadata.manifest));
                let mut entry = crate::transaction::folder_snapshot(self.project(), path);
                entry.state = ProjectEntryState::Dirty;
                let changes = vec![ProjectChange::EntryCreated {
                    entry: Box::new(entry),
                }];
                push = Some(ResourceStep::folder(changes.clone(), name));
                changes
            }
            ProjectCommand::RenameEntry { .. }
            | ProjectCommand::MoveEntries { .. }
            | ProjectCommand::DeleteEntries { .. }
            | ProjectCommand::RestoreEntries { .. }
            | ProjectCommand::RestoreResourceBatch { .. }
            | ProjectCommand::PurgeResourceBatch { .. }
            | ProjectCommand::Undo
            | ProjectCommand::Redo => {
                let edit = if matches!(command, ProjectCommand::Undo | ProjectCommand::Redo) {
                    let undo = matches!(command, ProjectCommand::Undo);
                    let step = history_update
                        .replay(undo)
                        .map_err(|error| port(operation, error))?;
                    self.replay_resource(
                        &reader,
                        &head,
                        &manifest,
                        &step,
                        undo,
                        &mut segment,
                        &mut budget,
                        &mut requirements,
                    )
                    .await
                } else if matches!(
                    command,
                    ProjectCommand::RestoreResourceBatch { .. }
                        | ProjectCommand::RestoreEntries { .. }
                        | ProjectCommand::PurgeResourceBatch { .. }
                ) {
                    self.prepare_trash_command(
                        &reader,
                        &head,
                        &manifest,
                        &command,
                        &mut history_update,
                        &mut segment,
                        &mut budget,
                        &mut requirements,
                    )
                    .await
                } else {
                    self.prepare_entry_edit(
                        &reader,
                        &head,
                        &manifest,
                        &command,
                        command_id,
                        &mut segment,
                        &mut budget,
                        &mut requirements,
                    )
                    .await
                }
                .map_err(|error| port(operation, error))?;
                push = edit.history;
                next.author = edit.directory;
                entries = edit.entries;
                saving |= edit.flush;
                let update_metadata = edit.trash.is_some()
                    || edit.manifest.is_some()
                    || matches!(command, ProjectCommand::PurgeResourceBatch { .. });
                if let Some((batch, add)) = edit.trash {
                    if add {
                        if history_update.trash.iter().any(|b| b.id == batch.id) {
                            return Err(port(operation, invalid("重复的回收站批次")));
                        }
                        history_update.trash.push(batch);
                        validate_trash(&history_update.trash).map_err(|e| port(operation, e))?;
                    } else {
                        let Some(index) = history_update.trash.iter().position(|b| *b == batch)
                        else {
                            return Err(port(operation, invalid("回收站批次已变化")));
                        };
                        history_update.trash.remove(index);
                    }
                }
                if update_metadata {
                    let metadata = ProjectMetadata {
                        manifest: edit.manifest.unwrap_or_else(|| (*manifest).clone()),
                        trash: history_update.trash.clone(),
                        policies: self.metadata.policies.clone(),
                    };
                    next.metadata = segment
                        .append_page(&metadata.encode().map_err(|error| port(operation, error))?)
                        .map_err(|error| port(operation, error))?;
                    manifest_update = Some(Arc::new(metadata.manifest));
                }
                edit.changes
            }
            ProjectCommand::SetEntrypoint { role, asset } => {
                crate::transaction::validate_entrypoint_role(&role)
                    .map_err(|error| port(operation, error))?;
                let before = manifest.entrypoints.get(&role).copied();
                for target in before.into_iter().chain(asset) {
                    let required = requirement(self.project(), Some(target), "asset.view")
                        .map_err(|error| port(operation, error))?;
                    self.check(&required)?;
                    requirements.insert(required);
                }
                if before == asset {
                    return Err(port(
                        operation,
                        invalid("entrypoint is already set to that asset"),
                    ));
                }
                let mut manifest = (*manifest).clone();
                if let Some(asset) = asset {
                    if reader
                        .lookup(
                            DocumentDirectorySource::Author(head.author_directory),
                            asset,
                            &mut budget,
                        )
                        .await
                        .map_err(|error| port(operation, error))?
                        .is_none()
                    {
                        return Err(port(
                            operation,
                            ProjectCommandError::new(
                                ProjectErrorCode::TargetNotFound,
                                "entrypoint document is absent",
                            ),
                        ));
                    }
                    manifest.set_entrypoint(role.clone(), asset);
                } else {
                    manifest.entrypoints.remove(&role);
                    manifest.updated_at = chrono::Utc::now();
                }
                let metadata = ProjectMetadata {
                    manifest,
                    trash: history_update.trash.clone(),
                    policies: self.metadata.policies.clone(),
                };
                next.metadata = segment
                    .append_page(&metadata.encode().map_err(|error| port(operation, error))?)
                    .map_err(|error| port(operation, error))?;
                manifest_update = Some(Arc::new(metadata.manifest));
                vec![ProjectChange::EntrypointChanged {
                    role,
                    before,
                    after: asset,
                }]
            }
            ProjectCommand::UpdateProjectSettings {
                settings,
                expected_manifest,
            } => {
                settings
                    .validate()
                    .map_err(|error| port(operation, invalid(error)))?;
                let before = manifest.settings();
                let current_bytes = serde_json::to_vec(&before)
                    .map_err(|error| port(operation, invalid(error.to_string())))?;
                if db::BlobId::for_bytes(&current_bytes) != expected_manifest {
                    return Err(port(
                        operation,
                        ProjectCommandError::new(
                            ProjectErrorCode::RevisionConflict,
                            "project settings manifest hash changed",
                        ),
                    ));
                }
                if let Some(asset) = settings.main {
                    let required = requirement(self.project(), Some(asset), "asset.view")
                        .map_err(|error| port(operation, error))?;
                    self.check(&required)?;
                    requirements.insert(required);
                    if reader
                        .lookup(
                            DocumentDirectorySource::Author(head.author_directory),
                            asset,
                            &mut budget,
                        )
                        .await
                        .map_err(|error| port(operation, error))?
                        .is_none()
                    {
                        return Err(port(
                            operation,
                            ProjectCommandError::new(
                                ProjectErrorCode::TargetNotFound,
                                "entrypoint document is absent",
                            ),
                        ));
                    }
                }
                let mut updated_manifest = (*manifest).clone();
                updated_manifest.apply_settings(&settings);
                let metadata = ProjectMetadata {
                    manifest: updated_manifest,
                    trash: history_update.trash.clone(),
                    policies: self.metadata.policies.clone(),
                };
                next.metadata = segment
                    .append_page(&metadata.encode().map_err(|error| port(operation, error))?)
                    .map_err(|error| port(operation, error))?;
                manifest_update = Some(Arc::new(metadata.manifest));
                vec![ProjectChange::ProjectSettingsChanged {
                    before: Box::new(before),
                    after: Box::new(settings),
                }]
            }
            ProjectCommand::ImportDocumentResources { resources } => {
                let roots = resources
                    .iter()
                    .map(|item| item.asset.path.clone())
                    .collect();
                let (changes, segments, inserted) = self
                    .prepare_resource_import(
                        &reader,
                        &head,
                        &mut next,
                        resources,
                        &manifest
                            .document_folder_paths()
                            .map_err(|error| port(operation, invalid(error)))?,
                        segment_namespace,
                        &mut segment,
                        &mut budget,
                        &mut requirements,
                    )
                    .await
                    .map_err(|error| port(operation, error))?;
                history_update
                    .reserve_ids(&reader, &inserted, &mut budget)
                    .await
                    .map_err(|e| port(operation, e))?;
                let mode = if copy_sources.is_empty() {
                    TransferMode::Import
                } else {
                    TransferMode::Copy
                };
                push = Some(
                    ResourceStep::inserted(
                        self.project(),
                        command_id,
                        mode,
                        roots,
                        inserted,
                        &mut segment,
                    )
                    .map_err(|e| port(operation, e))?,
                );
                resource_segments = segments;
                changes
            }
            ProjectCommand::ReplaceAssetContent { asset, role, bytes } => {
                let (changes, segments) = self
                    .prepare_replace_raw_content(
                        &reader,
                        &head,
                        &mut next,
                        asset,
                        &role,
                        bytes,
                        segment_namespace,
                        &mut segment,
                        &mut budget,
                        &mut requirements,
                    )
                    .await
                    .map_err(|error| port(operation, error))?;
                resource_segments = segments;
                changes
            }
            ProjectCommand::SaveAll => self
                .prepare_project_save(&reader, &head, &mut next, &mut requirements)
                .await
                .map_err(|error| port(operation, error))?,
            _ => unreachable!("project command validated above"),
        };
        for required in &requirements {
            self.check(required)?;
        }
        let requirements: Vec<_> = requirements.into_iter().collect();
        let status = if changes.is_empty() {
            ProjectCommandStatus::Validated
        } else if saving {
            ProjectCommandStatus::Applied
        } else {
            ProjectCommandStatus::AcceptedInSession
        };
        if !changes.is_empty() {
            next.sequence = next
                .sequence
                .checked_add(1)
                .ok_or_else(|| port(operation, invalid("document sequence exhausted")))?;
        }
        let revision = ProjectRevision::new(next.sequence);
        if let Some(step) = push {
            history_update.push(step).map_err(|e| port(operation, e))?;
        }
        let history = history_update.describe().state;
        let result = ProjectCommandResult {
            command_id,
            status,
            revision,
            diff: ProjectDiff {
                from_revision: expected,
                to_revision: revision,
                changes,
                history,
            },
            history,
            diagnostics: Vec::new(),
        };
        let publication = if result.diff.changes.is_empty() {
            None
        } else {
            let frozen = FrozenMutation {
                head,
                image,
                next,
                segment,
            };
            Some(
                frozen
                    .prepare_publication_with_segments(
                        &result_index,
                        ticket.clone(),
                        requirements.clone(),
                        &result,
                        created,
                        resource_segments,
                    )
                    .map_err(|error| port(operation, error))?,
            )
        };
        {
            let state = self.lock()?;
            check_project_command(&state, expected, command_id)?;
            if state.durable_image != image {
                return Err(conflict(
                    "project HEAD changed while preparing a document command",
                ));
            }
        }
        let mut affected_assets = BTreeSet::from_iter(entries.keys().copied());
        for change in &result.diff.changes {
            match change {
                ProjectChange::WorkingCopyChanged { asset, .. } => {
                    affected_assets.insert(*asset);
                }
                ProjectChange::AssetRevisionChanged { asset, .. } => {
                    affected_assets.insert(*asset);
                }
                ProjectChange::EntrypointChanged { before, after, .. } => {
                    affected_assets.extend(before.iter().chain(after).copied());
                }
                _ => {}
            }
        }
        Ok(ProjectPreparedCommand {
            preview: ProjectCommandPreview {
                command_id,
                expected_revision: expected,
                changes: result.diff.changes.clone(),
                affected_assets: affected_assets.into_iter().collect(),
                semantic_mapping: Vec::new(),
                imported_assets: Default::default(),
            },
            body: PreparedCommandBody::DocumentProject(Box::new(PreparedProjectDocumentCommand {
                session: self.session,
                image,
                ticket,
                requirements,
                result,
                publication,
                manifest_update,
                history_update,
                entries,
            })),
        })
    }

    pub(super) async fn apply_project(
        &self,
        plan: ProjectPreparedCommand,
    ) -> PortResult<ProjectCommandResult> {
        let PreparedCommandBody::DocumentProject(plan) = plan.body else {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::InvalidTarget,
                "apply document project command",
                "prepared plan does not contain a project-scoped document command",
            ));
        };
        let PreparedProjectDocumentCommand {
            session,
            image,
            ticket,
            requirements,
            result,
            publication,
            manifest_update,
            history_update,
            entries,
        } = *plan;
        if session != self.session || ticket.project != self.project() {
            return Err(conflict(
                "prepared command belongs to another project session",
            ));
        }
        self.authorize_result_principal(&ticket)?;
        let _generation = self.read_generation()?;
        self.writer()?;
        for required in &requirements {
            self.check(required)?;
        }
        self.verify_image(image, &OperationContext::default())
            .await?;
        {
            let mut state = self.lock()?;
            check_project_command(&state, ticket.expected_revision, ticket.command_id)?;
            if state.durable_image != image {
                return Err(conflict("project HEAD changed since command preparation"));
            }
            if let Some(publication) = publication {
                if publication.saving {
                    state.pending_catalog = Some((history_update, manifest_update));
                } else {
                    state.resource_history = history_update;
                    state.author = publication.plan.target().clone();
                    if let Some(manifest) = manifest_update {
                        state.author_manifest = manifest;
                    }
                    for (id, update) in &entries {
                        match update {
                            Some((metadata, renamed)) => {
                                if let Some(view) = state.opened.get_mut(id) {
                                    let doc = Arc::make_mut(&mut view.opened);
                                    doc.asset.path = renamed.path.clone();
                                    doc.asset.display_name = renamed.display_name.clone();
                                    doc.source.metadata = *metadata;
                                    doc.dirty = true;
                                }
                            }
                            None => { state.opened.remove(id); }
                        }
                    }
                    state.pending_entries = Arc::new(entries);
                }
                state.pending = Some(publication);
            } else {
                super::session_prepare_and_apply::remember_noop(&mut state, ticket.command_id)?;
            }
        }
        if result.status == ProjectCommandStatus::Applied {
            self.flush().await?;
        }
        Ok(result)
    }

    async fn check_creation_path(
        &self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        parent: &ProjectEntryRef,
        name: &str,
        folders: &BTreeSet<AssetPath>,
        budget: &mut DocumentStorageReadBudget,
    ) -> Result<AssetPath> {
        crate::transaction::validate_name(name)?;
        let parent_path = match parent {
            ProjectEntryRef::Project { id } if *id == self.project() => None,
            ProjectEntryRef::Project { .. } => {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::TargetNotFound,
                    "project root",
                ));
            }
            ProjectEntryRef::Folder { path } => Some(path.as_str()),
            ProjectEntryRef::Asset { .. } => {
                return Err(invalid("destination must be a folder or project"));
            }
        };
        let path = crate::transaction::join_optional(parent_path, name)?;
        let source = DocumentDirectorySource::Author(head.author_directory);
        let rows = reader
            .directory_entries(source, None, DIRECTORY_MAX_ASSETS, budget)
            .await?;
        if rows.len() == DIRECTORY_MAX_ASSETS {
            return Err(super::budget("document directory asset limit"));
        }
        let mut parent_exists = parent_path.is_none()
            || parent_path
                .is_some_and(|parent| folders.iter().any(|folder| folder.as_str() == parent));
        if folders
            .iter()
            .any(|folder| folder == &path || nested(folder.as_str(), path.as_str()))
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::PathConflict,
                "path conflicts with an existing directory",
            ));
        }
        for row in rows {
            let bytes = reader.read_record(row.metadata, PAGE_LIMIT, budget).await?;
            let existing = decode_asset(self.project(), row.asset, &bytes)?;
            let existing = existing.path.as_str();
            if existing == path.as_str()
                || nested(existing, path.as_str())
                || nested(path.as_str(), existing)
            {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::PathConflict,
                    "document path conflicts with the existing directory",
                ));
            }
            parent_exists |= parent_path.is_some_and(|parent| nested(existing, parent));
        }
        if !parent_exists {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::TargetNotFound,
                "document parent folder",
            ));
        }
        Ok(path)
    }

    async fn prepare_creation(
        &self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        command_id: ProjectCommandId,
        parent: &ProjectEntryRef,
        manifest: &ProjectManifest,
        name: String,
        kind: AssetKind,
        segment: &mut DocumentSegment,
        budget: &mut DocumentStorageReadBudget,
    ) -> Result<(Opened, Record)> {
        let folders = manifest.document_folder_paths().map_err(invalid)?;
        let path = self
            .check_creation_path(reader, head, parent, &name, &folders, budget)
            .await?;
        let source = DocumentDirectorySource::Author(head.author_directory);
        let asset = cell_id::NamespacedIdGenerator::new(self.project().into_raw())
            .derive::<AssetId>(format!("document-project/create/asset/{command_id}"));
        if reader.lookup(source, asset, budget).await?.is_some() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "creation identity was already accepted",
            ));
        }
        let (adapter, upper) = self.creation_adapter(&kind)?;
        let adapter = Arc::clone(adapter);
        let mut domain_budget = crate::reference_format::Budget::cold();
        crate::domain_preparation::prepare_environment(adapter.as_ref(), &mut domain_budget)?;
        let footprint = (upper as u64 * 2 + 128) * 16;
        domain_budget.work(footprint)?;
        domain_budget.stage(footprint)?;
        domain_budget.resident(footprint)?;
        let initial = adapter.create_document(asset)?;
        if initial.is_empty() || initial.len() > upper || initial.capacity() > upper * 2 + 128 {
            return Err(super::budget("initial document factory exceeded its bound"));
        }
        let pages = adapter.encode_document_pages(asset, &kind, &initial)?;
        if pages.groups.len() > PROJECT_DOCUMENT_MAX_GROUPS {
            return Err(super::budget("initial document page group count"));
        }
        let page_bytes = pages
            .groups
            .iter()
            .flat_map(|group| group.chunks.iter())
            .try_fold(0usize, |total, chunk| {
                total
                    .checked_add(chunk.capacity())
                    .filter(|total| *total <= upper * 2 + 128)
                    .ok_or_else(|| super::budget("initial document page capacity"))
            })?;
        domain_budget.resident(page_bytes as u64)?;
        let locations = pages
            .groups
            .iter()
            .map(|group| GroupLocation::append(group, segment))
            .collect::<Result<Vec<_>>>()?;
        let index = append_index(self.project(), asset, &locations, segment)?;
        let working = adapter.open_document_pages(asset, &kind, &pages)?;
        let dependencies = self
            .check_dependencies(reader, head, &working, false, budget)
            .await?;
        let author_revision = 1;
        let root = segment.append_page(
            &DocumentRootPage {
                asset,
                author_revision,
                first_page: index,
            }
            .encode(self.project())?,
        )?;
        let at = chrono::Utc::now();
        let record = AssetRecord {
            id: asset,
            kind,
            path,
            display_name: name,
            tags: BTreeSet::new(),
            current_revision: None,
            created_at: at,
            updated_at: at,
        };
        let metadata = segment.append_page(&encode_asset(self.project(), &record)?)?;
        let entry = DocumentDirectoryEntry {
            asset,
            author_revision,
            metadata,
            root,
            saved_revision: Some(SystemIdGenerator.generate()),
        };
        let directory = reader
            .insert_directory_entry(head.author_directory, entry, segment, budget)
            .await?;
        Ok((
            Opened {
                source: entry,
                asset: record,
                adapter,
                body: EditablePages::Stored(Arc::new(PageBody {
                    index,
                    locations,
                    pages,
                })),
                working,
                dependencies,
                dirty: true,
            },
            directory,
        ))
    }

    pub(super) async fn prepare_project_save(
        &self,
        reader: &Reader<'_, S>,
        head: &DocumentStorageHead,
        next: &mut Checkpoint,
        requirements: &mut BTreeSet<AuthorizationRequirement>,
    ) -> Result<Vec<ProjectChange>> {
        let mut changes = Vec::new();
        let mut budget = RecoveryBudget::reads();
        let mut payloads = RecoveryBudget::new();
        if next.metadata != next.saved_metadata {
            let (author, saved) = {
                let state = self.lock().map_err(|e| invalid(e.to_string()))?;
                (
                    Arc::clone(&state.author_manifest),
                    Arc::clone(&state.saved_manifest),
                )
            };
            for asset in saved
                .entrypoints
                .values()
                .chain(author.entrypoints.values())
            {
                let required = requirement(self.project(), Some(*asset), "asset.view")?;
                authorize(&self.metadata.policies, &self.principal, &required)?;
                requirements.insert(required);
            }
            changes.push(ProjectChange::SettingsSavedSelectionChanged {
                before: next.saved_metadata.digest,
                after: next.metadata.digest,
            });
        }
        if next.author != next.saved {
            changes.push(ProjectChange::ResourceSavedSelectionChanged {
                before: next.saved.digest,
                after: next.author.digest,
            });
            let changed = reader
                .changed_author_entries(next.author, next.saved, &mut budget)
                .await?;
            let mut replaced_imports = BTreeSet::new();
            for id in changed.removed {
                for cap in ["asset.view", "project.resource.delete"] {
                    let required = requirement(self.project(), Some(id), cap)?;
                    authorize(&self.metadata.policies, &self.principal, &required)?;
                    requirements.insert(required);
                }
            }
            for (author, saved) in changed.changed {
                if let Some(old) = saved.filter(|old| old.metadata != author.metadata) {
                    // A catalog rename changes only the path and label. Promoting
                    // an imported body may independently retire its raw marker.
                    let before = reader
                        .read_record(old.metadata, PAGE_LIMIT, &mut budget)
                        .await?;
                    let after = reader
                        .read_record(author.metadata, PAGE_LIMIT, &mut budget)
                        .await?;
                    let (mut prior, raw) =
                        decode_asset_with_manifest(self.project(), author.asset, &before)?;
                    let (current, marker) =
                        decode_asset_with_manifest(self.project(), author.asset, &after)?;
                    prior.path = current.path.clone();
                    prior.display_name = current.display_name.clone();
                    if prior != current || raw.is_some() && raw != old.saved_revision {
                        return Err(damaged("changed document metadata identity"));
                    }
                    if raw != marker {
                        let pin = raw.filter(|_| marker.is_none() && author.root != old.root)
                            .ok_or_else(|| damaged("unexpected changed document metadata"))?;
                        replaced_imports.insert((author.asset, pin));
                    }
                }
                for capability in ["asset.view", "project.domain.commit"] {
                    let required = requirement(self.project(), Some(author.asset), capability)?;
                    authorize(&self.metadata.policies, &self.principal, &required)?;
                    requirements.insert(required);
                }
                if saved.is_some_and(|old| old.root == author.root) {
                    // Immutable imports have no editable working body. A path
                    // change reuses its exact content root and saved revision.
                    changes.push(ProjectChange::WorkingCopyChanged { asset: author.asset, dirty: false });
                    continue;
                }
                if saved.is_none() {
                    let bytes = reader
                        .read_record(author.metadata, PAGE_LIMIT, &mut budget)
                        .await?;
                    let (record, raw) =
                        decode_asset_with_manifest(self.project(), author.asset, &bytes)?;
                    if raw.is_some()
                        || !self.domains.iter().any(|adapter| {
                            adapter.supports(&record.kind)
                                && adapter.supports_document_pages_for_kind(&record.kind)
                        })
                    {
                        // A restored immutable payload is not an editable document.
                        // Recheck the descriptor and its references in Author only.
                        let refs = self
                            .validate_archived_row(reader, author, &record, raw, &mut payloads)
                            .await?;
                        requirements.extend(
                            self.check_asset_references(reader, head, &refs, false, &mut budget)
                                .await?,
                        );
                        changes.push(ProjectChange::AssetRevisionChanged {
                            asset: author.asset,
                            before: None,
                            after: author.saved_revision,
                        });
                        continue;
                    }
                }
                let cached = self
                    .lock()
                    .map_err(|e| invalid(e.to_string()))?
                    .opened
                    .get(&author.asset)
                    .map(|doc| Arc::clone(&doc.opened));
                let doc = if let Some(cached) = cached {
                    cached
                } else {
                    Arc::new(
                        self.read_document(reader, head, author.asset, false, None, &mut budget)
                            .await?,
                    )
                };
                if author != doc.source {
                    return Err(damaged("changed document does not match save source"));
                }
                for dep in &doc.dependencies {
                    authorize(&self.metadata.policies, &self.principal, dep)?;
                    requirements.insert(dep.clone());
                }
                changes.push(ProjectChange::AssetRevisionChanged {
                    asset: author.asset,
                    before: saved.and_then(|saved| saved.saved_revision),
                    after: author.saved_revision,
                });
                changes.push(ProjectChange::WorkingCopyChanged {
                    asset: author.asset,
                    dirty: false,
                });
            }
            if !replaced_imports.is_empty() {
                self.verify_import_replacements(reader, head, &replaced_imports, &mut budget)
                    .await?;
            }
        }
        if !changes.is_empty() {
            next.saved = next.author;
            next.saved_metadata = next.metadata;
            next.saved_through = next
                .sequence
                .checked_add(1)
                .ok_or_else(|| invalid("document sequence exhausted"))?;
        }
        Ok(changes)
    }
}

fn nested(path: &str, parent: &str) -> bool {
    path.strip_prefix(parent)
        .is_some_and(|rest| rest.starts_with('/'))
}

fn selected_directory(
    head: &DocumentStorageHead,
    source: ProjectDocumentSource,
) -> DocumentDirectorySource {
    match source {
        ProjectDocumentSource::Author if head.author_directory != head.saved_directory => {
            DocumentDirectorySource::Author(head.author_directory)
        }
        _ => DocumentDirectorySource::Saved(head.saved_directory),
    }
}

fn check_project_command(
    state: &State,
    expected: ProjectRevision,
    command_id: ProjectCommandId,
) -> PortResult<()> {
    check_command(state, command_id)?;
    if state.pending.is_some() {
        return Err(busy());
    }
    if expected.value() < state.result_index.expired_through() {
        return Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::ResultDetailsExpired,
            "document project command",
            "the original project command source is below the acknowledged result watermark",
        ));
    }
    if expected.value() != state.author.sequence {
        return Err(conflict("project author revision changed"));
    }
    Ok(())
}
