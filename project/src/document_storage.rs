//! Range reads for the document-addressed container. The session must select a
//! validated HEAD and authorize the document before using the returned payload.

use cell_storage::{
    AsyncStorage, ByteRange, OperationContext, StorageError, StorageRangeCandidate, StorageScheme,
    VirtualPath,
};
use db::{AssetId, BlobId, DocumentStorageRecordRef, ProjectId};

use crate::{ProjectCommandError, ProjectErrorCode};

#[path = "document_storage_control.rs"]
pub(crate) mod control;
#[path = "document_storage_directory.rs"]
mod directory;
pub(crate) use directory::DIRECTORY_MAX_ASSETS;
#[path = "document_storage_pages.rs"]
pub(crate) mod pages;
#[path = "document_storage_recovery.rs"]
pub(crate) mod recovery;
#[path = "document_storage_results.rs"]
pub(crate) mod results;
#[path = "document_storage_segment.rs"]
pub(crate) mod segment;
use pages::{
    DocumentDirectoryChild, DocumentDirectoryEntry, DocumentDirectoryPage, DocumentRootPage,
};

#[cfg(test)]
#[path = "document_storage_tests.rs"]
mod tests;

type Result<T> = std::result::Result<T, ProjectCommandError>;

pub(crate) const DOCUMENT_PAGE_MAX_BYTES: u32 = 64 << 10;
pub(crate) const MAX_STORED_RECORD_BYTES: u32 =
    DOCUMENT_PAGE_MAX_BYTES + segment::MAX_FRAME_OVERHEAD;
const MAX_COALESCED_SPAN_BYTES: u64 = 4 << 20;

#[derive(Clone, Copy, Debug)]
pub(crate) enum DocumentDirectorySource {
    Author(DocumentStorageRecordRef),
    Saved(DocumentStorageRecordRef),
}

/// Cumulative requested range bytes and attempts, including backend failures.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DocumentStorageReadUsage {
    pub requested_bytes: u64,
    pub range_attempts: u32,
}

pub(crate) struct DocumentStorageReadBudget {
    byte_limit: u64,
    range_limit: u32,
    lookup_range_attempts: u32,
    usage: DocumentStorageReadUsage,
}

impl DocumentStorageReadBudget {
    pub(crate) fn new(byte_limit: u64, range_limit: u32) -> Self {
        Self {
            byte_limit,
            range_limit,
            lookup_range_attempts: 0,
            usage: DocumentStorageReadUsage::default(),
        }
    }

    pub(crate) fn usage(&self) -> DocumentStorageReadUsage {
        self.usage
    }

    fn reserve(&mut self, length: u64, context: &OperationContext) -> Result<()> {
        context.check(0).map_err(storage_read_error)?;
        let exhausted = || {
            ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "document storage range read budget exceeded",
            )
        };
        let requested_bytes = self
            .usage
            .requested_bytes
            .checked_add(length)
            .ok_or_else(exhausted)?;
        let range_attempts = self
            .usage
            .range_attempts
            .checked_add(1)
            .ok_or_else(exhausted)?;
        let lookup_range_attempts = self
            .lookup_range_attempts
            .checked_add(1)
            .ok_or_else(exhausted)?;
        if requested_bytes > self.byte_limit || lookup_range_attempts > self.range_limit {
            return Err(exhausted());
        }
        context.check(requested_bytes).map_err(storage_read_error)?;
        self.lookup_range_attempts = lookup_range_attempts;
        self.usage = DocumentStorageReadUsage {
            requested_bytes,
            range_attempts,
        };
        Ok(())
    }
}

pub(crate) struct DocumentStorageReader<'a, S: ?Sized> {
    storage: &'a S,
    project: ProjectId,
    context: &'a OperationContext,
}

impl<'a, S: AsyncStorage + ?Sized> DocumentStorageReader<'a, S> {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn project_id(&self) -> ProjectId {
        self.project
    }

    pub(crate) fn new(storage: &'a S, project: ProjectId, context: &'a OperationContext) -> Self {
        Self {
            storage,
            project,
            context,
        }
    }

