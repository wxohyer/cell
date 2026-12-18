//! Read-only selection of roots. A decoded HEAD alone does not authorize an editor or
//! certify the checkpoint, WAL, or data it refers to.
use super::{MAX_STORED_RECORD_BYTES, damaged, storage_read_error};
use cell_storage::{
    AsyncStorage, OperationContext, StorageError, StorageMutation, StorageScheme, VirtualPath,
};
use db::{BlobId, DocumentStorageBootstrap, DocumentStorageRecordRef, ProjectId};
use serde::{Deserialize, Serialize};

const HEAD_VERSION: u32 = db::DOCUMENT_STORAGE_VERSION;
const HEAD_SCHEMA: &str = "cell.document-project.head";
const MAX_HEAD_BYTES: usize = 8192;
/// Two independent recovery candidates, never alternate publication pointers.
pub(crate) const RECOVERY_HEAD_SLOTS: [&str; 2] = [
    ".cell/document-storage/recovery-head-0.json",
    ".cell/document-storage/recovery-head-1.json",
];

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DocumentStorageHead {
    schema: String,
    version: u32,
    pub project: ProjectId,
    pub generation: u64,
    pub sequence: u64,
    pub saved_through: u64,
    pub checkpoint_through: u64,
    pub author_directory: DocumentStorageRecordRef,
    pub saved_directory: DocumentStorageRecordRef,
    pub project_metadata: DocumentStorageRecordRef,
    pub saved_project_metadata: DocumentStorageRecordRef,
    pub result_root: Option<DocumentStorageRecordRef>,
    pub checkpoint: DocumentStorageRecordRef,
    pub wal_tail: Option<DocumentStorageRecordRef>,
}

impl DocumentStorageHead {
    pub(crate) fn bytes(&self) -> super::Result<Vec<u8>> {
        serde_json::to_vec(self).map_err(|e| damaged(e.to_string()))
    }

    pub(crate) fn at_checkpoint(
        project: ProjectId,
        generation: u64,
        state: super::recovery::Checkpoint,
        checkpoint: DocumentStorageRecordRef,
    ) -> super::Result<Self> {
        if generation == 0 || checkpoint.digest != BlobId::for_bytes(&state.encode(project)?) {
            return Err(damaged("document checkpoint root mismatch"));
        }
        Ok(Self {
            schema: HEAD_SCHEMA.into(),
            version: HEAD_VERSION,
            project,
            generation,
            sequence: state.sequence,
            saved_through: state.saved_through,
            checkpoint_through: state.sequence,
            author_directory: state.author,
            saved_directory: state.saved,
            project_metadata: state.metadata,
            saved_project_metadata: state.saved_metadata,
            result_root: state.result_root,
            checkpoint,
            wal_tail: None,
        })
    }

    fn decode(bootstrap: DocumentStorageBootstrap, bytes: &[u8]) -> super::Result<Self> {
        if bytes.len() > MAX_HEAD_BYTES {
            return Err(damaged("document HEAD size"));
        }
        let head: Self = serde_json::from_slice(bytes).map_err(|e| damaged(e.to_string()))?;
        if head.schema != HEAD_SCHEMA
            || head.version != HEAD_VERSION
            || head.generation == 0
            || head.project != bootstrap.project
            || head.saved_through > head.sequence
            || head.checkpoint_through > head.sequence
            || head.wal_tail.is_some() != (head.checkpoint_through < head.sequence)
            || head.bytes()? != bytes
        {
            return Err(damaged("document HEAD identity, sequence or encoding"));
        }
        for root in [
            head.author_directory,
            head.saved_directory,
            head.project_metadata,
            head.saved_project_metadata,
            head.checkpoint,
        ]
        .into_iter()
        .chain(head.result_root)
        .chain(head.wal_tail)
        {
            root.validate(MAX_STORED_RECORD_BYTES)
                .map_err(|e| damaged(e.to_string()))?;
        }
        Ok(head)
    }
}

