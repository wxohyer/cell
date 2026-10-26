//! Bounded recovery sidecar frames. Never a Project Head or an Applied receipt.
use cell_storage::{AsyncStorage, OperationContext, StorageError, VirtualPath};
use db::{AssetId, BlobId, ProjectId, ReversibleOperation};
use serde::{Deserialize, Serialize};

use crate::{
    ProjectCommandId, ProjectEditSessionId, ProjectResourceOperation, ProjectResourceState,
    ProjectWorkingCopy,
};

const MAGIC: &[u8; 8] = b"CELLRCB1";
pub const MAX_RECOVERY_FRAME_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_RECOVERY_LOG_BYTES: usize = 64 * 1024 * 1024;
/// CAS payload budget; the sidecar envelope remains within its existing 16 MiB limit.
pub const MAX_RECOVERY_OBJECT_BYTES: usize = 512 * 1024 * 1024;

pub(crate) fn recovery_epoch_root(
    session: ProjectEditSessionId,
    base_head: BlobId,
) -> Result<VirtualPath, RecoveryLogError> {
    Ok(VirtualPath::new(
        cell_storage::StorageScheme::Project,
        format!(".cell/recovery/{}/{}", session.as_raw(), base_head.hex()),
    )?)
}

/// Best-effort pruning after a Head publication has already succeeded. A failed
/// cleanup leaves stale-base sidecars visible for diagnosis, never replayable.
#[cfg(feature = "memory-first-authoring")]
pub(crate) async fn discard_published_segments<S: AsyncStorage>(
    storage: &S,
    session: ProjectEditSessionId,
) -> Result<(), RecoveryLogError> {
    let root = VirtualPath::new(
        cell_storage::StorageScheme::Project,
        format!(".cell/recovery/{}", session.as_raw()),
    )?;
    let entries = match storage.list_async(&root).await {
        Ok(entries) => entries,
        Err(StorageError::NotFound(_)) => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    if entries.len() > 2_048 {
        return Err(RecoveryLogError::Budget);
    }
    let publisher =
        crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(storage));
    let current = publisher
        .head()
        .await
        .map_err(|_| RecoveryLogError::Precondition)?
        .ok_or(RecoveryLogError::Precondition)?;
    let keep =
        BlobId::for_bytes(&serde_json::to_vec(&current).map_err(|_| RecoveryLogError::Corrupt)?)
            .hex();
    for epoch in entries.into_iter().filter(|entry| entry.is_directory) {
        if epoch.path.path().rsplit('/').next() == Some(keep.as_str()) {
            continue;
        }
        let segments = storage.list_async(&epoch.path).await?;
        if segments.len() > 2048 {
            return Err(RecoveryLogError::Budget);
        }
        for entry in segments
            .into_iter()
            .filter(|entry| !entry.is_directory && entry.path.path().ends_with(".rec"))
        {
            match storage.remove_async(&entry.path).await {
                Ok(()) | Err(StorageError::NotFound(_)) => {}
                Err(error) => return Err(error.into()),
            }
        }
    }
    storage.flush_async(root.scheme()).await?;
    Ok(())
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RecoveryHeader {
    pub schema_version: u32,
    pub project: ProjectId,
    pub base_head: BlobId,
    pub session: ProjectEditSessionId,
    pub first_seq: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RecoveryCopyMeta {
    pub domain: String,
    pub revision: u64,
    pub dirty: bool,
}

impl From<&ProjectWorkingCopy> for RecoveryCopyMeta {
    fn from(copy: &ProjectWorkingCopy) -> Self {
        Self {
            domain: copy.domain.clone(),
            revision: copy.revision,
            dirty: copy.dirty,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RecoveryCopyPatch {
    pub asset: AssetId,
    pub before: Option<RecoveryCopyMeta>,
    pub after: Option<RecoveryCopyMeta>,
    pub before_len: u64,
    pub after_len: u64,
    pub before_crc32: u32,
    pub after_crc32: u32,
    pub offset: u64,
    pub removed: Vec<u8>,
    pub inserted: Vec<u8>,
}

impl RecoveryCopyPatch {
    pub fn between(
        asset: AssetId,
        before: Option<&ProjectWorkingCopy>,
        after: Option<&ProjectWorkingCopy>,
    ) -> Result<Self, RecoveryLogError> {
        Self::between_bounded(asset, before, after, MAX_RECOVERY_FRAME_BYTES)
    }

    fn between_bounded(
        asset: AssetId,
        before: Option<&ProjectWorkingCopy>,
        after: Option<&ProjectWorkingCopy>,
        limit: usize,
    ) -> Result<Self, RecoveryLogError> {
        let old = before.map_or(&[][..], |copy| copy.bytes.as_slice());
        let new = after.map_or(&[][..], |copy| copy.bytes.as_slice());
        let (prefix, suffix) = shared_edges(old, new);
        let patch = Self {
            asset,
            before: before.map(RecoveryCopyMeta::from),
            after: after.map(RecoveryCopyMeta::from),
            before_len: old.len() as u64,
            after_len: new.len() as u64,
            before_crc32: crc32(old),
            after_crc32: crc32(new),
            offset: prefix as u64,
            removed: old[prefix..old.len() - suffix].to_vec(),
            inserted: new[prefix..new.len() - suffix].to_vec(),
        };
        if patch.removed.len() + patch.inserted.len() > limit {
            return Err(RecoveryLogError::Budget);
        }
        Ok(patch)
    }

    pub fn apply(
        &self,
        current: Option<&ProjectWorkingCopy>,
    ) -> Result<Option<ProjectWorkingCopy>, RecoveryLogError> {
        if current.map(RecoveryCopyMeta::from) != self.before {
            return Err(RecoveryLogError::Precondition);
        }
        let old = current.map_or(&[][..], |copy| copy.bytes.as_slice());
        if old.len() as u64 != self.before_len || crc32(old) != self.before_crc32 {
            return Err(RecoveryLogError::Precondition);
        }
        let start = usize::try_from(self.offset).map_err(|_| RecoveryLogError::Budget)?;
        let end = start
            .checked_add(self.removed.len())
            .ok_or(RecoveryLogError::Budget)?;
        if end > old.len() || old[start..end] != self.removed {
            return Err(RecoveryLogError::Precondition);
        }
        let mut bytes = Vec::with_capacity(
            old.len()
                .checked_sub(self.removed.len())
                .and_then(|len| len.checked_add(self.inserted.len()))
                .filter(|len| *len <= MAX_RECOVERY_LOG_BYTES)
                .ok_or(RecoveryLogError::Budget)?,
        );
        bytes.extend_from_slice(&old[..start]);
        bytes.extend_from_slice(&self.inserted);
        bytes.extend_from_slice(&old[end..]);
        if bytes.len() as u64 != self.after_len || crc32(&bytes) != self.after_crc32 {
            return Err(RecoveryLogError::Corrupt);
        }
        Ok(self.after.as_ref().map(|meta| ProjectWorkingCopy {
            domain: meta.domain.clone(),
            revision: meta.revision,
            dirty: meta.dirty,
            bytes: bytes.into(),
        }))
    }
}

fn shared_edges(old: &[u8], new: &[u8]) -> (usize, usize) {
    const CHUNK: usize = 4096;
    let common = old.len().min(new.len());
    let mut prefix = 0;
    while prefix + CHUNK <= common && old[prefix..prefix + CHUNK] == new[prefix..prefix + CHUNK] {
        prefix += CHUNK;
    }
    while prefix < common && old[prefix] == new[prefix] {
        prefix += 1;
    }
    let remaining = (old.len() - prefix).min(new.len() - prefix);
    let mut suffix = 0;
    while suffix + CHUNK <= remaining
        && old[old.len() - suffix - CHUNK..old.len() - suffix]
            == new[new.len() - suffix - CHUNK..new.len() - suffix]
    {
        suffix += CHUNK;
    }
    while suffix < remaining && old[old.len() - suffix - 1] == new[new.len() - suffix - 1] {
        suffix += 1;
    }
    (prefix, suffix)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecoveryFrame {
    pub seq: u64,
    pub command_id: ProjectCommandId,
    pub copies: Vec<RecoveryCopyPatch>,
    #[serde(default)]
    pub operations: Vec<ProjectResourceOperation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<RecoveryHistoryEffect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_seed: Option<RecoveryHistorySeed>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object_payload: Option<RecoveryObjectFrame>,
}

/// An immutable encoding of this same delta/history, never another author model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecoveryObjectFrame {
    pub blob: BlobId,
    pub len: u64,
    pub objects: std::collections::BTreeMap<BlobId, u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecoveryHistoryRecord {
    pub id: db::ChangeSetId,
    pub label: String,
    pub merge_key: Option<String>,
    pub affected_assets: Vec<AssetId>,
    pub operations: Vec<ProjectResourceOperation>,
    pub forward_changes: Vec<crate::ProjectChange>,
    pub reverse_changes: Vec<crate::ProjectChange>,
    pub capability: String,
    pub forward_requirements: Vec<crate::AuthorizationRequirement>,
    pub reverse_requirements: Vec<crate::AuthorizationRequirement>,
    pub objects: std::collections::BTreeMap<BlobId, u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecoveryHistorySeed {
    pub undo: Vec<RecoveryHistoryRecord>,
    pub redo: Vec<RecoveryHistoryRecord>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "effect", rename_all = "snake_case", deny_unknown_fields)]
pub enum RecoveryHistoryEffect {
    Execute { entry: RecoveryHistoryRecord },
    Checkpoint { entry: RecoveryHistoryRecord },
    Undo { id: db::ChangeSetId },
    Redo { id: db::ChangeSetId },
}

/// Captures immutable, shared author images at acceptance time. The expensive
/// splice/CRC/JSON work happens when the recovery batch is flushed.
#[derive(Clone, Debug)]
pub(crate) struct PendingRecoveryFrame {
    seq: u64,
    command_id: ProjectCommandId,
    copies: Vec<(
        AssetId,
        Option<ProjectWorkingCopy>,
        Option<ProjectWorkingCopy>,
    )>,
    operations: Vec<ProjectResourceOperation>,
    history: Option<RecoveryHistoryEffect>,
    history_seed: Option<db::OperationHistory<crate::ProjectChangeSet>>,
}

/// Cheap immutable capture taken while the ProjectSession lock is held.
/// `prepare` may run on a separate worker while later EditSeq values are accepted.
#[cfg(feature = "memory-first-authoring")]
#[derive(Clone, Debug)]
pub(crate) struct RecoveryBatchSnapshot {
    pub(crate) log: RecoveryLog,
    pub(crate) pending: Vec<PendingRecoveryFrame>,
    pub(crate) synced_seq: u64,
}

#[cfg(feature = "memory-first-authoring")]
pub(crate) struct PreparedRecoveryBatch {
    pub(crate) log: RecoveryLog,
    pub(crate) path: VirtualPath,
    pub(crate) bytes: Vec<u8>,
    pub(crate) from_synced_seq: u64,
    pub(crate) through_seq: u64,
    pub(crate) pending_count: usize,
    pub(crate) object_payloads: std::collections::BTreeMap<BlobId, Vec<u8>>,
}

#[cfg(feature = "memory-first-authoring")]
impl RecoveryBatchSnapshot {
    pub(crate) fn prepare(self) -> Result<PreparedRecoveryBatch, RecoveryLogError> {
        let mut span = crate::diagnostics::ProjectPerformanceSpan::start(
            crate::diagnostics::ProjectPerformanceStage::RecoveryPrepare,
            None,
        );
        if let Some(frame) = self.pending.last() {
            span.set_recovery_cursor(crate::ProjectEditCursor {
                session: self.log.header.session,
                seq: frame.seq(),
            });
        }
        let pending_count = self.pending.len();
        let mut log = self.log;
        let mut object_payloads = std::collections::BTreeMap::new();
        for pending in self.pending {
            let (frame, payload) = pending.to_storage_frame()?;
            if let Some((hash, bytes)) = payload {
                object_payloads.insert(hash, bytes);
            }
            log.push(frame)?;
        }
        let (through_seq, path, bytes) = log
            .segment_after(self.synced_seq)?
            .ok_or(RecoveryLogError::Sequence)?;
        span.set_work(crate::diagnostics::ProjectPerformanceWork {
            items: pending_count as u64,
            logical_bytes: bytes.len() as u64,
            physical_bytes: 0,
        });
        Ok(PreparedRecoveryBatch {
            log,
            path,
            bytes,
            from_synced_seq: self.synced_seq,
            through_seq,
            pending_count,
            object_payloads,
        })
    }
}

#[cfg(feature = "memory-first-authoring")]
impl PreparedRecoveryBatch {
    pub(crate) async fn persist<S: AsyncStorage>(
        &self,
        storage: &S,
    ) -> Result<(), RecoveryLogError> {
        let _performance = crate::diagnostics::ProjectPerformanceSpan::start(
            crate::diagnostics::ProjectPerformanceStage::RecoveryPersist,
            None,
        )
        .with_recovery_cursor(crate::ProjectEditCursor {
            session: self.log.header.session,
            seq: self.through_seq,
        });
        let publisher =
            crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(storage));
        for (hash, bytes) in &self.object_payloads {
            let actual = publisher
                .store_object_bounded(
                    bytes,
                    &OperationContext::default().with_budget(MAX_RECOVERY_OBJECT_BYTES as u64),
                )
                .await
                .map_err(recovery_object_error)?;
            if actual != *hash {
                return Err(RecoveryLogError::Corrupt);
            }
        }
        storage
            .flush_async(cell_storage::StorageScheme::Project)
            .await?;
        storage
            .write_atomic_async(&self.path, &self.bytes, &OperationContext::default())
            .await?;
        {
            let mut written = crate::diagnostics::ProjectPerformanceSpan::point(
                crate::diagnostics::ProjectPerformanceStage::PhysicalWrite,
                None,
            )
            .with_recovery_cursor(crate::ProjectEditCursor {
                session: self.log.header.session,
                seq: self.through_seq,
            });
            written.set_work(crate::diagnostics::ProjectPerformanceWork {
                items: 1,
                logical_bytes: 0,
                physical_bytes: self.bytes.len() as u64,
            });
        }
        storage.flush_async(self.path.scheme()).await?;
        Ok(())
    }
}

type RecoveryStorageFrame = (RecoveryFrame, Option<(BlobId, Vec<u8>)>);

impl PendingRecoveryFrame {
    pub(crate) fn with_checkpoint(mut self, change: &crate::ProjectChangeSet) -> Self {
        let mut entry = change.recovery_record();
        entry.operations.clear();
        self.history = Some(RecoveryHistoryEffect::Checkpoint { entry });
        self
    }
    pub(crate) fn with_history_execute(mut self, change: &crate::ProjectChangeSet) -> Self {
        let mut entry = change.recovery_record();
        entry.operations.clear();
        self.history = Some(RecoveryHistoryEffect::Execute { entry });
        self
    }
    pub(crate) fn with_history_move(mut self, id: db::ChangeSetId, undo: bool) -> Self {
        self.history = Some(if undo {
            RecoveryHistoryEffect::Undo { id }
        } else {
            RecoveryHistoryEffect::Redo { id }
        });
        self
    }
    pub(crate) fn with_history_seed(
        mut self,
        seed: Option<db::OperationHistory<crate::ProjectChangeSet>>,
    ) -> Self {
        self.history_seed = seed;
        self
    }
    pub(crate) fn from_domain_delta(
        seq: u64,
        command_id: ProjectCommandId,
        operations: &[ProjectResourceOperation],
        reverse: bool,
    ) -> Result<Self, RecoveryLogError> {
        if !matches!(
            operations,
            [ProjectResourceOperation::ApplyDomainDelta { .. }]
        ) {
            return Err(RecoveryLogError::Unsupported);
        }
        let mut operations = operations.to_vec();
        if let ProjectResourceOperation::ApplyDomainDelta { reversed, .. } = &mut operations[0] {
            *reversed ^= reverse;
        }
        Ok(Self {
            seq,
            command_id,
            copies: Vec::new(),
            operations,
            history: None,
            history_seed: None,
        })
    }
    pub(crate) fn from_author_transition(
        seq: u64,
        command_id: ProjectCommandId,
        before: &ProjectResourceState,
        after: &ProjectResourceState,
        operations: &[ProjectResourceOperation],
    ) -> Result<Self, RecoveryLogError> {
        let mut assets = Vec::new();
        let transition = crate::ProjectChangeSet::from_states(
            db::ChangeSetId::from_raw(command_id.into_raw()),
            "recovery transition",
            None,
            before,
            after,
            Vec::new(),
            Vec::new(),
            "project.domain.edit",
            crate::ProjectDependencyImpact::default(),
        );
        let other = transition
            .operations()
            .iter()
            .filter(|operation| {
                !matches!(operation, ProjectResourceOperation::SetWorkingCopy { .. })
            })
            .cloned()
            .collect();
        for operation in operations {
            match operation {
                ProjectResourceOperation::SetWorkingCopy { asset, .. } => {
                    if !assets.contains(asset) {
                        assets.push(*asset);
                    }
                }
                ProjectResourceOperation::InjectedFailure { .. } => {
                    return Err(RecoveryLogError::Unsupported);
                }
                _ => {}
            }
        }
        Ok(Self {
            seq,
            command_id,
            copies: assets
                .into_iter()
                .map(|asset| {
                    (
                        asset,
                        before.working_copies.get(&asset).cloned(),
                        after.working_copies.get(&asset).cloned(),
                    )
                })
                .collect(),
            operations: other,
            history: None,
            history_seed: None,
        })
    }

    pub(crate) fn to_frame(&self) -> Result<RecoveryFrame, RecoveryLogError> {
        self.to_frame_bounded(MAX_RECOVERY_FRAME_BYTES)
    }

    pub(crate) fn to_frame_bounded(&self, limit: usize) -> Result<RecoveryFrame, RecoveryLogError> {
        Ok(RecoveryFrame {
            seq: self.seq,
            command_id: self.command_id,
            copies: self
                .copies
                .iter()
                .map(|(asset, before, after)| {
                    RecoveryCopyPatch::between_bounded(
                        *asset,
                        before.as_ref(),
                        after.as_ref(),
                        limit,
                    )
                })
                .collect::<Result<_, _>>()?,
            operations: self.operations.clone(),
            history: self.history.clone(),
            // Explicit legacy wire boundary: capture is O(1), this existing seed
            // still materializes every retained entry during flush.
            history_seed: self.history_seed.as_ref().map(|history| {
                let mut span = crate::diagnostics::ProjectPerformanceSpan::start(
                    crate::diagnostics::ProjectPerformanceStage::HistorySeedEncode,
                    Some(self.command_id),
                );
                span.set_work(crate::diagnostics::ProjectPerformanceWork {
                    items: (history.undo_len() + history.redo_len()) as u64,
                    ..Default::default()
                });
                RecoveryHistorySeed {
                    undo: history
                        .iter_undo()
                        .map(crate::ProjectChangeSet::recovery_record)
                        .collect(),
                    redo: history
                        .iter_redo()
                        .map(crate::ProjectChangeSet::recovery_record)
                        .collect(),
                }
            }),
            object_payload: None,
        })
    }

    pub(crate) fn to_storage_frame(&self) -> Result<RecoveryStorageFrame, RecoveryLogError> {
        let mut span = crate::diagnostics::ProjectPerformanceSpan::start(
            crate::diagnostics::ProjectPerformanceStage::RecoveryFrameEncode,
            Some(self.command_id),
        );
        let frame = self.to_frame_bounded(MAX_RECOVERY_OBJECT_BYTES)?;
        let bytes = serde_json::to_vec(&frame).map_err(|_| RecoveryLogError::Corrupt)?;
        span.set_work(crate::diagnostics::ProjectPerformanceWork {
            items: 1,
            logical_bytes: bytes.len() as u64,
            physical_bytes: 0,
        });
        if bytes.len() > MAX_RECOVERY_OBJECT_BYTES {
            return Err(RecoveryLogError::Budget);
        }
        if bytes.len() <= MAX_RECOVERY_FRAME_BYTES {
            return Ok((frame, None));
        }
        let hash = BlobId::for_bytes(&bytes);
        let wrapper = RecoveryFrame {
            seq: frame.seq,
            command_id: frame.command_id,
            copies: Vec::new(),
            operations: Vec::new(),
            history: None,
            history_seed: None,
            object_payload: Some(RecoveryObjectFrame {
                blob: hash,
                len: bytes.len() as u64,
                objects: frame.object_roots()?,
            }),
        };
        Ok((wrapper, Some((hash, bytes))))
    }

    #[cfg(feature = "memory-first-authoring")]
    pub(crate) fn seq(&self) -> u64 {
        self.seq
    }
}

impl RecoveryFrame {
    fn object_roots(&self) -> Result<std::collections::BTreeMap<BlobId, u64>, RecoveryLogError> {
        let mut objects = std::collections::BTreeMap::new();
        let mut records = Vec::new();
        if let Some(seed) = &self.history_seed {
            records.extend(seed.undo.iter().chain(&seed.redo));
        }
        if let Some(
            RecoveryHistoryEffect::Execute { entry } | RecoveryHistoryEffect::Checkpoint { entry },
        ) = &self.history
        {
            records.push(entry);
        }
        let mut operations = self.operations.iter().collect::<Vec<_>>();
        for record in records {
            for (hash, len) in &record.objects {
                if objects.insert(*hash, *len).is_some_and(|old| old != *len) {
                    return Err(RecoveryLogError::Corrupt);
                }
            }
            operations.extend(record.operations.iter());
        }
        for op in operations {
            if let ProjectResourceOperation::SetRevisionRecord { before, after, .. } = op {
                for blob in before.iter().chain(after).flat_map(|r| &r.blobs) {
                    if objects
                        .insert(blob.blob, blob.len)
                        .is_some_and(|old| old != blob.len)
                    {
                        return Err(RecoveryLogError::Corrupt);
                    }
                }
            }
        }
        Ok(objects)
    }

    pub(crate) async fn materialize<S: AsyncStorage>(
        &self,
        storage: &S,
    ) -> Result<Self, RecoveryLogError> {
        let Some(payload) = &self.object_payload else {
            return Ok(self.clone());
        };
        if payload.len > MAX_RECOVERY_OBJECT_BYTES as u64
            || !self.copies.is_empty()
            || !self.operations.is_empty()
            || self.history.is_some()
            || self.history_seed.is_some()
        {
            return Err(RecoveryLogError::Corrupt);
        }
        let publisher =
            crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(storage));
        let bytes = publisher
            .object_bounded(
                payload.blob,
                payload.len,
                &OperationContext::default().with_budget(MAX_RECOVERY_OBJECT_BYTES as u64),
            )
            .await
            .map_err(recovery_object_error)?;
        let frame: Self = serde_json::from_slice(&bytes).map_err(|_| RecoveryLogError::Corrupt)?;
        if frame.object_payload.is_some()
            || frame.seq != self.seq
            || frame.command_id != self.command_id
            || frame.object_roots()? != payload.objects
        {
            return Err(RecoveryLogError::Corrupt);
        }
        Ok(frame)
    }
    pub fn from_author_transition(
        seq: u64,
        command_id: ProjectCommandId,
        before: &ProjectResourceState,
        after: &ProjectResourceState,
        operations: &[ProjectResourceOperation],
    ) -> Result<Self, RecoveryLogError> {
        PendingRecoveryFrame::from_author_transition(seq, command_id, before, after, operations)?
            .to_frame()
    }

    pub fn apply_to_state(&self, state: &mut ProjectResourceState) -> Result<(), RecoveryLogError> {
        if self.object_payload.is_some() {
            return Err(RecoveryLogError::Unsupported);
        }
        let mut candidate = state.clone();
        for patch in &self.copies {
            match patch.apply(candidate.working_copies.get(&patch.asset))? {
                Some(copy) => {
                    candidate.working_copies.insert(patch.asset, copy);
                }
                None => {
                    candidate.working_copies.remove(&patch.asset);
                }
            }
        }
        for mut operation in self.operations.clone() {
            operation
                .apply(&mut candidate)
                .map_err(|_| RecoveryLogError::Precondition)?;
        }
        candidate
            .validate()
            .map_err(|_| RecoveryLogError::Corrupt)?;
        *state = candidate;
        Ok(())
    }
}

fn recovery_object_error(error: crate::ProjectCommitError) -> RecoveryLogError {
    match error {
        crate::ProjectCommitError::Storage(error) => RecoveryLogError::Storage(error),
        _ => RecoveryLogError::Corrupt,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecoveryLog {
    pub header: RecoveryHeader,
    pub frames: Vec<RecoveryFrame>,
    encoded_len: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DecodedRecoveryLog {
    pub log: RecoveryLog,
    /// Uncommitted or damaged tail is retained for diagnosis, never silently replayed.
    pub tail: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecoveryRestoreReport {
    pub restored_through_seq: u64,
    pub saved_through_seq: u64,
    pub recovery_synced_seq: u64,
    pub frame_count: usize,
    pub ignored_tail_bytes: usize,
}

/// Complete source identity for observing a restore whose reply was lost.
/// This is not permission to restore again or evidence constructed from a cursor.
#[cfg(feature = "memory-first-authoring")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecoveryReconciliationRequest {
    pub project: ProjectId,
    pub expected_published_revision: crate::ProjectRevision,
    pub before_cursor: crate::ProjectEditCursor,
    pub expected_cursor: crate::ProjectEditCursor,
    pub base_head: BlobId,
    pub first_seq: u64,
    pub segment_count: usize,
    pub trailing_bytes: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecoveryCandidate {
    pub session: ProjectEditSessionId,
    pub base_head: BlobId,
    pub paths: Vec<VirtualPath>,
    pub first_seq: u64,
    pub last_seq: u64,
    pub trailing_bytes: usize,
    pub base_matches_current_head: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum RecoveryLogError {
    #[error("reference recovery: {0}")]
    Reference(crate::ProjectCommandError),
    #[error("recovery frame exceeds budget")]
    Budget,
    #[error("recovery precondition differs from current author state")]
    Precondition,
    #[error("recovery frame is corrupt")]
    Corrupt,
    #[error("recovery sequence is not contiguous")]
    Sequence,
    #[error("recovery operation needs a full snapshot before it can be logged")]
    Unsupported,
    #[error("recovery authorization or domain validation failed")]
    Validation,
    #[error("recovery storage failed: {0}")]
    Storage(#[from] StorageError),
}

impl RecoveryLog {
    pub fn new(header: RecoveryHeader) -> Self {
        let header_len = serde_json::to_vec(&header)
            .expect("typed recovery header is serializable")
            .len();
        Self {
            header,
            frames: Vec::new(),
            encoded_len: MAGIC.len() + 8 + header_len,
        }
    }

    pub fn push(&mut self, frame: RecoveryFrame) -> Result<(), RecoveryLogError> {
        let expected = self
            .header
            .first_seq
            .checked_add(self.frames.len() as u64)
            .ok_or(RecoveryLogError::Sequence)?;
        if frame.seq != expected {
            return Err(RecoveryLogError::Sequence);
        }
        let bytes = serde_json::to_vec(&frame).map_err(|_| RecoveryLogError::Corrupt)?;
        if bytes.len() > MAX_RECOVERY_FRAME_BYTES {
            return Err(RecoveryLogError::Budget);
        }
        let next_len = self
            .encoded_len
            .checked_add(8)
            .and_then(|len| len.checked_add(bytes.len()))
            .filter(|len| *len <= MAX_RECOVERY_LOG_BYTES)
            .ok_or(RecoveryLogError::Budget)?;
        self.frames.push(frame);
        self.encoded_len = next_len;
        Ok(())
    }

    pub fn encode(&self) -> Result<Vec<u8>, RecoveryLogError> {
        if self.header.schema_version != 1 {
            return Err(RecoveryLogError::Corrupt);
        }
        let mut bytes = Vec::with_capacity(self.encoded_len);
        bytes.extend_from_slice(MAGIC);
        append_record(&mut bytes, &self.header)?;
        for frame in &self.frames {
            append_record(&mut bytes, frame)?;
        }
        (bytes.len() == self.encoded_len && bytes.len() <= MAX_RECOVERY_LOG_BYTES)
            .then_some(bytes)
            .ok_or(RecoveryLogError::Budget)
    }

    pub fn decode(bytes: &[u8]) -> Result<DecodedRecoveryLog, RecoveryLogError> {
        if !bytes.starts_with(MAGIC) || bytes.len() > MAX_RECOVERY_LOG_BYTES {
            return Err(RecoveryLogError::Corrupt);
        }
        let (header, mut offset): (RecoveryHeader, usize) =
            read_record(bytes, MAGIC.len())?.ok_or(RecoveryLogError::Corrupt)?;
        if header.schema_version != 1 {
            return Err(RecoveryLogError::Corrupt);
        }
        let mut log = Self::new(header);
        while offset < bytes.len() {
            match read_record::<RecoveryFrame>(bytes, offset)? {
                Some((frame, end)) => {
                    log.push(frame)?;
                    offset = end;
                }
                None => break,
            }
        }
        Ok(DecodedRecoveryLog {
            log,
            tail: bytes[offset..].to_vec(),
        })
    }

    pub async fn persist<S: AsyncStorage>(
        &self,
        storage: &S,
        path: &VirtualPath,
    ) -> Result<u64, RecoveryLogError> {
        let bytes = self.encode()?;
        storage
            .write_atomic_async(path, &bytes, &OperationContext::default())
            .await?;
        storage.flush_async(path.scheme()).await?;
        Ok(self
            .frames
            .last()
            .map_or(self.header.first_seq.saturating_sub(1), |f| f.seq))
    }

    /// Publish only frames not yet acknowledged by the recovery writer. A fixed
    /// sequence range names each immutable segment, so repeated small flushes do
    /// not rewrite the entire growing log.
    pub async fn persist_after<S: AsyncStorage>(
        &self,
        storage: &S,
        synced_seq: u64,
    ) -> Result<Option<(u64, VirtualPath)>, RecoveryLogError> {
        let Some((last, path, bytes)) = self.segment_after(synced_seq)? else {
            return Ok(None);
        };
        storage
            .write_atomic_async(&path, &bytes, &OperationContext::default())
            .await?;
        storage.flush_async(path.scheme()).await?;
        Ok(Some((last, path)))
    }

    fn segment_after(
        &self,
        synced_seq: u64,
    ) -> Result<Option<(u64, VirtualPath, Vec<u8>)>, RecoveryLogError> {
        let Some(first) = self.frames.iter().find(|frame| frame.seq > synced_seq) else {
            return Ok(None);
        };
        let last = self.frames.last().expect("first frame exists").seq;
        let header = RecoveryHeader {
            first_seq: first.seq,
            ..self.header.clone()
        };
        let mut bytes = MAGIC.to_vec();
        append_record(&mut bytes, &header)?;
        for frame in self.frames.iter().filter(|frame| frame.seq > synced_seq) {
            append_record(&mut bytes, frame)?;
        }
        if bytes.len() > MAX_RECOVERY_LOG_BYTES {
            return Err(RecoveryLogError::Budget);
        }
        let path = VirtualPath::new(
            cell_storage::StorageScheme::Project,
            format!(
                "{}/{}-{}.rec",
                recovery_epoch_root(self.header.session, self.header.base_head)?.path(),
                first.seq,
                last,
            ),
        )?;
        Ok(Some((last, path, bytes)))
    }
}

fn append_record<T: Serialize>(output: &mut Vec<u8>, record: &T) -> Result<(), RecoveryLogError> {
    let bytes = serde_json::to_vec(record).map_err(|_| RecoveryLogError::Corrupt)?;
    let len = u32::try_from(bytes.len()).map_err(|_| RecoveryLogError::Budget)?;
    if bytes.len() > MAX_RECOVERY_FRAME_BYTES {
        return Err(RecoveryLogError::Budget);
    }
    output.extend_from_slice(&len.to_le_bytes());
    output.extend_from_slice(&crc32(&bytes).to_le_bytes());
    output.extend_from_slice(&bytes);
    Ok(())
}

fn read_record<T: for<'de> Deserialize<'de>>(
    input: &[u8],
    offset: usize,
) -> Result<Option<(T, usize)>, RecoveryLogError> {
    let remaining = &input[offset..];
    if remaining.len() < 8 {
        return Ok(None);
    }
    let len = u32::from_le_bytes(remaining[..4].try_into().unwrap()) as usize;
    if len > MAX_RECOVERY_FRAME_BYTES {
        return Err(RecoveryLogError::Budget);
    }
    let end = 8usize.checked_add(len).ok_or(RecoveryLogError::Budget)?;
    if remaining.len() < end {
        return Ok(None);
    }
    let wanted = u32::from_le_bytes(remaining[4..8].try_into().unwrap());
    if crc32(&remaining[8..end]) != wanted {
        if remaining.len() == end {
            return Ok(None);
        }
        return Err(RecoveryLogError::Corrupt);
    }
    let record =
        serde_json::from_slice(&remaining[8..end]).map_err(|_| RecoveryLogError::Corrupt)?;
    Ok(Some((record, offset + end)))
}

fn crc32(bytes: &[u8]) -> u32 {
    crc32fast::hash(bytes)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use cell_id::IdGeneratorExt;
    use cell_storage::{MemoryStorage, StorageScheme};

    #[test]
    fn chunked_edge_search_preserves_small_and_large_splices() {
        for (old, new) in [
            (b"".as_slice(), b"".as_slice()),
            (b"same".as_slice(), b"same".as_slice()),
            (b"abcdef".as_slice(), b"abXYef".as_slice()),
            (b"abcdef".as_slice(), b"abc".as_slice()),
            (b"abc".as_slice(), b"abcdef".as_slice()),
        ] {
            let (prefix, suffix) = shared_edges(old, new);
            assert!(prefix + suffix <= old.len());
            assert!(prefix + suffix <= new.len());
            assert_eq!(&old[..prefix], &new[..prefix]);
            assert_eq!(&old[old.len() - suffix..], &new[new.len() - suffix..]);
        }
        let old = vec![b'a'; 1024 * 1024];
        let mut new = old.clone();
        new[7] = b'b';
        assert_eq!(shared_edges(&old, &new), (7, old.len() - 8));
    }

    #[test]
    fn patches_and_bounded_frames_recover_a_torn_tail() {
        let asset = cell_id::SystemIdGenerator.generate();
        let old = ProjectWorkingCopy {
            domain: "test".into(),
            revision: 4,
            bytes: b"before: long unchanged suffix".to_vec().into(),
            dirty: true,
        };
        let new = ProjectWorkingCopy {
            domain: "test".into(),
            revision: 5,
            bytes: b"after: long unchanged suffix".to_vec().into(),
            dirty: true,
        };
        let patch = RecoveryCopyPatch::between(asset, Some(&old), Some(&new)).unwrap();
        assert_eq!(patch.apply(Some(&old)).unwrap(), Some(new.clone()));
        assert_eq!(patch.apply(None), Err(RecoveryLogError::Precondition));
        let header = RecoveryHeader {
            schema_version: 1,
            project: cell_id::SystemIdGenerator.generate(),
            base_head: BlobId::for_bytes(b"published"),
            session: cell_id::SystemIdGenerator.generate(),
            first_seq: 5,
        };
        let mut log = RecoveryLog::new(header);
        log.push(RecoveryFrame {
            seq: 5,
            command_id: cell_id::SystemIdGenerator.generate(),
            copies: vec![patch],
            object_payload: None,
            operations: vec![],
            history: None,
            history_seed: None,
        })
        .unwrap();
        assert_eq!(
            log.push(RecoveryFrame {
                seq: 7,
                command_id: cell_id::SystemIdGenerator.generate(),
                copies: vec![],
                object_payload: None,
                operations: vec![],
                history: None,
                history_seed: None,
            }),
            Err(RecoveryLogError::Sequence)
        );
        let bytes = log.encode().unwrap();
        assert_eq!(RecoveryLog::decode(&bytes).unwrap().log, log);
        let mut damaged_last = bytes.clone();
        *damaged_last.last_mut().unwrap() ^= 1;
        let decoded = RecoveryLog::decode(&damaged_last).unwrap();
        assert!(decoded.log.frames.is_empty());
        assert!(!decoded.tail.is_empty());
        let mut torn = bytes.clone();
        torn.extend_from_slice(&[1, 2, 3]);
        let decoded = RecoveryLog::decode(&torn).unwrap();
        assert_eq!(decoded.log, log);
        assert_eq!(decoded.tail, vec![1, 2, 3]);

        let mut two = log.clone();
        two.push(RecoveryFrame {
            seq: 6,
            command_id: cell_id::SystemIdGenerator.generate(),
            copies: vec![],
            object_payload: None,
            operations: vec![],
            history: None,
            history_seed: None,
        })
        .unwrap();
        let mut damaged_middle = two.encode().unwrap();
        let first_frame_end = bytes.len();
        damaged_middle[first_frame_end - 1] ^= 1;
        assert_eq!(
            RecoveryLog::decode(&damaged_middle),
            Err(RecoveryLogError::Corrupt)
        );
    }

    #[test]
    fn persists_only_explicit_batches() {
        pollster::block_on(async {
            let header = RecoveryHeader {
                schema_version: 1,
                project: cell_id::SystemIdGenerator.generate(),
                base_head: BlobId::for_bytes(b"published"),
                session: cell_id::SystemIdGenerator.generate(),
                first_seq: 1,
            };
            let mut log = RecoveryLog::new(header);
            log.push(RecoveryFrame {
                seq: 1,
                command_id: cell_id::SystemIdGenerator.generate(),
                copies: vec![],
                object_payload: None,
                operations: vec![],
                history: None,
                history_seed: None,
            })
            .unwrap();
            let storage = MemoryStorage::default();
            let path = VirtualPath::new(StorageScheme::Project, ".cell/recovery/test.log").unwrap();
            assert!(
                storage
                    .read_async(&path, &OperationContext::default())
                    .await
                    .is_err()
            );
            assert_eq!(log.persist(&storage, &path).await.unwrap(), 1);
            let bytes = storage
                .read_async(&path, &OperationContext::default())
                .await
                .unwrap();
            assert_eq!(RecoveryLog::decode(&bytes).unwrap().log, log);
        });
    }
}

/// Validate every current recovery segment before acquiring a write lease.
pub(crate) async fn preflight<S: AsyncStorage>(storage: &S) -> Result<(), RecoveryLogError> {
    let mut queue = vec![VirtualPath::new(
        cell_storage::StorageScheme::Project,
        ".cell/recovery",
    )?];
    let mut files = 0usize;
    let mut bytes = 0u64;
    while let Some(root) = queue.pop() {
        let entries = match storage.list_async(&root).await {
            Ok(e) => e,
            Err(StorageError::NotFound(_)) => continue,
            Err(e) => return Err(e.into()),
        };
        for entry in entries {
            files += 1;
            if files > 2048 {
                return Err(RecoveryLogError::Budget);
            }
            if entry.is_directory {
                queue.push(entry.path);
                continue;
            }
            if !entry.path.path().ends_with(".rec") {
                continue;
            }
            let meta = storage.metadata_async(&entry.path).await?;
            bytes = bytes
                .checked_add(meta.len)
                .ok_or(RecoveryLogError::Budget)?;
            if bytes > MAX_RECOVERY_LOG_BYTES as u64 {
                return Err(RecoveryLogError::Budget);
            }
            RecoveryLog::decode(
                &storage
                    .read_async(&entry.path, &OperationContext::default())
                    .await?,
            )?;
        }
    }
    Ok(())
}

/// Production dispatch keeps the new reference protocol separate from the
/// retained legacy codec fixtures; no new-format Session writes a legacy log.
#[cfg(feature = "memory-first-authoring")]
#[derive(Clone, Debug)]
pub(crate) enum SessionRecoverySnapshot {
    Reference(crate::reference_format::FrozenFlush),
    Legacy(RecoveryBatchSnapshot),
}
/// One public flush request's fixed owning prefix. WAL ordinal is independent
/// of author cursor: an accepted no-op must also be durably acknowledged.
#[cfg(feature = "memory-first-authoring")]
pub(crate) struct RecoveryFlushTarget {
    pub(crate) binding: std::sync::Weak<()>,
    pub(crate) cursor: crate::ProjectEditCursor,
    pub(crate) reference: Option<(ProjectId, ProjectEditSessionId, u64)>,
}
#[cfg(feature = "memory-first-authoring")]
pub(crate) enum SessionPreparedRecovery {
    Reference(crate::reference_format::PreparedFlush),
    Legacy(PreparedRecoveryBatch),
}
#[cfg(feature = "memory-first-authoring")]
impl From<PreparedRecoveryBatch> for SessionPreparedRecovery {
    fn from(value: PreparedRecoveryBatch) -> Self {
        Self::Legacy(value)
    }
}
#[cfg(feature = "memory-first-authoring")]
impl SessionRecoverySnapshot {
    pub(crate) fn prepare(self) -> Result<SessionPreparedRecovery, RecoveryLogError> {
        match self {
            Self::Reference(snapshot) => snapshot
                .prepare()
                .map(SessionPreparedRecovery::Reference)
                .map_err(RecoveryLogError::Reference),
            Self::Legacy(snapshot) => snapshot.prepare().map(SessionPreparedRecovery::Legacy),
        }
    }
}
#[cfg(feature = "memory-first-authoring")]
impl SessionPreparedRecovery {
    pub(crate) async fn persist<S: AsyncStorage>(
        &self,
        storage: &S,
    ) -> Result<(), RecoveryLogError> {
        match self {
            Self::Reference(batch) => batch
                .persist(storage)
                .await
                .map_err(RecoveryLogError::Reference),
            Self::Legacy(batch) => batch.persist(storage).await,
        }
    }
}
