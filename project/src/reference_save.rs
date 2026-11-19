//! Scoped publication over the existing author state and one history.
//! The original request/policy/source are frozen before materialization. IDs
//! never consume a competing tail's generator; no producer is inferred from ID.
use super::*;
use crate::reference_format as refs;
use db::AssetId;
use serde::Serialize;
use std::sync::Mutex;

pub(crate) enum ReferenceSavePrepareStep<G> {
    Ready(crate::ProjectPreparedSessionSave<G>),
    Project {
        ticket: ReferenceSaveProjectionTicket,
        task: refs::FrozenPrefixProjection,
    },
}
pub(crate) struct ReferenceSaveProjectionTicket {
    request: ProjectCommandRequest,
    expected: ProjectEditCursor,
    history: crate::ProjectSessionSaveHistory,
    source: refs::LiveSource,
    epoch: u64,
    allocation: u64,
    policy: u64,
    adapters: usize,
}
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(crate) fn begin_reference_save_prepare(
        &self,
        request: &ProjectCommandRequest,
        expected: ProjectEditCursor,
        history: crate::ProjectSessionSaveHistory,
    ) -> Result<ReferenceSavePrepareStep<G>, ProjectCommandError> {
        let runtime = self
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("Save projection source missing"))?;
        // Existing CID/flight facts and true no-ops never create projection work.
        let has_save = {
            runtime
                .lane
                .lock()
                .map_err(|_| refs::invalid("Save lane poisoned"))?
                .save
                .is_some()
        };
        if runtime.result_facts.contains_key(&request.command_id) || has_save {
            return self
                .reference_save_review(request, expected, history)
                .map(ReferenceSavePrepareStep::Ready);
        }
        let noop = self.reference_save_preflight(request, expected)?;
        let immutable_cid = runtime
            .results
            .get(&request.command_id.to_string(), &mut refs::Budget::hot())?
            .is_some();
        if immutable_cid || noop || runtime.projection_source().is_some() {
            return self
                .reference_save_review(request, expected, history)
                .map(ReferenceSavePrepareStep::Ready);
        }
        let ticket = ReferenceSaveProjectionTicket {
            request: request.clone(),
            expected,
            history,
            source: runtime.live_source(),
            epoch: self.state_epoch,
            allocation: self.review_allocation_epoch,
            policy: self.entrypoint_policy_generation,
            adapters: self.domain_adapters.len(),
        };
        let task = runtime.freeze_prefix_projection()?;
        Ok(ReferenceSavePrepareStep::Project { ticket, task })
    }
    pub(crate) fn resume_reference_save_prepare(
        &self,
        ticket: ReferenceSaveProjectionTicket,
        completion: refs::ReferenceProjectionCompletion,
    ) -> Result<ReferenceSavePrepareStep<G>, ProjectCommandError> {
        let runtime = self
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("Save projection source missing"))?;
        let projection = completion.projection_source()?;
        if runtime.live_source() != ticket.source
            || completion.source() != ticket.source
            || runtime.projection_source().as_ref() != Some(&projection)
            || self.state_epoch != ticket.epoch
            || self.review_allocation_epoch != ticket.allocation
            || self.entrypoint_policy_generation != ticket.policy
            || self.domain_adapters.len() != ticket.adapters
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "Save projection original source changed",
            ));
        }
        // Recheck the original request and permissions before deriving IDs from N.
        self.reference_save_review(&ticket.request, ticket.expected, ticket.history)
            .map(ReferenceSavePrepareStep::Ready)
    }
    pub(super) async fn drive_reference_save_prepare(
        &self,
        request: &ProjectCommandRequest,
        expected: ProjectEditCursor,
        history: crate::ProjectSessionSaveHistory,
    ) -> Result<crate::ProjectPreparedSessionSave<G>, ProjectCommandError> {
        let mut step = self.begin_reference_save_prepare(request, expected, history)?;
        loop {
            step = match step {
                ReferenceSavePrepareStep::Ready(prepared) => return Ok(prepared),
                ReferenceSavePrepareStep::Project { ticket, task } => {
                    let completion = task.drive().await?;
                    self.resume_reference_save_prepare(ticket, completion)?
                }
            };
        }
    }
    /// Checks original request/selected permissions without CAS materialization.
    /// Returns true only for a semantic no-op; it allocates no saved IDs.
    pub(super) fn reference_save_preflight(
        &self,
        request: &ProjectCommandRequest,
        expected: ProjectEditCursor,
    ) -> Result<bool, ProjectCommandError> {
        self.validate_request(request)?;
        self.authorize(&request.principal, "project.view")?;
        refs::require(expected == self.edit_cursor(), "Save author cursor changed")?;
        refs::require(
            !request.dry_run && request.merge_key.is_none(),
            "Save request flags",
        )?;
        let runtime = self
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("Save reference source missing"))?;
        let owner = match &request.command {
            ProjectCommand::SaveAll | ProjectCommand::SaveSettings => None,
            ProjectCommand::CommitWorkingCopy { asset, .. } => Some(*asset),
            _ => {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::Unsupported,
                    "Save scope is outside scalar profile",
                ));
            }
        };
        if let Some(owner) = owner {
            refs::require(
                runtime.owners.contains_key(&owner),
                "Save selected owner missing",
            )?;
        }
        let physical = self
            .published_state
            .as_ref()
            .ok_or_else(|| refs::invalid("actual Published state absent"))?;
        super::reference_resource_save::require_partial_target(
            &request.command,
            &self.state,
            runtime.selected_resource_catalog_value.as_ref(),
            physical,
        )?;
        let settings_scope = matches!(
            request.command,
            ProjectCommand::SaveAll | ProjectCommand::SaveSettings
        );
        if settings_scope
            && (matches!(request.command, ProjectCommand::SaveSettings)
                || runtime.settings != runtime.selected_settings
                || runtime.settings != runtime.physical_settings)
        {
            self.authorize(&request.principal, "project.settings.edit")?;
            self.authorize_settings_main(
                &request.principal,
                self.state.entrypoints.get("main").copied(),
            )?;
        }
        let folders_scope = matches!(request.command, ProjectCommand::SaveAll);
        let folders_dirty = runtime.folders_ref != runtime.selected_folders_ref;
        if folders_scope && folders_dirty {
            self.authorize(&request.principal, "project.domain.commit")?;
        }
        let paths_dirty = !super::reference_asset_paths::same_paths(
            runtime.catalog_value.as_ref(),
            runtime.selected_resource_catalog_value.as_ref(),
        );
        if folders_scope && paths_dirty {
            self.authorize(&request.principal, "project.domain.commit")?;
        }
        if folders_scope
            && (runtime.archive != runtime.selected_archive
                || runtime.archive != runtime.physical_archive
                || runtime.folders_ref != runtime.physical_folders
                || !super::reference_resource_save::same_resource_business(
                    &self.state.catalog,
                    &physical.catalog,
                ))
        {
            self.authorize(&request.principal, "project.domain.commit")?;
        }
        for id in super::reference_resource_save::physical_changed_owners(
            &request.command,
            &runtime.owners,
            &runtime.selections,
            &runtime.physical_selections,
        ) {
            // 仍在Author的原body targets会由下面原gate核；此处补真实P中已退休/已逻辑撤销的owner。
            if runtime.owners.contains_key(&id) {
                continue;
            }
            for capability in ["asset.view", "project.domain.commit"] {
                self.authorize_requirement(
                    &request.principal,
                    &crate::AuthorizationRequirement::asset(&physical.catalog, capability, id),
                )?;
            }
        }
        let mut noop = (!folders_scope || !paths_dirty)
            && (!settings_scope || runtime.settings == runtime.selected_settings)
            && (!folders_scope || !folders_dirty);
        for (id, author) in &runtime.owners {
            if matches!(request.command, ProjectCommand::SaveSettings)
                || owner.is_some_and(|owner| owner != *id)
            {
                continue;
            }
            for capability in ["asset.view", "project.domain.commit"] {
                self.authorize_requirement(
                    &request.principal,
                    &crate::AuthorizationRequirement::asset(&self.state.catalog, capability, *id),
                )?;
            }
            let saved = runtime.selections.get(id);
            let copy = self
                .state
                .working_copies
                .get(id)
                .ok_or_else(|| refs::invalid("selected author copy missing"))?;
            refs::require(
                copy.revision == author.revision
                    && copy.dirty == saved.is_none_or(|s| author.image != s.image),
                "selected author source metadata",
            )?;
            let domain = self.adapter_for(*id)?;
            let descriptor = domain
                .persistence_descriptor()
                .ok_or_else(|| refs::invalid("selected domain profile absent"))?;
            refs::require(
                copy.bytes.size_upper_bound() as u64 <= descriptor.max_body_bytes,
                "selected body bound before materialization",
            )?;
            noop &= saved
                .is_some_and(|s| s.image == author.image && s.author_revision == author.revision)
                && super::reference_resource_save::same_optional_saved(
                    saved,
                    runtime.physical_selections.get(id),
                );
        }
        if matches!(request.command, ProjectCommand::SaveAll) {
            noop &= super::reference_resource_save::same_resource_business(
                &self.state.catalog,
                &physical.catalog,
            ) && self.state.folders == physical.folders
                && runtime.archive_value.as_ref() == runtime.selected_archive_value.as_ref()
                && runtime.archive == runtime.physical_archive
                && self.state.catalog.project_name == physical.catalog.project_name
                && self.state.catalog.project_metadata == physical.catalog.project_metadata
                && self.state.entrypoints == physical.entrypoints;
        } else if matches!(request.command, ProjectCommand::SaveSettings) {
            noop &= self.state.catalog.project_name == physical.catalog.project_name
                && self.state.catalog.project_metadata == physical.catalog.project_metadata
                && self.state.entrypoints == physical.entrypoints;
        }
        Ok(noop)
    }
    pub(crate) fn reference_save_prepare_failure(
        &self,
        request: &ProjectCommandRequest,
        error: ProjectCommandError,
    ) -> crate::ProjectSessionSaveResult {
        self.reference_save_failure(request, error)
    }
}

