//! Frozen pages belonging to a single writer's unpublished transaction.
use super::{DOCUMENT_PAGE_MAX_BYTES, Result, segment_path};
use crate::publication::ProjectPublisher;
use crate::{ProjectCommandError, ProjectCommandId, ProjectErrorCode};
use cell_storage::{AsyncStorage, OperationContext};
use db::{BlobId, DocumentStorageRecordRef, ProjectId};

const SEGMENT_MAX: usize = 8 << 20;

pub(crate) struct DocumentSegment {
    id: BlobId,
    bytes: Vec<u8>,
}

impl DocumentSegment {
    /// A stable transaction/ordinal namespace allows parents to reference children in
    /// the same segment before it is sealed. Every individual range is content verified.
    pub(crate) fn new(project: ProjectId, command: ProjectCommandId, ordinal: u32) -> Self {
        let mut key = Vec::from(b"cell.document-project.segment.v1\0".as_slice());
        key.extend(project.to_bytes());
        key.extend(command.to_bytes());
        key.extend(ordinal.to_le_bytes());
        Self {
            id: BlobId::for_bytes(&key),
            bytes: Vec::new(),
        }
    }

    pub(crate) fn append_page(&mut self, bytes: &[u8]) -> Result<DocumentStorageRecordRef> {
        if bytes.is_empty() || bytes.len() > DOCUMENT_PAGE_MAX_BYTES as usize {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "invalid page length",
            ));
        }
        if bytes.len() > SEGMENT_MAX - self.bytes.len() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "document segment full",
            ));
        }
        let location = DocumentStorageRecordRef {
            segment: self.id,
            offset: self.bytes.len() as u64,
            length: bytes.len() as u32,
            digest: BlobId::for_bytes(bytes),
        };
        self.bytes.extend_from_slice(bytes);
        Ok(location)
    }

    pub(crate) fn inventory_entry(&self) -> (BlobId, u64) {
        (self.id, self.bytes.len() as u64)
    }

    pub(crate) fn available(&self) -> usize {
        SEGMENT_MAX - self.bytes.len()
    }

    /// Caller holds the project writer's lease. Successful staging alone does not
    /// publish a transaction. Retry a failed attempt with the same frozen bytes.
    pub(crate) async fn stage<S: AsyncStorage>(
        &self,
        publisher: &ProjectPublisher<S>,
        context: &OperationContext,
    ) -> std::result::Result<(), crate::ProjectCommitError> {
        if self.bytes.is_empty() {
            return Err(crate::ProjectCommitError::InvalidPlan(
                "empty document segment".into(),
            ));
        }
        context.check(self.bytes.len() as u64)?;
        let path = segment_path(self.id)?;
        publisher
            .store_immutable_at(path.clone(), &self.bytes, context)
            .await?;
        // A retry can find the exact bytes of a previous write whose rename
        // succeeded but whose parent sync failed.
        publisher.storage().flush_parent_async(&path).await?;
        Ok(())
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::document_storage::{DocumentStorageReadBudget, DocumentStorageReader};
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_storage::MemoryStorage;

    #[test]
    fn staging_is_idempotent_and_a_collision_preserves_the_first_segment() {
        pollster::block_on(async {
            let mut ids = SequenceIdGenerator::new(0x513);
            let project = ids.generate();
            let command = ids.generate();
            let publisher = ProjectPublisher::new(MemoryStorage::default());
            let context = OperationContext::default();
            let mut first = DocumentSegment::new(project, command, 0);
            first.append_page(b"first").unwrap();
            let second_page = first.append_page(b"selected").unwrap();
            first.stage(&publisher, &context).await.unwrap();
            first.stage(&publisher, &context).await.unwrap();
            let mut collision = DocumentSegment::new(project, command, 0);
            collision.append_page(b"otherselected").unwrap();
            assert!(collision.stage(&publisher, &context).await.is_err());
            let reader = DocumentStorageReader::new(publisher.storage(), project, &context);
            let bytes = reader
                .read_record(
                    second_page,
                    DOCUMENT_PAGE_MAX_BYTES,
                    &mut DocumentStorageReadBudget::new(8, 1),
                )
                .await
                .unwrap();
            assert_eq!(bytes, b"selected");
        });
    }
}
