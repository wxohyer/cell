//! 会话保存尾部编辑筛选、重放恢复与检查点判定实现。

use super::*;

pub(super) fn save_selects_asset(command: &ProjectCommand, asset: AssetId) -> bool {
    match command {
        ProjectCommand::SaveAll => true,
        ProjectCommand::CommitWorkingCopy {
            asset: selected, ..
        } => *selected == asset,
        _ => false,
    }
}

pub(super) fn copy_asset(operation: &crate::ProjectResourceOperation) -> Option<AssetId> {
    match operation {
        crate::ProjectResourceOperation::SetWorkingCopy { asset, .. }
        | crate::ProjectResourceOperation::ApplyDomainDelta { asset, .. } => Some(*asset),
        _ => None,
    }
}

pub(super) fn tail_change(
    edit: &SavedTailEdit,
    state: &ProjectResourceState,
) -> Result<ProjectChangeSet, ProjectCommandError> {
    let mut record = edit.change.recovery_record();
    let mut before_dirty = BTreeMap::new();
    let mut after_dirty = BTreeMap::new();
    for operation in &mut record.operations {
        match operation {
            crate::ProjectResourceOperation::SetWorkingCopy {
                asset,
                before,
                after,
            } => {
                *before = state.working_copies.get(asset).cloned().map(Box::new);
                *after = edit.copies.get(asset).cloned().flatten().map(Box::new);
                before_dirty.insert(*asset, before.as_ref().is_some_and(|copy| copy.dirty));
                after_dirty.insert(*asset, after.as_ref().is_some_and(|copy| copy.dirty));
            }
            crate::ProjectResourceOperation::ApplyDomainDelta {
                asset,
                before,
                after,
                reversed,
                ..
            } => {
                let old =
                    crate::session_recovery::RecoveryCopyMeta::from(&state.working_copies[asset]);
                let new = crate::session_recovery::RecoveryCopyMeta::from(
                    edit.copies[asset].as_ref().expect("accepted delta body"),
                );
                before_dirty.insert(*asset, old.dirty);
                after_dirty.insert(*asset, new.dirty);
                (*before, *after) = if *reversed { (new, old) } else { (old, new) };
            }
            crate::ProjectResourceOperation::SetAsset { id, before, after } => {
                let unchanged_version = before.as_ref().map(|a| a.current_revision)
                    == after.as_ref().map(|a| a.current_revision);
                *before = state.catalog.assets.get(id).cloned().map(Box::new);
                if unchanged_version && let Some(after) = after {
                    after.current_revision = before.as_ref().and_then(|a| a.current_revision);
                }
            }
            crate::ProjectResourceOperation::SetRetiredAsset { id, before, after } => {
                *before = state.catalog.retired_assets.get(id).cloned().map(Box::new);
                if let (Some(after), Some(published)) = (after, state.catalog.assets.get(id)) {
                    after.current_revision = published.current_revision;
                }
            }
            crate::ProjectResourceOperation::SetCatalogUpdatedAt { before, .. } => {
                *before = state.catalog.updated_at;
            }
            _ => {}
        }
    }
    for (changes, flags) in [
        (&mut record.forward_changes, &after_dirty),
        (&mut record.reverse_changes, &before_dirty),
    ] {
        for change in changes {
            if let ProjectChange::WorkingCopyChanged { asset, dirty } = change
                && let Some(flag) = flags.get(asset)
            {
                *dirty = *flag;
            }
        }
    }
    // Process-local contextual copy only. The current tail/move CID must NOT
    // replace the original entry producer, even in Redo-as-Execute fallback.
    ProjectChangeSet::from_recovery_record(&state.catalog, record)
        .with_contextual_origin_from(&edit.change)
}

