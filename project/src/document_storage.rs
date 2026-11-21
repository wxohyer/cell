//! Range reads for the document-addressed container. The session must select a
//! validated HEAD and authorize the document before using the returned payload.

use cell_storage::{
    AsyncStorage, ByteRange, OperationContext, StorageError, StorageScheme, VirtualPath,
};
use db::{AssetId, BlobId, DocumentStorageRecordRef, ProjectId};

use crate::{ProjectCommandError, ProjectErrorCode};

#[path = "document_storage_control.rs"]
pub(crate) mod control;
#[path = "document_storage_pages.rs"]
pub(crate) mod pages;
#[path = "document_storage_recovery.rs"]
pub(crate) mod recovery;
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
    usage: DocumentStorageReadUsage,
}

impl DocumentStorageReadBudget {
    pub(crate) fn new(byte_limit: u64, range_limit: u32) -> Self {
        Self {
            byte_limit,
            range_limit,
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
        if requested_bytes > self.byte_limit || range_attempts > self.range_limit {
            return Err(exhausted());
        }
        context.check(requested_bytes).map_err(storage_read_error)?;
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

    /// Prove that replacing the selected Saved row yields the authoritative
    /// author directory. Each other leaf row and unopened subtree retains
    /// exactly the same immutable address. This reads two index paths.
    pub(crate) async fn author_change_isolated(
        &self,
        author: DocumentStorageRecordRef,
        saved: DocumentStorageRecordRef,
        selected: DocumentDirectoryEntry,
        budget: &mut DocumentStorageReadBudget,
    ) -> Result<bool> {
        let mut author_path = Vec::new();
        let mut saved_path = Vec::new();
        let Some((author_rows, author_index)) = self
            .locate(
                DocumentDirectorySource::Author(author),
                selected.asset,
                budget,
                Some(&mut author_path),
            )
            .await?
        else {
            return Ok(false);
        };
        let Some((saved_rows, saved_index)) = self
            .locate(
                DocumentDirectorySource::Saved(saved),
                selected.asset,
                budget,
                Some(&mut saved_path),
            )
            .await?
        else {
            return Ok(false);
        };
        let author_matches = author_rows[author_index] == selected
            && selected.saved_revision.is_some()
            && selected.author_revision > saved_rows[saved_index].author_revision;
        let only_selected_differs = author_index == saved_index
            && author_rows.len() == saved_rows.len()
            && author_rows
                .iter()
                .zip(&saved_rows)
                .enumerate()
                .all(|(index, (author, saved))| index == author_index || author == saved);
        let unchanged_siblings = author_path.len() == saved_path.len()
            && author_path.iter().zip(&saved_path).all(
                |(
                    (author_height, author_children, author_index),
                    (saved_height, saved_children, saved_index),
                )| {
                    author_height == saved_height
                        && author_index == saved_index
                        && author_children.len() == saved_children.len()
                        && author_children.iter().zip(saved_children).enumerate().all(
                            |(index, (author, saved))| {
                                if index == *author_index {
                                    (author.first, author.last) == (saved.first, saved.last)
                                } else {
                                    author == saved
                                }
                            },
                        )
                },
            );
        Ok(author_matches && only_selected_differs && unchanged_siblings)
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
        if before.asset != after.asset || after.author_revision <= before.author_revision {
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
        record
            .validate(max_length)
            .map_err(|error| damaged(error.to_string()))?;
        let path = segment_path(record.segment).map_err(storage_read_error)?;
        let length = u64::from(record.length);
        budget.reserve(length, self.context)?;
        let bytes = self
            .storage
            .read_range_async(&path, ByteRange::new(record.offset, length), self.context)
            .await
            .map_err(storage_read_error)?;
        self.context.check(0).map_err(storage_read_error)?;
        if bytes.len() as u64 != length || BlobId::for_bytes(&bytes) != record.digest {
            return Err(damaged("document storage range length or digest mismatch"));
        }
        Ok(bytes)
    }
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