    pub(crate) async fn lookup(
        &self,
        source: DocumentDirectorySource,
        asset: AssetId,
        budget: &mut DocumentStorageReadBudget,
    ) -> Result<Option<DocumentDirectoryEntry>> {
        Ok(self
            .locate(source, asset, budget, None)
            .await?
            .map(|(entries, index)| entries[index]))
    }

    /// Prepare an immutable replacement path. The session must still authorize the change
    /// and publish from the exact source HEAD. Unchanged branches retain their addresses.
    pub(crate) async fn replace_author_entry(
        &self,
        root: DocumentStorageRecordRef,
        before: DocumentDirectoryEntry,
        after: DocumentDirectoryEntry,
        segment: &mut segment::DocumentSegment,
        budget: &mut DocumentStorageReadBudget,
    ) -> Result<DocumentStorageRecordRef> {
        // A project-level rename replaces only metadata. It cannot advance a
        // document's content revision or change its immutable root/identity.
        let metadata_only = before.metadata != after.metadata
            && after
                == (DocumentDirectoryEntry {
                    metadata: after.metadata,
                    ..before
                });
        if before.asset != after.asset
            || (!metadata_only && after.author_revision <= before.author_revision)
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "document update identity or revision",
            ));
        }
        let mut parents = Vec::new();
        let Some((mut entries, index)) = self
            .locate(
                DocumentDirectorySource::Author(root),
                before.asset,
                budget,
                Some(&mut parents),
            )
            .await?
        else {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::TargetNotFound,
                "document entry missing",
            ));
        };
        if entries[index] != before {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "document entry changed",
            ));
        }
        entries[index] = after;
        let mut page =
            segment.append_page(&DocumentDirectoryPage::Leaf(entries).encode(self.project)?)?;
        for (height, mut children, index) in parents.into_iter().rev() {
            children[index].page = page;
            page = segment.append_page(
                &DocumentDirectoryPage::Branch { height, children }.encode(self.project)?,
            )?;
        }
        Ok(page)
    }

    async fn locate(
        &self,
        source: DocumentDirectorySource,
        asset: AssetId,
        budget: &mut DocumentStorageReadBudget,
        mut parents: Option<&mut Vec<(u8, Vec<DocumentDirectoryChild>, usize)>>,
    ) -> Result<Option<(Vec<DocumentDirectoryEntry>, usize)>> {
        let (mut page_ref, saved) = match source {
            DocumentDirectorySource::Author(root) => (root, false),
            DocumentDirectorySource::Saved(root) => (root, true),
        };
        let mut expected = None;
        loop {
            let bytes = self
                .read_record(page_ref, DOCUMENT_PAGE_MAX_BYTES, budget)
                .await?;
            let page = DocumentDirectoryPage::decode(self.project, &bytes)?;
            if let Some((height, first, last)) = expected
                && (page.height() != height || page.bounds() != Some((first, last)))
            {
                return Err(damaged("document directory child binding"));
            }
            match page {
                DocumentDirectoryPage::Leaf(entries) => {
                    if saved && entries.iter().any(|entry| entry.saved_revision.is_none()) {
                        return Err(damaged(
                            "Saved document directory entry lacks an exact revision",
                        ));
                    }
                    let index = entries.binary_search_by_key(&asset, |entry| entry.asset);
                    return Ok(index.ok().map(|index| (entries, index)));
                }
                DocumentDirectoryPage::Branch { height, children } => {
                    let index = children.partition_point(|child| child.last < asset);
                    let Some(child) = children.get(index).filter(|child| child.first <= asset)
                    else {
                        return Ok(None);
                    };
                    expected = Some((height - 1, child.first, child.last));
                    page_ref = child.page;
                    if let Some(path) = parents.as_deref_mut() {
                        path.push((height, children, index));
                    }
                }
            }
        }
    }

    pub(crate) async fn read_document_root(
        &self,
        entry: DocumentDirectoryEntry,
        budget: &mut DocumentStorageReadBudget,
    ) -> Result<DocumentRootPage> {
        let bytes = self
            .read_record(entry.root, DOCUMENT_PAGE_MAX_BYTES, budget)
            .await?;
        let root = DocumentRootPage::decode(self.project, &bytes)?;
        if root.asset != entry.asset || root.author_revision != entry.author_revision {
            return Err(damaged("document root asset or author revision mismatch"));
        }
        Ok(root)
    }

    /// Reads one immutable span. Callers decoding a typed payload also verify
    /// its role, project ownership and any expected document identity.
    pub(crate) async fn read_record(
        &self,
        record: DocumentStorageRecordRef,
        max_length: u32,
        budget: &mut DocumentStorageReadBudget,
    ) -> Result<Vec<u8>> {
        let physical_limit = max_length.saturating_add(segment::MAX_FRAME_OVERHEAD);
        record
            .validate(physical_limit)
            .map_err(|error| damaged(error.to_string()))?;
        let path = segment_path(record.segment).map_err(storage_read_error)?;
        let length = u64::from(record.length);
        self.read_verified_range(
            &path,
            ByteRange::new(record.offset, length),
            budget,
            |bytes| decode_verified_frame(bytes, max_length, record.digest),
        )
        .await
    }

    async fn read_verified_range<T>(
        &self,
        path: &VirtualPath,
        range: ByteRange,
        budget: &mut DocumentStorageReadBudget,
        verify: impl Fn(&[u8]) -> Result<T>,
    ) -> Result<T> {
        let verify = |bytes: &[u8]| {
            if bytes.len() as u64 != range.length {
                return Err(damaged("document storage range length mismatch"));
            }
            verify(bytes)
        };
        budget.reserve(range.length, self.context)?;
        let candidate = self
            .storage
            .read_range_candidate_async(path, range, self.context)
            .await
            .map_err(storage_read_error)?;
        self.context.check(0).map_err(storage_read_error)?;
        match candidate {
            StorageRangeCandidate::Authoritative(bytes) => verify(&bytes),
            StorageRangeCandidate::Mirror(bytes) => match verify(&bytes) {
                Ok(value) => Ok(value),
                Err(_) => {
                    self.storage.reject_range_mirror(path);
                    drop(bytes);
                    // A physical retry is bounded and may be cancelled. The
                    // same length, structure and digest checks apply to IDB.
                    budget.reserve(range.length, self.context)?;
                    let bytes = self
                        .storage
                        .read_range_authoritative_async(path, range, self.context)
                        .await
                        .map_err(storage_read_error)?;
                    self.context.check(0).map_err(storage_read_error)?;
                    verify(&bytes)
                }
            },
        }
    }

    /// Charge a structurally bounded metadata scan to the calling operation's
    /// byte limit, without using its random lookup allowance for every row.
    /// The caller bounds the total number of records by the directory format;
    /// each call bounds decoded memory and physical attempts independently.
    pub(crate) async fn read_directory_metadata_window(
        &self,
        records: &[DocumentStorageRecordRef],
        budget: &mut DocumentStorageReadBudget,
    ) -> Result<Vec<Vec<u8>>> {
        if records.len() > 128 {
            return Err(damaged("document directory metadata window is too large"));
        }
        let mut window = DocumentStorageReadBudget::new(
            budget
                .byte_limit
                .min(self.context.byte_budget.unwrap_or(u64::MAX))
                .saturating_sub(budget.usage.requested_bytes),
            records.len() as u32,
        );
        let result = self
            .read_records(records, DOCUMENT_PAGE_MAX_BYTES, &mut window)
            .await;
        budget.usage.requested_bytes += window.usage.requested_bytes;
        budget.usage.range_attempts = budget
            .usage
            .range_attempts
            .checked_add(window.usage.range_attempts)
            .ok_or_else(|| damaged("document directory range accounting overflow"))?;
        self.context
            .check(budget.usage.requested_bytes)
            .map_err(storage_read_error)?;
        result
    }

    /// Reads multiple immutable spans, coalescing contiguous or overlapping ranges
    /// within the same segment (zero gap, so zero unattributed neighbor bytes are read).
    pub(crate) async fn read_records(
        &self,
        records: &[DocumentStorageRecordRef],
        max_length: u32,
        budget: &mut DocumentStorageReadBudget,
    ) -> Result<Vec<Vec<u8>>> {
        if records.is_empty() {
            return Ok(Vec::new());
        }
        if records.len() == 1 {
            return Ok(vec![
                self.read_record(records[0], max_length, budget).await?,
            ]);
        }
        let physical_limit = max_length.saturating_add(segment::MAX_FRAME_OVERHEAD);
        for record in records {
            record
                .validate(physical_limit)
                .map_err(|error| damaged(error.to_string()))?;
        }
        let mut by_segment: std::collections::BTreeMap<
            BlobId,
            Vec<(usize, DocumentStorageRecordRef)>,
        > = std::collections::BTreeMap::new();
        for (index, &record) in records.iter().enumerate() {
            by_segment
                .entry(record.segment)
                .or_default()
                .push((index, record));
        }
        let mut results: Vec<Option<Vec<u8>>> = (0..records.len()).map(|_| None).collect();
        for (segment_id, mut items) in by_segment {
            items.sort_unstable_by_key(|(_, rec)| (rec.offset, rec.length));
            let path = segment_path(segment_id).map_err(storage_read_error)?;
            let mut cursor = 0;
            while cursor < items.len() {
                let span_start = items[cursor].1.offset;
                let mut span_end = span_start + u64::from(items[cursor].1.length);
                let mut group_end = cursor + 1;
                while group_end < items.len() {
                    let next = items[group_end].1;
                    let next_end = next.offset + u64::from(next.length);
                    if next.offset <= span_end
                        && next_end.max(span_end) - span_start <= MAX_COALESCED_SPAN_BYTES
                    {
                        span_end = span_end.max(next_end);
                        group_end += 1;
                    } else {
                        break;
                    }
                }
                let span_len = span_end - span_start;
                let group = &items[cursor..group_end];
                let decoded = self
                    .read_verified_range(
                        &path,
                        ByteRange::new(span_start, span_len),
                        budget,
                        |buffer| {
                            group
                                .iter()
                                .map(|(_, rec)| {
                                    let start = (rec.offset - span_start) as usize;
                                    let end = start + rec.length as usize;
                                    decode_verified_frame(
                                        &buffer[start..end],
                                        max_length,
                                        rec.digest,
                                    )
                                })
                                .collect::<Result<Vec<_>>>()
                        },
                    )
                    .await?;
                // A rejected coalesced candidate must not install a partial
                // result for earlier records in that same physical range.
                for (&(original_index, _), bytes) in group.iter().zip(decoded) {
                    results[original_index] = Some(bytes);
                }
                cursor = group_end;
            }
        }
        Ok(results
            .into_iter()
            .map(|item| item.expect("every requested record decoded"))
            .collect())
    }
}

