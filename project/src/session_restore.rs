//! Explicit, isolated recovery of a selected session sidecar.
use super::*;
use crate::session_recovery::{
    RecoveryCandidate, RecoveryLog, RecoveryLogError, RecoveryRestoreReport,
};
use cell_storage::{OperationContext, StorageError, StorageScheme, VirtualPath};
use std::collections::BTreeSet;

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
            let entries = self.storage.list_async(&directory.path).await?;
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
                    .filter(|len| *len <= crate::session_recovery::MAX_RECOVERY_LOG_BYTES as u64)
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
            || self.has_unpublished_edits()
            || paths.is_empty()
        {
            return Err(RecoveryLogError::Precondition);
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
        let mut candidate = self.state.clone();
        for frame in &combined.frames {
            for patch in &frame.copies {
                crate::external_plan::authorize(
                    &candidate,
                    principal,
                    "project.domain.edit",
                    Some(patch.asset),
                )
                .map_err(|_| RecoveryLogError::Validation)?;
            }
            frame.apply_to_state(&mut candidate)?;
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
                        .find(|adapter| adapter.supports(kind))
                        .ok_or(RecoveryLogError::Validation)?;
                    adapter
                        .validate_document(&copy.bytes)
                        .map_err(|_| RecoveryLogError::Validation)?;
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
        let published = self.state.clone();
        self.install_state(candidate, self.revision);
        self.published_state = Some(published);
        self.edit_session = header.session;
        self.edit_seq = last;
        self.saved_through_seq = header.first_seq.saturating_sub(1);
        self.recovery_synced_seq = last;
        self.recovery_log = Some(combined);
        self.recovery_pending.clear();
        self.recovery_disabled = false;
        self.accepted_edit_ids = seen_commands;
        self.edit_receipts.clear();
        self.edit_receipt_order.clear();
        self.history.clear();
        Ok(RecoveryRestoreReport {
            restored_through_seq: last,
            frame_count: self.recovery_log.as_ref().unwrap().frames.len(),
            ignored_tail_bytes,
        })
    }
}