#[derive(Clone)]
pub(super) struct SaveSelection {
    pub owner: db::AssetId,
    pub author: refs::AuthorOwner,
    pub before: Option<refs::SavedOwner>,
    pub reuse: Option<refs::SavedOwner>,
    pub acted: bool,
    pub body: crate::ProjectDocumentBytes,
    pub domain: Arc<dyn ProjectDomainAdapter>,
    pub revision: db::AssetRevisionId,
}
pub(super) struct SaveBinding {
    pub project: db::ProjectId,
    pub request: ProjectCommandRequest,
    pub expected: ProjectEditCursor,
    /// 全项目已保存前缀；Settings scope不能跨其它未保存的owner。
    /// expected仍是本次scope的冻结作者坐标，二者不能互换。
    pub saved_through: ProjectEditCursor,
    pub policy: crate::ProjectSessionSaveHistory,
    pub digest: db::BlobId,
    pub frozen_digest: db::BlobId,
    pub live_source: refs::LiveSource,
    pub source: refs::ProjectionSource,
    pub epoch: u64,
    pub allocation: u64,
    pub policy_generation: u64,
    pub history: OperationHistory<ProjectChangeSet>,
    pub selected: Vec<SaveSelection>,
    pub settings: Option<refs::SettingsSelectionChange>,
    pub folders: Option<refs::FoldersSelectionChange>,
    pub resource_catalog: Option<refs::ResourceSelectionChange>,
    pub archive: Option<refs::ArchiveSelectionChange>,
    pub physical_changed: bool,
    pub at: chrono::DateTime<chrono::Utc>,
    pub checkpoint_id: Option<db::ChangeSetId>,
    pub preview: crate::ProjectCommandPreview,
    pub requirements: Vec<crate::AuthorizationRequirement>,
}
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(super) fn prepare_reference_save_binding(
        &self,
        request: &ProjectCommandRequest,
        expected: ProjectEditCursor,
        policy: crate::ProjectSessionSaveHistory,
    ) -> Result<SaveBinding, ProjectCommandError> {
        self.validate_request(request)?;
        self.authorize(&request.principal, "project.view")?;
        refs::require(expected == self.edit_cursor(), "Save author cursor changed")?;
        refs::require(
            !request.dry_run && request.merge_key.is_none(),
            "Save request flags",
        )?;
        let reference = self
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("reference authority missing"))?;
        let profile = match &request.command {
            ProjectCommand::SaveAll | ProjectCommand::SaveSettings => None,
            ProjectCommand::CommitWorkingCopy { asset, .. } => Some(*asset),
            _ => {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::Unsupported,
                    "Save scope is outside scalar profile",
                ));
            }
        };
        if let Some(owner) = profile {
            refs::require(
                reference.owners.contains_key(&owner),
                "Save selected owner missing",
            )?;
        }
        let physical = self
            .published_state
            .as_ref()
            .ok_or_else(|| refs::invalid("actual Published state absent"))?;
        super::reference_resource_save::require_partial_target(
            &request.command,
            &self.state,
            reference.selected_resource_catalog_value.as_ref(),
            physical,
        )?;
        let history_name = match policy {
            crate::ProjectSessionSaveHistory::Checkpoint => "checkpoint",
            crate::ProjectSessionSaveHistory::Preserve => "preserve",
        };
        let mut budget = refs::Budget::hot();
        let digest = refs::save_binding(request, expected, policy.into(), &mut budget)?;
        let selected_ids: Vec<_> = reference
            .owners
            .keys()
            .filter(|id| {
                !matches!(request.command, ProjectCommand::SaveSettings)
                    && profile.is_none_or(|target| target == **id)
            })
            .copied()
            .collect();
        let source = reference
            .projection_source()
            .ok_or_else(|| refs::invalid("Save N projection is pending"))?;
        let frozen_digest =
            refs::frozen_save_binding(digest, &source.state, &selected_ids, &mut budget)?;
        let namespace = cell_id::NamespacedIdGenerator::new(reference.project.into_raw());
        let mut selected = Vec::new();
        let mut requirements = BTreeSet::new();
        let mut changes = Vec::new();
        let settings_main = self.state.entrypoints.get("main").copied();
        let settings = if matches!(request.command, ProjectCommand::SaveSettings)
            || (matches!(request.command, ProjectCommand::SaveAll)
                && reference.settings != reference.selected_settings)
        {
            let required = crate::AuthorizationRequirement::project(
                &self.state.catalog,
                "project.settings.edit",
            );
            self.authorize_requirement(&request.principal, &required)?;
            requirements.insert(required);
            self.authorize_settings_main(&request.principal, settings_main)?;
            if let Some(asset) = settings_main {
                requirements.insert(crate::AuthorizationRequirement::asset(
                    &self.state.catalog,
                    "asset.view",
                    asset,
                ));
            }
            (reference.settings != reference.selected_settings).then(|| {
                refs::SettingsSelectionChange {
                    before: reference.selected_settings.clone(),
                    after: reference.settings.clone(),
                }
            })
        } else {
            None
        };
        if let Some(edge) = &settings {
            changes.push(ProjectChange::SettingsSavedSelectionChanged {
                before: edge.before.digest,
                after: edge.after.digest,
            });
        }
        let folders = if matches!(request.command, ProjectCommand::SaveAll)
            && reference.folders_ref != reference.selected_folders_ref
        {
            let required = crate::AuthorizationRequirement::project(
                &self.state.catalog,
                "project.domain.commit",
            );
            self.authorize_requirement(&request.principal, &required)?;
            requirements.insert(required);
            requirements.insert(crate::AuthorizationRequirement::project(
                &self.state.catalog,
                "project.view",
            ));
            Some(refs::FoldersSelectionChange {
                before: reference.selected_folders_ref.clone(),
                after: reference.folders_ref.clone(),
            })
        } else {
            None
        };
        if let Some(edge) = &folders {
            changes.push(ProjectChange::FoldersSavedSelectionChanged {
                before: edge.before.digest,
                after: edge.after.digest,
            });
        }
        let resource_catalog = if matches!(request.command, ProjectCommand::SaveAll)
            && super::reference_resources::resource_projection_token(
                reference.catalog_value.as_ref(),
                &mut budget,
            )? != super::reference_resources::resource_projection_token(
                reference.selected_resource_catalog_value.as_ref(),
                &mut budget,
            )? {
            let required = crate::AuthorizationRequirement::project(
                &self.state.catalog,
                "project.domain.commit",
            );
            self.authorize_requirement(&request.principal, &required)?;
            requirements.insert(required);
            requirements.insert(crate::AuthorizationRequirement::project(
                &self.state.catalog,
                "project.view",
            ));
            let before = super::reference_resources::resource_projection_token(
                reference.selected_resource_catalog_value.as_ref(),
                &mut budget,
            )?;
            let after = super::reference_resources::resource_projection_token(
                reference.catalog_value.as_ref(),
                &mut budget,
            )?;
            changes.push(ProjectChange::ResourceSavedSelectionChanged { before, after });
            Some(refs::ResourceSelectionChange {
                before: reference.selected_resource_catalog.clone(),
                after: reference.catalog.clone(),
            })
        } else {
            None
        };
        let archive = if matches!(request.command, ProjectCommand::SaveAll)
            && reference.archive != reference.selected_archive
        {
            let required = crate::AuthorizationRequirement::project(
                &self.state.catalog,
                "project.domain.commit",
            );
            self.authorize_requirement(&request.principal, &required)?;
            requirements.insert(required);
            changes.push(ProjectChange::ResourceArchiveSavedSelectionChanged {
                before: reference.selected_archive.digest,
                after: reference.archive.digest,
            });
            Some(refs::ArchiveSelectionChange {
                before: reference.selected_archive.clone(),
                after: reference.archive.clone(),
            })
        } else {
            None
        };
        for (&owner, author) in &reference.owners {
            if matches!(request.command, ProjectCommand::SaveSettings)
                || profile.is_some_and(|target| target != owner)
            {
                continue;
            }
            let before = reference.selections.get(&owner);
            let reuse = super::reference_resource_save::reusable_candidate(
                author,
                before,
                reference.physical_selections.get(&owner),
            );
            let copy = self
                .state
                .working_copies
                .get(&owner)
                .ok_or_else(|| refs::invalid("selected author copy missing"))?;
            refs::require(
                copy.revision == author.revision
                    && copy.dirty == before.is_none_or(|s| author.image != s.image),
                "selected author source metadata",
            )?;
            let domain = self.adapter_for(owner)?;
            let descriptor = domain
                .persistence_descriptor()
                .ok_or_else(|| refs::invalid("selected domain profile absent"))?;
            refs::require(
                copy.bytes.size_upper_bound() as u64 <= descriptor.max_body_bytes,
                "selected body bound before materialization",
            )?;
            for capability in ["asset.view", "project.domain.commit"] {
                let required =
                    crate::AuthorizationRequirement::asset(&self.state.catalog, capability, owner);
                self.authorize_requirement(&request.principal, &required)?;
                requirements.insert(required);
            }
            let revision = if let Some(reuse) = &reuse {
                reuse.revision
            } else {
                let value = namespace.derive::<db::AssetRevisionId>(format!(
                    "reference-saved-revision/1/{}/{frozen_digest}/{owner}/{}",
                    request.command_id, author.image
                ));
                refs::require(
                    !self.state.catalog.revisions.contains_key(&value),
                    "saved revision key already bound",
                )?;
                value
            };
            if before.map(|s| s.revision) != Some(revision) {
                changes.push(ProjectChange::AssetRevisionChanged {
                    asset: owner,
                    before: before.map(|s| s.revision),
                    after: Some(revision),
                });
            }
            if copy.dirty {
                changes.push(ProjectChange::WorkingCopyChanged {
                    asset: owner,
                    dirty: false,
                });
            }
            let acted = reuse.as_ref().is_none_or(|target| {
                !super::reference_resource_save::same_optional_saved(before, Some(target))
                    || !super::reference_resource_save::same_optional_saved(
                        reference.physical_selections.get(&owner),
                        Some(target),
                    )
            });
            selected.push(SaveSelection {
                owner,
                author: author.clone(),
                before: before.cloned(),
                reuse,
                acted,
                body: copy.bytes.clone(),
                domain,
                revision,
            });
        }
        if matches!(request.command, ProjectCommand::SaveAll) {
            for owner in reference
                .selections
                .keys()
                .filter(|id| !reference.owners.contains_key(id))
            {
                for capability in ["asset.view", "project.domain.commit"] {
                    let required = crate::AuthorizationRequirement::asset(
                        &self.state.catalog,
                        capability,
                        *owner,
                    );
                    self.authorize_requirement(&request.principal, &required)?;
                    requirements.insert(required);
                }
            }
        }
        let all_scope = matches!(request.command, ProjectCommand::SaveAll);
        let physical_metadata_changed = all_scope
            && (!super::reference_resource_save::same_resource_business(
                &self.state.catalog,
                &physical.catalog,
            ) || reference.folders_ref != reference.physical_folders
                || reference.archive != reference.physical_archive);
        if physical_metadata_changed {
            let required = crate::AuthorizationRequirement::project(
                &self.state.catalog,
                "project.domain.commit",
            );
            self.authorize_requirement(&request.principal, &required)?;
            requirements.insert(required);
            requirements.insert(crate::AuthorizationRequirement::project(
                &self.state.catalog,
                "project.view",
            ));
        }
        if matches!(
            request.command,
            ProjectCommand::SaveAll | ProjectCommand::SaveSettings
        ) && reference.settings != reference.physical_settings
        {
            let required = crate::AuthorizationRequirement::project(
                &self.state.catalog,
                "project.settings.edit",
            );
            self.authorize_requirement(&request.principal, &required)?;
            requirements.insert(required);
            self.authorize_settings_main(&request.principal, settings_main)?;
            if let Some(id) = settings_main {
                requirements.insert(crate::AuthorizationRequirement::asset(
                    &self.state.catalog,
                    "asset.view",
                    id,
                ));
            }
        }
        for id in super::reference_resource_save::physical_changed_owners(
            &request.command,
            &reference.owners,
            &reference.selections,
            &reference.physical_selections,
        ) {
            for capability in ["asset.view", "project.domain.commit"] {
                let required =
                    crate::AuthorizationRequirement::asset(&physical.catalog, capability, id);
                self.authorize_requirement(&request.principal, &required)?;
                requirements.insert(required);
            }
        }
        refs::require(selected.len() <= refs::MAX_ACTIVE_AUTHORS, "Save K bound")?;
        let logical_body_changed = selected.iter().any(|s| {
            s.before
                .as_ref()
                .is_none_or(|old| old.revision != s.revision)
        });
        let removed = matches!(request.command, ProjectCommand::SaveAll)
            && reference
                .selections
                .keys()
                .any(|id| !reference.owners.contains_key(id));
        let logical_changed = logical_body_changed
            || removed
            || settings.is_some()
            || folders.is_some()
            || resource_catalog.is_some()
            || archive.is_some();
        let checkpoint_id =
            if logical_changed && policy == crate::ProjectSessionSaveHistory::Checkpoint {
                Some(namespace.derive::<db::ChangeSetId>(format!(
                    "reference-save-checkpoint/1/{}/{frozen_digest}",
                    request.command_id
                )))
            } else {
                None
            };
        let metadata_dirty = reference.folders_ref != reference.selected_folders_ref
            || reference.archive != reference.selected_archive
            || super::reference_resources::resource_projection_token(
                reference.catalog_value.as_ref(),
                &mut budget,
            )? != super::reference_resources::resource_projection_token(
                reference.selected_resource_catalog_value.as_ref(),
                &mut budget,
            )?;
        let saved_through = if super::reference_resource_save::covers_frozen_author(
            &request.command,
            &reference.owners,
            &reference.selections,
            metadata_dirty,
            reference.settings != reference.selected_settings,
        ) {
            expected
        } else {
            reference.saved_through
        };
        let physical_changed = !self.reference_save_preflight(request, expected)?;
        let preview = crate::ProjectCommandPreview {
            command_id: request.command_id,
            expected_revision: request.expected_revision,
            changes,
            affected_assets: selected.iter().map(|s| s.owner).collect(),
            semantic_mapping: Vec::new(),
            imported_assets: Default::default(),
        };
        Ok(SaveBinding {
            project: reference.project,
            request: request.clone(),
            expected,
            saved_through,
            policy,
            digest,
            frozen_digest,
            live_source: reference.live_source(),
            source,
            epoch: self.state_epoch,
            allocation: self.review_allocation_epoch,
            policy_generation: self.entrypoint_policy_generation,
            history: self.history.clone(),
            selected,
            settings,
            folders,
            resource_catalog,
            archive,
            physical_changed,
            at: chrono::Utc::now(),
            checkpoint_id,
            preview,
            requirements: requirements.into_iter().collect(),
        })
    }
}

#[derive(Clone)]
struct RuntimeCapture {
    project: db::ProjectId,
    head: refs::ConfirmedHead,
    fence: crate::ProjectReferenceWriterGuard,
    author: refs::Index,
    saved: refs::Index,
    images: refs::Index,
    results: refs::Index,
    result_ledger: refs::QuotaSet,
    result_fact_ledger: refs::QuotaSet,
    history_ledger: refs::HistoryLedger,
    history_baseline: BTreeMap<AssetId, refs::ObjectRef>,
    owners: BTreeMap<AssetId, refs::AuthorOwner>,
    selections: BTreeMap<AssetId, refs::SavedOwner>,
    physical: BTreeMap<AssetId, refs::SavedOwner>,
    catalog: refs::ObjectRef,
    catalog_value: Arc<db::ResourceCatalog>,
    settings: refs::ObjectRef,
    selected_settings: refs::ObjectRef,
    selected_settings_value: Arc<db::ProjectSettings>,
    archive: refs::ObjectRef,
    selected_archive: refs::ObjectRef,
    archive_value: Arc<refs::ResourceArchive>,
    selected_archive_value: Arc<refs::ResourceArchive>,
    folders_value: Arc<refs::Folders>,
    selected_folders_value: Arc<refs::Folders>,
    selected_resource_catalog: refs::ObjectRef,
    selected_resource_catalog_ref: refs::ObjectRef,
    selected_resource_catalog_value: Arc<db::ResourceCatalog>,
    folders: Option<refs::ObjectRef>,
    selected_folders: Option<refs::ObjectRef>,
    folders_ref: refs::ObjectRef,
    selected_folders_ref: refs::ObjectRef,
    sequence: u64,
    state: Option<refs::ObjectRef>,
    live_source: refs::LiveSource,
    projection_source: Option<refs::ProjectionSource>,
    pending: refs::PendingReservations,
    control: refs::ControlReservation,
    projection: refs::HistoryProjection,
    expired: u64,
}
impl RuntimeCapture {
    fn from_runtime(value: &refs::Runtime) -> Result<Self, ProjectCommandError> {
        Ok(Self {
            project: value.project,
            head: value.head.clone(),
            fence: value
                .fence
                .clone()
                .ok_or_else(|| refs::invalid("Save requires writer guard"))?,
            author: value.author.clone(),
            saved: value.saved.clone(),
            images: value.images.clone(),
            results: value.results.clone(),
            result_ledger: value.result_ledger.clone(),
            result_fact_ledger: value.result_fact_ledger.clone(),
            history_ledger: value.history_ledger.clone(),
            history_baseline: value.history_baseline.clone(),
            owners: value.owners.clone(),
            selections: value.selections.clone(),
            physical: value.physical_selections.clone(),
            catalog: value.catalog.clone(),
            catalog_value: value.catalog_value.clone(),
            settings: value.settings.clone(),
            selected_settings: value.selected_settings.clone(),
            selected_settings_value: value.selected_settings_value.clone(),
            archive: value.archive.clone(),
            selected_archive: value.selected_archive.clone(),
            archive_value: value.archive_value.clone(),
            selected_archive_value: value.selected_archive_value.clone(),
            folders_value: value.folders_value.clone(),
            selected_folders_value: value.selected_folders_value.clone(),
            selected_resource_catalog: value.selected_resource_catalog.clone(),
            selected_resource_catalog_ref: value.selected_resource_catalog.clone(),
            selected_resource_catalog_value: value.selected_resource_catalog_value.clone(),
            folders: value.folders.clone(),
            selected_folders: value.selected_folders.clone(),
            folders_ref: value.folders_ref.clone(),
            selected_folders_ref: value.selected_folders_ref.clone(),
            sequence: value.sequence,
            state: value.projection_source().map(|source| source.state),
            live_source: value.live_source(),
            projection_source: value.projection_source(),
            pending: value.pending_reservations.clone(),
            control: value.control_reservation.clone(),
            projection: value.source_history.clone(),
            expired: value.expired_result_snapshots_through,
        })
    }
}
#[derive(Clone)]
struct LiveSnapshot {
    runtime: RuntimeCapture,
    copies: BTreeMap<AssetId, crate::ProjectWorkingCopy>,
    tombstones: Vec<crate::ProjectResourceTombstone>,
    asset_publication:
        BTreeMap<AssetId, (Option<db::AssetRevisionId>, chrono::DateTime<chrono::Utc>)>,
    catalog_time: chrono::DateTime<chrono::Utc>,
    cursor: ProjectEditCursor,
    revision: ProjectRevision,
    epoch: u64,
    policy: u64,
    allocation: u64,
    history: OperationHistory<ProjectChangeSet>,
}
impl LiveSnapshot {
    fn capture<S: AsyncStorage, G: IdGenerator + Clone>(
        session: &ProjectResourceSession<S, G>,
    ) -> Result<Self, ProjectCommandError> {
        let runtime = RuntimeCapture::from_runtime(
            session
                .reference
                .as_ref()
                .ok_or_else(|| refs::invalid("reference Save source missing"))?,
        )?;
        refs::require(
            session.state.catalog.assets.len() <= refs::MAX_ACTIVE_AUTHORS
                && session
                    .state
                    .catalog
                    .assets
                    .len()
                    .checked_add(session.state.catalog.retired_assets.len())
                    .is_some_and(|n| n <= refs::MAX_KNOWN_RESOURCE_IDENTITIES)
                && session.state.working_copies.len() == runtime.owners.len(),
            "Save live owner scope",
        )?;
        Ok(Self {
            runtime,
            copies: session.state.working_copies.clone(),
            tombstones: session.state.tombstones.clone(),
            asset_publication: session
                .state
                .catalog
                .assets
                .iter()
                .map(|(id, a)| (*id, (a.current_revision, a.updated_at)))
                .collect(),
            catalog_time: session.state.catalog.updated_at,
            cursor: session.edit_cursor(),
            revision: session.revision,
            epoch: session.state_epoch,
            policy: session.entrypoint_policy_generation,
            allocation: session.review_allocation_epoch,
            history: session.history.clone(),
        })
    }
}
#[derive(Clone, Copy)]
pub(super) enum AcceptedTailKind {
    Execute,
    Undo,
    Redo,
    Noop,
}
#[derive(Clone)]
pub(super) struct AcceptedSaveTail {
    kind: AcceptedTailKind,
    entry: Option<db::operation_history::HistoryEntryLease<ProjectChangeSet>>,
    before: Option<refs::ObjectRef>,
    after: Option<refs::ObjectRef>,
    live_before: refs::LiveSource,
    live_after: refs::LiveSource,
    frame: Option<refs::ObjectRef>,
    reservation: refs::WalReservation,
    command_id: crate::ProjectCommandId,
    binding: db::BlobId,
    terminal: refs::ObjectRef,
    entry_ref: Option<refs::ObjectRef>,
    sequence: u64,
    from: ProjectEditCursor,
    to: ProjectEditCursor,
    before_history: OperationHistory<ProjectChangeSet>,
    after_history: OperationHistory<ProjectChangeSet>,
}
struct SaveCapture {
    binding: Arc<SaveBinding>,
    author: ProjectResourceState,
    physical: ProjectResourceState,
    live: LiveSnapshot,
}
#[derive(Clone, Copy, Eq, PartialEq)]
enum ReferenceSavePhase {
    Preparing,
    Sealed,
    Writing,
    KnownFailed,
    Unknown,
    Confirmed,
    Complete,
}
struct SaveFlightData {
    publisher: std::sync::Weak<()>,
    phase: ReferenceSavePhase,
    live: LiveSnapshot,
    tail: Vec<AcceptedSaveTail>,
    plan: Option<Arc<refs::PreparedPublication>>,
    candidate: Option<Arc<SaveCandidate>>,
    outcome: Option<Result<refs::ConfirmedHead, ProjectCommandError>>,
    budgets: Option<refs::ProjectionBudgets>,
    projection_task: Option<refs::FrozenPrefixProjection>,
    prepublication_failure: bool,
}
pub(crate) struct ReferenceSaveFlight {
    capture: Arc<SaveCapture>,
    data: Mutex<SaveFlightData>,
}
/// Cancelling any async worker returns its consumed budget to the same flight.
/// A projection task owns the slot while it is being driven and is retained
/// separately in SaveFlightData so cancellation cannot erase that continuation.
struct SaveBudgetLease<'a> {
    flight: &'a ReferenceSaveFlight,
    value: Option<refs::ProjectionBudgets>,
}
impl<'a> SaveBudgetLease<'a> {
    fn take(flight: &'a ReferenceSaveFlight) -> Result<Self, ProjectCommandError> {
        let value = flight
            .data
            .lock()
            .map_err(|_| refs::invalid("Save flight poisoned"))?
            .budgets
            .take()
            .ok_or_else(|| refs::invalid("Save budget already owned"))?;
        Ok(Self {
            flight,
            value: Some(value),
        })
    }
    fn budgets(&mut self) -> &mut refs::ProjectionBudgets {
        self.value.as_mut().expect("Save budget lease owned")
    }
}
impl Drop for SaveBudgetLease<'_> {
    fn drop(&mut self) {
        if let Some(value) = self.value.take() {
            if let Ok(mut data) = self.flight.data.lock() {
                debug_assert!(data.budgets.is_none());
                data.budgets = Some(value);
            }
        }
    }
}
struct SaveCandidate {
    images: refs::Index,
    saved: refs::Index,
    results: refs::Index,
    result_ledger: refs::QuotaSet,
    result_fact_ledger: refs::QuotaSet,
    history_ledger: refs::HistoryLedger,
    history_baseline: BTreeMap<AssetId, refs::ObjectRef>,
    selections: BTreeMap<AssetId, refs::SavedOwner>,
    physical_selections: BTreeMap<AssetId, refs::SavedOwner>,
    history: OperationHistory<ProjectChangeSet>,
    catalog: refs::ObjectRef,
    settings: refs::ObjectRef,
    selected_settings: refs::ObjectRef,
    selected_settings_value: Arc<db::ProjectSettings>,
    archive: refs::ObjectRef,
    selected_archive: refs::ObjectRef,
    archive_value: Arc<refs::ResourceArchive>,
    selected_archive_value: Arc<refs::ResourceArchive>,
    folders_value: Arc<refs::Folders>,
    selected_folders_value: Arc<refs::Folders>,
    selected_resource_catalog: refs::ObjectRef,
    selected_resource_catalog_ref: refs::ObjectRef,
    selected_resource_catalog_value: Arc<db::ResourceCatalog>,
    folders: Option<refs::ObjectRef>,
    selected_folders: Option<refs::ObjectRef>,
    folders_ref: refs::ObjectRef,
    selected_folders_ref: refs::ObjectRef,
    author_folders: BTreeSet<db::AssetPath>,
    author_tombstones: Vec<crate::ProjectResourceTombstone>,
    author_catalog: Arc<db::ResourceCatalog>,
    state: refs::ObjectRef,
    sequence: u64,
    next_revision: ProjectRevision,
    physical: ProjectResourceState,
    physical_archive: refs::ObjectRef,
    physical_folders: refs::ObjectRef,
    physical_settings: refs::ObjectRef,
    records: Vec<db::AssetRevision>,
    changes: Vec<ProjectChange>,
    terminal_fact: Arc<refs::TerminalResult>,
    receipt_principal: Arc<PrincipalContext>,
    live: LiveSnapshot,
    expired: u64,
    next_epoch: u64,
}
pub(super) struct FrozenReferenceSave {
    publisher: Arc<()>,
    pub(super) flight: Arc<ReferenceSaveFlight>,
    lane: Arc<Mutex<refs::PublicationLane>>,
    finished: bool,
}
pub(super) struct CompletedReferenceSave {
    pub(super) flight: Arc<ReferenceSaveFlight>,
    lane: Arc<Mutex<refs::PublicationLane>>,
}

