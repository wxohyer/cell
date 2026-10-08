//! AcceptedRoot uses existing command preparation, not a second Catalog reducer.
use super::*;
use std::collections::BTreeMap;

#[cfg(feature = "memory-first-authoring")]
pub(super) fn accepts_catalog(command: &ProjectCommand) -> bool {
    matches!(
        command,
        ProjectCommand::CreateCheckpoint { .. }
            | ProjectCommand::RenameEntry { .. }
            | ProjectCommand::MoveEntries { .. }
            | ProjectCommand::SetEntrypoint { .. }
            | ProjectCommand::UpdateProjectSettings { .. }
            | ProjectCommand::CreateFolder { .. }
            | ProjectCommand::CreateAsset { .. }
            | ProjectCommand::DeleteEntries { .. }
            | ProjectCommand::RestoreEntries { .. }
            | ProjectCommand::DuplicateAssets { .. }
            | ProjectCommand::ImportFiles { .. }
            | ProjectCommand::ReplaceAssetContent { .. }
            | ProjectCommand::ExtractDomainArtifact { .. }
    )
}

#[cfg(feature = "memory-first-authoring")]
pub(super) fn catalog_capability(capability: &str) -> bool {
    matches!(
        capability,
        "project.resource.rename"
            | "project.resource.move"
            | "project.resource.set_entrypoint"
            | "project.settings.edit"
            | "project.resource.create"
            | "project.resource.delete"
            | "project.resource.restore"
            | "project.resource.duplicate"
            | "project.resource.import"
            | "project.domain.commit"
    )
}

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    /// Shared by durable and accepted checkpoints. Checkpoints only name saved
    /// revisions and do not commit documents or enter transient operation history.
    pub(super) async fn prepare_checkpoint_change(
        &self,
        request: &ProjectCommandRequest,
        message: &str,
        ids: &mut G,
    ) -> Result<ProjectChangeSet, ProjectCommandError> {
        self.authorize(&request.principal, "project.checkpoint")?;
        let saved = self
            .state
            .catalog
            .assets
            .iter()
            .filter_map(|(asset, record)| {
                record.current_revision.map(|revision| (*asset, revision))
            })
            .collect::<BTreeMap<_, _>>();
        for asset in saved.keys() {
            self.authorize_requirement(
                &request.principal,
                &crate::AuthorizationRequirement::asset(&self.state.catalog, "asset.view", *asset),
            )?;
        }
        let evidence = self
            .validate_candidate_relations(
                &request.principal,
                &self.state,
                &Default::default(),
                &cell_storage::OperationContext::default(),
            )
            .await?;
        let checkpoint = ids.generate::<db::ProjectCheckpointId>();
        let mut candidate = self.state.clone();
        candidate.catalog.checkpoints.insert(
            checkpoint,
            db::ProjectCheckpoint {
                id: checkpoint,
                created_at: chrono::Utc::now(),
                author: request.principal.principal(),
                message: message.into(),
                revisions: saved,
            },
        );
        candidate.catalog.updated_at = chrono::Utc::now();
        let mut change = ProjectChangeSet::from_states(
            db::ChangeSetId::from_raw(request.command_id.into_raw()),
            &request.label,
            None,
            &self.state,
            &candidate,
            vec![ProjectChange::CheckpointCreated { checkpoint }],
            Vec::new(),
            "project.checkpoint",
            crate::ProjectDependencyImpact::default(),
        );
        change.relation_evidence = evidence;
        self.authorize_change_set(&request.principal, &change, false)?;
        Ok(change)
    }

    #[cfg(feature = "memory-first-authoring")]
    pub(super) async fn prepare_accepted_catalog(
        &self,
        request: &ProjectCommandRequest,
        ids: &mut G,
    ) -> Result<ProjectChangeSet, ProjectCommandError> {
        if request.label.len() > 4096 {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "recovery command label exceeds budget",
            ));
        }
        let change = if let ProjectCommand::CreateCheckpoint { message } = &request.command {
            self.prepare_checkpoint_change(request, message, ids)
                .await?
        } else {
            self.prepare_change_set(request, ids).await?
        };
        let change = self.complete_domain_dependencies(&request.principal, change)?;
        let change = self
            .complete_domain_relations(
                &request.principal,
                change,
                &cell_storage::OperationContext::default(),
            )
            .await?;
        self.check_deleted_domain_references(&change).await?;
        self.authorize_change_set(&request.principal, &change, false)?;
        self.validate_change_documents(&change).await?;
        Ok(change)
    }
}