pub(super) type SaveReplay = (
    ProjectResourceState,
    OperationHistory<ProjectChangeSet>,
    Result<
        Vec<crate::session_recovery::PendingRecoveryFrame>,
        crate::session_recovery::RecoveryLogError,
    >,
);
pub(super) fn replay_save_tail(
    prepared: &PreparedSessionSave,
    tail: &[SavedTailEdit],
    cursor: ProjectEditCursor,
) -> Result<SaveReplay, ProjectCommandError> {
    use crate::session_recovery::PendingRecoveryFrame;
    let mut state = prepared.author.clone();
    let mut history = prepared.history.clone();
    if !prepared.checkpoint.operations().is_empty() {
        let checkpoint = history
            .prepare_execute(&mut state, prepared.checkpoint.clone())
            .map_err(history_error)?;
        // Local synchronous scratch, no await or history mutation since prepare.
        require_history_source(&history, &checkpoint)?;
        history.commit_prepared::<ProjectResourceState>(checkpoint);
    }
    // Frames must start at the actual published image, including its final
    // catalog timestamp, not an earlier checkpoint-application intermediate.
    state = if prepared.settings_only {
        let mut author = prepared.author.clone();
        author.catalog.project_manifest_hash = prepared.candidate.catalog.project_manifest_hash;
        author.catalog.updated_at = prepared.candidate.catalog.updated_at;
        author
    } else {
        prepared.candidate.clone()
    };
    state
        .retain_published_history(&prepared.candidate)
        .map_err(operation_error)?;
    // Frozen capture is O(1); the unchanged legacy seed is enumerated only
    // later by PendingRecoveryFrame::to_frame_bounded.
    let seed = history.clone();
    let mut pending = Ok(Vec::new());
    for (index, edit) in tail.iter().enumerate() {
        if edit.seq != cursor.seq + index as u64 + 1 {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RecoveryRequired,
                "save tail sequence differs",
            ));
        }
        let before = state.clone();
        let (change, move_direction, implicit_checkpoint_undo) = match edit.kind {
            TailKind::Checkpoint => {
                let mut change = tail_change(edit, &state)?;
                change.apply(&mut state).map_err(operation_error)?;
                (change, None, false)
            }
            TailKind::Execute => {
                let change = tail_change(edit, &state)?;
                let execution = history
                    .prepare_execute(&mut state, change.clone())
                    .map_err(history_error)?;
                // Local synchronous scratch, no await or history mutation since prepare.
                require_history_source(&history, &execution)?;
                history.commit_prepared::<ProjectResourceState>(execution);
                (change, None, false)
            }
            TailKind::Undo => {
                let mut implicit = false;
                if history
                    .next_undo()
                    .is_some_and(|c| c.id == prepared.checkpoint.id)
                    && edit.change.id != prepared.checkpoint.id
                {
                    // An Undo already accepted while the save was invisible targeted
                    // the earlier author command. Cross the newly inserted checkpoint
                    // before that target; both entries remain on the Redo stack.
                    history.prepare_undo(&mut state).map_err(history_error)?;
                    state
                        .retain_published_history(&prepared.candidate)
                        .map_err(operation_error)?;
                    history.commit_undo::<ProjectResourceState>();
                    implicit = true;
                }
                let change = history
                    .next_undo()
                    .filter(|c| c.id == edit.change.id)
                    .cloned()
                    .ok_or_else(|| {
                        ProjectCommandError::new(
                            ProjectErrorCode::RecoveryRequired,
                            "save tail Undo target differs",
                        )
                    })?;
                history.prepare_undo(&mut state).map_err(history_error)?;
                history.commit_undo::<ProjectResourceState>();
                (change, Some(true), implicit)
            }
            TailKind::Redo if history.next_redo().is_some_and(|c| c.id == edit.change.id) => {
                let change = history.next_redo().expect("same Redo target").clone();
                history.prepare_redo(&mut state).map_err(history_error)?;
                history.commit_redo::<ProjectResourceState>();
                (change, Some(false), false)
            }
            TailKind::Redo => {
                // Save cleared a frozen Redo branch, but this Redo was accepted
                // before publication. Preserve its identity as a suffix execution.
                let change = tail_change(edit, &state)?;
                let execution = history
                    .prepare_execute(&mut state, change.clone())
                    .map_err(history_error)?;
                // Local synchronous scratch, no await or history mutation since prepare.
                require_history_source(&history, &execution)?;
                history.commit_prepared::<ProjectResourceState>(execution);
                (change, None, false)
            }
        };
        state
            .retain_published_history(&prepared.candidate)
            .map_err(operation_error)?;
        // Retain the actual accepted COW body rather than a replay-created clone.
        // Metadata belongs to the contextual history; bodies are the same validated effect.
        for (asset, body) in &edit.copies {
            if let (Some(copy), Some(body)) = (state.working_copies.get_mut(asset), body) {
                copy.bytes = body.bytes.clone();
            }
        }
        let frame = (|| {
            // A crossing Undo is one accepted EditSeq but moves two existing
            // history entries. Keep Undo{id} pointed at its original target and
            // capture the complete checkpoint + target transition, including
            // Catalog/version changes and every affected working copy.
            let crossing_operations = implicit_checkpoint_undo.then(|| {
                prepared
                    .checkpoint
                    .operations()
                    .iter()
                    .chain(change.operations())
                    .cloned()
                    .collect::<Vec<_>>()
            });
            let operations = crossing_operations
                .as_deref()
                .unwrap_or(change.operations());
            let mut frame = if !implicit_checkpoint_undo && change.is_domain_delta() {
                PendingRecoveryFrame::from_domain_delta(
                    edit.seq,
                    edit.command_id,
                    change.operations(),
                    move_direction.unwrap_or(false),
                )?
            } else {
                PendingRecoveryFrame::from_author_transition(
                    edit.seq,
                    edit.command_id,
                    &before,
                    &state,
                    operations,
                )?
            };
            frame = match move_direction {
                Some(undo) => frame.with_history_move(change.id, undo),
                None if matches!(edit.kind, TailKind::Checkpoint) => frame.with_checkpoint(&change),
                None => frame.with_history_execute(&change),
            };
            if index == 0 {
                frame = frame.with_history_seed(Some(seed.clone()));
            }
            Ok(frame)
        })();
        match (&mut pending, frame) {
            (Ok(frames), Ok(frame)) => frames.push(frame),
            (slot @ Ok(_), Err(error)) => *slot = Err(error),
            _ => {}
        }
    }
    Ok((state, history, pending))
}

