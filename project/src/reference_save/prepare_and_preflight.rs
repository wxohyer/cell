//! 引用保存的准备阶段入口、前缀投影推进与预检逻辑。

use super::*;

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
    pub(in super::super) async fn drive_reference_save_prepare(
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
    pub(in super::super) fn reference_save_preflight(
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
        super::super::reference_resource_save::require_partial_target(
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
        let paths_dirty = !super::super::reference_asset_paths::same_paths(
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
                || !super::super::reference_resource_save::same_resource_business(
                    &self.state.catalog,
                    &physical.catalog,
                ))
        {
            self.authorize(&request.principal, "project.domain.commit")?;
        }
        for id in super::super::reference_resource_save::physical_changed_owners(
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
                && super::super::reference_resource_save::same_optional_saved(
                    saved,
                    runtime.physical_selections.get(id),
                );
        }
        if matches!(request.command, ProjectCommand::SaveAll) {
            noop &= super::super::reference_resource_save::same_resource_business(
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