fn decode_verified_frame(bytes: &[u8], max_length: u32, digest: BlobId) -> Result<Vec<u8>> {
    let logical = segment::decode_frame(bytes, max_length)?;
    if BlobId::for_bytes(&logical) != digest {
        return Err(damaged("document storage range digest mismatch"));
    }
    Ok(logical)
}

pub(crate) fn segment_path(segment: BlobId) -> std::result::Result<VirtualPath, StorageError> {
    VirtualPath::new(
        StorageScheme::Project,
        format!(".cell/document-storage/segments/{}.dat", segment.hex()),
    )
}

pub(crate) fn damaged(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::RecoveryRequired, message)
}

pub(crate) fn storage_read_error(error: StorageError) -> ProjectCommandError {
    let code = match error {
        StorageError::Cancelled => ProjectErrorCode::Cancelled,
        StorageError::BudgetExceeded { .. } | StorageError::SizeLimitExceeded { .. } => {
            ProjectErrorCode::BudgetExceeded
        }
        StorageError::NotFound(_)
        | StorageError::IsDirectory(_)
        | StorageError::InvalidRange { .. } => ProjectErrorCode::RecoveryRequired,
        _ => ProjectErrorCode::OperationFailed,
    };
    ProjectCommandError::new(code, error.to_string())
}