/// Carries the source storage image as well as the immutable materials of ONE change.
/// The session owns one serialized publication lane and retains this plan across Unknown.
pub(crate) struct DocumentPublication {
    source: BlobId,
    target: DocumentStorageHead,
    target_bytes: Vec<u8>,
    target_image: BlobId,
    segment: super::segment::DocumentSegment,
    additional_segments: Vec<super::segment::DocumentSegment>,
}

impl DocumentPublication {
    pub(crate) fn inventory_entry(&self) -> (BlobId, u64) {
        self.segment.inventory_entry()
    }

    pub(crate) fn inventory_entries(&self) -> impl Iterator<Item = (BlobId, u64)> {
        std::iter::once(&self.segment)
            .chain(&self.additional_segments)
            .map(super::segment::DocumentSegment::inventory_entry)
    }

    pub(crate) fn with_additional_segments(
        mut self,
        segments: Vec<super::segment::DocumentSegment>,
    ) -> Self {
        self.additional_segments = segments;
        self
    }

    pub(crate) fn target(&self) -> &DocumentStorageHead {
        &self.target
    }
    pub(crate) fn prepare(
        original: &DocumentStorageHead,
        source: BlobId,
        next: super::recovery::Checkpoint,
        command: crate::ProjectCommandId,
        binding: BlobId,
        mut segment: super::segment::DocumentSegment,
    ) -> super::Result<Self> {
        if BlobId::for_bytes(&original.bytes()?) != source {
            return Err(damaged("document publication source identity"));
        }
        let target = super::recovery::advance(original, next, command, binding, &mut segment)?;
        Self::seal(source, target, segment)
    }

    /// Acknowledgement only changes result retention and the physical HEAD
    /// generation. Reanchor the exact current author and Saved selections.
    pub(crate) fn prepare_acknowledgement(
        original: &DocumentStorageHead,
        source: BlobId,
        result_root: DocumentStorageRecordRef,
        segment: super::segment::DocumentSegment,
    ) -> super::Result<Self> {
        let next = super::recovery::Checkpoint {
            result_root: Some(result_root),
            ..super::recovery::Checkpoint::selected(original)
        };
        Self::prepare_physical_checkpoint(original, source, next, segment)
    }

    pub(crate) fn prepare_physical_checkpoint(
        original: &DocumentStorageHead,
        source: BlobId,
        next: super::recovery::Checkpoint,
        mut segment: super::segment::DocumentSegment,
    ) -> super::Result<Self> {
        if BlobId::for_bytes(&original.bytes()?) != source
            || next.sequence != original.sequence
            || next.saved_through != original.saved_through
        {
            return Err(damaged(
                "physical checkpoint source or logical sequence changed",
            ));
        }
        let generation = original
            .generation
            .checked_add(1)
            .ok_or_else(|| damaged("document generation exhausted"))?;
        let checkpoint = segment.append_page(&next.encode(original.project)?)?;
        let target =
            DocumentStorageHead::at_checkpoint(original.project, generation, next, checkpoint)?;
        Self::seal(source, target, segment)
    }

    fn seal(
        source: BlobId,
        target: DocumentStorageHead,
        segment: super::segment::DocumentSegment,
    ) -> super::Result<Self> {
        let target_bytes = target.bytes()?;
        let target_image = BlobId::for_bytes(&target_bytes);
        Ok(Self {
            source,
            target,
            target_bytes,
            target_image,
            segment,
            additional_segments: Vec::new(),
        })
    }

