//! Opt-in Delta Journal protocol model.
//!
//! This module defines the record and recovery invariants for the future durable
//! journal path. It is intentionally not wired into the existing `.cell` publisher:
//! the current publication kernel remains the project authority.

use cell_storage::{AsyncStorage, OperationContext, StorageError, StorageScheme, VirtualPath};
use db::BlobId;
use db::ReversibleOperation;
use serde::{Deserialize, Serialize};

pub const DELTA_JOURNAL_SCHEMA_VERSION: u32 = 1;
pub const DELTA_JOURNAL_MAX_PAYLOAD_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeltaJournalState {
    Prepared,
    Committed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeltaReplayDirection {
    Forward,
    Reverse,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeltaReplayPayload {
    pub direction: DeltaReplayDirection,
    pub operations: Vec<crate::resource_operation::ProjectResourceOperation>,
}

impl DeltaReplayPayload {
    pub fn forward(operations: Vec<crate::resource_operation::ProjectResourceOperation>) -> Self {
        Self {
            direction: DeltaReplayDirection::Forward,
            operations,
        }
    }

    pub fn reverse(operations: Vec<crate::resource_operation::ProjectResourceOperation>) -> Self {
        Self {
            direction: DeltaReplayDirection::Reverse,
            operations,
        }
    }

    pub fn apply_to(&self, state: &mut crate::ProjectResourceState) -> Result<(), String> {
        // This experimental, non-authoritative helper prioritizes atomic failure.
        // Session publication does not call it until a complete protocol is reviewed.
        let mut candidate = state.clone();
        let reverse = self.direction == DeltaReplayDirection::Reverse;
        for offset in 0..self.operations.len() {
            let index = if reverse {
                self.operations.len() - 1 - offset
            } else {
                offset
            };
            let result = if reverse {
                self.operations[index].clone().revert(&mut candidate)
            } else {
                self.operations[index].clone().apply(&mut candidate)
            };
            result.map_err(|error| error.to_string())?;
        }
        candidate.validate().map_err(|error| error.to_string())?;
        *state = candidate;
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DeltaJournalRecord {
    pub format_generation: String,
    pub schema_version: u32,
    pub sequence: u64,
    pub project: String,
    pub document: String,
    pub before_revision: u64,
    pub after_revision: u64,
    pub operation: String,
    pub operation_version: u32,
    pub payload: Vec<u8>,
    pub precondition: BlobId,
    pub checksum: BlobId,
    pub state: DeltaJournalState,
}

impl DeltaJournalRecord {
    pub fn prepared(
        sequence: u64,
        project: impl Into<String>,
        document: impl Into<String>,
        before_revision: u64,
        after_revision: u64,
        operation: impl Into<String>,
        operation_version: u32,
        payload: Vec<u8>,
        precondition: BlobId,
    ) -> Result<Self, DeltaJournalError> {
        if payload.len() > DELTA_JOURNAL_MAX_PAYLOAD_BYTES {
            return Err(DeltaJournalError::PayloadTooLarge {
                actual: payload.len(),
                limit: DELTA_JOURNAL_MAX_PAYLOAD_BYTES,
            });
        }
        if after_revision != before_revision.saturating_add(1) {
            return Err(DeltaJournalError::NonAdjacentRevision {
                before: before_revision,
                after: after_revision,
            });
        }
        let mut record = Self {
            format_generation: db::CELL_FORMAT_GENERATION.to_owned(),
            schema_version: DELTA_JOURNAL_SCHEMA_VERSION,
            sequence,
            project: project.into(),
            document: document.into(),
            before_revision,
            after_revision,
            operation: operation.into(),
            operation_version,
            payload,
            precondition,
            checksum: BlobId::for_bytes(&[]),
            state: DeltaJournalState::Prepared,
        };
        record.checksum = record.compute_checksum()?;
        Ok(record)
    }

    fn compute_checksum(&self) -> Result<BlobId, DeltaJournalError> {
        let bytes = serde_json::to_vec(&(
            &self.format_generation,
            self.schema_version,
            self.sequence,
            &self.project,
            &self.document,
            self.before_revision,
            self.after_revision,
            &self.operation,
            self.operation_version,
            &self.payload,
            self.precondition,
            self.state,
        ))
        .map_err(|error| DeltaJournalError::Encoding(error.to_string()))?;
        Ok(BlobId::for_bytes(&bytes))
    }

    pub fn verify(&self) -> Result<(), DeltaJournalError> {
        if self.format_generation != db::CELL_FORMAT_GENERATION
            || self.schema_version != DELTA_JOURNAL_SCHEMA_VERSION
        {
            return Err(DeltaJournalError::UnsupportedSchema(self.schema_version));
        }
        if self.payload.len() > DELTA_JOURNAL_MAX_PAYLOAD_BYTES {
            return Err(DeltaJournalError::PayloadTooLarge {
                actual: self.payload.len(),
                limit: DELTA_JOURNAL_MAX_PAYLOAD_BYTES,
            });
        }
        if self.after_revision != self.before_revision.saturating_add(1) {
            return Err(DeltaJournalError::NonAdjacentRevision {
                before: self.before_revision,
                after: self.after_revision,
            });
        }
        if self.checksum != self.compute_checksum()? {
            return Err(DeltaJournalError::ChecksumMismatch(self.sequence));
        }
        Ok(())
    }

    pub fn replay_payload(&self) -> Result<DeltaReplayPayload, DeltaJournalError> {
        self.verify()?;
        serde_json::from_slice(&self.payload)
            .map_err(|error| DeltaJournalError::Encoding(error.to_string()))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DeltaJournalError {
    SequenceGap { expected: u64, actual: u64 },
    UnknownSequence(u64),
    InvalidTransition(u64),
    ChecksumMismatch(u64),
    UnsupportedSchema(u32),
    NonAdjacentRevision { before: u64, after: u64 },
    PayloadTooLarge { actual: usize, limit: usize },
    Encoding(String),
}

impl std::fmt::Display for DeltaJournalError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "delta journal error: {self:?}")
    }
}

impl std::error::Error for DeltaJournalError {}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DeltaJournal {
    records: Vec<DeltaJournalRecord>,
}

pub const DELTA_JOURNAL_PATH: &str = ".cell/session/delta-journal.json";

#[derive(Debug, thiserror::Error)]
pub enum DeltaJournalStorageError {
    #[error("delta journal storage error: {0}")]
    Storage(#[from] StorageError),
    #[error("delta journal encoding error: {0}")]
    Encoding(String),
    #[error("delta journal protocol error: {0}")]
    Protocol(DeltaJournalError),
}

impl From<DeltaJournalError> for DeltaJournalStorageError {
    fn from(error: DeltaJournalError) -> Self {
        Self::Protocol(error)
    }
}

fn journal_path() -> Result<VirtualPath, DeltaJournalStorageError> {
    VirtualPath::new(StorageScheme::Project, DELTA_JOURNAL_PATH).map_err(Into::into)
}

/// Writes the journal image through the platform storage port and flushes it. This helper is
/// deliberately separate from ProjectResourceSession so callers must explicitly opt into the
/// experimental protocol.
pub async fn persist_delta_journal<S: AsyncStorage>(
    storage: &S,
    journal: &DeltaJournal,
    context: &OperationContext,
) -> Result<(), DeltaJournalStorageError> {
    let bytes = serde_json::to_vec(journal)
        .map_err(|error| DeltaJournalStorageError::Encoding(error.to_string()))?;
    let path = journal_path()?;
    storage.write_atomic_async(&path, &bytes, context).await?;
    storage.flush_async(StorageScheme::Project).await?;
    Ok(())
}

pub async fn load_delta_journal<S: AsyncStorage>(
    storage: &S,
    context: &OperationContext,
) -> Result<DeltaJournal, DeltaJournalStorageError> {
    let path = journal_path()?;
    match storage.read_async(&path, context).await {
        Ok(bytes) => {
            let journal: DeltaJournal = serde_json::from_slice(&bytes)
                .map_err(|error| DeltaJournalStorageError::Encoding(error.to_string()))?;
            for record in journal.records() {
                record.verify()?;
            }
            Ok(journal)
        }
        Err(StorageError::NotFound(_)) => Ok(DeltaJournal::default()),
        Err(error) => Err(error.into()),
    }
}

impl DeltaJournal {
    pub fn append_prepared(
        &mut self,
        record: DeltaJournalRecord,
    ) -> Result<u64, DeltaJournalError> {
        record.verify()?;
        let expected = self.records.len() as u64;
        if record.sequence != expected {
            return Err(DeltaJournalError::SequenceGap {
                expected,
                actual: record.sequence,
            });
        }
        self.records.push(record);
        Ok(expected)
    }

    pub fn commit(&mut self, sequence: u64) -> Result<(), DeltaJournalError> {
        let record = self
            .records
            .get_mut(sequence as usize)
            .ok_or(DeltaJournalError::UnknownSequence(sequence))?;
        if record.sequence != sequence || record.state != DeltaJournalState::Prepared {
            return Err(DeltaJournalError::InvalidTransition(sequence));
        }
        record.state = DeltaJournalState::Committed;
        record.checksum = record.compute_checksum()?;
        Ok(())
    }

    pub fn records(&self) -> &[DeltaJournalRecord] {
        &self.records
    }

    pub fn committed_replay_payloads(
        &self,
    ) -> Result<Vec<(u64, DeltaReplayPayload)>, DeltaJournalError> {
        self.records
            .iter()
            .filter(|record| record.state == DeltaJournalState::Committed)
            .map(|record| Ok((record.sequence, record.replay_payload()?)))
            .collect()
    }

    /// Removes only a trailing Prepared suffix after recovery proves that all prior
    /// records are committed. A Prepared record in the middle is still an error.
    pub fn discard_prepared_tail(&mut self) -> Result<Vec<u64>, DeltaJournalError> {
        let recovery = self.recover()?;
        if recovery.discard_prepared_tail.is_empty() {
            return Ok(Vec::new());
        }
        let committed_len = recovery.committed.len();
        let discarded = recovery.discard_prepared_tail;
        self.records.truncate(committed_len);
        Ok(discarded)
    }

    pub fn recover(&self) -> Result<DeltaJournalRecovery, DeltaJournalError> {
        let mut committed = Vec::new();
        let mut prepared_tail = Vec::new();
        for (index, record) in self.records.iter().enumerate() {
            record.verify()?;
            if record.sequence != index as u64 {
                return Err(DeltaJournalError::SequenceGap {
                    expected: index as u64,
                    actual: record.sequence,
                });
            }
            match record.state {
                DeltaJournalState::Committed if prepared_tail.is_empty() => {
                    committed.push(record.sequence)
                }
                DeltaJournalState::Prepared => prepared_tail.push(record.sequence),
                DeltaJournalState::Committed => {
                    return Err(DeltaJournalError::InvalidTransition(record.sequence));
                }
            }
        }
        Ok(DeltaJournalRecovery {
            committed,
            discard_prepared_tail: prepared_tail,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeltaJournalRecovery {
    pub committed: Vec<u64>,
    pub discard_prepared_tail: Vec<u64>,
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use cell_id::IdGeneratorExt;

    fn record(sequence: u64) -> DeltaJournalRecord {
        DeltaJournalRecord::prepared(
            sequence,
            "project",
            "document",
            sequence,
            sequence + 1,
            "ui.property_set",
            1,
            vec![sequence as u8],
            BlobId::for_bytes(b"precondition"),
        )
        .unwrap()
    }

    #[test]
    fn journal_commits_and_recovers_only_a_prepared_tail() {
        let mut journal = DeltaJournal::default();
        journal.append_prepared(record(0)).unwrap();
        journal.commit(0).unwrap();
        journal.append_prepared(record(1)).unwrap();

        assert_eq!(
            journal.recover().unwrap(),
            DeltaJournalRecovery {
                committed: vec![0],
                discard_prepared_tail: vec![1],
            }
        );
        assert_eq!(journal.discard_prepared_tail().unwrap(), vec![1]);
        assert_eq!(journal.records().len(), 1);
    }

    #[test]
    fn journal_rejects_checksum_tampering_and_sequence_gaps() {
        let mut journal = DeltaJournal::default();
        let mut tampered = record(0);
        tampered.payload.push(9);
        assert!(matches!(
            journal.append_prepared(tampered),
            Err(DeltaJournalError::ChecksumMismatch(0))
        ));
        assert!(matches!(
            journal.append_prepared(record(1)),
            Err(DeltaJournalError::SequenceGap {
                expected: 0,
                actual: 1
            })
        ));
    }

    #[test]
    fn journal_storage_roundtrip_uses_the_shared_project_port() {
        pollster::block_on(async {
            let storage = cell_storage::MemoryStorage::default();
            let mut journal = DeltaJournal::default();
            journal.append_prepared(record(0)).unwrap();
            journal.commit(0).unwrap();
            persist_delta_journal(&storage, &journal, &OperationContext::default())
                .await
                .unwrap();
            let loaded = load_delta_journal(&storage, &OperationContext::default())
                .await
                .unwrap();
            assert_eq!(loaded.records(), journal.records());
            assert_eq!(loaded.recover().unwrap().committed, vec![0]);
        });
    }

    #[test]
    fn replay_payload_roundtrips_typed_operations_and_applies_atomically() {
        let mut ids = cell_id::SequenceIdGenerator::new(700_000);
        let project = ids.generate::<db::ProjectId>();
        let catalog = db::ResourceCatalog::new(project, "Replay");
        let mut state = crate::ProjectResourceState::new(catalog, Default::default()).unwrap();
        let path = db::AssetPath::new("ReplayFolder").unwrap();
        let payload = DeltaReplayPayload::forward(vec![
            crate::resource_operation::ProjectResourceOperation::SetFolder {
                path: path.clone(),
                before: false,
                after: true,
            },
        ]);
        let bytes = serde_json::to_vec(&payload).unwrap();
        let record = DeltaJournalRecord::prepared(
            0,
            project.to_string(),
            "replay",
            0,
            1,
            "project.change_set",
            1,
            bytes,
            BlobId::for_bytes(b"before"),
        )
        .unwrap();
        let decoded = record.replay_payload().unwrap();
        decoded.apply_to(&mut state).unwrap();
        assert!(state.folders.contains(&path));
    }

    #[test]
    fn reverse_replay_reverses_operation_order_and_failures_preserve_state() {
        use crate::ProjectResourceOperation::SetFolder;
        let mut ids = cell_id::SequenceIdGenerator::new(710_000);
        let mut state = crate::ProjectResourceState::new(
            db::ResourceCatalog::new(ids.generate(), "Replay"),
            Default::default(),
        )
        .unwrap();
        let original = state.clone();
        let path = db::AssetPath::new("Temporary").unwrap();
        let operations = vec![
            SetFolder {
                path: path.clone(),
                before: false,
                after: true,
            },
            SetFolder {
                path,
                before: true,
                after: false,
            },
        ];
        DeltaReplayPayload::forward(operations.clone())
            .apply_to(&mut state)
            .unwrap();
        DeltaReplayPayload::reverse(operations)
            .apply_to(&mut state)
            .unwrap();
        assert_eq!(state, original);
        // Individual operation succeeds, final tree validation fails (missing parent).
        let invalid = DeltaReplayPayload::forward(vec![SetFolder {
            path: db::AssetPath::new("Missing/Child").unwrap(),
            before: false,
            after: true,
        }]);
        assert!(invalid.apply_to(&mut state).is_err());
        assert_eq!(state, original);
    }
}
