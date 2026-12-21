//! Immutable project command results selected by the same HEAD as their effects.
use super::pages::{page_buffer, page_payload, validate_page_ref};
use super::{
    DOCUMENT_PAGE_MAX_BYTES, DocumentStorageReadBudget, DocumentStorageReader, Result, damaged,
    segment::DocumentSegment,
};
use crate::{
    AuthorizationRequirement, ProjectCommandError, ProjectCommandId, ProjectCommandResult,
    ProjectCommandStatus, ProjectErrorCode, ProjectRevision,
};
use cell_storage::AsyncStorage;
use db::{BlobId, DocumentStorageRecordRef as Record, ProjectId};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::BTreeSet;

const INDEX_ROLE: u8 = 8;
const RESULT_ROLE: u8 = 9;
const MAX_RETAINED_RESULTS: usize = 128;
const MAX_RESULT_BYTES: usize = 2 << 20;
const MAX_RETAINED_BYTES: usize = 32 << 20;
const CHUNK_BYTES: usize = DOCUMENT_PAGE_MAX_BYTES as usize;

/// Original input coordinates. The binding includes the authenticated
/// principal and the full typed request. A ticket carries no authority.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectDocumentCommandTicket {
    pub project: ProjectId,
    pub command_id: ProjectCommandId,
    pub expected_revision: ProjectRevision,
    pub principal_binding: BlobId,
    pub request_binding: BlobId,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectDocumentResultConfirmation {
    pub ticket: ProjectDocumentCommandTicket,
    pub revision: ProjectRevision,
    pub result_digest: BlobId,
}