    /// An IO error can occur after HEAD has been installed. Reconciliation invokes this
    /// method with the original plan; reaching its target only confirms the durability barrier.
    pub(crate) async fn install<S: AsyncStorage>(
        &self,
        publisher: &crate::publication::ProjectPublisher<S>,
        writer: &crate::ProjectReferenceWriterGuard,
        context: &OperationContext,
    ) -> super::Result<BlobId> {
        let project = self.target.project;
        writer.publication_check(project)?;
        let storage = publisher.storage();
        let capabilities = storage
            .capabilities_async(StorageScheme::Project)
            .await
            .map_err(storage_read_error)?;
        if capabilities.read_only || !capabilities.atomic_replace {
            return Err(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::Unsupported,
                "document publication requires atomic replacement",
            ));
        }
        let path = VirtualPath::new(
            StorageScheme::Project,
            crate::publication::PROJECT_HEAD_PATH,
        )
        .map_err(storage_read_error)?;
        let (observed, current) = read_selected_head(storage, context).await?;
        if current == self.target_image {
            storage
                .flush_parent_async(&path)
                .await
                .map_err(|e| damaged(e.to_string()))?;
            writer.check(project)?;
            return Ok(self.target_image);
        }
        if observed.project != project || current != self.source {
            return Err(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::RevisionConflict,
                "document publication source changed",
            ));
        }
        for segment in self
            .additional_segments
            .iter()
            .chain(std::iter::once(&self.segment))
        {
            segment
                .stage(publisher, context)
                .await
                .map_err(|e| damaged(e.to_string()))?;
        }
        writer.publication_check(project)?;
        if read_selected_head(storage, context).await?.1 != self.source {
            return Err(damaged("document HEAD changed while staging"));
        }
        // Only rotate on logical publication. Acknowledgement and compaction
        // must not overwrite a useful recovery point with the same revision.
        if observed.sequence != self.target.sequence {
            // Retry writes the same slot. If source retention installs but
            // the primary replacement fails, the other slot still points at
            // a strictly earlier logical commit.
            let slot = self.target.sequence as usize & 1;
            let previous = VirtualPath::new(StorageScheme::Project, RECOVERY_HEAD_SLOTS[slot])
                .map_err(storage_read_error)?;
            let original_bytes = observed.bytes()?;
            if capabilities.atomic_batch {
                // IndexedDB can publish the two small control records as one transaction.
                storage
                    .apply_batch_atomic_async(
                        &[
                            StorageMutation::Write {
                                path: previous,
                                bytes: original_bytes,
                            },
                            StorageMutation::Write {
                                path,
                                bytes: self.target_bytes.clone(),
                            },
                        ],
                        context,
                    )
                    .await
                    .map_err(storage_read_error)?;
                writer.check(project)?;
                return Ok(self.target_image);
            }
            storage
                .write_atomic_async(&previous, &original_bytes, context)
                .await
                .map_err(storage_read_error)?;
            storage
                .flush_parent_async(&previous)
                .await
                .map_err(storage_read_error)?;
            writer.publication_check(project)?;
            if read_selected_head(storage, context).await?.1 != self.source {
                return Err(damaged(
                    "document HEAD changed while retaining recovery point",
                ));
            }
        }
        storage
            .write_atomic_async(&path, &self.target_bytes, context)
            .await
            .map_err(|e| damaged(e.to_string()))?;
        writer.check(project)?;
        Ok(self.target_image)
    }
}

/// Opens the bootstrap first, so an incompatible project cannot cause a HEAD or body read.
/// The caller pins the underlying read generation and rechecks HEAD when acquiring a lease.
pub(crate) async fn read_selected_head<S: AsyncStorage + ?Sized>(
    storage: &S,
    context: &OperationContext,
) -> super::Result<(DocumentStorageHead, BlobId)> {
    read_head_at(storage, crate::publication::PROJECT_HEAD_PATH, context).await
}

/// On older projects there can be no candidate. An existing, malformed
/// candidate is an error, not an excuse for garbage collection to forget roots.
pub(crate) async fn read_recovery_head<S: AsyncStorage + ?Sized>(
    storage: &S,
    slot: usize,
    context: &OperationContext,
) -> super::Result<Option<(DocumentStorageHead, BlobId)>> {
    let name = RECOVERY_HEAD_SLOTS
        .get(slot)
        .ok_or_else(|| damaged("document recovery slot is invalid"))?;
    let path = VirtualPath::new(StorageScheme::Project, name).map_err(storage_read_error)?;
    match storage.metadata_async(&path).await {
        Ok(_) => read_head_at(storage, name, context).await.map(Some),
        Err(StorageError::NotFound(_)) => Ok(None),
        Err(error) => Err(storage_read_error(error)),
    }
}

