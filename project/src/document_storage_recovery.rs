//! Validate a bounded committed suffix against the checkpoint before selecting a document.
//! Only recovery records are read here. The directory and body paths are verified on access.
use super::control::DocumentStorageHead;
use super::pages::{
    page_buffer, page_payload, push_record, read_field, read_record, validate_page_ref,
};
use super::{DocumentStorageReadBudget, DocumentStorageReader, Result, damaged};
use crate::ProjectCommandId;
use cell_storage::AsyncStorage;
use db::{BlobId, DocumentStorageRecordRef, ProjectId};
use std::collections::{BTreeMap, BTreeSet};

type VerifiedCommands = BTreeMap<ProjectCommandId, (u64, BlobId)>;

const CHECKPOINT: u8 = 3;
const WAL_FRAME: u8 = 4;
const MAX_TAIL_FRAMES: u64 = 64;
const RECOVERY_PAGE_LIMIT: u32 = 512;

/// Used after a domain command has prepared all changed state/index pages. A checkpoint
/// is complete at the batch boundary; creating it never re-encodes unchanged documents.
pub(crate) fn advance(
    head: &DocumentStorageHead,
    next: Checkpoint,
    command: ProjectCommandId,
    request_binding: BlobId,
    segment: &mut super::segment::DocumentSegment,
) -> Result<DocumentStorageHead> {
    if Some(next.sequence) != head.sequence.checked_add(1)
        || next.saved_through < head.saved_through
    {
        return Err(damaged("document commit sequence"));
    }
    let generation = head
        .generation
        .checked_add(1)
        .ok_or_else(|| damaged("document generation exhausted"))?;
    let after = next.encode(head.project)?;
    if next.saved_through > head.saved_through
        || next
            .sequence
            .checked_sub(head.checkpoint_through)
            .is_none_or(|n| n > MAX_TAIL_FRAMES)
    {
        let checkpoint = segment.append_page(&after)?;
        return DocumentStorageHead::at_checkpoint(head.project, generation, next, checkpoint);
    }
    let frame = WalFrame {
        sequence: next.sequence,
        command,
        request_binding,
        previous: head.wal_tail.unwrap_or(head.checkpoint),
        before: BlobId::for_bytes(&Checkpoint::selected(head).encode(head.project)?),
        after: BlobId::for_bytes(&after),
    };
    let wal_tail = segment.append_page(&frame.encode(head.project)?)?;
    let mut updated = head.clone();
    updated.generation = generation;
    updated.sequence = next.sequence;
    updated.saved_through = next.saved_through;
    updated.author_directory = next.author;
    updated.saved_directory = next.saved;
    updated.project_metadata = next.metadata;
    updated.saved_project_metadata = next.saved_metadata;
    updated.result_root = next.result_root;
    updated.wal_tail = Some(wal_tail);
    Ok(updated)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Checkpoint {
    pub sequence: u64,
    pub saved_through: u64,
    pub author: DocumentStorageRecordRef,
    pub saved: DocumentStorageRecordRef,
    pub metadata: DocumentStorageRecordRef,
    pub saved_metadata: DocumentStorageRecordRef,
    pub result_root: Option<DocumentStorageRecordRef>,
}

impl Checkpoint {
    pub(crate) fn selected(head: &DocumentStorageHead) -> Self {
        Self {
            sequence: head.sequence,
            saved_through: head.saved_through,
            author: head.author_directory,
            saved: head.saved_directory,
            metadata: head.project_metadata,
            saved_metadata: head.saved_project_metadata,
            result_root: head.result_root,
        }
    }

    pub(crate) fn encode(&self, project: ProjectId) -> Result<Vec<u8>> {
        if self.saved_through > self.sequence {
            return Err(damaged("checkpoint save cursor ahead of author"));
        }
        let mut bytes = page_buffer(
            project,
            CHECKPOINT,
            2 * 8 + 4 * 76 + 1 + 76 * usize::from(self.result_root.is_some()),
        );
        bytes.extend(self.sequence.to_le_bytes());
        bytes.extend(self.saved_through.to_le_bytes());
        for root in [self.author, self.saved, self.metadata, self.saved_metadata] {
            validate_page_ref(root)?;
            push_record(&mut bytes, root);
        }
        bytes.push(u8::from(self.result_root.is_some()));
        if let Some(root) = self.result_root {
            validate_page_ref(root)?;
            push_record(&mut bytes, root);
        }
        Ok(bytes)
    }

    fn decode(project: ProjectId, bytes: &[u8]) -> Result<Self> {
        let mut payload = page_payload(project, CHECKPOINT, bytes)?;
        let checkpoint = Self {
            sequence: u64::from_le_bytes(read_field(&mut payload)?),
            saved_through: u64::from_le_bytes(read_field(&mut payload)?),
            author: read_record(&mut payload)?,
            saved: read_record(&mut payload)?,
            metadata: read_record(&mut payload)?,
            saved_metadata: read_record(&mut payload)?,
            result_root: match read_field::<1>(&mut payload)? {
                [0] => None,
                [1] => Some(read_record(&mut payload)?),
                _ => return Err(damaged("invalid document result root tag")),
            },
        };
        if !payload.is_empty() || checkpoint.saved_through > checkpoint.sequence {
            return Err(damaged("invalid document checkpoint"));
        }
        for root in [
            checkpoint.author,
            checkpoint.saved,
            checkpoint.metadata,
            checkpoint.saved_metadata,
        ]
        .into_iter()
        .chain(checkpoint.result_root)
        {
            validate_page_ref(root)?;
        }
        Ok(checkpoint)
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct WalFrame {
    pub sequence: u64,
    pub command: ProjectCommandId,
    pub request_binding: BlobId,
    /// Predecessor frame or the checkpoint covered by this suffix.
    pub previous: DocumentStorageRecordRef,
    pub before: BlobId,
    pub after: BlobId,
}

impl WalFrame {
    pub(crate) fn encode(&self, project: ProjectId) -> Result<Vec<u8>> {
        self.previous
            .validate(RECOVERY_PAGE_LIMIT)
            .map_err(|e| damaged(e.to_string()))?;
        let mut bytes = page_buffer(project, WAL_FRAME, 8 + 16 + 32 + 76 + 64);
        bytes.extend(self.sequence.to_le_bytes());
        bytes.extend(self.command.to_bytes());
        bytes.extend(self.request_binding.as_bytes());
        push_record(&mut bytes, self.previous);
        bytes.extend(self.before.as_bytes());
        bytes.extend(self.after.as_bytes());
        Ok(bytes)
    }

    fn decode(project: ProjectId, bytes: &[u8]) -> Result<Self> {
        let mut p = page_payload(project, WAL_FRAME, bytes)?;
        let frame = Self {
            sequence: u64::from_le_bytes(read_field(&mut p)?),
            command: ProjectCommandId::from_bytes(read_field(&mut p)?)
                .map_err(|_| damaged("invalid WAL command identity"))?,
            request_binding: BlobId::from_bytes(read_field(&mut p)?),
            previous: read_record(&mut p)?,
            before: BlobId::from_bytes(read_field(&mut p)?),
            after: BlobId::from_bytes(read_field(&mut p)?),
        };
        if !p.is_empty() {
            return Err(damaged("trailing document WAL bytes"));
        }
        Ok(frame)
    }
}

/// HEAD supplies the latest roots. Walk backwards to prove exact continuity, without
/// reapplying author commands or materializing intermediate versions.
pub(crate) async fn verify_committed_tail<S: AsyncStorage + ?Sized>(
    reader: &DocumentStorageReader<'_, S>,
    head: &DocumentStorageHead,
    budget: &mut DocumentStorageReadBudget,
) -> Result<VerifiedCommands> {
    Ok(verified_tail(reader, head, budget).await?.0)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) async fn retained_tail<S: AsyncStorage + ?Sized>(
    reader: &DocumentStorageReader<'_, S>,
    head: &DocumentStorageHead,
    budget: &mut DocumentStorageReadBudget,
) -> Result<(Checkpoint, BTreeSet<BlobId>)> {
    let (_, checkpoint, segments) = verified_tail(reader, head, budget).await?;
    Ok((checkpoint, segments))
}

async fn verified_tail<S: AsyncStorage + ?Sized>(
    reader: &DocumentStorageReader<'_, S>,
    head: &DocumentStorageHead,
    budget: &mut DocumentStorageReadBudget,
) -> Result<(VerifiedCommands, Checkpoint, BTreeSet<BlobId>)> {
    let mut segments = BTreeSet::from([head.checkpoint.segment]);
    if reader.project != head.project
        || !matches!(head.sequence.checked_sub(head.checkpoint_through), Some(n) if n <= MAX_TAIL_FRAMES)
    {
        return Err(damaged("document recovery window or project mismatch"));
    }
    let project = head.project;
    let mut expected = BlobId::for_bytes(&Checkpoint::selected(head).encode(project)?);
    let mut current = head.wal_tail.unwrap_or(head.checkpoint);
    let mut sequence = head.sequence;
    let mut commands = BTreeMap::new();
    while sequence > head.checkpoint_through {
        segments.insert(current.segment);
        let bytes = reader
            .read_record(current, RECOVERY_PAGE_LIMIT, budget)
            .await?;
        let frame = WalFrame::decode(project, &bytes)?;
        if frame.sequence != sequence
            || frame.after != expected
            || commands
                .insert(frame.command, (sequence, frame.request_binding))
                .is_some()
        {
            return Err(damaged("disconnected document WAL"));
        }
        current = frame.previous;
        expected = frame.before;
        sequence -= 1;
    }
    if current != head.checkpoint || current.digest != expected {
        return Err(damaged("document WAL checkpoint binding"));
    }
    let bytes = reader
        .read_record(current, RECOVERY_PAGE_LIMIT, budget)
        .await?;
    let checkpoint = Checkpoint::decode(project, &bytes)?;
    if checkpoint.sequence != sequence {
        return Err(damaged("document checkpoint sequence"));
    }
    Ok((commands, checkpoint, segments))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::document_storage::segment::DocumentSegment;
    use crate::publication::ProjectPublisher;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_storage::{MemoryStorage, OperationContext};

    #[test]
    fn verify_dirty_state_without_reading_any_document_and_reject_spliced_tail() {
        pollster::block_on(async {
            let mut ids = SequenceIdGenerator::new(203);
            let project = ids.generate();
            let publisher = ProjectPublisher::new(MemoryStorage::default());
            let context = OperationContext::default();
            let mut segment = DocumentSegment::new(project, ids.generate(), 0);
            let address = segment.append_page(b"index bytes").unwrap();
            let state = Checkpoint {
                sequence: 42,
                saved_through: 42,
                author: address,
                saved: address,
                metadata: address,
                saved_metadata: address,
                result_root: None,
            };
            let anchor = segment
                .append_page(&state.encode(project).unwrap())
                .unwrap();
            let initial = DocumentStorageHead::at_checkpoint(project, 9, state, anchor).unwrap();
            let next = Checkpoint {
                sequence: 43,
                author: segment.append_page(b"new index").unwrap(),
                ..state
            };
            let updated = advance(
                &initial,
                next,
                ids.generate(),
                BlobId::for_bytes(b"request"),
                &mut segment,
            )
            .unwrap();
            segment.stage(&publisher, &context).await.unwrap();
            let reader = DocumentStorageReader::new(publisher.storage(), project, &context);
            let mut budget = DocumentStorageReadBudget::new(1024, 2);
            verify_committed_tail(&reader, &updated, &mut budget)
                .await
                .unwrap();
            assert_eq!(budget.usage().range_attempts, 2);
            assert_eq!(updated.saved_directory, initial.saved_directory);
            let mut spliced = updated.clone();
            spliced.author_directory = initial.author_directory;
            let mut budget = DocumentStorageReadBudget::new(1024, 2);
            assert!(
                verify_committed_tail(&reader, &spliced, &mut budget)
                    .await
                    .is_err()
            );
            let mut overflow = updated;
            overflow.sequence = initial.sequence + MAX_TAIL_FRAMES + 1;
            let mut budget = DocumentStorageReadBudget::new(1024, 2);
            assert!(
                verify_committed_tail(&reader, &overflow, &mut budget)
                    .await
                    .is_err()
            );
            assert_eq!(budget.usage().range_attempts, 0);
        });
    }
}