/// Recovery may never turn a metadata permission into arbitrary document/version edits.
#[cfg(feature = "memory-first-authoring")]
pub(super) fn validate_catalog_transition(
    capability: &str,
    before: &ProjectResourceState,
    after: &ProjectResourceState,
    operations: &[crate::ProjectResourceOperation],
) -> Result<(), crate::session_recovery::RecoveryLogError> {
    use crate::ProjectResourceOperation as Op;
    use crate::session_recovery::RecoveryLogError as Error;
    if matches!(
        capability,
        "project.resource.duplicate"
            | "project.resource.import"
            | "project.domain.commit"
            | "project.domain.edit"
    ) {
        return validate_object_transition(capability, before, after, operations);
    }
    let structural = matches!(
        capability,
        "project.resource.delete" | "project.resource.restore"
    );
    if !catalog_capability(capability) && capability != "project.checkpoint" {
        return Err(Error::Validation);
    }
    for operation in operations {
        let allowed = match operation {
            Op::SetCatalogUpdatedAt { .. } => true,
            Op::SetCheckpoint {
                id,
                before: None,
                after: Some(checkpoint),
            } if capability == "project.checkpoint" => {
                // Admission took CURRENT saved revisions. A frozen publication can
                // later precede this already accepted effect; recovery restores its
                // historical saved snapshot rather than reissuing CreateCheckpoint.
                checkpoint.id == *id
                    && !before.catalog.checkpoints.contains_key(id)
                    && checkpoint.revisions.iter().all(|(asset, revision)| {
                        before.catalog.assets.contains_key(asset)
                            && before
                                .catalog
                                .revisions
                                .get(revision)
                                .is_some_and(|r| r.asset_id == *asset)
                    })
            }
            Op::SetProjectMetadata { .. } => capability == "project.settings.edit",
            Op::SetEntrypoint { .. } => {
                structural
                    || matches!(
                        capability,
                        "project.settings.edit" | "project.resource.set_entrypoint"
                    )
            }
            Op::SetFolder { .. } => {
                structural
                    || matches!(
                        capability,
                        "project.resource.create"
                            | "project.resource.rename"
                            | "project.resource.move"
                    )
            }
            Op::SetRetiredAsset { .. } | Op::SetTombstone { .. } | Op::SetDependencies { .. } => {
                structural
            }
            Op::SetAsset {
                before: old,
                after: new,
                ..
            } => match (old, new) {
                (Some(old), Some(new))
                    if matches!(
                        capability,
                        "project.resource.rename" | "project.resource.move"
                    ) =>
                {
                    let mut expected = (**old).clone();
                    expected.path = new.path.clone();
                    expected.display_name = new.display_name.clone();
                    expected.updated_at = new.updated_at;
                    expected == **new
                }
                (None, Some(new)) => {
                    matches!(
                        capability,
                        "project.resource.create" | "project.resource.restore"
                    ) && (capability != "project.resource.create" || new.current_revision.is_none())
                }
                (Some(_), None) => capability == "project.resource.delete",
                _ => false,
            },
            Op::SetWorkingCopy {
                asset,
                before: None,
                after: Some(copy),
            } if capability == "project.resource.create" => {
                !before.catalog.assets.contains_key(asset)
                    && after
                        .catalog
                        .assets
                        .get(asset)
                        .is_some_and(|record| record.current_revision.is_none())
                    && copy.revision == 0
                    && copy.dirty
            }
            Op::SetWorkingCopy { .. } => structural,
            _ => false,
        };
        if !allowed {
            return Err(Error::Validation);
        }
    }
    if !structural && before.working_copies != after.working_copies {
        if capability != "project.resource.create"
            || before
                .working_copies
                .iter()
                .any(|(asset, old)| after.working_copies.get(asset) != Some(old))
            || after
                .working_copies
                .iter()
                .filter(|(asset, _)| !before.working_copies.contains_key(asset))
                .any(|(asset, copy)| {
                    before.catalog.assets.contains_key(asset)
                        || !after
                            .catalog
                            .assets
                            .get(asset)
                            .is_some_and(|record| record.current_revision.is_none())
                        || copy.revision != 0
                        || !copy.dirty
                })
        {
            return Err(Error::Validation);
        }
    }
    if structural {
        for asset in before
            .working_copies
            .keys()
            .chain(after.working_copies.keys())
            .copied()
            .collect::<BTreeSet<_>>()
        {
            match (
                before.working_copies.get(&asset),
                after.working_copies.get(&asset),
            ) {
                (Some(old), Some(new)) if old != new => return Err(Error::Validation),
                (Some(old), None)
                    if !after
                        .tombstones
                        .iter()
                        .any(|t| t.working_copies.get(&asset) == Some(old)) =>
                {
                    return Err(Error::Validation);
                }
                (None, Some(new))
                    if !before
                        .tombstones
                        .iter()
                        .any(|t| t.working_copies.get(&asset) == Some(new)) =>
                {
                    return Err(Error::Validation);
                }
                _ => {}
            }
        }
    }
    after.validate().map_err(|_| Error::Validation)
}