#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) struct ReferenceSaveProbe {
    pub(crate) phase: &'static str,
    pub(crate) identity: usize,
    pub(crate) project: db::ProjectId,
    pub(crate) command_id: crate::ProjectCommandId,
    pub(crate) expected: ProjectEditCursor,
    pub(crate) publisher_live: bool,
    pub(crate) prepublication_failure: bool,
    pub(crate) plan: Option<crate::ProjectReferencePublicationRecovery>,
    pub(crate) parent: Option<refs::BudgetAllowance>,
    pub(crate) projection: Option<refs::BudgetAllowance>,
    pub(crate) publication: Option<refs::BudgetAllowance>,
    pub(crate) budget_leased: bool,
}

#[cfg(test)]
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    /// 仅给独立测试观察原flight；不能设置phase、制造完成或注入预算。
    pub(crate) fn reference_save_probe_for_test(
        &self,
    ) -> Result<Option<ReferenceSaveProbe>, ProjectCommandError> {
        let Some(runtime) = &self.reference else {
            return Ok(None);
        };
        let flight = runtime
            .lane
            .lock()
            .map_err(|_| refs::invalid("Save probe lane poisoned"))?
            .save
            .clone();
        let Some(flight) = flight else {
            return Ok(None);
        };
        let data = flight
            .data
            .lock()
            .map_err(|_| refs::invalid("Save probe flight poisoned"))?;
        let phase = match data.phase {
            ReferenceSavePhase::Preparing => "Preparing",
            ReferenceSavePhase::Sealed => "Sealed",
            ReferenceSavePhase::Writing => "Writing",
            ReferenceSavePhase::KnownFailed => "KnownFailed",
            ReferenceSavePhase::Unknown => "Unknown",
            ReferenceSavePhase::Confirmed => "Confirmed",
            ReferenceSavePhase::Complete => "Complete",
        };
        Ok(Some(ReferenceSaveProbe {
            phase,
            identity: Arc::as_ptr(&flight) as usize,
            project: flight.capture.binding.project,
            command_id: flight.capture.binding.request.command_id,
            expected: flight.capture.binding.expected,
            publisher_live: data.publisher.upgrade().is_some(),
            prepublication_failure: data.prepublication_failure,
            plan: data.plan.as_ref().map(|plan| plan.recovery_context()),
            parent: data
                .budgets
                .as_ref()
                .map(|b| b.parent.remaining_allowance()),
            projection: data
                .budgets
                .as_ref()
                .map(|b| b.projection.remaining_allowance()),
            publication: data
                .budgets
                .as_ref()
                .map(|b| b.publication.remaining_allowance()),
            budget_leased: data.budgets.is_none(),
        }))
    }
}
impl ReferenceSaveFlight {
    fn retained_prepublication_failure(data: &SaveFlightData) -> bool {
        data.phase == ReferenceSavePhase::KnownFailed
            && data.prepublication_failure
            && data
                .outcome
                .as_ref()
                .is_some_and(|outcome| outcome.is_err())
    }

    pub(crate) fn acceptance_gate(&self) -> Result<(), ProjectCommandError> {
        let data = self
            .data
            .lock()
            .map_err(|_| refs::invalid("Save flight poisoned"))?;
        if data.phase == ReferenceSavePhase::Preparing && data.tail.len() < 256 {
            Ok(())
        } else {
            Err(ProjectCommandError::new(
                ProjectErrorCode::OperationFailed,
                "Save publication Busy; command has not been accepted",
            ))
        }
    }
    pub(crate) fn needs_reconcile(&self) -> bool {
        self.data
            .lock()
            .map(|data| {
                matches!(
                    data.phase,
                    ReferenceSavePhase::Unknown | ReferenceSavePhase::Confirmed
                ) || ((matches!(
                    data.phase,
                    ReferenceSavePhase::Preparing | ReferenceSavePhase::Sealed
                ) || Self::retained_prepublication_failure(&data))
                    && data.publisher.upgrade().is_none())
            })
            .unwrap_or(true)
    }
    pub(crate) fn uncertain(&self) -> bool {
        self.data
            .lock()
            .map(|d| d.phase == ReferenceSavePhase::Unknown)
            .unwrap_or(true)
    }
    pub(crate) fn owns_transition(
        &self,
        source: &[u8],
        actual: &[u8],
    ) -> Result<bool, ProjectCommandError> {
        let data = self
            .data
            .lock()
            .map_err(|_| refs::invalid("Save flight poisoned"))?;
        Ok(data
            .plan
            .as_ref()
            .is_some_and(|p| p.source() == Some(source) && p.recognizes_head(actual)))
    }
}

fn same_owner(a: &refs::AuthorOwner, b: &refs::AuthorOwner) -> bool {
    a.owner == b.owner
        && a.image == b.image
        && a.revision == b.revision
        && a.auxiliary == b.auxiliary
        && a.pinned_content == b.pinned_content
}
fn same_selection(a: &refs::SavedOwner, b: &refs::SavedOwner) -> bool {
    a.owner == b.owner
        && a.image == b.image
        && a.author_revision == b.author_revision
        && a.revision == b.revision
        && a.updated_at == b.updated_at
}
fn actual_selection_changes(
    live: &LiveSnapshot,
    selections: &BTreeMap<AssetId, refs::SavedOwner>,
) -> Result<Vec<ProjectChange>, ProjectCommandError> {
    let mut changes = Vec::new();
    for (owner, image) in &live.runtime.owners {
        let before = live
            .asset_publication
            .get(owner)
            .ok_or_else(|| refs::invalid("completion active publication source missing"))?;
        let after = selections.get(owner);
        let pin = after.map(|s| s.revision);
        if before.0 != pin {
            changes.push(ProjectChange::AssetRevisionChanged {
                asset: *owner,
                before: before.0,
                after: pin,
            });
        }
        let dirty = after.is_none_or(|s| image.image != s.image);
        if live
            .copies
            .get(owner)
            .ok_or_else(|| refs::invalid("completion active body missing"))?
            .dirty
            != dirty
        {
            changes.push(ProjectChange::WorkingCopyChanged {
                asset: *owner,
                dirty,
            });
        }
    }
    Ok(changes)
}
fn replay_history(
    capture: &SaveCapture,
    live: &LiveSnapshot,
    tail: &[AcceptedSaveTail],
    checkpoint: Option<&ProjectChangeSet>,
    published: &[refs::SelectionChange],
    paths: &mut refs::AssetPathsReplay,
) -> Result<
    (
        OperationHistory<ProjectChangeSet>,
        BTreeMap<AssetId, refs::SavedOwner>,
        refs::ObjectRef,
        refs::ObjectRef,
    ),
    ProjectCommandError,
> {
    refs::require(tail.len() <= 256, "accepted Save tail bound")?;
    let mut original_history = capture.binding.history.clone();
    let mut original_state = capture.binding.source.state.clone();
    let mut original_live = capture.binding.live_source.clone();
    let mut sequence = capture.live.runtime.sequence;
    let mut cursor = capture.binding.expected;
    let mut history = capture.binding.history.clone();
    let mut owners = capture.live.runtime.owners.clone();
    let mut selections = capture.live.runtime.selections.clone();
    let mut settings = capture.live.runtime.settings.clone();
    let mut selected_settings = capture.live.runtime.selected_settings.clone();
    let mut folders = capture.live.runtime.folders_ref.clone();
    let mut selected_folders = capture.live.runtime.selected_folders_ref.clone();
    if let Some(checkpoint) = checkpoint {
        let effect = &checkpoint
            .reference_entry()
            .ok_or_else(|| refs::invalid("Save checkpoint proof"))?
            .effect;
        refs::interpret_save_effect(
            effect,
            false,
            &mut owners,
            &mut selections,
            &mut settings,
            &mut selected_settings,
            &mut folders,
            &mut selected_folders,
            paths,
        )?;
        let plan = history
            .prepare_record::<ProjectResourceState>(checkpoint.clone())
            .map_err(history_error)?;
        history.commit_prepared::<ProjectResourceState>(plan);
    }
    if checkpoint.is_none() {
        if let Some(edge) = &capture.binding.archive {
            paths.selected_archive = edge.after.clone();
        }
        if let Some(edge) = &capture.binding.resource_catalog {
            paths.selected = edge.after.clone();
        }
        if let Some(edge) = &capture.binding.folders {
            selected_folders = edge.after.clone();
        }
        if let Some(edge) = &capture.binding.settings {
            selected_settings = edge.after.clone();
        }
        for edge in published {
            if let Some(after) = &edge.after {
                selections.insert(edge.owner, after.clone());
            } else {
                selections.remove(&edge.owner);
            }
        }
    }
    for accepted in tail {
        refs::require(
            sequence.checked_add(1) == Some(accepted.sequence)
                && accepted.before.as_ref() == Some(&original_state)
                && accepted.live_before == original_live
                && accepted.live_after == original_live.next_event(accepted.sequence)?
                && accepted.from == cursor
                && accepted.before_history.shares_root_with(&original_history),
            "continuous actual accepted Save tail",
        )?;
        refs::replay_save_step(
            match accepted.kind {
                AcceptedTailKind::Execute => refs::SaveReplayKind::Execute,
                AcceptedTailKind::Undo => refs::SaveReplayKind::Undo,
                AcceptedTailKind::Redo => refs::SaveReplayKind::Redo,
                AcceptedTailKind::Noop => refs::SaveReplayKind::Noop,
            },
            accepted.entry.as_ref(),
            checkpoint,
            &mut history,
            &mut owners,
            &mut selections,
            &mut settings,
            &mut selected_settings,
            &mut folders,
            &mut selected_folders,
            paths,
        )?;
        if !matches!(accepted.kind, AcceptedTailKind::Noop) {
            refs::require(
                accepted.from.seq.checked_add(1) == Some(accepted.to.seq),
                "tail author step",
            )?;
        }
        sequence = accepted.sequence;
        cursor = accepted.to;
        original_state = accepted
            .after
            .clone()
            .ok_or_else(|| refs::invalid("Save tail projection missing"))?;
        original_live = accepted.live_after.clone();
        original_history = accepted.after_history.clone();
    }
    refs::require(
        sequence == live.runtime.sequence
            && cursor == live.cursor
            && live.runtime.state.as_ref() == Some(&original_state)
            && original_live == live.runtime.live_source
            && original_history.shares_root_with(&live.history),
        "completion source is exact accepted tail, not refreshed freeze baseline",
    )?;
    refs::require(
        owners.len() == live.runtime.owners.len()
            && owners.iter().all(|(owner, a)| {
                live.runtime
                    .owners
                    .get(owner)
                    .is_some_and(|b| same_owner(a, b))
            }),
        "Save changed actual accepted semantic endpoints",
    )?;
    for (owner, selection) in &live.runtime.selections {
        if !published.iter().any(|s| s.owner == *owner) {
            refs::require(
                selections
                    .get(owner)
                    .is_some_and(|s| same_selection(s, selection)),
                "Save overwrote unselected owner metadata",
            )?;
        }
    }
    refs::require(
        settings == live.runtime.settings,
        "Save tail preserves active author Settings",
    )?;
    refs::require(
        folders == live.runtime.folders_ref,
        "Save tail preserves active author folders",
    )?;
    Ok((history, selections, selected_settings, selected_folders))
}

