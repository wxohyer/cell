//! 引用保存的目标选择、候选复用判定与绑定计划构建。

use super::*;

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(in super::super) fn prepare_reference_save_binding(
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
        super::super::reference_resource_save::require_partial_target(
            &request.command,
            &self.state,
            reference.selected_resource_catalog_value.as_ref(),
            physical,
        )?;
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
            && super::super::reference_resources::resource_projection_token(
                reference.catalog_value.as_ref(),
                &mut budget,
            )? != super::super::reference_resources::resource_projection_token(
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
            let before = super::super::reference_resources::resource_projection_token(
                reference.selected_resource_catalog_value.as_ref(),
                &mut budget,
            )?;
            let after = super::super::reference_resources::resource_projection_token(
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
            let reuse = super::super::reference_resource_save::reusable_candidate(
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
                !super::super::reference_resource_save::same_optional_saved(before, Some(target))
                    || !super::super::reference_resource_save::same_optional_saved(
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
            && (!super::super::reference_resource_save::same_resource_business(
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
        for id in super::super::reference_resource_save::physical_changed_owners(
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
            || super::super::reference_resources::resource_projection_token(
                reference.catalog_value.as_ref(),
                &mut budget,
            )? != super::super::reference_resources::resource_projection_token(
                reference.selected_resource_catalog_value.as_ref(),
                &mut budget,
            )?;
        let saved_through = if super::super::reference_resource_save::covers_frozen_author(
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