async fn read_head_at<S: AsyncStorage + ?Sized>(
    storage: &S,
    name: &str,
    context: &OperationContext,
) -> super::Result<(DocumentStorageHead, BlobId)> {
    let bytes = read_control(
        storage,
        "project.json",
        DocumentStorageBootstrap::MAX_BYTES,
        context,
    )
    .await?;
    let bootstrap_bytes = bytes.len() as u64;
    let bootstrap = DocumentStorageBootstrap::decode(&bytes).map_err(|e| {
        crate::ProjectCommandError::new(crate::ProjectErrorCode::InvalidRequest, e.to_string())
    })?;
    let mut remaining = context.clone();
    remaining.byte_budget = context
        .byte_budget
        .map(|limit| limit.saturating_sub(bootstrap_bytes));
    let bytes = read_control(storage, name, MAX_HEAD_BYTES, &remaining).await?;
    Ok((
        DocumentStorageHead::decode(bootstrap, &bytes)?,
        BlobId::for_bytes(&bytes),
    ))
}

async fn read_control<S: AsyncStorage + ?Sized>(
    storage: &S,
    name: &str,
    limit: usize,
    context: &OperationContext,
) -> super::Result<Vec<u8>> {
    context.check(0).map_err(storage_read_error)?;
    let path = VirtualPath::new(StorageScheme::Project, name).map_err(storage_read_error)?;
    let info = storage
        .metadata_async(&path)
        .await
        .map_err(storage_read_error)?;
    if info.is_directory || info.len == 0 || info.len > limit as u64 {
        return Err(damaged("document control length"));
    }
    context.check(info.len).map_err(storage_read_error)?;
    let bounded = context.clone().with_budget(info.len);
    let bytes = storage
        .read_if_length_matches_async(&path, info.len, &bounded)
        .await
        .map_err(storage_read_error)?
        .ok_or_else(|| damaged("document control changed"))?;
    if bytes.len() as u64 != info.len {
        return Err(damaged("document control incomplete"));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn incompatible_bootstrap_is_rejected_before_head_io() {
        let project = "project:00000000-0000-4000-8000-000000000001"
            .parse()
            .unwrap();
        let storage = cell_storage::MemoryStorage::default();
        let bootstrap = serde_json::to_vec(&db::ProjectBootstrap::new(project)).unwrap();
        storage
            .insert_read_only(
                VirtualPath::new(StorageScheme::Project, "project.json").unwrap(),
                bootstrap,
            )
            .unwrap();
        let error = pollster::block_on(read_selected_head(&storage, &OperationContext::default()))
            .unwrap_err();
        assert_eq!(error.code, crate::ProjectErrorCode::InvalidRequest);
        assert!(error.message.contains("cell-packed-project"));
    }

    #[test]
    fn committed_tail_is_bound_to_the_project_and_checkpoint() {
        let project = "project:00000000-0000-4000-8000-000000000001"
            .parse()
            .unwrap();
        let bootstrap = DocumentStorageBootstrap { project };
        let digest = BlobId::for_bytes(b"test");
        let page = DocumentStorageRecordRef {
            segment: digest,
            offset: 0,
            length: 4,
            digest,
        };
        let mut head = DocumentStorageHead {
            schema: HEAD_SCHEMA.into(),
            version: HEAD_VERSION,
            project,
            generation: 2,
            sequence: 1,
            saved_through: 0,
            checkpoint_through: 0,
            author_directory: page,
            saved_directory: page,
            project_metadata: page,
            saved_project_metadata: page,
            result_root: None,
            checkpoint: page,
            wal_tail: Some(page),
        };
        let decode = |h: &DocumentStorageHead| {
            DocumentStorageHead::decode(bootstrap, &serde_json::to_vec(h).unwrap())
        };
        assert_eq!(decode(&head).unwrap(), head);
        head.wal_tail = None;
        assert!(decode(&head).is_err());
        head.checkpoint_through = 1;
        assert_eq!(decode(&head).unwrap(), head);
        head.project = "project:00000000-0000-4000-8000-000000000002"
            .parse()
            .unwrap();
        assert!(decode(&head).is_err());
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod native_publication {
    use super::*;
    use crate::document_storage::{
        DocumentStorageReadBudget, DocumentStorageReader, recovery, segment::DocumentSegment,
    };
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_storage::{DesktopFsStorage, Storage};
    use db::ProjectLayout;
    use std::sync::{Arc, Mutex};

    #[test]
    fn original_plan_reconciles_and_new_mount_reads_only_checkpoint_and_tail() {
        pollster::block_on(async {
            let temp = tempfile::tempdir().unwrap();
            let layout = ProjectLayout::new(temp.path().join("Test.cell")).unwrap();
            std::fs::create_dir_all(layout.resource_storage_root()).unwrap();
            let open = || {
                DesktopFsStorage::builder()
                    .mount(StorageScheme::Project, layout.root())
                    .build()
                    .unwrap()
            };
            let publisher = crate::publication::ProjectPublisher::new(open());
            let project = SequenceIdGenerator::new(8).generate();
            let writer = crate::ProjectReferenceWriterGuard::native(Arc::new(Mutex::new(
                crate::ProjectWriteLease::acquire(&layout, project).unwrap(),
            )));
            let context = OperationContext::default();
            let path = |s: &str| VirtualPath::new(StorageScheme::Project, s).unwrap();
            let mut ids = SequenceIdGenerator::new(10);
            let mut segment = DocumentSegment::new(project, ids.generate(), 0);
            let page = segment.append_page(b"fixture root").unwrap();
            let initial = recovery::Checkpoint {
                sequence: 0,
                saved_through: 0,
                author: page,
                saved: page,
                metadata: page,
                saved_metadata: page,
                result_root: None,
            };
            let anchor = segment
                .append_page(&initial.encode(project).unwrap())
                .unwrap();
            segment.stage(&publisher, &context).await.unwrap();
            let head = DocumentStorageHead::at_checkpoint(project, 1, initial, anchor).unwrap();
            publisher
                .storage()
                .write_atomic(
                    &path("project.json"),
                    &DocumentStorageBootstrap { project }.encode().unwrap(),
                    &context,
                )
                .unwrap();
            let bytes = head.bytes().unwrap();
            publisher
                .storage()
                .write_atomic(
                    &path(crate::publication::PROJECT_HEAD_PATH),
                    &bytes,
                    &context,
                )
                .unwrap();
            let command = ids.generate();
            let mut change = DocumentSegment::new(project, command, 0);
            let next = recovery::Checkpoint {
                sequence: 1,
                author: change.append_page(b"new author root").unwrap(),
                ..initial
            };
            let plan = DocumentPublication::prepare(
                &head,
                BlobId::for_bytes(&bytes),
                next,
                command,
                BlobId::for_bytes(b"request"),
                change,
            )
            .unwrap();
            let image = plan.install(&publisher, &writer, &context).await.unwrap();
            assert_eq!(
                plan.install(&publisher, &writer, &context).await.unwrap(),
                image
            );
            drop(writer);
            drop(publisher);
            let storage = open();
            let (actual, actual_image) = read_selected_head(&storage, &context).await.unwrap();
            assert_eq!(image, actual_image);
            assert_eq!(recovery::Checkpoint::selected(&actual), next);
            let reader = DocumentStorageReader::new(&storage, project, &context);
            let mut budget = DocumentStorageReadBudget::new(1024, 2);
            recovery::verify_committed_tail(&reader, &actual, &mut budget)
                .await
                .unwrap();
            assert_eq!(budget.usage().range_attempts, 2);
        });
    }
}