/// Aggregate owning Arc metadata only after the original Save budget is leased.
fn projected_prefix_objects(
    pending: &refs::PendingReservations,
    budget: &mut refs::Budget,
) -> Result<refs::ObjectBatch, ProjectCommandError> {
    let mut objects = refs::ObjectBatch::default();
    for row in pending.ordered(budget)? {
        let event = row
            .projected()
            .ok_or_else(|| refs::invalid("Save prefix projection pending"))?;
        objects.merge_charged(&event.objects, budget)?;
    }
    Ok(objects)
}

/// Materialized frozen K, prepared before sealing the actual accepted tail.
/// The one cold budget is moved into final construction; no phase borrows a
/// fresh allowance for work already performed here.
struct PreparedSelection {
    witness: refs::FrozenSaveWitness,
    baseline_updates: BTreeMap<AssetId, refs::ObjectRef>,
    objects: refs::ObjectBatch,
    image_refs: Vec<(refs::ImageId, refs::ObjectRef)>,
    records: Vec<db::AssetRevision>,
    selected: Vec<refs::SelectionChange>,
    body_targets: Vec<refs::SavedBodyProof>,
    physical: ProjectResourceState,
    physical_selections: BTreeMap<AssetId, refs::SavedOwner>,
}
impl ReferenceSaveFlight {
    async fn prepare_selected<S: AsyncStorage>(
        &self,
        storage: &S,
        b: &mut refs::Budget,
    ) -> Result<PreparedSelection, ProjectCommandError> {
        let capture = &self.capture;
        let binding = &capture.binding;
        let project = binding.project;
        capture.live.runtime.fence.check(project)?;
        let mut objects = projected_prefix_objects(&capture.live.runtime.pending, b)?;
        let header: refs::StateRoot = refs::read_mixed(
            storage,
            &objects,
            &binding.source.state,
            project,
            refs::Role::StateRoot,
            b,
        )
        .await?;
        refs::require(header.cursor == binding.expected, "frozen header cursor")?;
        let mut author_paths = Vec::new();
        let mut saved_paths = Vec::new();
        let mut image_paths = BTreeMap::new();
        for (owner, author) in &capture.live.runtime.owners {
            author_paths.push(capture.live.runtime.author.membership(
                &owner.to_string(),
                project,
                &mut objects,
                b,
            )?);
            let key = author.image.to_string();
            if !image_paths.contains_key(&key) {
                image_paths.insert(
                    key.clone(),
                    capture
                        .live
                        .runtime
                        .images
                        .membership(&key, project, &mut objects, b)?,
                );
            }
        }
        for (owner, saved) in &capture.live.runtime.selections {
            saved_paths.push(capture.live.runtime.saved.membership(
                &owner.to_string(),
                project,
                &mut objects,
                b,
            )?);
            let key = saved.image.to_string();
            if !image_paths.contains_key(&key) {
                image_paths.insert(
                    key.clone(),
                    capture
                        .live
                        .runtime
                        .images
                        .membership(&key, project, &mut objects, b)?,
                );
            }
        }
        let actual_publication: refs::PublishedCommit = refs::read_mixed(
            storage,
            &objects,
            &capture.live.runtime.head.head.root_view.published_commit,
            project,
            refs::Role::PublishedCommit,
            b,
        )
        .await?;
        let actual_index =
            refs::Index::load(storage, &actual_publication.owners, project, b).await?;
        let mut physical_paths = Vec::new();
        for owner in capture.live.runtime.physical.keys() {
            physical_paths.push(actual_index.membership(
                &owner.to_string(),
                project,
                &mut objects,
                b,
            )?);
        }
        let physical_witness = refs::FrozenPhysicalWitness {
            publication: capture
                .live
                .runtime
                .head
                .head
                .root_view
                .published_commit
                .clone(),
            catalog: actual_publication.catalog.clone(),
            owners: physical_paths,
        };
        let mut image_refs = Vec::new();
        let mut baseline_updates = BTreeMap::new();
        let mut records = Vec::new();
        let mut selected = Vec::new();
        let mut body_targets = Vec::new();
        super::reference_folders::reserve_state(&capture.physical, 1, b)?;
        let mut physical = capture.physical.clone();
        let all = matches!(binding.request.command, ProjectCommand::SaveAll);
        let settings_scope = all || matches!(binding.request.command, ProjectCommand::SaveSettings);
        let business = if all {
            &capture.author.catalog
        } else {
            &capture.physical.catalog
        };
        physical.catalog = (*super::reference_resources::project_resource_metadata(
            &capture.author.catalog,
            business,
            b,
        )?)
        .clone();
        let settings_source = if settings_scope {
            &capture.author
        } else {
            &capture.physical
        };
        physical
            .catalog
            .project_name
            .clone_from(&settings_source.catalog.project_name);
        physical
            .catalog
            .project_metadata
            .clone_from(&settings_source.catalog.project_metadata);
        physical
            .entrypoints
            .clone_from(&settings_source.entrypoints);
        if all {
            super::reference_folders::reserve_state(&capture.author, 1, b)?;
            physical.folders.clone_from(&capture.author.folders);
            physical.tombstones.clone_from(&capture.author.tombstones);
        }
        physical
            .working_copies
            .retain(|id, _| physical.catalog.assets.contains_key(id));
        let mut physical_selections = capture.live.runtime.physical.clone();
        if all {
            physical_selections.retain(|id, _| capture.author.catalog.assets.contains_key(id));
        }
        let mut logical_after = capture.live.runtime.selections.clone();
        if all {
            logical_after.retain(|id, _| capture.author.catalog.assets.contains_key(id));
        }
        for selection in &binding.selected {
            if !selection.acted {
                let existing = selection.reuse.as_ref().ok_or_else(|| {
                    refs::invalid("unchanged target cannot require a new revision")
                })?;
                logical_after.insert(selection.owner, existing.clone());
                physical_selections.insert(selection.owner, existing.clone());
                continue;
            }
            let (after, saved_body) = if let Some(reuse) = &selection.reuse {
                let record = capture
                    .author
                    .catalog
                    .revisions
                    .get(&reuse.revision)
                    .ok_or_else(|| {
                        refs::invalid("reused immutable revision absent from known library")
                    })?;
                let raw = refs::saved_content_reference(project, reuse, record, b)?;
                let image_ref = capture
                    .live
                    .runtime
                    .images
                    .get(&reuse.image.to_string(), b)?
                    .ok_or_else(|| refs::invalid("reused Saved image absent"))?;
                let image: refs::Image =
                    refs::read_mixed(storage, &objects, image_ref, project, refs::Role::Image, b)
                        .await?;
                refs::verify_saved_image(
                    project,
                    reuse,
                    &raw,
                    &image,
                    selection.domain.as_ref(),
                    b,
                )?;
                let bytes = refs::read_mixed_raw(storage, &objects, &raw, project, b).await?;
                baseline_updates.insert(selection.owner, raw);
                let body = if let Some(state) = selection.body.working_state() {
                    crate::ProjectDocumentBytes::with_baseline(state.clone(), bytes)
                } else {
                    bytes.into()
                };
                (reuse.clone(), body)
            } else {
                let descriptor = selection
                    .domain
                    .persistence_descriptor()
                    .ok_or_else(|| refs::invalid("selected domain profile missing"))?;
                let bound = selection.body.size_upper_bound() as u64;
                refs::require(
                    bound <= descriptor.max_body_bytes,
                    "selected body before allocation",
                )?;
                // 先从原父预算锁定本次同步工作的完整峰值；结束只返还未使用部分。
                // 原排版可比规范输出短，不能分配输出后才尝试取得驻留额度，也不能
                // 对两个微小 owner 永久扣掉两份领域最大正文。
                let output_bound = descriptor.max_body_bytes;
                let upper = refs::BudgetAllowance {
                    visits: 0,
                    logical_io: 0,
                    work: bound
                        .checked_mul(3)
                        .and_then(|input| input.checked_add(output_bound.checked_mul(4)?))
                        .and_then(|work| work.checked_add(512))
                        .ok_or_else(|| refs::budget("selected canonical work upper"))?,
                    stage: bound
                        .checked_add(
                            output_bound
                                .checked_mul(5)
                                .ok_or_else(|| refs::budget("selected canonical stage upper"))?,
                        )
                        .and_then(|stage| stage.checked_add(512))
                        .ok_or_else(|| refs::budget("selected canonical stage upper"))?,
                    resident: bound
                        .checked_add(
                            output_bound
                                .checked_mul(3)
                                .ok_or_else(|| refs::budget("selected canonical resident upper"))?,
                        )
                        .and_then(|resident| resident.checked_add(512))
                        .ok_or_else(|| refs::budget("selected canonical resident upper"))?,
                };
                let (raw, saved_body) = b.with_escrow(upper, |scope| {
                    scope.stage(bound)?;
                    // materialize、原输入校验和canonical解码先收费；输出编码/校验
                    // 按已锁的领域上界保守收费，失败也不退款已执行的codec工作。
                    scope.work(
                        bound
                            .checked_mul(3)
                            .and_then(|input| input.checked_add(output_bound.checked_mul(2)?))
                            .ok_or_else(|| refs::budget("selected canonical domain passes"))?,
                    )?;
                    let bytes = selection.body.materialize(output_bound as usize)?;
                    scope.resident(bytes.len() as u64)?;
                    let canonical = match refs::canonical_author_content(
                        selection.domain.as_ref(),
                        selection.owner,
                        bytes,
                    ) {
                        Ok(value) => value,
                        Err(error) => {
                            // 输出容量未知，但helper可能已经分配/校验；保留相应
                            // 上界费用，不能把失败当作未发生任何输出工作。
                            scope.stage(output_bound.checked_mul(2).ok_or_else(|| {
                                refs::budget("failed selected canonical staging")
                            })?)?;
                            scope.resident(output_bound)?;
                            return Err(error);
                        }
                    };
                    scope.stage(
                        (canonical.capacity() as u64)
                            .checked_mul(2)
                            .ok_or_else(|| refs::budget("selected canonical vector staging"))?,
                    )?;
                    scope.resident(canonical.capacity() as u64)?;
                    let metadata = (std::mem::size_of::<crate::ProjectDocumentBytes>()
                        + std::mem::size_of::<Vec<u8>>()
                        + 12 * std::mem::size_of::<usize>())
                        as u64;
                    scope.work(metadata)?;
                    scope.stage(metadata)?;
                    // 在分配RawBody的Arc及Saved基线之前消费实际峰值。Vec在
                    // 不同字节分支直接move，不能再收一次同payload驻留。
                    scope.resident(
                        (canonical.len() as u64)
                            .checked_add(metadata)
                            .ok_or_else(|| refs::budget("selected canonical RawBody resident"))?,
                    )?;
                    // 比较与raw哈希的费用也只来自本scope。
                    scope.work(canonical.len() as u64)?;
                    let raw = objects.raw(project, Arc::from(canonical.as_slice()), scope)?;
                    let saved_body = if canonical.as_slice() == bytes {
                        selection.body.clone()
                    } else {
                        match selection.body.working_state() {
                            Some(state) => {
                                crate::ProjectDocumentBytes::with_baseline(state.clone(), canonical)
                            }
                            None => canonical.into(),
                        }
                    };
                    Ok((raw, saved_body))
                })?;
                baseline_updates.insert(selection.owner, raw.clone());
                let old_image = capture
                    .live
                    .runtime
                    .images
                    .get(&selection.author.image.to_string(), b)?
                    .ok_or_else(|| refs::invalid("frozen selected image missing"))?;
                let mut image: refs::Image =
                    refs::read_mixed(storage, &objects, old_image, project, refs::Role::Image, b)
                        .await?;
                refs::require(
                    image.id == selection.author.image
                        && image.owner == selection.owner
                        && image.author_revision == selection.author.revision
                        && image.auxiliary == selection.author.auxiliary
                        && image.pinned_content == selection.author.pinned_content,
                    "selected exact frozen image witness",
                )?;
                refs::descriptor_matches(
                    &refs::descriptor(selection.domain.as_ref())?,
                    &image.codec,
                )?;
                image.representation = refs::Representation::Full {
                    body: raw.clone(),
                    semantic_digest: raw.digest,
                };
                let image_ref = objects.put(project, refs::Role::Image, &image, b)?;
                objects.ledger_image(&image_ref, &image);
                image_refs.push((image.id, image_ref));
                let message = match &binding.request.command {
                    ProjectCommand::CommitWorkingCopy { message, .. } => message.clone(),
                    _ => binding.request.label.clone(),
                };
                let record = db::AssetRevision {
                    id: selection.revision,
                    asset_id: selection.owner,
                    parent: selection.before.as_ref().map(|s| s.revision),
                    author: binding.request.principal.principal(),
                    created_at: binding.at,
                    message,
                    blobs: std::iter::once(db::BlobReference {
                        role: "content".into(),
                        blob: raw.digest,
                        len: raw.length,
                    })
                    .chain(selection.author.auxiliary.iter().cloned())
                    .collect(),
                };
                refs::require(
                    !physical.catalog.revisions.contains_key(&record.id),
                    "immutable saved revision already bound",
                )?;
                physical.catalog.revisions.insert(record.id, record.clone());
                records.push(record);
                let after = refs::SavedOwner {
                    owner: selection.owner,
                    image: selection.author.image,
                    author_revision: selection.author.revision,
                    revision: selection.revision,
                    updated_at: binding.at,
                };
                (after, saved_body)
            };
            let member = image_paths
                .get(&selection.author.image.to_string())
                .ok_or_else(|| refs::invalid("acted original target image membership missing"))?;
            let record = physical
                .catalog
                .revisions
                .get(&after.revision)
                .ok_or_else(|| refs::invalid("acted target real revision missing"))?;
            let content = refs::saved_content_reference(project, &after, record, b)?;
            body_targets.push(refs::SavedBodyProof {
                target: refs::ResourceImageProof {
                    owner: selection.owner,
                    image: selection.author.image,
                    reference: member.value.clone(),
                },
                selection: after.clone(),
                content: refs::ResourceContentProof {
                    blob_role: "content".into(),
                    owner: selection.owner,
                    revision: Some(after.revision),
                    content,
                },
            });
            logical_after.insert(selection.owner, after.clone());
            physical_selections.insert(selection.owner, after.clone());
            let asset = physical
                .catalog
                .assets
                .get_mut(&selection.owner)
                .ok_or_else(|| refs::invalid("physical selected asset missing"))?;
            asset.current_revision = Some(after.revision);
            asset.updated_at = asset.updated_at.max(after.updated_at);
            physical.working_copies.insert(
                selection.owner,
                crate::ProjectWorkingCopy {
                    domain: selection.domain.domain().to_string(),
                    revision: selection.author.revision,
                    bytes: saved_body,
                    dirty: false,
                },
            );
        }
        let keys: BTreeSet<_> = capture
            .live
            .runtime
            .selections
            .keys()
            .chain(logical_after.keys())
            .copied()
            .collect();
        for owner in keys {
            let before = capture.live.runtime.selections.get(&owner);
            let after = logical_after.get(&owner);
            if !super::reference_resource_save::same_optional_saved(before, after) {
                selected.push(refs::SelectionChange {
                    owner,
                    before: before.cloned(),
                    after: after.cloned(),
                });
            }
        }
        refs::require(
            selected.len() <= refs::MAX_OWNER_SET_DIFFERENCES
                && physical_selections.len() <= refs::MAX_ACTIVE_AUTHORS,
            "saved sparse difference/physical bound",
        )?;
        for (&owner, slot) in &physical_selections {
            let asset = physical.catalog.assets.get_mut(&owner).ok_or_else(|| {
                refs::invalid("physical selected owner missing from target inventory")
            })?;
            asset.current_revision = Some(slot.revision);
            asset.updated_at = asset.updated_at.max(slot.updated_at);
        }
        let witness = refs::FrozenSaveWitness {
            physical: physical_witness,
            body_targets: body_targets.clone(),
            source: binding.source.state.clone(),
            header,
            author: author_paths,
            saved: saved_paths,
            images: image_paths.into_values().collect(),
        };

        Ok(PreparedSelection {
            witness,
            baseline_updates,
            objects,
            image_refs,
            records,
            selected,
            body_targets,
            physical,
            physical_selections,
        })
    }
    async fn build<S: AsyncStorage>(
        &self,
        storage: &S,
        live: LiveSnapshot,
        tail: &[AcceptedSaveTail],
        prepared: PreparedSelection,
        b: &mut refs::Budget,
    ) -> Result<(Arc<refs::PreparedPublication>, Arc<SaveCandidate>), ProjectCommandError> {
        use db::ReversibleOperation;
        let capture = &self.capture;
        let binding = &capture.binding;
        let project = binding.project;
        live.runtime.fence.check(project)?;
        refs::require(
            live.runtime.head.bytes.as_ref() == capture.live.runtime.head.bytes.as_ref(),
            "Save lane physical source changed",
        )?;
        let PreparedSelection {
            witness,
            baseline_updates,
            objects: selected_objects,
            image_refs,
            records,
            selected,
            body_targets,
            mut physical,
            physical_selections,
        } = prepared;
        refs::require(
            live.runtime.results.len() < 4096,
            "settled result details need compaction/backpressure",
        )?;
        let mut objects = projected_prefix_objects(&live.runtime.pending, b)?;
        let prefix_objects: BTreeSet<_> = objects.refs.keys().cloned().collect();
        objects.merge(selected_objects, b)?;
        let mut images = live.runtime.images.clone();
        for (id, reference) in image_refs {
            images = images.put(id.to_string(), reference, b)?;
        }
        let published_time = binding.at.max(live.catalog_time);
        physical.catalog.updated_at = published_time;
        // Unselected physical slots and metadata are copied from the actual
        // previous publication, never from a whole logical Saved-root switch.
        for (owner, old) in &live.runtime.physical {
            let owns_physical_slot = match &binding.request.command {
                ProjectCommand::SaveAll => true,
                ProjectCommand::CommitWorkingCopy { asset, .. } => asset == owner,
                ProjectCommand::SaveSettings => false,
                _ => return Err(refs::invalid("Save scope unsupported")),
            };
            if !owns_physical_slot {
                refs::require(
                    physical_selections
                        .get(owner)
                        .is_some_and(|now| same_selection(old, now)),
                    "unselected physical Saved metadata changed",
                )?;
            }
        }
        let revision = self
            .capture
            .live
            .runtime
            .head
            .head
            .root_view
            .published_commit
            .clone();
        let predecessor: refs::PublishedCommit = refs::read_mixed(
            storage,
            &objects,
            &revision,
            project,
            refs::Role::PublishedCommit,
            b,
        )
        .await?;
        let next_revision = ProjectRevision::new(
            predecessor
                .publication_generation
                .checked_add(1)
                .ok_or_else(|| refs::budget("publication revision"))?,
        );
        physical
            .validate()
            .map_err(|e| refs::invalid(e.to_string()))?;
        let physical_catalog = objects.put(project, refs::Role::Catalog, &physical.catalog, b)?;
        let physical_settings = if matches!(
            binding.request.command,
            ProjectCommand::SaveAll | ProjectCommand::SaveSettings
        ) {
            capture.live.runtime.settings.clone()
        } else {
            predecessor.settings.clone()
        };
        let mut physical_index = refs::Index::default();
        for (owner, selection) in &physical_selections {
            let r = objects.put(project, refs::Role::SavedOwner, selection, b)?;
            physical_index = physical_index.put(owner.to_string(), r, b)?;
        }
        let published = refs::PublishedCommit {
            archive: if matches!(binding.request.command, ProjectCommand::SaveAll) {
                capture.live.runtime.archive.clone()
            } else {
                predecessor.archive.clone()
            },
            folders: if matches!(binding.request.command, ProjectCommand::SaveAll) {
                capture.live.runtime.folders.clone()
            } else {
                predecessor.folders.clone()
            },
            parent: Some(live.runtime.head.head.root_view.published_commit.clone()),
            publication_generation: next_revision.value(),
            catalog: physical_catalog.clone(),
            settings: physical_settings,
            owners: physical_index.project(project, &mut objects, b)?,
            principal: binding.request.principal.clone(),
            at: published_time,
        };
        let published_ref = objects.put(project, refs::Role::PublishedCommit, &published, b)?;
        let original = objects.put(
            project,
            refs::Role::Request,
            &refs::RequestDataBorrowed::Save {
                value: &binding.request,
                expected: binding.expected,
                history: binding.policy.into(),
            },
            b,
        )?;
        let checkpoint_change = if binding.checkpoint_id.is_some() {
            let effect = refs::Effect::SavedSelection {
                folders: binding.folders.clone(),
                resource_catalog: binding.resource_catalog.clone(),
                archive: binding.archive.clone(),
                settings: binding.settings.clone(),
                owners: selected.clone(),
                frozen_owners: capture.live.runtime.owners.values().cloned().collect(),
                frozen_saved: capture.live.runtime.selections.values().cloned().collect(),
                witness,
            };
            let effect_ref = objects.put(project, refs::Role::Effect, &effect, b)?;
            let mut forward = Vec::new();
            let mut reverse = Vec::new();
            for edge in &selected {
                if let Some(author) = capture.live.runtime.owners.get(&edge.owner) {
                    forward.push(ProjectChange::AssetRevisionChanged {
                        asset: edge.owner,
                        before: edge.before.as_ref().map(|s| s.revision),
                        after: edge.after.as_ref().map(|s| s.revision),
                    });
                    forward.push(ProjectChange::WorkingCopyChanged {
                        asset: edge.owner,
                        dirty: edge.after.as_ref().is_none_or(|s| s.image != author.image),
                    });
                }
            }
            for edge in selected.iter().rev() {
                if let Some(author) = capture.live.runtime.owners.get(&edge.owner) {
                    reverse.push(ProjectChange::AssetRevisionChanged {
                        asset: edge.owner,
                        before: edge.after.as_ref().map(|s| s.revision),
                        after: edge.before.as_ref().map(|s| s.revision),
                    });
                    reverse.push(ProjectChange::WorkingCopyChanged {
                        asset: edge.owner,
                        dirty: edge.before.as_ref().is_none_or(|s| s.image != author.image),
                    });
                }
            }
            if let Some(edge) = &binding.settings {
                forward.push(ProjectChange::SettingsSavedSelectionChanged {
                    before: edge.before.digest,
                    after: edge.after.digest,
                });
                reverse.push(ProjectChange::SettingsSavedSelectionChanged {
                    before: edge.after.digest,
                    after: edge.before.digest,
                });
            }
            if let Some(edge) = &binding.folders {
                forward.push(ProjectChange::FoldersSavedSelectionChanged {
                    before: edge.before.digest,
                    after: edge.after.digest,
                });
                reverse.push(ProjectChange::FoldersSavedSelectionChanged {
                    before: edge.after.digest,
                    after: edge.before.digest,
                });
            }
            if binding.resource_catalog.is_some() {
                let before = super::reference_resources::resource_projection_token(
                    capture
                        .live
                        .runtime
                        .selected_resource_catalog_value
                        .as_ref(),
                    b,
                )?;
                let after = super::reference_resources::resource_projection_token(
                    capture.live.runtime.catalog_value.as_ref(),
                    b,
                )?;
                forward.push(ProjectChange::ResourceSavedSelectionChanged { before, after });
                reverse.push(ProjectChange::ResourceSavedSelectionChanged {
                    before: after,
                    after: before,
                });
            }
            if let Some(edge) = &binding.archive {
                forward.push(ProjectChange::ResourceArchiveSavedSelectionChanged {
                    before: edge.before.digest,
                    after: edge.after.digest,
                });
                reverse.push(ProjectChange::ResourceArchiveSavedSelectionChanged {
                    before: edge.after.digest,
                    after: edge.before.digest,
                });
            }
            let producer = crate::entry_origin::EntryProducer::from_validated_request(
                project,
                &binding.request,
                crate::entry_origin::ProducerKind::ExplicitSaveCheckpoint,
                Some(binding.expected.into()),
            );
            let change = ProjectChangeSet::from_reference_selection(
                binding
                    .checkpoint_id
                    .ok_or_else(|| refs::invalid("genuine Save checkpoint ID missing"))?,
                &binding.request.label,
                selected.iter().map(|edge| edge.owner).collect(),
                forward,
                reverse,
                binding.requirements.clone(),
            )
            .with_fresh_entry_producer(producer)?;
            let wire = refs::Entry {
                logical_id: change.id,
                label: change.label.clone(),
                origin: refs::Origin::Single {
                    request: original.clone(),
                },
                effect: effect_ref,
                forward_requirements: binding.requirements.clone(),
                reverse_requirements: binding.requirements.clone(),
                charge: change.estimated_bytes() as u64,
            };
            let reference = objects.put(project, refs::Role::HistoryEntry, &wire, b)?;
            objects.ledger_entry(&reference, &wire, &effect);
            let change = change.with_reference_entry(refs::StoredEntry {
                reference,
                effect,
                request: original.clone(),
            });
            let change = if let Some(edge) = &binding.resource_catalog {
                change.with_asset_path_catalogs(
                    (
                        edge.before.clone(),
                        capture.live.runtime.selected_resource_catalog_value.clone(),
                    ),
                    (
                        edge.after.clone(),
                        capture.live.runtime.catalog_value.clone(),
                    ),
                    b,
                )?
            } else {
                change
            };
            let change = if let Some(edge) = &binding.folders {
                change.with_resource_folders(
                    (
                        edge.before.clone(),
                        capture.live.runtime.selected_folders_value.clone(),
                    ),
                    (
                        edge.after.clone(),
                        capture.live.runtime.folders_value.clone(),
                    ),
                    b,
                )?
            } else {
                change
            };
            let change = if let Some(edge) = &binding.archive {
                change.with_resource_archives(
                    (
                        edge.before.clone(),
                        capture.live.runtime.selected_archive_value.clone(),
                    ),
                    (
                        edge.after.clone(),
                        capture.live.runtime.archive_value.clone(),
                    ),
                    b,
                )?
            } else {
                change
            };
            let change = if let Some(edge) = &binding.settings {
                let before: db::ProjectSettings = refs::read_mixed(
                    storage,
                    &objects,
                    &edge.before,
                    project,
                    refs::Role::Settings,
                    b,
                )
                .await?;
                let after: db::ProjectSettings = refs::read_mixed(
                    storage,
                    &objects,
                    &edge.after,
                    project,
                    refs::Role::Settings,
                    b,
                )
                .await?;
                change.with_resource_settings(
                    (edge.before.clone(), Arc::new(before)),
                    (edge.after.clone(), Arc::new(after)),
                    b,
                )?
            } else {
                change
            };
            Some(change)
        } else {
            None
        };
        let mut paths = refs::AssetPathsReplay::new(
            super::reference_resources::resource_projection_token(
                capture.live.runtime.catalog_value.as_ref(),
                b,
            )?,
            capture.live.runtime.selected_resource_catalog_ref.clone(),
            capture.live.runtime.archive.clone(),
            capture.live.runtime.selected_archive.clone(),
        );
        paths.register(
            &capture.live.runtime.catalog,
            capture.live.runtime.catalog_value.as_ref(),
            b,
        )?;
        paths.register(
            &capture.live.runtime.selected_resource_catalog_ref,
            capture
                .live
                .runtime
                .selected_resource_catalog_value
                .as_ref(),
            b,
        )?;
        paths.register(
            &live.runtime.catalog,
            live.runtime.catalog_value.as_ref(),
            b,
        )?;
        paths.register(
            &live.runtime.selected_resource_catalog_ref,
            live.runtime.selected_resource_catalog_value.as_ref(),
            b,
        )?;
        if let Some(change) = &checkpoint_change {
            paths
                .read_effect(
                    storage,
                    &objects,
                    project,
                    &change
                        .reference_entry()
                        .ok_or_else(|| refs::invalid("path checkpoint missing"))?
                        .effect,
                    b,
                )
                .await?;
        }
        for accepted in tail {
            if let Some(entry) = &accepted.entry {
                paths
                    .read_effect(
                        storage,
                        &objects,
                        project,
                        &entry
                            .operation()
                            .reference_entry()
                            .ok_or_else(|| refs::invalid("path tail entry missing"))?
                            .effect,
                        b,
                    )
                    .await?;
            }
        }
        let (history, selections, selected_settings, selected_folders_ref) = replay_history(
            capture,
            &live,
            tail,
            checkpoint_change.as_ref(),
            &selected,
            &mut paths,
        )?;
        refs::require(
            paths.author
                == super::reference_resources::resource_projection_token(
                    live.runtime.catalog_value.as_ref(),
                    b,
                )?,
            "Save tail preserves M paths",
        )?;
        let selected_resource_catalog_ref = paths.selected.clone();
        let selected_resource_catalog = selected_resource_catalog_ref.clone();
        let selected_resource_catalog_value: db::ResourceCatalog = refs::read_mixed(
            storage,
            &objects,
            &selected_resource_catalog,
            project,
            refs::Role::Catalog,
            b,
        )
        .await?;
        let selected_resource_catalog_value = Arc::new(selected_resource_catalog_value);
        let selected_archive = paths.selected_archive.clone();
        let selected_archive_value: refs::ResourceArchive = refs::read_mixed(
            storage,
            &objects,
            &selected_archive,
            project,
            refs::Role::ResourceArchive,
            b,
        )
        .await?;
        let selected_archive_value = Arc::new(selected_archive_value);
        let archive = live.runtime.archive.clone();
        let archive_value = live.runtime.archive_value.clone();
        refs::require(paths.archive == archive, "Save tail exact author Archive M")?;
        let mut saved = refs::Index::default();
        for (owner, selection) in &selections {
            let r = objects.put(project, refs::Role::SavedOwner, selection, b)?;
            saved = saved.put(owner.to_string(), r, b)?;
        }
        // Save的C仅覆盖冻结来源当前可达图；旧热缓存可能含早先声明后已不可达的节点。
        // 全部有界history节点metadata实际编码进本D/ledger/CAS，沿原Save预算付费；
        // 不重编码Entry/领域正文，普通编辑热路径仍保留原cache。
        let mut history_objects = refs::ObjectBatch::default();
        let history_ref = refs::HistoryProjection::default().project(
            &history,
            project,
            published_ref.clone(),
            &mut history_objects,
            b,
        )?;
        objects.merge_charged(&history_objects, b)?;
        let mut history_baseline = live.runtime.history_baseline.clone();
        history_baseline.retain(|id, _| physical_selections.contains_key(id));
        history_baseline.extend(baseline_updates);
        let history_ledger = live.runtime.history_ledger.transition(
            project,
            objects.borrowed_ledger_plan(b)?,
            history_ref.clone(),
            &history_baseline.values().cloned().collect::<Vec<_>>(),
            b,
        )?;
        // Author Catalog保留M作者metadata，只应用本次逻辑Saved选择/修订；
        // physical Catalog独立保留实际N发布，不能把Saved伪造成current。
        let author_settings: db::ProjectSettings = refs::read_mixed(
            storage,
            &objects,
            &live.runtime.settings,
            project,
            refs::Role::Settings,
            b,
        )
        .await?;
        super::reference_settings::reserve_catalog_copy(live.runtime.catalog_value.as_ref(), 1, b)?;
        let mut author_catalog = live.runtime.catalog_value.as_ref().clone();
        for (id, record) in &physical.catalog.revisions {
            if let Some(old) = author_catalog.revisions.get(id) {
                refs::require(old == record, "Save immutable record rebound")?;
            } else {
                author_catalog.revisions.insert(*id, record.clone());
            }
        }
        author_catalog.project_metadata = Some(author_settings.metadata());
        author_catalog.project_name = author_settings.name;
        author_catalog.updated_at = author_catalog.updated_at.max(physical.catalog.updated_at);
        for (owner, asset) in &mut author_catalog.assets {
            if let Some(selection) = selections.get(owner) {
                asset.current_revision = Some(selection.revision);
                asset.updated_at = asset.updated_at.max(selection.updated_at);
            } else {
                asset.current_revision = None;
            }
            if let Some(published) = physical
                .catalog
                .assets
                .get(owner)
                .or_else(|| physical.catalog.retired_assets.get(owner))
            {
                asset.updated_at = asset.updated_at.max(published.updated_at);
            }
        }
        super::reference_resource_save::retain_publication_times(
            &mut author_catalog,
            &physical.catalog,
        )?;
        super::reference_resources::normalize_known_pins_from_sparse(
            &mut author_catalog,
            &selections,
        )?;
        let catalog = objects.put(project, refs::Role::Catalog, &author_catalog, b)?;
        let author_catalog = Arc::new(author_catalog);
        let settings = live.runtime.settings.clone();
        let mut changes = actual_selection_changes(&live, &selections)?;
        if selected_settings != live.runtime.selected_settings {
            changes.push(ProjectChange::SettingsSavedSelectionChanged {
                before: live.runtime.selected_settings.digest,
                after: selected_settings.digest,
            });
        }
        if selected_folders_ref != live.runtime.selected_folders_ref {
            changes.push(ProjectChange::FoldersSavedSelectionChanged {
                before: live.runtime.selected_folders_ref.digest,
                after: selected_folders_ref.digest,
            });
        }
        let before_paths = super::reference_resources::resource_projection_token(
            live.runtime.selected_resource_catalog_value.as_ref(),
            b,
        )?;
        let after_paths = super::reference_resources::resource_projection_token(
            selected_resource_catalog_value.as_ref(),
            b,
        )?;
        if before_paths != after_paths {
            changes.push(ProjectChange::ResourceSavedSelectionChanged {
                before: before_paths,
                after: after_paths,
            });
        }
        let folders = live.runtime.folders.clone();
        let folders_ref = live.runtime.folders_ref.clone();
        let selected_folders =
            if live.runtime.selected_folders.is_some() || binding.folders.is_some() {
                Some(selected_folders_ref.clone())
            } else {
                None
            };
        let folder_value = super::reference_folders::resolve_folders(
            storage,
            &objects,
            project,
            folders.as_ref(),
            &catalog,
            author_catalog.as_ref(),
            b,
        )
        .await?;
        refs::require(
            folder_value.reference == folders_ref,
            "Save author folders exact M",
        )?;
        let author_directories = super::reference_folders::validate_state(
            &folder_value.value,
            author_catalog.as_ref(),
            b,
        )?;
        let author_folders = author_directories.folders;
        let author_tombstones = live.tombstones.clone();
        let selected_directories = super::reference_folders::resolve_folders(
            storage,
            &objects,
            project,
            selected_folders.as_ref(),
            &selected_resource_catalog_ref,
            selected_resource_catalog_value.as_ref(),
            b,
        )
        .await?;
        refs::require(
            selected_directories.reference == selected_folders_ref,
            "Save selected folders exact selected paths source",
        )?;
        let selected_folders_value: refs::Folders = refs::read_mixed(
            storage,
            &objects,
            &selected_folders_ref,
            project,
            refs::Role::Folders,
            b,
        )
        .await?;
        let selected_folders_value = Arc::new(selected_folders_value);
        let folders_value = live.runtime.folders_value.clone();
        let selected_settings_value: db::ProjectSettings = refs::read_mixed(
            storage,
            &objects,
            &selected_settings,
            project,
            refs::Role::Settings,
            b,
        )
        .await?;
        let selected_settings_value = Arc::new(selected_settings_value);
        let selected_layer = super::reference_resources::project_resource_metadata(
            author_catalog.as_ref(),
            selected_resource_catalog_value.as_ref(),
            b,
        )?;
        super::reference_resource_save::validate_archive_layer(
            selected_archive_value.as_ref(),
            selected_layer.as_ref(),
            b,
        )?;
        refs::require(
            selected_settings_value
                .main
                .is_none_or(|id| selected_layer.assets.contains_key(&id)),
            "Save selected main membership",
        )?;
        if selected_archive != live.runtime.selected_archive {
            changes.push(ProjectChange::ResourceArchiveSavedSelectionChanged {
                before: live.runtime.selected_archive.digest,
                after: selected_archive.digest,
            });
        }
        let actual_diff = objects.put(project, refs::Role::Diff, &changes, b)?;
        let sequence = live
            .runtime
            .sequence
            .checked_add(1)
            .ok_or_else(|| refs::budget("Save WAL sequence"))?;
        let terminal = refs::TerminalResult {
            snapshot_folders: folders.clone(),
            snapshot_selected_folders: selected_folders.clone(),
            snapshot_selected_resource_catalog: selected_resource_catalog.clone(),
            snapshot_archive: archive.clone(),
            snapshot_selected_archive: selected_archive.clone(),
            wal_sequence: sequence,
            snapshot_owners: Vec::new(),
            snapshot_saved: Vec::new(),
            snapshot_catalog: catalog.clone(),
            snapshot_settings: settings.clone(),
            request: original.clone(),
            command_id: binding.request.command_id,
            binding: binding.digest,
            outcome: refs::TerminalOutcome::Publication {
                status: ProjectCommandStatus::Applied,
                saved_through: binding.saved_through,
            },
            published_revision: next_revision,
            from: live.cursor,
            to: live.cursor,
            history_summary: history_state(&history),
            actual_diff: actual_diff.clone(),
            changed_images: Vec::new(),
        };
        let terminal_ref = objects.put(project, refs::Role::TerminalResult, &terminal, b)?;
        // Details before this Save boundary retire; this Save's own receipt
        // stays available until the next Save. Proof/WAL roots remain independent.
        let result_ledger = refs::admit_result_details(
            &refs::QuotaSet::default(),
            project,
            &[terminal.request.clone(), actual_diff],
            b,
        )?;
        let result_fact_ledger = refs::admit_result_facts(
            &live.runtime.result_fact_ledger,
            project,
            &[terminal_ref.clone()],
            b,
        )?;
        let fact_metadata = terminal_ref
            .length
            .checked_add(128)
            .ok_or_else(|| refs::budget("Save fact metadata"))?;
        b.work(fact_metadata)?;
        b.stage(fact_metadata)?;
        b.resident(fact_metadata)?;
        let terminal_fact = Arc::new(terminal);
        let principal_bytes =
            refs::encode(&binding.request.principal, refs::DATA_BYTES, b)?.len() as u64;
        b.work(principal_bytes)?;
        b.stage(principal_bytes)?;
        b.resident(principal_bytes)?;
        let receipt_principal = Arc::new(binding.request.principal.clone());
        let results = live.runtime.results.put(
            binding.request.command_id.to_string(),
            terminal_ref.clone(),
            b,
        )?;
        let root = refs::StateRoot {
            folders: folders.clone(),
            selected_folders: selected_folders.clone(),
            selected_settings: Some(selected_settings.clone()),
            selected_resource_catalog: selected_resource_catalog.clone(),
            archive: archive.clone(),
            selected_archive: selected_archive.clone(),
            expired_result_snapshots_through: sequence,
            author: live.runtime.author.project(project, &mut objects, b)?,
            saved: saved.project(project, &mut objects, b)?,
            images: images.project(project, &mut objects, b)?,
            results: results.project(project, &mut objects, b)?,
            history: history_ref,
            catalog: catalog.clone(),
            settings: settings.clone(),
            cursor: live.cursor,
            saved_through: binding.saved_through,
        };
        let state = objects.put(project, refs::Role::StateRoot, &root, b)?;
        let save = refs::SaveCompletion {
            body_targets: body_targets.clone(),
            at: binding.at,
            archive: binding.archive.clone(),
            archive_at: binding.archive.as_ref().map(|_| binding.at),
            resource_catalog: binding.resource_catalog.clone(),
            resource_catalog_at: binding.resource_catalog.as_ref().map(|_| binding.at),
            folders: binding.folders.clone(),
            folders_at: binding.folders.as_ref().map(|_| binding.at),
            original,
            frozen_state: binding.source.state.clone(),
            frozen_binding: binding.frozen_digest,
            frozen_cursor: binding.expected,
            frozen_sequence: capture.live.runtime.sequence,
            frozen_previous: binding.source.previous_frame,
            through_state: live
                .runtime
                .state
                .clone()
                .ok_or_else(|| refs::invalid("Save M projection missing"))?,
            history: binding.policy.into(),
            selected: selected.clone(),
            settings: binding.settings.clone(),
            settings_at: binding.settings.as_ref().map(|_| binding.at),
            records: records.clone(),
            checkpoint_entry: checkpoint_change
                .as_ref()
                .and_then(|c| c.reference_entry())
                .map(|e| e.reference.clone()),
            tail: tail
                .iter()
                .map(|t| {
                    t.frame
                        .clone()
                        .ok_or_else(|| refs::invalid("Save tail frame missing"))
                })
                .collect::<Result<_, _>>()?,
            published_commit: published_ref.clone(),
        };
        objects.check_inventory(project, b)?;
        let frame = refs::WalFrame {
            save: Some(save),
            source: live
                .runtime
                .state
                .clone()
                .ok_or_else(|| refs::invalid("Save M projection missing"))?,
            entry: checkpoint_change
                .as_ref()
                .and_then(|c| c.reference_entry())
                .map(|e| e.reference.clone()),
            new_objects: objects
                .refs
                .iter()
                // 本次实际编码的最终history图必须进D；早先pending声明不等于冻结N的C覆盖。
                .filter(|(key, _)| {
                    !prefix_objects.contains(key) || history_objects.refs.contains_key(key)
                })
                .map(|(_, value)| value.clone())
                .collect(),
            epoch: live.cursor.session,
            sequence,
            previous: live
                .runtime
                .projection_source
                .as_ref()
                .ok_or_else(|| refs::invalid("Save M projection missing"))?
                .previous_frame,
            command_id: binding.request.command_id,
            binding: binding.digest,
            kind: refs::WalKind::Save,
            from: live.cursor,
            to: live.cursor,
            state: state.clone(),
            terminal: terminal_ref,
        };
        let frame = objects.put(project, refs::Role::WalFrame, &frame, b)?;
        let checkpoint = objects.put(
            project,
            refs::Role::Checkpoint,
            &refs::Checkpoint {
                save_proof: Some(frame.clone()),
                source_state_digest: state.digest,
                reanchored: Vec::new(),
                state: state.clone(),
                epoch: live.cursor.session,
                covered_sequence: sequence,
                covered_frame_id: Some(frame.digest),
            },
            b,
        )?;
        let mut head = live.runtime.head.head.clone();
        head.root_view.published_commit = published_ref;
        head.root_view.checkpoint = checkpoint;
        head.root_view.covered_sequence = sequence;
        head.root_view.covered_frame_id = Some(frame.digest);
        head.root_view.last_sequence = sequence;
        head.root_view.wal_tip = None;
        let next_epoch = live
            .epoch
            .checked_add(1)
            .ok_or_else(|| refs::budget("Save completion epoch"))?;
        let plan = Arc::new(
            refs::PreparedPublication::prepare(
                storage,
                project,
                Some(live.runtime.head.bytes.to_vec()),
                head,
                binding.request.command_id,
                vec![state.clone()],
                objects,
                b,
            )
            .await?,
        );
        let candidate = Arc::new(SaveCandidate {
            images,
            saved,
            results,
            result_ledger,
            result_fact_ledger,
            history_ledger,
            history_baseline,
            selections,
            physical_selections,
            history,
            catalog,
            settings,
            selected_settings,
            selected_settings_value,
            archive,
            selected_archive,
            archive_value,
            selected_archive_value,
            folders_value,
            selected_folders_value,
            selected_resource_catalog,
            selected_resource_catalog_ref,
            selected_resource_catalog_value,
            folders,
            selected_folders,
            folders_ref,
            selected_folders_ref,
            author_folders,
            author_tombstones,
            author_catalog,
            state,
            sequence,
            next_revision,
            physical,
            physical_archive: published.archive.clone(),
            physical_folders: published
                .folders
                .clone()
                .ok_or_else(|| refs::invalid("new Published Folders missing"))?,
            physical_settings: published.settings.clone(),
            records,
            changes,
            terminal_fact,
            receipt_principal,
            live,
            expired: sequence,
            next_epoch,
        });
        Ok((plan, candidate))
    }
}