impl ProjectDocumentCommandTicket {
    /// Bind acknowledgement to the complete observed receipt.
    pub fn confirmation(
        &self,
        result: &ProjectCommandResult,
    ) -> std::result::Result<ProjectDocumentResultConfirmation, ProjectCommandError> {
        verify_result(result, self.command_id, result.revision.value())?;
        if result.revision <= self.expected_revision {
            return Err(invalid("result revision is not after the original request"));
        }
        let bytes = encode_bounded(result, MAX_RESULT_BYTES)?;
        Ok(ProjectDocumentResultConfirmation {
            ticket: self.clone(),
            revision: result.revision,
            result_digest: BlobId::for_bytes(&bytes),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ProjectDocumentCommandOutcome {
    AwaitingRecovery,
    Synced {
        result: ProjectCommandResult,
    },
    /// Full details are unavailable. This does not prove a particular rejected
    /// or expired original request executed.
    Expired,
    NotCommitted,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectDocumentCommandAcknowledgement {
    Acknowledged,
    Expired,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ResultSlot {
    // Reconstructed from the bound descriptor for receipts preceding a compacted gap.
    #[serde(skip)]
    sequence: u64,
    pub command_id: ProjectCommandId,
    pub binding: BlobId,
    pub record: Option<Record>,
    pub bytes: u32,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ResultIndex {
    // Number of retired positions. Together with slots.len() this always
    // identifies HEAD.sequence, even if an earlier receipt is still live.
    retired_through: u64,
    slots: Vec<ResultSlot>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredResult {
    ticket: ProjectDocumentCommandTicket,
    revision: ProjectRevision,
    requirements: Vec<AuthorizationRequirement>,
    bytes: u32,
    digest: BlobId,
    chunks: Vec<Record>,
}

impl ResultIndex {
    pub(crate) fn through(&self) -> u64 {
        self.retired_through + self.slots.len() as u64
    }

    // Only use this after looking up the original ID. A retained receipt
    // can precede a gap, and its ticket remains valid until explicitly confirmed.
    pub(crate) fn expired_through(&self) -> u64 {
        let mut through = self.through();
        for slot in self.slots.iter().rev() {
            if slot.sequence != through {
                break;
            }
            through -= 1;
        }
        through
    }

    pub(crate) fn retired_sequence(&self, sequence: u64) -> bool {
        (1..=self.through()).contains(&sequence)
            && !self.slots.iter().any(|slot| slot.sequence == sequence)
    }

    fn sparse(&self) -> bool {
        self.slots
            .first()
            .is_some_and(|slot| slot.sequence <= self.retired_through)
    }

    fn compact_acknowledged(&mut self) {
        let through = self.through();
        self.slots.retain(|slot| slot.record.is_some());
        self.retired_through = through - self.slots.len() as u64;
    }

    pub(crate) fn find(&self, id: ProjectCommandId) -> Option<(u64, ResultSlot)> {
        self.slots
            .iter()
            .find(|slot| slot.command_id == id)
            .map(|slot| (slot.sequence, *slot))
    }

    pub(crate) fn append(
        &self,
        project: ProjectId,
        ticket: ProjectDocumentCommandTicket,
        requirements: Vec<AuthorizationRequirement>,
        result: &ProjectCommandResult,
        segment: &mut DocumentSegment,
    ) -> Result<(Self, Record)> {
        let mut candidate = self.clone();
        if candidate.slots.len() >= MAX_RETAINED_RESULTS {
            candidate.compact_acknowledged();
            if candidate.slots.len() >= MAX_RETAINED_RESULTS {
                return Err(budget("document command results await acknowledgement"));
            }
        }
        let sequence = self
            .through()
            .checked_add(1)
            .ok_or_else(|| invalid("document command sequence exhausted"))?;
        if ticket.project != project
            || ticket.command_id != result.command_id
            || ticket.expected_revision >= result.revision
            || self.find(ticket.command_id).is_some()
        {
            return Err(invalid("document command result binding"));
        }
        verify_result(result, ticket.command_id, sequence)?;
        let bytes = encode_bounded(result, MAX_RESULT_BYTES)?;
        let retained = self
            .slots
            .iter()
            .map(|slot| slot.bytes as usize)
            .sum::<usize>();
        if retained + bytes.len() > MAX_RETAINED_BYTES {
            return Err(budget("document command result byte budget exceeded"));
        }
        let stored = StoredResult {
            revision: result.revision,
            requirements,
            bytes: bytes.len() as u32,
            digest: BlobId::for_bytes(&bytes),
            chunks: bytes
                .chunks(CHUNK_BYTES)
                .map(|bytes| segment.append_page(bytes))
                .collect::<Result<_>>()?,
            ticket,
        };
        let record = segment.append_page(&encode_page(project, RESULT_ROLE, &stored)?)?;
        candidate.slots.push(ResultSlot {
            sequence,
            command_id: stored.ticket.command_id,
            binding: stored.ticket.request_binding,
            record: Some(record),
            bytes: stored.bytes,
        });
        let index = candidate.append_page(project, segment)?;
        Ok((candidate, index))
    }

    pub(crate) fn acknowledge(
        &self,
        project: ProjectId,
        sequence: u64,
        ticket: &ProjectDocumentCommandTicket,
        segment: &mut DocumentSegment,
    ) -> Result<(Self, Record)> {
        let mut candidate = self.clone();
        let Some(slot) = candidate
            .slots
            .iter_mut()
            .find(|slot| slot.command_id == ticket.command_id)
        else {
            return Err(invalid("document result acknowledgement is absent"));
        };
        if slot.sequence != sequence
            || slot.binding != ticket.request_binding
            || slot.record.is_none()
        {
            return Err(invalid("document result acknowledgement binding"));
        }
        slot.record = None;
        slot.bytes = 0;
        if self.sparse() {
            // Without a descriptor an acknowledged slot has no original
            // sequence. Only a dense index can retain such tombstones.
            candidate.compact_acknowledged();
        } else {
            let acknowledged = candidate
                .slots
                .iter()
                .take_while(|row| row.record.is_none())
                .count();
            candidate.slots.drain(..acknowledged);
            candidate.retired_through += acknowledged as u64;
        }
        let index = candidate.append_page(project, segment)?;
        Ok((candidate, index))
    }

    fn append_page(&self, project: ProjectId, segment: &mut DocumentSegment) -> Result<Record> {
        self.validate()?;
        self.validate_sequences()?;
        segment.append_page(&encode_page(project, INDEX_ROLE, self)?)
    }

    fn validate_sequences(&self) -> Result<()> {
        let mut previous = 0;
        for (offset, slot) in self.slots.iter().enumerate() {
            if slot.sequence <= previous
                || slot.sequence > self.retired_through + offset as u64 + 1
                || (self.sparse() && slot.record.is_none())
            {
                return Err(damaged("document result index sequence"));
            }
            previous = slot.sequence;
        }
        Ok(())
    }

    fn validate(&self) -> Result<()> {
        if self.slots.len() > MAX_RETAINED_RESULTS
            || self.slots.first().is_some_and(|slot| slot.record.is_none())
            || self
                .retired_through
                .checked_add(self.slots.len() as u64)
                .is_none()
        {
            return Err(damaged("document result index bounds"));
        }
        let mut ids = BTreeSet::new();
        let mut bytes = 0;
        for slot in &self.slots {
            if !ids.insert(slot.command_id)
                || slot.record.is_some() != (slot.bytes != 0)
                || slot.bytes as usize > MAX_RESULT_BYTES
            {
                return Err(damaged("document result index slot identity or length"));
            }
            if let Some(record) = slot.record {
                validate_page_ref(record)?;
            }
            bytes += slot.bytes as usize;
            if bytes > MAX_RETAINED_BYTES {
                return Err(damaged("document result index byte budget"));
            }
        }
        Ok(())
    }
}

pub(crate) async fn read_result_index<S: AsyncStorage + ?Sized>(
    reader: &DocumentStorageReader<'_, S>,
    root: Option<Record>,
    budget: &mut DocumentStorageReadBudget,
) -> Result<ResultIndex> {
    load_result_index(reader, root, budget, None, false).await
}

async fn load_result_index<S: AsyncStorage + ?Sized>(
    reader: &DocumentStorageReader<'_, S>,
    root: Option<Record>,
    budget: &mut DocumentStorageReadBudget,
    mut retained: Option<&mut BTreeSet<BlobId>>,
    verify_payloads: bool,
) -> Result<ResultIndex> {
    let Some(root) = root else {
        return Ok(ResultIndex::default());
    };
    let bytes = reader
        .read_record(root, DOCUMENT_PAGE_MAX_BYTES, budget)
        .await?;
    let mut index: ResultIndex = decode_page(reader.project, INDEX_ROLE, &bytes)?;
    index.validate()?;
    // A gap can only be compacted on append past a full window. Once a
    // sequence reaches its upper bound, all later positions must be dense.
    // Mount needs only the ambiguous prefix. GC visits every descriptor once.
    let mut ambiguous = index.retired_through > 0 && index.through() > MAX_RETAINED_RESULTS as u64;
    for (offset, slot) in index.slots.iter_mut().enumerate() {
        let upper = index.retired_through + offset as u64 + 1;
        slot.sequence = upper;
        if let Some(record) = slot.record
            && (ambiguous || retained.is_some())
        {
            let descriptor = read_descriptor(reader, *slot, budget).await?;
            slot.sequence = descriptor.revision.value();
            if !ambiguous && slot.sequence != upper {
                return Err(damaged("document result descriptor sequence"));
            }
            ambiguous = slot.sequence < upper;
            if verify_payloads {
                for chunks in descriptor.chunks.chunks(16) {
                    reader
                        .read_records(chunks, DOCUMENT_PAGE_MAX_BYTES, budget)
                        .await?;
                }
            }
            if let Some(segments) = retained.as_deref_mut() {
                segments.insert(record.segment);
                segments.extend(descriptor.chunks.into_iter().map(|chunk| chunk.segment));
            }
        }
    }
    // A dense-only writer can still confirm a suffix receipt after a
    // downgrade. Recover such mixed indexes without inventing a sequence for
    // tombstones. All live entries retain their independently bound revision.
    if index.sparse() {
        index.compact_acknowledged();
    }
    index.validate_sequences()?;
    Ok(index)
}

pub(crate) async fn read_result<S: AsyncStorage + ?Sized>(
    reader: &DocumentStorageReader<'_, S>,
    sequence: u64,
    slot: ResultSlot,
    budget: &mut DocumentStorageReadBudget,
    ticket: &ProjectDocumentCommandTicket,
    authorize: impl FnOnce(&[AuthorizationRequirement]) -> Result<()>,
) -> Result<ProjectCommandResult> {
    let stored = read_descriptor(reader, slot, budget).await?;
    if stored.revision.value() != sequence {
        return Err(damaged("document result descriptor sequence"));
    }
    authorize(&stored.requirements)?;
    if &stored.ticket != ticket {
        return Err(invalid("original document command ticket differs"));
    }

    let mut body = Vec::with_capacity(stored.bytes as usize);
    for chunk in reader
        .read_records(&stored.chunks, DOCUMENT_PAGE_MAX_BYTES, budget)
        .await?
    {
        body.extend_from_slice(&chunk);
    }
    if body.len() != stored.bytes as usize || BlobId::for_bytes(&body) != stored.digest {
        return Err(damaged("document result body binding"));
    }
    let result = serde_json::from_slice(&body).map_err(|error| damaged(error.to_string()))?;
    verify_result(&result, slot.command_id, sequence)?;
    if encode_bounded(&result, MAX_RESULT_BYTES)? != body {
        return Err(damaged("document result body is not canonical"));
    }
    Ok(result)
}

pub(crate) async fn read_result_confirmation<S: AsyncStorage + ?Sized>(
    reader: &DocumentStorageReader<'_, S>,
    sequence: u64,
    slot: ResultSlot,
    budget: &mut DocumentStorageReadBudget,
    authorize: impl FnOnce(&[AuthorizationRequirement]) -> Result<()>,
) -> Result<ProjectDocumentResultConfirmation> {
    let stored = read_descriptor(reader, slot, budget).await?;
    if stored.revision.value() != sequence {
        return Err(damaged("document result descriptor sequence"));
    }
    authorize(&stored.requirements)?;
    Ok(ProjectDocumentResultConfirmation {
        ticket: stored.ticket,
        revision: stored.revision,
        result_digest: stored.digest,
    })
}

/// Mark the index and each result payload retained by the exact selected root.
/// Acknowledged slots keep only their compact binding while earlier slots are
/// outstanding. Neither a Diff nor its request binding is a content reference.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) async fn collect_retained_segments<S: AsyncStorage + ?Sized>(
    reader: &DocumentStorageReader<'_, S>,
    root: Option<Record>,
    budget: &mut DocumentStorageReadBudget,
    verify_payloads: bool,
) -> Result<BTreeSet<BlobId>> {
    let mut segments = root
        .into_iter()
        .map(|root| root.segment)
        .collect::<BTreeSet<_>>();
    load_result_index(reader, root, budget, Some(&mut segments), verify_payloads).await?;
    Ok(segments)
}

async fn read_descriptor<S: AsyncStorage + ?Sized>(
    reader: &DocumentStorageReader<'_, S>,
    slot: ResultSlot,
    budget: &mut DocumentStorageReadBudget,
) -> Result<StoredResult> {
    let record = slot
        .record
        .ok_or_else(|| damaged("document result was acknowledged"))?;
    let bytes = reader
        .read_record(record, DOCUMENT_PAGE_MAX_BYTES, budget)
        .await?;
    let value: StoredResult = decode_page(reader.project, RESULT_ROLE, &bytes)?;
    if value.ticket.project != reader.project
        || value.ticket.command_id != slot.command_id
        || value.ticket.request_binding != slot.binding
        || value.ticket.expected_revision >= value.revision
        || value.bytes != slot.bytes
        || value.chunks.len() != (value.bytes as usize).div_ceil(CHUNK_BYTES)
        || value.requirements.windows(2).any(|pair| pair[0] >= pair[1])
    {
        return Err(damaged("document result descriptor binding"));
    }
    let mut remaining = value.bytes as usize;
    for chunk in &value.chunks {
        validate_page_ref(*chunk)?;
        let expected = remaining.min(CHUNK_BYTES);
        if chunk.length as usize > expected + (super::segment::MAX_FRAME_OVERHEAD as usize) {
            return Err(damaged("document result chunk extent"));
        }
        remaining -= expected;
    }
    Ok(value)
}

fn verify_result(
    result: &ProjectCommandResult,
    command: ProjectCommandId,
    sequence: u64,
) -> Result<()> {
    if result.command_id != command
        || result.revision.value() != sequence
        || result.diff.to_revision != result.revision
        || result.diff.from_revision.value().checked_add(1) != Some(sequence)
        || result.diff.history != result.history
        || result.diff.changes.is_empty()
        || !matches!(
            result.status,
            ProjectCommandStatus::AcceptedInSession | ProjectCommandStatus::Applied
        )
    {
        return Err(damaged(
            "document command result identity, revision or status",
        ));
    }
    Ok(())
}

fn encode_page(project: ProjectId, role: u8, source: &impl Serialize) -> Result<Vec<u8>> {
    let payload = encode_bounded(source, CHUNK_BYTES)?;
    let mut bytes = page_buffer(project, role, payload.len());
    bytes.extend(payload);
    if bytes.len() > CHUNK_BYTES {
        return Err(budget("document result metadata exceeds one page"));
    }
    Ok(bytes)
}

fn encode_bounded(value: &impl Serialize, limit: usize) -> Result<Vec<u8>> {
    struct Buffer {
        bytes: Vec<u8>,
        limit: usize,
    }
    impl std::io::Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if bytes.len() > self.limit - self.bytes.len() {
                return Err(std::io::ErrorKind::FileTooLarge.into());
            }
            self.bytes.extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut buffer = Buffer {
        bytes: Vec::new(),
        limit,
    };
    serde_json::to_writer(&mut buffer, value).map_err(|error| {
        if error.io_error_kind() == Some(std::io::ErrorKind::FileTooLarge) {
            budget("document result encoding budget exceeded")
        } else {
            invalid(error.to_string())
        }
    })?;
    Ok(buffer.bytes)
}

fn decode_page<T: DeserializeOwned + Serialize>(
    project: ProjectId,
    role: u8,
    bytes: &[u8],
) -> Result<T> {
    let payload = page_payload(project, role, bytes)?;
    let value = serde_json::from_slice(payload).map_err(|error| damaged(error.to_string()))?;
    if encode_page(project, role, &value)? != bytes {
        return Err(damaged("document result metadata is not canonical"));
    }
    Ok(value)
}

fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}

fn budget(message: &'static str) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::BudgetExceeded, message)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::{ProjectChange, ProjectDiff, ProjectHistoryState, publication::ProjectPublisher};
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_storage::{MemoryStorage, OperationContext};

    fn result(
        project: ProjectId,
        sequence: u64,
        ids: &mut SequenceIdGenerator,
    ) -> (ProjectDocumentCommandTicket, ProjectCommandResult) {
        let command_id = ids.generate();
        let before = ProjectRevision::new(sequence - 1);
        let revision = ProjectRevision::new(sequence);
        let history = ProjectHistoryState::default();
        (
            ProjectDocumentCommandTicket {
                project,
                command_id,
                expected_revision: before,
                principal_binding: BlobId::for_bytes(b"test principal"),
                request_binding: BlobId::for_bytes(&sequence.to_le_bytes()),
            },
            ProjectCommandResult {
                command_id,
                status: ProjectCommandStatus::AcceptedInSession,
                revision,
                diff: ProjectDiff {
                    from_revision: before,
                    to_revision: revision,
                    history,
                    changes: vec![ProjectChange::EntrypointChanged {
                        role: "main".into(),
                        before: None,
                        after: Some(ids.generate()),
                    }],
                },
                history,
                diagnostics: Vec::new(),
            },
        )
    }

    #[test]
    fn receipt_index_capacity_backpressures_until_acknowledged_prefix() {
        let mut ids = SequenceIdGenerator::new(111);
        let project = ids.generate();
        let mut index = ResultIndex::default();
        let mut first = None;
        for sequence in 1..=MAX_RETAINED_RESULTS as u64 {
            let (ticket, result) = result(project, sequence, &mut ids);
            if first.is_none() {
                first = Some(ticket.clone());
            }
            let mut segment = DocumentSegment::new(project, ids.generate(), 0);
            (index, _) = index
                .append(project, ticket, Vec::new(), &result, &mut segment)
                .unwrap();
        }
        let (ticket, result) = result(project, MAX_RETAINED_RESULTS as u64 + 1, &mut ids);
        let mut segment = DocumentSegment::new(project, ids.generate(), 0);
        assert!(matches!(
            index.append(project, ticket.clone(), Vec::new(), &result, &mut segment),
            Err(error) if error.code == ProjectErrorCode::BudgetExceeded
        ));
        let (index, _) = index
            .acknowledge(project, 1, &first.unwrap(), &mut segment)
            .unwrap();
        assert_eq!(index.expired_through(), 1);
        let (index, _) = index
            .append(project, ticket, Vec::new(), &result, &mut segment)
            .unwrap();
        assert_eq!(index.through(), MAX_RETAINED_RESULTS as u64 + 1);
    }

    #[test]
    fn sparse_index_accepts_a_dense_writer_acknowledging_the_last_receipt() {
        pollster::block_on(async {
            let mut ids = SequenceIdGenerator::new(113);
            let project = ids.generate();
            let publisher = ProjectPublisher::new(MemoryStorage::default());
            let context = OperationContext::default();
            let reader = DocumentStorageReader::new(publisher.storage(), project, &context);
            let (ticket, receipt) = result(project, 1, &mut ids);
            let mut segment = DocumentSegment::new(project, ids.generate(), 0);
            let (mut index, _) = ResultIndex::default()
                .append(project, ticket.clone(), Vec::new(), &receipt, &mut segment)
                .unwrap();
            // The older writer retained the already acknowledged suffix as
            // a tombstone, with the first receipt still live at revision 1.
            index.retired_through = 127;
            index.slots.push(ResultSlot {
                sequence: 129,
                command_id: ids.generate(),
                binding: BlobId::for_bytes(b"ack"),
                record: None,
                bytes: 0,
            });
            let root = segment
                .append_page(&encode_page(project, INDEX_ROLE, &index).unwrap())
                .unwrap();
            segment.stage(&publisher, &context).await.unwrap();
            let mut limit = DocumentStorageReadBudget::new(1 << 20, 32);
            let restored = read_result_index(&reader, Some(root), &mut limit)
                .await
                .unwrap();
            assert_eq!(restored.through(), 129);
            assert_eq!(restored.expired_through(), 129);
            assert_eq!(restored.slots.len(), 1);
            let (sequence, slot) = restored.find(ticket.command_id).unwrap();
            assert_eq!(sequence, 1);
            assert_eq!(
                read_result(&reader, sequence, slot, &mut limit, &ticket, |_| Ok(()))
                    .await
                    .unwrap(),
                receipt
            );
        });
    }

    #[test]
    fn retained_segments_follow_live_receipts_across_out_of_order_acknowledgement() {
        pollster::block_on(async {
            let mut ids = SequenceIdGenerator::new(112);
            let project = ids.generate();
            let publisher = ProjectPublisher::new(MemoryStorage::default());
            let context = OperationContext::default();
            let reader = DocumentStorageReader::new(publisher.storage(), project, &context);
            let mut budget = DocumentStorageReadBudget::new(1 << 20, 32);
            let (first, first_result) = result(project, 1, &mut ids);
            let (second, second_result) = result(project, 2, &mut ids);
            let mut first_segment = DocumentSegment::new(project, ids.generate(), 0);
            let (index, first_root) = ResultIndex::default()
                .append(
                    project,
                    first.clone(),
                    Vec::new(),
                    &first_result,
                    &mut first_segment,
                )
                .unwrap();
            first_segment.stage(&publisher, &context).await.unwrap();
            let mut second_segment = DocumentSegment::new(project, ids.generate(), 0);
            let (index, second_root) = index
                .append(
                    project,
                    second.clone(),
                    Vec::new(),
                    &second_result,
                    &mut second_segment,
                )
                .unwrap();
            second_segment.stage(&publisher, &context).await.unwrap();
            assert_eq!(
                collect_retained_segments(&reader, Some(second_root), &mut budget, false)
                    .await
                    .unwrap(),
                BTreeSet::from([first_root.segment, second_root.segment]),
            );
            let first_slot = index.find(first.command_id).unwrap().1;
            let first_loaded = read_result(&reader, 1, first_slot, &mut budget, &first, |_| Ok(()))
                .await
                .unwrap();
            assert_eq!(first_loaded, first_result);

            let mut ack_segment = DocumentSegment::new(project, ids.generate(), 0);
            let (index, root) = index
                .acknowledge(project, 2, &second, &mut ack_segment)
                .unwrap();
            ack_segment.stage(&publisher, &context).await.unwrap();
            assert_eq!(index.expired_through(), 0);
            assert!(index.find(second.command_id).unwrap().1.record.is_none());
            assert_eq!(
                collect_retained_segments(&reader, Some(root), &mut budget, false)
                    .await
                    .unwrap(),
                BTreeSet::from([first_root.segment, root.segment]),
            );
            let mut ack_segment = DocumentSegment::new(project, ids.generate(), 0);
            let (index, root) = index
                .acknowledge(project, 1, &first, &mut ack_segment)
                .unwrap();
            ack_segment.stage(&publisher, &context).await.unwrap();
            assert_eq!(index.expired_through(), 2);
            assert_eq!(
                collect_retained_segments(&reader, Some(root), &mut budget, false)
                    .await
                    .unwrap(),
                BTreeSet::from([root.segment]),
            );
        });
    }
}