#[cfg(feature = "memory-first-authoring")]
fn validate_object_transition(
    capability: &str,
    before: &ProjectResourceState,
    after: &ProjectResourceState,
    operations: &[crate::ProjectResourceOperation],
) -> Result<(), crate::session_recovery::RecoveryLogError> {
    use crate::ProjectResourceOperation as Op;
    use crate::session_recovery::RecoveryLogError as Error;
    let existing_edit = matches!(capability, "project.domain.edit" | "project.domain.commit");
    for op in operations {
        let allowed = match op {
            Op::SetCatalogUpdatedAt { .. } | Op::SetDependencies { .. } => true,
            Op::SetFolder {
                path,
                before: false,
                after: true,
            } if matches!(
                capability,
                "project.resource.import" | "project.resource.duplicate"
            ) =>
            {
                let prefix = format!("{}/", path.as_str());
                !before.folders.contains(path)
                    && after.folders.contains(path)
                    && after.catalog.assets.iter().any(|(id, record)| {
                        !before.catalog.assets.contains_key(id)
                            && record.path.as_str().starts_with(&prefix)
                    })
            }
            Op::SetAsset {
                id,
                before: None,
                after: Some(record),
            } => {
                capability != "project.domain.commit"
                    && record.id == *id
                    && !before.catalog.retired_assets.contains_key(id)
            }
            Op::SetAsset {
                before: Some(old),
                after: Some(new),
                ..
            } if capability == "project.domain.commit" => {
                let mut expected = (**old).clone();
                expected.current_revision = new.current_revision;
                expected == **new
            }
            Op::SetRevisionRecord {
                id,
                before: None,
                after: Some(revision),
            } => {
                revision.id == *id
                    && !before.catalog.revisions.contains_key(id)
                    && after.catalog.assets.contains_key(&revision.asset_id)
                    && (!before.catalog.assets.contains_key(&revision.asset_id)
                        || capability == "project.domain.commit")
            }
            Op::SetWorkingCopy {
                asset,
                after: Some(_),
                ..
            } => !before.catalog.assets.contains_key(asset) || existing_edit,
            _ => false,
        };
        if !allowed {
            return Err(Error::Validation);
        }
    }
    for (asset, old) in &before.working_copies {
        let Some(new) = after.working_copies.get(asset) else {
            return Err(Error::Validation);
        };
        if old != new
            && (!existing_edit
                || new.revision != old.revision.checked_add(1).ok_or(Error::Validation)?
                || (capability == "project.domain.edit"
                    && (!new.dirty || old.domain != new.domain)))
        {
            return Err(Error::Validation);
        }
    }
    for (asset, copy) in &after.working_copies {
        if copy.dirty {
            continue;
        }
        let revision = after
            .catalog
            .assets
            .get(asset)
            .and_then(|a| a.current_revision)
            .and_then(|id| after.catalog.revisions.get(&id))
            .ok_or(Error::Validation)?;
        if !revision.blobs.iter().any(|b| {
            b.role == "content"
                && b.len == copy.bytes.len() as u64
                && b.blob == db::BlobId::for_bytes(&copy.bytes)
        }) {
            return Err(Error::Validation);
        }
    }
    after.validate().map_err(|_| Error::Validation)
}

#[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
#[path = "session_catalog_tests.rs"]
mod tests;