impl Drop for FrozenReferenceSave {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        if let Ok(mut lane) = self.lane.lock() {
            if let Ok(mut data) = self.flight.data.lock() {
                if !data.publisher.ptr_eq(&Arc::downgrade(&self.publisher)) {
                    return;
                }
                match data.phase {
                    ReferenceSavePhase::Preparing | ReferenceSavePhase::Sealed => {
                        if lane
                            .save
                            .as_ref()
                            .is_some_and(|f| Arc::ptr_eq(f, &self.flight))
                        {
                            let data = &mut *data;
                            if lane
                                .return_save_projection(
                                    &self.flight.capture.binding.live_source,
                                    &self.flight.capture.binding.source,
                                    &mut data.projection_task,
                                    &mut data.budgets,
                                )
                                .is_ok()
                            {
                                data.phase = ReferenceSavePhase::Complete;
                                lane.save = None;
                            }
                            // A failed return keeps the original slots and lane.
                            // The same CID may resume after this publisher drops.
                        }
                    }
                    ReferenceSavePhase::Writing => {
                        data.phase = ReferenceSavePhase::Unknown;
                    }
                    _ => {}
                }
            }
        }
        refs::notify_lane(&self.lane);
    }
}
impl FrozenReferenceSave {
    pub(super) async fn publish<S: AsyncStorage>(mut self, storage: &S) -> CompletedReferenceSave {
        let was_uncertain = self.flight.uncertain();
        let result = self.publish_checked(storage).await;
        if let Err(mut error) = result {
            if was_uncertain && error.code != ProjectErrorCode::RecoveryRequired {
                error = ProjectCommandError::new(
                    ProjectErrorCode::RecoveryRequired,
                    format!(
                        "original Save remains Unknown; reconciliation did not prove an outcome: {error}"
                    ),
                );
            }
            if let Ok(mut data) = self.flight.data.lock() {
                if !data.publisher.ptr_eq(&Arc::downgrade(&self.publisher)) {
                    self.finished = true;
                    return CompletedReferenceSave {
                        flight: self.flight.clone(),
                        lane: self.lane.clone(),
                    };
                }
                // Once publication began, every unresolved error keeps the
                // original plan and budget available for reconciliation.
                if data.phase == ReferenceSavePhase::Writing
                    && error.code != ProjectErrorCode::RecoveryRequired
                {
                    error = ProjectCommandError::new(
                        ProjectErrorCode::RecoveryRequired,
                        format!("original Save publication remains unresolved: {error}"),
                    );
                }
                // Preserve the pre-I/O fact before the wrapper records a terminal
                // failure; KnownFailed alone must never authorize demotion.
                data.prepublication_failure = matches!(
                    data.phase,
                    ReferenceSavePhase::Preparing | ReferenceSavePhase::Sealed
                );
                data.phase = if error.code == ProjectErrorCode::RecoveryRequired {
                    ReferenceSavePhase::Unknown
                } else {
                    ReferenceSavePhase::KnownFailed
                };
                data.outcome = Some(Err(error));
            }
        }
        self.finished = true;
        CompletedReferenceSave {
            flight: self.flight.clone(),
            lane: self.lane.clone(),
        }
    }
    async fn project_sealed_tail<S: AsyncStorage>(
        &self,
        storage: &S,
        live: &mut LiveSnapshot,
        tail: &mut [AcceptedSaveTail],
        budget: &mut SaveBudgetLease<'_>,
    ) -> Result<(), ProjectCommandError> {
        if tail
            .iter()
            .any(|accepted| accepted.reservation.projected().is_none())
        {
            let task = refs::FrozenPrefixProjection::with_budget(
                live.runtime.live_source.clone(),
                live.runtime.pending.clone(),
                self.flight.capture.binding.source.clone(),
                live.runtime.control.clone(),
                &mut budget.value,
            )?;
            self.flight
                .data
                .lock()
                .map_err(|_| refs::invalid("Save flight poisoned"))?
                .projection_task = Some(task.clone());
            let completion = task.drive().await?;
            refs::require(
                completion.source() == live.runtime.live_source,
                "sealed Save M projection source",
            )?;
            budget.value = Some(completion.take_save_budget()?);
            self.flight
                .data
                .lock()
                .map_err(|_| refs::invalid("Save flight poisoned"))?
                .projection_task = None;
        }
        let mut before = self.flight.capture.binding.source.state.clone();
        let mut previous = self.flight.capture.binding.source.previous_frame;
        for accepted in tail.iter_mut() {
            // Deferred tickets already own and charge their facts/root graph.
            // Exact fallback tickets retain only encoded objects, so the tail
            // keeps fixed identity fields instead of another facts/root owner.
            if let Some(facts) = accepted.reservation.facts() {
                refs::require(
                    facts.live_before == accepted.live_before
                        && facts.live_after == accepted.live_after
                        && facts.sequence == accepted.sequence
                        && facts.from == accepted.from
                        && facts.to == accepted.to
                        && facts.command_id == accepted.command_id
                        && facts.binding == accepted.binding
                        && facts.terminal == accepted.terminal
                        && facts.entry == accepted.entry_ref,
                    "sealed Save tail facts identity",
                )?;
            }
            let event = accepted
                .reservation
                .projected()
                .ok_or_else(|| refs::invalid("sealed Save tail projection pending"))?;
            let frame: refs::WalFrame = refs::read_mixed(
                storage,
                &event.objects,
                &event.frame,
                live.runtime.project,
                refs::Role::WalFrame,
                &mut budget.budgets().parent,
            )
            .await?;
            refs::require(
                frame.source == before
                    && frame.previous == previous
                    && frame.state == event.state
                    && frame.epoch == live.cursor.session
                    && frame.terminal == accepted.terminal
                    && frame.save.is_none()
                    && frame.sequence == accepted.sequence
                    && frame.from == accepted.from
                    && frame.to == accepted.to
                    && frame.command_id == accepted.command_id
                    && frame.binding == accepted.binding
                    && frame.entry == accepted.entry_ref,
                "sealed Save tail actual frame chain",
            )?;
            accepted.before = Some(frame.source);
            accepted.after = Some(frame.state);
            accepted.frame = Some(event.frame.clone());
            before = event.state.clone();
            previous = Some(event.frame.digest);
        }
        if let Some(last) = tail.last() {
            let event = last
                .reservation
                .projected()
                .ok_or_else(|| refs::invalid("sealed Save endpoint missing"))?;
            live.runtime.state = Some(event.state.clone());
            live.runtime.projection_source = Some(refs::ProjectionSource {
                state: event.state.clone(),
                previous_frame: Some(event.frame.digest),
            });
        }
        Ok(())
    }
    async fn publish_checked<S: AsyncStorage>(
        &self,
        storage: &S,
    ) -> Result<(), ProjectCommandError> {
        let existing = {
            let lane = self
                .lane
                .lock()
                .map_err(|_| refs::invalid("Save lane poisoned"))?;
            refs::require(
                lane.save
                    .as_ref()
                    .is_some_and(|f| Arc::ptr_eq(f, &self.flight)),
                "original Save lane changed",
            )?;
            let mut data = self
                .flight
                .data
                .lock()
                .map_err(|_| refs::invalid("Save flight poisoned"))?;
            refs::require(
                data.publisher.ptr_eq(&Arc::downgrade(&self.publisher)),
                "Save publisher owner changed",
            )?;
            if data.phase == ReferenceSavePhase::Confirmed {
                return Ok(());
            }
            if ReferenceSaveFlight::retained_prepublication_failure(&data) {
                // 这里只重交原确定失败完成。保持原分类/结果/预算，不能令外层
                // publish把KnownFailed误重算成一次新发布失败，也不重做codec或I/O。
                return Ok(());
            }
            if data.phase == ReferenceSavePhase::Writing {
                return Err(refs::invalid("Save already publishing"));
            }
            data.plan.clone()
        };
        let retained_task = self
            .flight
            .data
            .lock()
            .map_err(|_| refs::invalid("Save flight poisoned"))?
            .projection_task
            .clone();
        if let Some(task) = retained_task {
            let completion = task.drive().await?;
            let budgets = completion.take_save_budget()?;
            let mut data = self
                .flight
                .data
                .lock()
                .map_err(|_| refs::invalid("Save flight poisoned"))?;
            refs::require(
                data.budgets.is_none(),
                "retained Save projection budget duplicated",
            )?;
            data.budgets = Some(budgets);
            data.projection_task = None;
        }
        let mut budget = SaveBudgetLease::take(&self.flight)?;
        let plan = if let Some(plan) = existing {
            plan
        } else {
            // No lane/data mutex is held across reads or materialization.
            #[cfg(all(test, target_arch = "wasm32"))]
            {
                let preparing = self
                    .flight
                    .data
                    .lock()
                    .map(|data| data.phase == ReferenceSavePhase::Preparing)
                    .unwrap_or(false);
                crate::web_session::reference_save_projection_port_tests::preparing_port_tests::preparing_turn_gate(
                    self.flight.capture.binding.project,
                    self.flight.capture.binding.request.command_id,
                    self.flight.capture.binding.expected,
                    preparing,
                ).await;
            }
            // The unique publisher owns the worker, while accepted commands
            // keep advancing data.live/tail under the original source proof.
            let prepared = self
                .flight
                .prepare_selected(storage, &mut budget.budgets().parent)
                .await?;
            let (mut live, mut tail) = {
                let lane = self
                    .lane
                    .lock()
                    .map_err(|_| refs::invalid("Save lane poisoned"))?;
                refs::require(
                    lane.save
                        .as_ref()
                        .is_some_and(|f| Arc::ptr_eq(f, &self.flight)),
                    "original Save lane changed before seal",
                )?;
                let mut data = self
                    .flight
                    .data
                    .lock()
                    .map_err(|_| refs::invalid("Save flight poisoned"))?;
                refs::require(
                    data.phase == ReferenceSavePhase::Preparing
                        && data.publisher.ptr_eq(&Arc::downgrade(&self.publisher)),
                    "Save preparation owner/phase changed",
                )?;
                data.phase = ReferenceSavePhase::Sealed;
                (data.live.clone(), data.tail.clone())
            };
            self.project_sealed_tail(storage, &mut live, &mut tail, &mut budget)
                .await?;
            let (plan, candidate) = self
                .flight
                .build(storage, live, &tail, prepared, &mut budget.budgets().parent)
                .await?;
            let mut data = self
                .flight
                .data
                .lock()
                .map_err(|_| refs::invalid("Save flight poisoned"))?;
            data.plan = Some(plan.clone());
            data.candidate = Some(candidate);
            plan
        };
        {
            self.flight
                .data
                .lock()
                .map_err(|_| refs::invalid("Save flight poisoned"))?
                .phase = ReferenceSavePhase::Writing;
        }
        let fence = &self.flight.capture.live.runtime.fence;
        let budgets = budget.budgets();
        plan.fund_reconcile(&mut budgets.parent, &mut budgets.publication)?;
        let confirmed = match plan
            .reconcile(storage, fence, &mut budgets.publication)
            .await?
        {
            Some(head) => head,
            None => {
                plan.fund_persist(&mut budgets.parent, &mut budgets.publication)?;
                plan.persist(storage, fence, &mut budgets.publication)
                    .await?
            }
        };
        let mut data = self
            .flight
            .data
            .lock()
            .map_err(|_| refs::invalid("Save flight poisoned"))?;
        data.phase = ReferenceSavePhase::Confirmed;
        data.outcome = Some(Ok(confirmed));
        Ok(())
    }
}
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(super) fn start_reference_save(
        &mut self,
        binding: Arc<SaveBinding>,
    ) -> Result<FrozenReferenceSave, ProjectCommandError> {
        self.reference_save_preflight(&binding.request, binding.expected)?;
        for requirement in &binding.requirements {
            self.authorize_requirement(&binding.request.principal, requirement)?;
        }
        let reference = self
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("reference Save authority missing"))?;
        let lane = reference.lane.clone();
        let mut guard = lane
            .lock()
            .map_err(|_| refs::invalid("publication lane poisoned"))?;
        if guard.save.is_some() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::OperationFailed,
                "Save Busy: the original frozen publisher owns this lane; query/reconcile its original outcome",
            ));
        }

        refs::require(
            reference.live_source() == binding.live_source
                && reference.projection_source().as_ref() == Some(&binding.source)
                && self.state_epoch == binding.epoch
                && self.review_allocation_epoch == binding.allocation
                && self.entrypoint_policy_generation == binding.policy_generation
                && self.edit_cursor() == binding.expected
                && self.history.shares_root_with(&binding.history),
            "reviewed Save original source changed",
        )?;
        refs::require(
            !binding.selected.is_empty()
                || binding.settings.is_some()
                || binding.folders.is_some()
                || binding.resource_catalog.is_some()
                || binding.archive.is_some()
                || binding.physical_changed,
            "no-op Save must return Validated without a publication flight",
        )?;
        for selected in &binding.selected {
            let actual = self
                .state
                .working_copies
                .get(&selected.owner)
                .ok_or_else(|| refs::invalid("selected actual author missing"))?;
            refs::require(
                actual.bytes.ptr_eq(&selected.body) && actual.revision == selected.author.revision,
                "selected frozen body source changed",
            )?;
        }
        let mut budgets = match guard.take_projection_budget_for_save(&binding.live_source)? {
            Some(budgets) => budgets,
            None => refs::ProjectionBudgets::new_save(&reference.control_reservation)?,
        };
        super::reference_folders::reserve_state(&self.state, 1, &mut budgets.parent)?;
        if let Some(physical) = &self.published_state {
            super::reference_folders::reserve_state(physical, 1, &mut budgets.parent)?;
        }
        let live = LiveSnapshot::capture(self)?;
        let physical = self
            .published_state
            .as_ref()
            .ok_or_else(|| refs::invalid("physical publication metadata missing"))?
            .clone();
        let capture = Arc::new(SaveCapture {
            binding,
            author: self.state.clone(),
            physical,
            live: live.clone(),
        });
        let publisher = Arc::new(());
        let flight = Arc::new(ReferenceSaveFlight {
            capture,
            data: Mutex::new(SaveFlightData {
                publisher: Arc::downgrade(&publisher),
                phase: ReferenceSavePhase::Preparing,
                live,
                tail: Vec::new(),
                plan: None,
                candidate: None,
                outcome: None,
                budgets: Some(budgets),
                projection_task: None,
                prepublication_failure: false,
            }),
        });
        guard.save = Some(flight.clone());
        drop(guard);
        Ok(FrozenReferenceSave {
            publisher,
            flight,
            lane,
            finished: false,
        })
    }
    pub(super) fn complete_reference_save(
        &mut self,
        completed: CompletedReferenceSave,
    ) -> crate::ProjectSessionSaveResult {
        let binding = completed.flight.capture.binding.clone();
        let owns_completion = self.reference.as_ref().is_some_and(|runtime| {
            runtime.project == binding.project
                && Arc::ptr_eq(&runtime.lane, &completed.lane)
                && runtime.head.head.root_view.wal_epoch == binding.expected.session
        }) && self.edit_session == binding.expected.session;
        if !owns_completion {
            // 外来完成不属于接收方，也不能借接收方处理原lane的失败/退役。
            // 必须早于cache、outcome及recovery flag；真正本lane源错仍由下方处理。
            return self.reference_save_failure(
                &binding.request,
                ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    "Save completion belongs to another owning Session/project/epoch",
                ),
            );
        }
        if self.state.catalog.project_id == binding.project {
            if let Some((digest, result)) = self
                .reference
                .as_ref()
                .and_then(|runtime| runtime.saved_results.get(&binding.request.command_id))
            {
                if *digest == binding.digest {
                    return crate::ProjectSessionSaveResult {
                        command: result.command.clone(),
                        saved_through: result.saved_through,
                    };
                }
            }
        }

        let (candidate, outcome) = {
            let data = match completed.flight.data.lock() {
                Ok(d) => d,
                Err(_) => {
                    return self.reference_save_failure(
                        &binding.request,
                        refs::invalid("Save flight poisoned"),
                    );
                }
            };
            (data.candidate.clone(), data.outcome.clone())
        };
        let confirmed = match outcome {
            Some(Ok(head)) => head,
            Some(Err(error)) => {
                if error.code != ProjectErrorCode::RecoveryRequired {
                    if let Ok(mut lane) = completed.lane.lock() {
                        if lane
                            .save
                            .as_ref()
                            .is_some_and(|f| Arc::ptr_eq(f, &completed.flight))
                        {
                            if let Ok(mut data) = completed.flight.data.lock() {
                                let data = &mut *data;
                                if data.prepublication_failure
                                    && lane
                                        .return_save_projection(
                                            &binding.live_source,
                                            &binding.source,
                                            &mut data.projection_task,
                                            &mut data.budgets,
                                        )
                                        .is_ok()
                                {
                                    lane.save = None;
                                } else if data.prepublication_failure {
                                    data.phase = ReferenceSavePhase::Preparing;
                                }
                            }
                        }
                    }
                } else {
                    self.recovery_required = true;
                }
                refs::notify_lane(&completed.lane);
                return self.reference_save_failure(&binding.request, error);
            }
            None => {
                return self.reference_save_failure(
                    &binding.request,
                    refs::invalid("Save worker returned no outcome"),
                );
            }
        };
        let Some(candidate) = candidate else {
            return self.reference_save_failure(
                &binding.request,
                refs::invalid("confirmed Save candidate missing"),
            );
        };
        let check: std::result::Result<(), ProjectCommandError> = (|| {
            let runtime = self
                .reference
                .as_ref()
                .ok_or_else(|| refs::invalid("completion reference authority missing"))?;
            refs::require(
                self.state.catalog.project_id == binding.project,
                "Save completion current project source changed",
            )?;
            refs::require(
                self.edit_cursor() == candidate.live.cursor
                    && self.state_epoch == candidate.live.epoch
                    && self.entrypoint_policy_generation == candidate.live.policy
                    && self.review_allocation_epoch == candidate.live.allocation
                    && runtime.live_source() == candidate.live.runtime.live_source
                    && runtime.projection_source() == candidate.live.runtime.projection_source
                    && self.history.shares_root_with(&candidate.live.history)
                    && runtime.head.bytes.as_ref() == candidate.live.runtime.head.bytes.as_ref(),
                "Save completion exact sealed current source changed",
            )?;
            refs::require(
                self.state.catalog.assets.len() == candidate.live.copies.len()
                    && self.state.working_copies.len() == candidate.live.copies.len()
                    && self
                        .state
                        .catalog
                        .assets
                        .len()
                        .checked_add(self.state.catalog.retired_assets.len())
                        .is_some_and(|n| n <= refs::MAX_KNOWN_RESOURCE_IDENTITIES),
                "Save completion owner set changed",
            )?;
            for (owner, copy) in &candidate.live.copies {
                let actual = self
                    .state
                    .working_copies
                    .get(owner)
                    .ok_or_else(|| refs::invalid("completion author owner missing"))?;
                refs::require(
                    actual.bytes.ptr_eq(&copy.bytes)
                        && actual.domain == copy.domain
                        && actual.revision == copy.revision
                        && actual.dirty == copy.dirty,
                    "completion actual accepted body/root changed",
                )?;
                let asset = self
                    .state
                    .catalog
                    .assets
                    .get(owner)
                    .ok_or_else(|| refs::invalid("completion asset missing"))?;
                refs::require(
                    candidate.live.asset_publication.get(owner)
                        == Some(&(asset.current_revision, asset.updated_at)),
                    "completion current publication fields changed",
                )?;
            }
            refs::require(
                self.state.folders == candidate.author_folders
                    && self.state.tombstones == candidate.author_tombstones
                    && self.state.catalog.updated_at == candidate.live.catalog_time
                    && self.state.catalog.project_name == candidate.author_catalog.project_name
                    && self.state.catalog.project_metadata
                        == candidate.author_catalog.project_metadata,
                "completion global catalog metadata changed",
            )?;
            for record in &candidate.records {
                refs::require(
                    !self.state.catalog.revisions.contains_key(&record.id),
                    "completion revision key was rebound",
                )?;
            }
            Ok(())
        })();
        if let Err(error) = check {
            self.recovery_required = true;
            return self.reference_save_failure(
                &binding.request,
                ProjectCommandError::new(
                    ProjectErrorCode::RecoveryRequired,
                    format!("Save published; current source cannot be replaced: {error}"),
                ),
            );
        }
        // Commit updates the real current author in place. Already accepted body
        // roots/reducers and every unrelated field survive; only K publication
        // fields and permanent selected revision records are installed.
        for record in &candidate.records {
            self.state
                .catalog
                .revisions
                .insert(record.id, record.clone());
        }
        if let Err(error) = super::reference_resources::normalize_active_from_sparse(
            &mut self.state,
            &candidate.live.runtime.owners,
            &candidate.selections,
        ) {
            self.recovery_required = true;
            return self.reference_save_failure(&binding.request, error);
        }

        self.state.catalog = candidate.author_catalog.as_ref().clone();
        self.history = candidate.history.clone();
        self.revision = candidate.next_revision;
        self.state_epoch = candidate.next_epoch;
        self.published_state = Some(candidate.physical.clone());
        self.saved_through_seq = binding.saved_through.seq;
        self.recovery_synced_seq = candidate.live.cursor.seq;
        let runtime = self
            .reference
            .as_mut()
            .expect("checked reference authority");
        runtime.images = candidate.images.clone();
        runtime.saved = candidate.saved.clone();
        runtime.results = candidate.results.clone();
        runtime.result_ledger = candidate.result_ledger.clone();
        runtime.result_fact_ledger = candidate.result_fact_ledger.clone();
        runtime.result_facts.insert(
            candidate.terminal_fact.command_id,
            candidate.terminal_fact.clone(),
        );
        // Older completion facts remain available for late original ACKs, while
        // their large Diff bodies retire. The current completion is delivered below.
        for (_, receipt) in runtime.saved_results.values_mut() {
            receipt.principal = None;
            receipt.command.status = ProjectCommandStatus::ResultDetailsExpired;
            receipt.command.diff.changes = Vec::new();
            receipt.command.diagnostics = vec![ProjectDiagnostic::new(
                ProjectErrorCode::ResultDetailsExpired,
                "original Save settled; result details expired; never retry",
            )];
        }
        runtime.wal_ledger = refs::QuotaSet::default();
        runtime.pending_reservations = refs::PendingReservations::default();
        runtime.maintenance_requested = false;
        runtime.history_ledger = candidate.history_ledger.clone();
        runtime.history_baseline = candidate.history_baseline.clone();
        runtime.selections = candidate.selections.clone();
        runtime.physical_selections = candidate.physical_selections.clone();
        runtime.physical_archive = candidate.physical_archive.clone();
        runtime.physical_folders = candidate.physical_folders.clone();
        runtime.physical_settings = candidate.physical_settings.clone();
        runtime.catalog = candidate.catalog.clone();
        runtime.catalog_value = candidate.author_catalog.clone();
        runtime.settings = candidate.settings.clone();
        runtime.selected_settings = candidate.selected_settings.clone();
        runtime.selected_settings_value = candidate.selected_settings_value.clone();
        runtime.archive = candidate.archive.clone();
        runtime.selected_archive = candidate.selected_archive.clone();
        runtime.archive_value = candidate.archive_value.clone();
        runtime.selected_archive_value = candidate.selected_archive_value.clone();
        runtime.folders_value = candidate.folders_value.clone();
        runtime.selected_folders_value = candidate.selected_folders_value.clone();
        runtime.selected_resource_catalog = candidate.selected_resource_catalog.clone();

        runtime.selected_resource_catalog_value = candidate.selected_resource_catalog_value.clone();
        runtime.folders = candidate.folders.clone();
        runtime.selected_folders = candidate.selected_folders.clone();
        runtime.folders_ref = candidate.folders_ref.clone();
        runtime.selected_folders_ref = candidate.selected_folders_ref.clone();
        runtime.state_root = candidate.state.clone();
        runtime.sequence = candidate.sequence;
        runtime.saved_through = binding.saved_through;
        runtime.latest_frame = None;
        runtime.pending = refs::ObjectBatch::default();
        runtime.pending_count = 0;
        runtime.pending_bytes = 0;
        runtime.expired_result_snapshots_through = candidate.expired;
        runtime.head = confirmed;
        self.recovery_required = false;
        self.last_publication = Some(self.reference_publication_receipt());
        let result = crate::ProjectSessionSaveResult {
            command: self.applied(
                &binding.request,
                self.revision,
                candidate.changes.clone(),
                self.history_state(),
            ),
            saved_through: binding.saved_through,
        };
        if let Ok(mut lane) = completed.lane.lock() {
            if lane
                .save
                .as_ref()
                .is_some_and(|f| Arc::ptr_eq(f, &completed.flight))
            {
                // Only the confirmed, installed Save retires its covered
                // registry prefix; later carriers keep their original owner.
                lane.retire_projection_carriers(candidate.sequence);
                lane.save = None;
            }
        }
        refs::notify_lane(&completed.lane);
        if let Ok(mut data) = completed.flight.data.lock() {
            data.phase = ReferenceSavePhase::Complete;
        }
        if let Some(runtime) = self.reference.as_mut() {
            runtime.saved_results.insert(
                binding.request.command_id,
                (
                    binding.digest,
                    refs::SavedReceipt {
                        principal: Some(candidate.receipt_principal.clone()),
                        command: result.command.clone(),
                        saved_through: result.saved_through,
                    },
                ),
            );
        }
        self.retire_reference_result_deliveries();
        super::session_save::record_save_alias(
            self.state.catalog.project_id,
            completed.flight.capture.live.revision,
            self.revision,
            binding.expected,
        );
        result
    }
    fn reference_save_failure(
        &self,
        request: &ProjectCommandRequest,
        error: ProjectCommandError,
    ) -> crate::ProjectSessionSaveResult {
        crate::ProjectSessionSaveResult {
            command: self.failure(request, error),
            saved_through: ProjectEditCursor {
                session: self.edit_session,
                seq: self.saved_through_seq,
            },
        }
    }
}

