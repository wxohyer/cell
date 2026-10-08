//! Explicit, isolated recovery of a selected session sidecar.
use super::*;
use crate::session_recovery::{
    RecoveryCandidate, RecoveryLog, RecoveryLogError, RecoveryRestoreReport,
};
use crate::session_recovery::{RecoveryHistoryEffect, RecoveryHistoryRecord};
use cell_storage::{OperationContext, StorageError, StorageScheme, VirtualPath};
use db::ReversibleOperation;
use std::collections::BTreeSet;

pub(super) struct PreparedRecoveryRestore {
    pub state: ProjectResourceState,
    pub history: OperationHistory<ProjectChangeSet>,
    pub log: RecoveryLog,
    pub command_ids: BTreeSet<crate::ProjectCommandId>,
    pub report: RecoveryRestoreReport,
}

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    /// Discover bounded recovery choices. Stale-base candidates remain visible
    /// for diagnosis but can never be replayed over another published Head.
    pub async fn recovery_candidates(&self) -> Result<Vec<RecoveryCandidate>, RecoveryLogError> {
        let root = VirtualPath::new(StorageScheme::Project, ".cell/recovery")?;
        let sessions = match self.storage.list_async(&root).await {
            Ok(entries) => entries,
            Err(StorageError::NotFound(_)) => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        if sessions.len() > 64 {
            return Err(RecoveryLogError::Budget);
        }
        let expected_head = self
            .last_publication
            .as_ref()
            .and_then(|receipt| receipt.paths.get(crate::publication::PROJECT_HEAD_PATH))
            .copied()
            .flatten()
            .ok_or(RecoveryLogError::Precondition)?;
        let mut candidates = Vec::new();
        for directory in sessions.into_iter().filter(|entry| entry.is_directory) {
            let epochs = self.storage.list_async(&directory.path).await?;
            if epochs.len() > 2048 {
                return Err(RecoveryLogError::Budget);
            }
            for epoch in epochs.into_iter().filter(|entry| entry.is_directory) {
                let entries = self.storage.list_async(&epoch.path).await?;
                if entries.len() > 2_048 {
                    return Err(RecoveryLogError::Budget);
                }
                let mut segments = Vec::new();
                let mut total_bytes = 0u64;
                for entry in entries
                    .into_iter()
                    .filter(|entry| !entry.is_directory && entry.path.path().ends_with(".rec"))
                {
                    total_bytes = total_bytes
                        .checked_add(entry.len)
                        .filter(|len| {
                            *len <= crate::session_recovery::MAX_RECOVERY_LOG_BYTES as u64
                        })
                        .ok_or(RecoveryLogError::Budget)?;
                    let bytes = self
                        .storage
                        .read_async(
                            &entry.path,
                            &OperationContext::default().with_budget(entry.len),
                        )
                        .await?;
                    segments.push((entry.path, RecoveryLog::decode(&bytes)?));
                }
                segments.sort_by_key(|(_, decoded)| decoded.log.header.first_seq);
                let Some((_, first)) = segments.first() else {
                    continue;
                };
                let header = first.log.header.clone();
                if header.project != self.state.catalog.project_id
                    || directory.path.path().rsplit('/').next()
                        != Some(header.session.as_raw().to_string().as_str())
                    || epoch.path
                        != crate::session_recovery::recovery_epoch_root(
                            header.session,
                            header.base_head,
                        )?
                {
                    return Err(RecoveryLogError::Precondition);
                }
                let mut last_seq = header.first_seq.saturating_sub(1);
                let mut tail = 0;
                let mut paths = Vec::new();
                for (path, decoded) in segments {
                    if decoded.log.header.project != header.project
                        || decoded.log.header.session != header.session
                        || decoded.log.header.base_head != header.base_head
                        || decoded.log.header.first_seq != last_seq.saturating_add(1)
                    {
                        return Err(RecoveryLogError::Sequence);
                    }
                    if !decoded.tail.is_empty() {
                        tail += decoded.tail.len();
                    }
                    if let Some(frame) = decoded.log.frames.last() {
                        last_seq = frame.seq;
                    }
                    paths.push(path);
                }
                if !paths.is_empty() {
                    candidates.push(RecoveryCandidate {
                        session: header.session,
                        base_head: header.base_head,
                        paths,
                        first_seq: header.first_seq,
                        last_seq,
                        trailing_bytes: tail,
                        base_matches_current_head: header.base_head == expected_head,
                    });
                }
            }
        }
        Ok(candidates)
    }

    /// The caller selects candidate segment paths after presenting recovery choices.
    /// This method never publishes Head; it installs only a fully verified memory candidate.
    pub async fn restore_recovery_segments(
        &mut self,
        principal: &PrincipalContext,
        paths: &[VirtualPath],
    ) -> Result<RecoveryRestoreReport, RecoveryLogError> {
        if self.access_mode != ProjectAccessMode::Writable
            || self.recovery_required
            || paths.is_empty()
        {
            return Err(RecoveryLogError::Precondition);
        }
        if self.has_unpublished_edits() {
            // Resume only the exact Head-protected retained root. Never overwrite
            // an accepted live suffix, even if its document bytes happen to match.
            let stored = crate::managed::load(&self.storage)
                .await
                .map_err(|_| RecoveryLogError::Precondition)?;
            let root = stored
                .retained
                .as_ref()
                .ok_or(RecoveryLogError::Precondition)?;
            if stored.revision != self.revision
                || stored.state != self.state
                || root.session != self.edit_session
                || root.seq != self.edit_seq
                || stored.published_state != self.published_state
            {
                return Err(RecoveryLogError::Precondition);
            }
            let (undo, redo) = self.history.entries_for_backup();
            if undo
                .iter()
                .map(ProjectChangeSet::recovery_record)
                .collect::<Vec<_>>()
                != root.undo
                || redo
                    .iter()
                    .map(ProjectChangeSet::recovery_record)
                    .collect::<Vec<_>>()
                    != root.redo
            {
                return Err(RecoveryLogError::Precondition);
            }
        }
        let before_cursor = self.edit_cursor();
        let prepared = self
            .prepare_recovery_restore(principal, paths, &self.state)
            .await?;
        let report = prepared.report;
        let proof = crate::session_recovery::RecoveryReconciliationRequest {
            project: self.state.catalog.project_id,
            expected_published_revision: self.revision,
            before_cursor,
            expected_cursor: ProjectEditCursor {
                session: prepared.log.header.session,
                seq: report.restored_through_seq,
            },
            base_head: prepared.log.header.base_head,
            first_seq: prepared.log.header.first_seq,
            segment_count: paths.len(),
            trailing_bytes: report.ignored_tail_bytes,
        };
        let published = self.published_state.as_ref().unwrap_or(&self.state).clone();
        self.install_state(prepared.state, self.revision);
        self.published_state = Some(published);
        self.edit_session = proof.expected_cursor.session;
        self.edit_seq = report.restored_through_seq;
        self.saved_through_seq = report.saved_through_seq;
        self.recovery_synced_seq = report.recovery_synced_seq;
        self.recovery_log = Some(prepared.log);
        self.recovery_pending.clear();
        self.recovery_disabled = false;
        self.accepted_edit_ids = prepared.command_ids;
        self.edit_receipts.clear();
        self.edit_receipt_order.clear();
        self.history = prepared.history;
        self.recovery_restore_source = Some(super::session_reconcile::RecoveryRestoreSource {
            proof,
            paths: paths.to_vec(),
            state_epoch: self.state_epoch,
            report,
        });
        Ok(report)
    }

    /// Reuse exactly the restore verifier without installing or publishing anything.
    pub(super) async fn prepare_recovery_restore(
        &self,
        principal: &PrincipalContext,
        paths: &[VirtualPath],
        baseline: &ProjectResourceState,
    ) -> Result<PreparedRecoveryRestore, RecoveryLogError> {
        let stored_baseline = crate::managed::load(&self.storage)
            .await
            .map_err(|_| RecoveryLogError::Precondition)?;
        let baseline = if stored_baseline.retained.is_some() {
            &stored_baseline.state
        } else {
            baseline
        };
        if paths.is_empty() || paths.len() > 2048 {
            return Err(RecoveryLogError::Budget);
        }
        let expected_head = self
            .last_publication
            .as_ref()
            .and_then(|receipt| receipt.paths.get(crate::publication::PROJECT_HEAD_PATH))
            .copied()
            .flatten()
            .ok_or(RecoveryLogError::Precondition)?;
        crate::resource_read::verify_head(
            &self.storage,
            expected_head,
            &OperationContext::default(),
        )
        .await
        .map_err(|_| RecoveryLogError::Precondition)?;
        let mut segments = Vec::new();
        let mut total_bytes = 0usize;
        for path in paths {
            if path.scheme() != StorageScheme::Project
                || !path.path().starts_with(".cell/recovery/")
            {
                return Err(RecoveryLogError::Precondition);
            }
            let bytes = self
                .storage
                .read_async(path, &OperationContext::default())
                .await?;
            total_bytes = total_bytes
                .checked_add(bytes.len())
                .filter(|len| *len <= crate::session_recovery::MAX_RECOVERY_LOG_BYTES)
                .ok_or(RecoveryLogError::Budget)?;
            segments.push(RecoveryLog::decode(&bytes)?);
        }
        segments.sort_by_key(|decoded| decoded.log.header.first_seq);
        let header = segments
            .first()
            .ok_or(RecoveryLogError::Precondition)?
            .log
            .header
            .clone();
        if header.project != self.state.catalog.project_id || header.base_head != expected_head {
            return Err(RecoveryLogError::Precondition);
        }
        let epoch = crate::session_recovery::recovery_epoch_root(header.session, header.base_head)?;
        if paths
            .iter()
            .any(|path| !path.path().starts_with(&format!("{}/", epoch.path())))
        {
            return Err(RecoveryLogError::Precondition);
        }
        let mut combined = RecoveryLog::new(header.clone());
        let mut seen_commands = BTreeSet::new();
        let mut ignored_tail_bytes = 0;
        for (index, segment) in segments.iter().enumerate() {
            if segment.log.header.project != header.project
                || segment.log.header.base_head != header.base_head
                || segment.log.header.session != header.session
                || Some(segment.log.header.first_seq)
                    != header.first_seq.checked_add(combined.frames.len() as u64)
                || (index + 1 < segments.len() && !segment.tail.is_empty())
            {
                return Err(RecoveryLogError::Sequence);
            }
            ignored_tail_bytes += segment.tail.len();
            for frame in &segment.log.frames {
                if !seen_commands.insert(frame.command_id) {
                    return Err(RecoveryLogError::Sequence);
                }
                combined.push(frame.clone())?;
            }
        }
        let last = combined
            .frames
            .last()
            .ok_or(RecoveryLogError::Precondition)?
            .seq;
        let mut candidate = baseline.clone();
        let mut replay_frames = Vec::with_capacity(combined.frames.len());
        for frame in &combined.frames {
            replay_frames.push(frame.materialize(&self.storage).await?);
        }
        let seed = replay_frames
            .first()
            .and_then(|frame| frame.history_seed.as_ref())
            .ok_or(RecoveryLogError::Unsupported)?;
        let mut history_ids = BTreeSet::new();
        // Catalog frames may carry read-only immutable relation/history evidence.
        // Validate real objects, not just their serialized hash/length assertions.
        let mut record_objects = std::collections::BTreeMap::new();
        for record in seed
            .undo
            .iter()
            .chain(&seed.redo)
            .chain(
                replay_frames
                    .iter()
                    .filter_map(|frame| match &frame.history {
                        Some(
                            RecoveryHistoryEffect::Execute { entry }
                            | RecoveryHistoryEffect::Checkpoint { entry },
                        ) => Some(entry),
                        _ => None,
                    }),
            )
        {
            for (id, len) in &record.objects {
                if record_objects
                    .insert(*id, *len)
                    .is_some_and(|old| old != *len)
                {
                    return Err(RecoveryLogError::Validation);
                }
            }
        }
        let record_objects = {
            for frame in &replay_frames {
                for op in &frame.operations {
                    if let crate::ProjectResourceOperation::SetRevisionRecord {
                        before,
                        after,
                        ..
                    } = op
                    {
                        for blob in before.iter().chain(after).flat_map(|r| &r.blobs) {
                            if record_objects
                                .insert(blob.blob, blob.len)
                                .is_some_and(|old| old != blob.len)
                            {
                                return Err(RecoveryLogError::Validation);
                            }
                        }
                    }
                }
            }
            record_objects
        };
        let mut object_bytes = 0u64;
        for (hash, len) in record_objects {
            object_bytes = object_bytes
                .checked_add(len)
                .filter(|v| *v <= crate::session_recovery::MAX_RECOVERY_OBJECT_BYTES as u64)
                .ok_or(RecoveryLogError::Budget)?;
            crate::domain_relations::read_object(
                &self.storage,
                hash,
                len,
                &OperationContext::default()
                    .with_budget(crate::session_recovery::MAX_RECOVERY_OBJECT_BYTES as u64),
            )
            .await
            .map_err(|_| RecoveryLogError::Validation)?;
        }
        let load_entry =
            |record: &RecoveryHistoryRecord| -> Result<ProjectChangeSet, RecoveryLogError> {
                self.check_recovery_history_record(record, false)?;
                Ok(ProjectChangeSet::from_recovery_record(
                    &candidate.catalog,
                    record.clone(),
                ))
            };
        let undo = seed
            .undo
            .iter()
            .map(&load_entry)
            .collect::<Result<Vec<_>, _>>()?;
        let redo = seed
            .redo
            .iter()
            .map(&load_entry)
            .collect::<Result<Vec<_>, _>>()?;
        for entry in undo.iter().chain(&redo) {
            if !history_ids.insert(entry.id) {
                return Err(RecoveryLogError::Validation);
            }
        }
        // Verify seeded entries against the actual published author baseline in
        // each stack direction. No seed operation is installed into live state.
        let mut backwards = candidate.clone();
        for mut change in undo.iter().rev().cloned() {
            self.initialize_recovery_delta(&mut backwards, change.operations())?;
            change
                .revert(&mut backwards)
                .map_err(|_| RecoveryLogError::Precondition)?;
        }
        let mut forwards = candidate.clone();
        for mut change in redo.iter().rev().cloned() {
            self.initialize_recovery_delta(&mut forwards, change.operations())?;
            change
                .apply(&mut forwards)
                .map_err(|_| RecoveryLogError::Precondition)?;
        }
        let mut history = db::OperationHistory::from_entries::<ProjectResourceState>(
            undo,
            redo,
            self.history.limits(),
        )
        .map_err(|_| RecoveryLogError::Budget)?;
        for frame in &replay_frames {
            let history_move = matches!(
                frame.history,
                Some(RecoveryHistoryEffect::Undo { .. } | RecoveryHistoryEffect::Redo { .. })
            );
            let catalog_frame = matches!(
                &frame.history,
                Some(RecoveryHistoryEffect::Checkpoint { .. })
            ) || matches!(&frame.history, Some(RecoveryHistoryEffect::Execute { entry })
                    if super::session_catalog::catalog_capability(&entry.capability)
                    || (entry.capability == "project.domain.edit" && frame.operations.iter().any(|op|
                        matches!(op, crate::ProjectResourceOperation::SetAsset { before: None, after: Some(_), .. }))));
            if frame.seq != header.first_seq && frame.history_seed.is_some() {
                return Err(RecoveryLogError::Validation);
            }
            for operation in &frame.operations {
                match operation {
                    crate::ProjectResourceOperation::ApplyDomainDelta {
                        asset,
                        schema,
                        before,
                        after,
                        ..
                    } => {
                        if !frame.copies.is_empty()
                            || frame.operations.len() != 1
                            || before.domain != after.domain
                        {
                            return Err(RecoveryLogError::Validation);
                        }
                        crate::external_plan::authorize(
                            &candidate,
                            principal,
                            "project.domain.edit",
                            Some(*asset),
                        )
                        .map_err(|_| RecoveryLogError::Validation)?;
                        let kind = &candidate
                            .catalog
                            .assets
                            .get(asset)
                            .ok_or(RecoveryLogError::Validation)?
                            .kind;
                        let adapter = self
                            .domain_adapters
                            .iter()
                            .find(|adapter| adapter.supports(kind))
                            .ok_or(RecoveryLogError::Validation)?;
                        if adapter.working_state_schema() != Some(schema.as_str())
                            || adapter.domain().as_str() != before.domain
                        {
                            return Err(RecoveryLogError::Validation);
                        }
                        let copy = candidate
                            .working_copies
                            .get_mut(asset)
                            .ok_or(RecoveryLogError::Precondition)?;
                        if copy
                            .bytes
                            .working_state()
                            .is_none_or(|state| state.schema() != schema)
                        {
                            let bytes = copy.bytes.as_ref().clone();
                            let state = adapter
                                .open_working_state(*asset, &bytes)
                                .map_err(|_| RecoveryLogError::Validation)?
                                .ok_or(RecoveryLogError::Validation)?;
                            copy.bytes = crate::ProjectDocumentBytes::with_baseline(state, bytes);
                        }
                        let state = candidate.working_copies[asset]
                            .bytes
                            .working_state()
                            .ok_or(RecoveryLogError::Validation)?;
                        crate::transaction::validate_domain_reference_list(
                            &candidate,
                            principal,
                            state.referenced_assets(),
                        )
                        .map_err(|_| RecoveryLogError::Validation)?;
                    }
                    crate::ProjectResourceOperation::SetDependencies { before, after } => {
                        if history_move || catalog_frame {
                            continue;
                        }
                        let edited = frame
                            .copies
                            .iter()
                            .map(|patch| patch.asset)
                            .collect::<BTreeSet<_>>();
                        for edge in before
                            .iter()
                            .filter(|edge| !after.contains(edge))
                            .chain(after.iter().filter(|edge| !before.contains(edge)))
                        {
                            if !edited.contains(&edge.source) || !edge.role.starts_with("domain:") {
                                return Err(RecoveryLogError::Validation);
                            }
                        }
                    }
                    _ if history_move || catalog_frame => {}
                    _ => return Err(RecoveryLogError::Validation),
                }
            }
            for patch in &frame.copies {
                if history_move || catalog_frame {
                    continue;
                }
                crate::external_plan::authorize(
                    &candidate,
                    principal,
                    "project.domain.edit",
                    Some(patch.asset),
                )
                .map_err(|_| RecoveryLogError::Validation)?;
            }
            match frame
                .history
                .as_ref()
                .ok_or(RecoveryLogError::Unsupported)?
            {
                RecoveryHistoryEffect::Execute { entry } => {
                    self.check_recovery_history_record(entry, true)?;
                    if !history_ids.insert(entry.id) {
                        return Err(RecoveryLogError::Validation);
                    }
                    let mut after = candidate.clone();
                    frame.apply_to_state(&mut after)?;
                    if catalog_frame {
                        super::session_catalog::validate_catalog_transition(
                            &entry.capability,
                            &candidate,
                            &after,
                            &frame.operations,
                        )?;
                    }
                    let mut entry = entry.clone();
                    let copies = frame
                        .copies
                        .iter()
                        .map(|patch| crate::ProjectResourceOperation::SetWorkingCopy {
                            asset: patch.asset,
                            before: candidate
                                .working_copies
                                .get(&patch.asset)
                                .cloned()
                                .map(Box::new),
                            after: after
                                .working_copies
                                .get(&patch.asset)
                                .cloned()
                                .map(Box::new),
                        })
                        .collect::<Vec<_>>();
                    entry.operations = if catalog_frame {
                        // Existing Catalog reducer emits working copies after its
                        // metadata operations. Preserve its exact reversible order.
                        frame.operations.iter().filter(|op| !matches!(op, crate::ProjectResourceOperation::SetRevisionRecord { .. }))
                            .cloned().chain(copies)
                            .chain(frame.operations.iter().filter(|op| matches!(op, crate::ProjectResourceOperation::SetRevisionRecord { .. })).cloned()).collect()
                    } else {
                        copies
                            .into_iter()
                            .chain(frame.operations.iter().cloned())
                            .collect()
                    };
                    let change = ProjectChangeSet::from_recovery_record(&candidate.catalog, entry);
                    for requirement in change.authorization_requirements(false) {
                        if !candidate
                            .catalog
                            .policies
                            .authorize(cell_permission::AuthorizationRequest::new(
                                principal,
                                &requirement.capability,
                                &requirement.scope,
                            ))
                            .is_allowed()
                        {
                            return Err(RecoveryLogError::Validation);
                        }
                    }
                    let prepared = history
                        .prepare_execute(&mut candidate, change)
                        .map_err(|_| RecoveryLogError::Precondition)?;
                    history.commit_prepared::<ProjectResourceState>(prepared);
                }
                RecoveryHistoryEffect::Checkpoint { entry } => {
                    self.check_recovery_history_record(entry, true)?;
                    if entry.capability != "project.checkpoint"
                        || entry.id != db::ChangeSetId::from_raw(frame.command_id.into_raw())
                        || !history_ids.insert(entry.id)
                        || !frame.copies.is_empty()
                    {
                        return Err(RecoveryLogError::Validation);
                    }
                    let mut after = candidate.clone();
                    frame.apply_to_state(&mut after)?;
                    super::session_catalog::validate_catalog_transition(
                        "project.checkpoint",
                        &candidate,
                        &after,
                        &frame.operations,
                    )?;
                    let created = frame
                        .operations
                        .iter()
                        .filter_map(|op| match op {
                            crate::ProjectResourceOperation::SetCheckpoint {
                                id,
                                before: None,
                                after: Some(_),
                            } => Some(*id),
                            _ => None,
                        })
                        .collect::<Vec<_>>();
                    if created.len() != 1
                        || entry.forward_changes
                            != vec![ProjectChange::CheckpointCreated {
                                checkpoint: created[0],
                            }]
                        || !entry.reverse_changes.is_empty()
                    {
                        return Err(RecoveryLogError::Validation);
                    }
                    let mut record = entry.clone();
                    record.operations = frame.operations.clone();
                    let mut change =
                        ProjectChangeSet::from_recovery_record(&candidate.catalog, record);
                    self.authorize_change_set(principal, &change, false)
                        .map_err(|_| RecoveryLogError::Validation)?;
                    change
                        .apply(&mut candidate)
                        .map_err(|_| RecoveryLogError::Precondition)?;
                    // Deliberately no execute/commit into Undo and no Redo clearing.
                }
                RecoveryHistoryEffect::Undo { id } | RecoveryHistoryEffect::Redo { id } => {
                    let undo = matches!(frame.history, Some(RecoveryHistoryEffect::Undo { .. }));
                    let before = candidate.clone();
                    let operations = self.apply_recovery_history_move(
                        principal,
                        &mut history,
                        &mut candidate,
                        *id,
                        undo,
                        |candidate, operations| {
                            self.initialize_recovery_delta(candidate, operations)
                        },
                    )?;
                    if matches!(
                        operations.as_slice(),
                        [crate::ProjectResourceOperation::ApplyDomainDelta { .. }]
                    ) {
                        let expected =
                            crate::session_recovery::PendingRecoveryFrame::from_domain_delta(
                                frame.seq,
                                frame.command_id,
                                &operations,
                                undo,
                            )?
                            .to_frame()?;
                        if !frame.copies.is_empty() || frame.operations != expected.operations {
                            return Err(RecoveryLogError::Precondition);
                        }
                    } else {
                        let expected =
                            crate::session_recovery::PendingRecoveryFrame::from_author_transition(
                                frame.seq,
                                frame.command_id,
                                &before,
                                &candidate,
                                &operations,
                            )?
                            .to_frame_bounded(crate::session_recovery::MAX_RECOVERY_OBJECT_BYTES)?;
                        if frame.copies != expected.copies
                            || frame.operations != expected.operations
                        {
                            return Err(RecoveryLogError::Precondition);
                        }
                    }
                }
            }
            for patch in &frame.copies {
                if let Some(copy) = candidate.working_copies.get(&patch.asset) {
                    let kind = &candidate
                        .catalog
                        .assets
                        .get(&patch.asset)
                        .ok_or(RecoveryLogError::Validation)?
                        .kind;
                    let adapter = self
                        .domain_adapters
                        .iter()
                        .find(|adapter| adapter.supports(kind));
                    if let Some(adapter) = adapter {
                        adapter
                            .validate_document(&copy.bytes)
                            .map_err(|_| RecoveryLogError::Validation)?;
                    } else if copy.domain != "cell.import"
                        || copy.dirty
                        || crate::transaction::import_requires_adapter(
                            candidate.catalog.assets[&patch.asset].path.as_str(),
                        )
                    {
                        return Err(RecoveryLogError::Validation);
                    }
                }
            }
        }
        self.validate_candidate_relations(
            principal,
            &candidate,
            &Default::default(),
            &OperationContext::default(),
        )
        .await
        .map_err(|_| RecoveryLogError::Validation)?;
        crate::resource_read::verify_head(
            &self.storage,
            expected_head,
            &OperationContext::default(),
        )
        .await
        .map_err(|_| RecoveryLogError::Precondition)?;
        let report = RecoveryRestoreReport {
            restored_through_seq: last,
            saved_through_seq: if let Some(root) = &stored_baseline.retained {
                if root.session != header.session || root.seq != header.first_seq.saturating_sub(1)
                {
                    return Err(RecoveryLogError::Precondition);
                }
                root.saved_through
            } else {
                header.first_seq.saturating_sub(1)
            },
            recovery_synced_seq: last,
            frame_count: combined.frames.len(),
            ignored_tail_bytes,
        };
        Ok(PreparedRecoveryRestore {
            state: candidate,
            history,
            log: combined,
            command_ids: seen_commands,
            report,
        })
    }

    fn initialize_recovery_delta(
        &self,
        state: &mut ProjectResourceState,
        operations: &[crate::ProjectResourceOperation],
    ) -> Result<(), RecoveryLogError> {
        for operation in operations {
            if let crate::ProjectResourceOperation::ApplyDomainDelta { asset, schema, .. } =
                operation
            {
                let kind = &state
                    .catalog
                    .assets
                    .get(asset)
                    .ok_or(RecoveryLogError::Precondition)?
                    .kind;
                let adapter = self
                    .domain_adapters
                    .iter()
                    .find(|adapter| adapter.supports(kind))
                    .ok_or(RecoveryLogError::Validation)?;
                if adapter.working_state_schema() != Some(schema.as_str()) {
                    return Err(RecoveryLogError::Validation);
                }
                let copy = state
                    .working_copies
                    .get_mut(asset)
                    .ok_or(RecoveryLogError::Precondition)?;
                if copy
                    .bytes
                    .working_state()
                    .is_none_or(|body| body.schema() != schema)
                {
                    let bytes = copy.bytes.as_ref().clone();
                    let body = adapter
                        .open_working_state(*asset, &bytes)
                        .map_err(|_| RecoveryLogError::Validation)?
                        .ok_or(RecoveryLogError::Validation)?;
                    copy.bytes = crate::ProjectDocumentBytes::with_baseline(body, bytes);
                }
            }
        }
        Ok(())
    }

    fn check_recovery_history_record(
        &self,
        record: &RecoveryHistoryRecord,
        command: bool,
    ) -> Result<(), RecoveryLogError> {
        let project_scope = db::project_scope(&self.state.catalog)
            .map_err(|_| RecoveryLogError::Validation)?
            .to_string();
        if !matches!(
            record.capability.as_str(),
            "project.domain.edit"
                | "project.domain.commit"
                | "project.resource.create"
                | "project.resource.duplicate"
                | "project.resource.import"
                | "project.resource.delete"
                | "project.resource.restore"
                | "project.resource.move"
                | "project.resource.rename"
                | "project.resource.set_entrypoint"
                | "project.resource.reconcile"
                | "project.settings.edit"
                | "project.checkpoint"
        ) || record.label.len() > 4096
            || record.capability.len() > 128
            || record.affected_assets.len() > 65536
            || record.operations.len() > 100_000
            || record
                .forward_requirements
                .iter()
                .chain(&record.reverse_requirements)
                .any(|requirement| {
                    let scope = requirement.scope.to_string();
                    scope != project_scope && !scope.starts_with(&format!("{project_scope}/"))
                })
            || (command
                && ((record.capability != "project.domain.edit"
                    && record.capability != "project.checkpoint"
                    && !super::session_catalog::catalog_capability(&record.capability))
                    || record.merge_key.is_some()
                    || !record.operations.is_empty()))
            || record.operations.iter().any(|operation| {
                matches!(
                    operation,
                    crate::ProjectResourceOperation::InjectedFailure { .. }
                )
            })
        {
            return Err(RecoveryLogError::Validation);
        }
        Ok(())
    }
}