/// Prove a save checkpoint from its exact reversible effects, not its label or
/// serialized capability. Only a content commit with an unchanged author body,
/// clean-marker transition and matching immutable revision ancestry is eligible.
pub(super) fn is_recovery_save_checkpoint(change: &ProjectChangeSet, state: &ProjectResourceState) -> bool {
    use crate::ProjectResourceOperation as Op;
    use std::collections::BTreeSet;
    if change.capability() != "project.domain.commit" {
        return false;
    }
    let mut assets = BTreeSet::new();
    let mut copies = BTreeSet::new();
    let mut revisions = BTreeSet::new();
    for operation in change.operations() {
        match operation {
            Op::SetAsset {
                id,
                before: Some(before),
                after: Some(after),
            } => {
                let Some(revision_id) = after.current_revision else {
                    return false;
                };
                if before.current_revision == after.current_revision
                    || state.catalog.assets.get(id) != Some(after.as_ref())
                {
                    return false;
                }
                let mut metadata = before.as_ref().clone();
                metadata.current_revision = after.current_revision;
                if metadata != **after {
                    return false;
                }
                let Some(revision) = state.catalog.revisions.get(&revision_id) else {
                    return false;
                };
                if revision.asset_id != *id || revision.parent != before.current_revision {
                    return false;
                }
                if !assets.insert(*id) {
                    return false;
                }
            }
            Op::SetWorkingCopy {
                asset,
                before: Some(before),
                after: Some(after),
            } => {
                if !before.dirty
                    || after.dirty
                    || before.domain != after.domain
                    || before.revision != after.revision
                    || before.bytes != after.bytes
                    || state.working_copies.get(asset) != Some(after.as_ref())
                {
                    return false;
                }
                if !copies.insert(*asset) {
                    return false;
                }
            }
            Op::SetRevisionRecord {
                id,
                before: None,
                after: Some(record),
            } => {
                if record.id != *id
                    || state.catalog.revisions.get(id) != Some(record.as_ref())
                    || state
                        .catalog
                        .assets
                        .get(&record.asset_id)
                        .and_then(|a| a.current_revision)
                        != Some(*id)
                    || !revisions.insert(record.asset_id)
                {
                    return false;
                }
                let Some(copy) = state.working_copies.get(&record.asset_id) else {
                    return false;
                };
                if record.blobs.len() != 1
                    || record.blobs[0].role != "content"
                    || record.blobs[0].blob != db::BlobId::for_bytes(&copy.bytes)
                    || record.blobs[0].len != copy.bytes.len() as u64
                {
                    return false;
                }
            }
            Op::SetCatalogUpdatedAt { .. } => {}
            _ => return false,
        }
    }
    // A timestamp-only/no-op Save checkpoint grants no document/layout effect.
    // Its target step still gets independently authorized and identity-checked.
    assets == copies && assets == revisions
}

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    /// Recovery hook for one accepted history move. It may cross exactly one
    /// proven Save checkpoint before the original Undo target. Caller must compare
    /// the resulting full transition against the frame before installing anything.
    /// The supplied initializer keeps codec/source validation in the restore owner.
    pub(in super::super) fn apply_recovery_history_move<F>(
        &self,
        principal: &PrincipalContext,
        history: &mut OperationHistory<ProjectChangeSet>,
        candidate: &mut ProjectResourceState,
        target: ChangeSetId,
        undo: bool,
        mut initialize: F,
    ) -> Result<Vec<crate::ProjectResourceOperation>, crate::session_recovery::RecoveryLogError>
    where
        F: FnMut(
            &mut ProjectResourceState,
            &[crate::ProjectResourceOperation],
        ) -> Result<(), crate::session_recovery::RecoveryLogError>,
    {
        use crate::session_recovery::RecoveryLogError as Error;
        let next = if undo {
            history.next_undo()
        } else {
            history.next_redo()
        }
        .ok_or(Error::Precondition)?;
        let crossing = undo && next.id != target;
        if crossing {
            let (entries, _) = history.entries_for_backup();
            if entries.len() < 2
                || entries[entries.len() - 2].id != target
                || !is_recovery_save_checkpoint(next, candidate)
            {
                return Err(Error::Precondition);
            }
        } else if next.id != target {
            return Err(Error::Precondition);
        }
        let checkpoint_id = crossing.then_some(next.id);
        // Work on isolated candidates so authorization/shape/codec failure never
        // leaves even the caller's scratch history partially moved.
        let mut scratch = candidate.clone();
        let mut scratch_history = history.clone();
        let mut operations = Vec::new();
        for expected in checkpoint_id.into_iter().chain(std::iter::once(target)) {
            let change = if undo {
                scratch_history.next_undo()
            } else {
                scratch_history.next_redo()
            }
            .filter(|change| change.id == expected)
            .cloned()
            .ok_or(Error::Precondition)?;
            for requirement in change.requirements_for_history(&scratch.catalog, undo) {
                let authorization = cell_permission::AuthorizationRequest::new(
                    principal,
                    &requirement.capability,
                    &requirement.scope,
                );
                if !scratch
                    .catalog
                    .policies
                    .authorize(authorization)
                    .is_allowed()
                {
                    return Err(Error::Validation);
                }
            }
            initialize(&mut scratch, change.operations())?;
            let moved = if undo {
                scratch_history.prepare_undo(&mut scratch)
            } else {
                scratch_history.prepare_redo(&mut scratch)
            }
            .map_err(|_| Error::Precondition)?;
            if !moved {
                return Err(Error::Precondition);
            }
            scratch
                .retain_published_history(&self.state)
                .map_err(|_| Error::Validation)?;
            operations.extend_from_slice(change.operations());
            if undo {
                scratch_history.commit_undo::<ProjectResourceState>();
            } else {
                scratch_history.commit_redo::<ProjectResourceState>();
            }
        }
        *candidate = scratch;
        *history = scratch_history;
        Ok(operations)
    }
}