pub(super) struct SaveAcceptance<'a> {
    data: std::sync::MutexGuard<'a, SaveFlightData>,
    after: LiveSnapshot,
    tail: AcceptedSaveTail,
}
impl ReferenceSaveFlight {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn before_accept<'a, S: AsyncStorage, G: IdGenerator + Clone>(
        &'a self,
        session: &ProjectResourceSession<S, G>,
        after: &ProjectResourceState,
        history: &OperationHistory<ProjectChangeSet>,
        event: &refs::PreparedEvent,
        result: &ProjectSessionEditResult,
        epoch: u64,
        kind: AcceptedTailKind,
        entry: Option<db::operation_history::HistoryEntryLease<ProjectChangeSet>>,
    ) -> Result<SaveAcceptance<'a>, ProjectCommandError> {
        let mut data = self
            .data
            .lock()
            .map_err(|_| refs::invalid("Save acceptance flight poisoned"))?;
        refs::require(
            data.phase == ReferenceSavePhase::Preparing && data.tail.len() < 256,
            "Save acceptance is sealed/Busy",
        )?;
        let runtime = session
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("Save tail reference authority missing"))?;
        refs::require(
            data.live.runtime.live_source == runtime.live_source()
                && data
                    .live
                    .runtime
                    .projection_source
                    .as_ref()
                    .is_none_or(|source| runtime.projection_source().as_ref() == Some(source))
                && data.live.cursor == session.edit_cursor()
                && data.live.history.shares_root_with(&session.history),
            "accepted Save tail current source is discontinuous",
        )?;
        data.tail
            .try_reserve(1)
            .map_err(|_| refs::budget("accepted Save tail allocation"))?;
        let reservation = event
            .reservation
            .clone()
            .ok_or_else(|| refs::invalid("Save tail reservation missing"))?;
        refs::require(
            event.facts.live_before == runtime.live_source()
                && event.facts.live_after == runtime.live_source().next_event(event.sequence)?,
            "Save tail accepted facts source",
        )?;
        let pending = runtime.pending_reservations.append(reservation.clone())?;
        let projected = reservation.projected();
        let projection_source = projected.as_ref().map(|event| refs::ProjectionSource {
            state: event.state.clone(),
            previous_frame: Some(event.frame.digest),
        });
        let metadata = RuntimeCapture {
            project: runtime.project,
            head: runtime.head.clone(),
            fence: runtime
                .fence
                .clone()
                .ok_or_else(|| refs::invalid("tail writer guard missing"))?,
            author: event.author.clone(),
            saved: event.saved.clone(),
            images: event.images.clone(),
            results: event.results.clone(),
            result_ledger: event.result_ledger.clone(),
            result_fact_ledger: event.result_fact_ledger.clone(),
            history_ledger: event.history_ledger.clone(),
            history_baseline: runtime.history_baseline.clone(),
            owners: event.owners.clone(),
            selections: event.selections.clone(),
            physical: runtime.physical_selections.clone(),
            catalog: event.facts.catalog.clone(),
            catalog_value: event.catalog_value.clone(),
            settings: event.facts.settings.clone(),
            selected_settings: event.facts.selected_settings.clone(),
            selected_settings_value: event.selected_settings_value.clone(),
            archive: event.facts.archive.clone(),
            selected_archive: event.facts.selected_archive.clone(),
            archive_value: event.archive_value.clone(),
            selected_archive_value: event.selected_archive_value.clone(),
            folders_value: event.folders_value.clone(),
            selected_folders_value: event.selected_folders_value.clone(),
            selected_resource_catalog: event.facts.selected_resource_catalog.clone(),
            selected_resource_catalog_ref: event.facts.selected_resource_catalog.clone(),
            selected_resource_catalog_value: event.selected_resource_catalog_value.clone(),
            folders: event.facts.folders.clone(),
            selected_folders: event.facts.selected_folders.clone(),
            folders_ref: event.folders_ref.clone(),
            selected_folders_ref: event.selected_folders_ref.clone(),
            sequence: event.sequence,
            state: projected.as_ref().map(|event| event.state.clone()),
            live_source: event.facts.live_after.clone(),
            projection_source,
            pending,
            control: runtime.control_reservation.clone(),
            projection: runtime.source_history.clone(),
            expired: runtime.expired_result_snapshots_through,
        };
        let next = LiveSnapshot {
            runtime: metadata,
            copies: after.working_copies.clone(),
            tombstones: after.tombstones.clone(),
            asset_publication: after
                .catalog
                .assets
                .iter()
                .map(|(id, a)| (*id, (a.current_revision, a.updated_at)))
                .collect(),
            catalog_time: after.catalog.updated_at,
            cursor: result.to,
            revision: session.revision,
            epoch,
            policy: session.entrypoint_policy_generation,
            allocation: session.review_allocation_epoch,
            history: history.clone(),
        };
        let tail = AcceptedSaveTail {
            kind,
            entry,
            before: None,
            after: projected.as_ref().map(|event| event.state.clone()),
            live_before: runtime.live_source(),
            live_after: next.runtime.live_source.clone(),
            frame: projected.as_ref().map(|event| event.frame.clone()),
            reservation,
            command_id: event.facts.command_id,
            binding: event.facts.binding,
            terminal: event.facts.terminal.clone(),
            entry_ref: event.facts.entry.clone(),
            sequence: event.sequence,
            from: result.from,
            to: result.to,
            before_history: session.history.clone(),
            after_history: history.clone(),
        };
        // All allocations/proofs happen before the actual author acceptance.
        // The caller holds the SINGLE lane plus this flight guard until commit.
        Ok(SaveAcceptance {
            data,
            after: next,
            tail,
        })
    }
}
impl SaveAcceptance<'_> {
    pub(super) fn commit(mut self) {
        self.data.live = self.after;
        self.data.tail.push(self.tail);
    }
}
impl ReferenceSaveFlight {
    pub(super) fn original_binding(&self) -> Arc<SaveBinding> {
        self.capture.binding.clone()
    }
}
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(super) fn resume_reference_save(
        &self,
        flight: Arc<ReferenceSaveFlight>,
    ) -> Result<FrozenReferenceSave, ProjectCommandError> {
        let runtime = self
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("reference authority missing"))?;
        let lane = runtime.lane.clone();
        refs::require(
            lane.lock()
                .map_err(|_| refs::invalid("publication lane poisoned"))?
                .save
                .as_ref()
                .is_some_and(|f| Arc::ptr_eq(f, &flight)),
            "original uncertain Save retired",
        )?;
        let publisher = {
            let mut data = flight
                .data
                .lock()
                .map_err(|_| refs::invalid("original Save flight poisoned"))?;
            let prepublication = matches!(
                data.phase,
                ReferenceSavePhase::Preparing | ReferenceSavePhase::Sealed
            );
            refs::require(
                matches!(
                    data.phase,
                    ReferenceSavePhase::Unknown | ReferenceSavePhase::Confirmed
                ) || prepublication
                    || ReferenceSaveFlight::retained_prepublication_failure(&data),
                "original Save is not awaiting reconciliation/installation",
            )?;
            refs::require(
                data.publisher.upgrade().is_none(),
                "original publisher is still active",
            )?;
            if prepublication {
                data.phase = ReferenceSavePhase::Preparing;
            }
            let publisher = Arc::new(());
            data.publisher = Arc::downgrade(&publisher);
            publisher
        };
        Ok(FrozenReferenceSave {
            publisher,
            flight,
            lane,
            finished: false,
        })
    }
}
