//! CDP3 pages use fixed-width fields with little-endian integers. The header
//! carries the page version, role and project. References carry the segment
//! identity, offset, encoded length and digest of the referenced byte range.

use db::{AssetId, AssetRevisionId, BlobId, DocumentStorageRecordRef, ProjectId};

use super::{DOCUMENT_PAGE_MAX_BYTES, Result, damaged};

const PAGE_MAGIC: [u8; 4] = *b"CDP3";
const PAGE_VERSION: u8 = 1;
const DIRECTORY_ROLE: u8 = 1;
const DOCUMENT_ROOT_ROLE: u8 = 2;
const HEADER_BYTES: usize = 4 + 1 + 1 + 16;
const DIRECTORY_HEADER_BYTES: usize = 1 + 2;
const RECORD_BYTES: usize = 32 + 8 + 4 + 32;
const DIRECTORY_ENTRY_BYTES: usize = 16 + 8 + 16 + 2 * RECORD_BYTES;
const DIRECTORY_CHILD_BYTES: usize = 16 + 16 + RECORD_BYTES;
const DOCUMENT_ROOT_BYTES: usize = 16 + 8 + RECORD_BYTES;
pub(super) const DIRECTORY_MAX_ITEMS: usize = 64;
const DIRECTORY_MAX_HEIGHT: u8 = 8;

const _: () = assert!(
    HEADER_BYTES + DIRECTORY_HEADER_BYTES + DIRECTORY_MAX_ITEMS * DIRECTORY_ENTRY_BYTES
        <= DOCUMENT_PAGE_MAX_BYTES as usize
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DocumentDirectoryEntry {
    pub asset: AssetId,
    pub author_revision: u64,
    /// Exact saved identity if this entry references that Saved revision.
    pub saved_revision: Option<AssetRevisionId>,
    /// The asset's kind, access and interface metadata is independently addressable.
    pub metadata: DocumentStorageRecordRef,
    pub root: DocumentStorageRecordRef,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DocumentDirectoryChild {
    pub first: AssetId,
    pub last: AssetId,
    pub page: DocumentStorageRecordRef,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DocumentDirectoryPage {
    Leaf(Vec<DocumentDirectoryEntry>),
    Branch {
        height: u8,
        children: Vec<DocumentDirectoryChild>,
    },
}

impl DocumentDirectoryPage {
    pub(crate) fn encode(&self, project: ProjectId) -> Result<Vec<u8>> {
        self.validate()?;
        let (count, item_bytes) = match self {
            Self::Leaf(entries) => (entries.len(), DIRECTORY_ENTRY_BYTES),
            Self::Branch { children, .. } => (children.len(), DIRECTORY_CHILD_BYTES),
        };
        let mut bytes = page_buffer(
            project,
            DIRECTORY_ROLE,
            DIRECTORY_HEADER_BYTES + count * item_bytes,
        );
        bytes.push(self.height());
        bytes.extend((count as u16).to_le_bytes());
        match self {
            Self::Leaf(entries) => {
                for entry in entries {
                    bytes.extend(entry.asset.to_bytes());
                    bytes.extend(entry.author_revision.to_le_bytes());
                    bytes.extend(entry.saved_revision.map_or([0; 16], |id| id.to_bytes()));
                    push_record(&mut bytes, entry.metadata);
                    push_record(&mut bytes, entry.root);
                }
            }
            Self::Branch { children, .. } => {
                for child in children {
                    bytes.extend(child.first.to_bytes());
                    bytes.extend(child.last.to_bytes());
                    push_record(&mut bytes, child.page);
                }
            }
        }
        Ok(bytes)
    }

    pub(crate) fn decode(project: ProjectId, bytes: &[u8]) -> Result<Self> {
        let mut payload = page_payload(project, DIRECTORY_ROLE, bytes)?;
        let [height] = read_field(&mut payload)?;
        let count = usize::from(u16::from_le_bytes(read_field(&mut payload)?));
        let item_bytes = if height == 0 {
            DIRECTORY_ENTRY_BYTES
        } else {
            DIRECTORY_CHILD_BYTES
        };
        if height > DIRECTORY_MAX_HEIGHT
            || count > DIRECTORY_MAX_ITEMS
            || payload.len() != count * item_bytes
        {
            return Err(damaged("document directory page height, count or length"));
        }
        let page = if height == 0 {
            let mut entries = Vec::with_capacity(count);
            for _ in 0..count {
                let asset = read_asset(&mut payload)?;
                let author_revision = u64::from_le_bytes(read_field(&mut payload)?);
                let saved_revision = match read_field(&mut payload)? {
                    id if id == [0; 16] => None,
                    id => Some(
                        AssetRevisionId::from_bytes(id)
                            .map_err(|_| damaged("invalid Saved asset revision"))?,
                    ),
                };
                entries.push(DocumentDirectoryEntry {
                    asset,
                    author_revision,
                    saved_revision,
                    metadata: read_record(&mut payload)?,
                    root: read_record(&mut payload)?,
                });
            }
            Self::Leaf(entries)
        } else {
            let mut children = Vec::with_capacity(count);
            for _ in 0..count {
                children.push(DocumentDirectoryChild {
                    first: read_asset(&mut payload)?,
                    last: read_asset(&mut payload)?,
                    page: read_record(&mut payload)?,
                });
            }
            Self::Branch { height, children }
        };
        page.validate()?;
        Ok(page)
    }

    pub(crate) fn height(&self) -> u8 {
        match self {
            Self::Leaf(_) => 0,
            Self::Branch { height, .. } => *height,
        }
    }

    pub(crate) fn bounds(&self) -> Option<(AssetId, AssetId)> {
        match self {
            Self::Leaf(entries) => Some((entries.first()?.asset, entries.last()?.asset)),
            Self::Branch { children, .. } => Some((children.first()?.first, children.last()?.last)),
        }
    }

    fn validate(&self) -> Result<()> {
        match self {
            Self::Leaf(entries) => {
                if entries.len() > DIRECTORY_MAX_ITEMS
                    || entries
                        .windows(2)
                        .any(|pair| pair[0].asset >= pair[1].asset)
                {
                    return Err(damaged("document directory leaf size or key order"));
                }
                for entry in entries {
                    validate_page_ref(entry.metadata)?;
                    validate_page_ref(entry.root)?;
                }
            }
            Self::Branch { height, children } => {
                if !(1..=DIRECTORY_MAX_HEIGHT).contains(height)
                    || children.is_empty()
                    || children.len() > DIRECTORY_MAX_ITEMS
                    || children
                        .windows(2)
                        .any(|pair| pair[0].last >= pair[1].first)
                {
                    return Err(damaged(
                        "document directory branch height, size or child order",
                    ));
                }
                for child in children {
                    if child.first > child.last {
                        return Err(damaged("inverted document directory child range"));
                    }
                    validate_page_ref(child.page)?;
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DocumentRootPage {
    pub asset: AssetId,
    pub author_revision: u64,
    /// Adapter-owned entry into the document's content pages.
    pub first_page: DocumentStorageRecordRef,
}

impl DocumentRootPage {
    pub(crate) fn encode(self, project: ProjectId) -> Result<Vec<u8>> {
        validate_page_ref(self.first_page)?;
        let mut bytes = page_buffer(project, DOCUMENT_ROOT_ROLE, DOCUMENT_ROOT_BYTES);
        bytes.extend(self.asset.to_bytes());
        bytes.extend(self.author_revision.to_le_bytes());
        push_record(&mut bytes, self.first_page);
        Ok(bytes)
    }

    pub(crate) fn decode(project: ProjectId, bytes: &[u8]) -> Result<Self> {
        let mut payload = page_payload(project, DOCUMENT_ROOT_ROLE, bytes)?;
        if payload.len() != DOCUMENT_ROOT_BYTES {
            return Err(damaged("document root page length"));
        }
        let asset = read_asset(&mut payload)?;
        let author_revision = u64::from_le_bytes(read_field(&mut payload)?);
        let first_page = read_record(&mut payload)?;
        validate_page_ref(first_page)?;
        Ok(Self {
            asset,
            author_revision,
            first_page,
        })
    }
}

pub(crate) fn page_buffer(project: ProjectId, role: u8, payload_bytes: usize) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(HEADER_BYTES + payload_bytes);
    bytes.extend(PAGE_MAGIC);
    bytes.extend([PAGE_VERSION, role]);
    bytes.extend(project.to_bytes());
    bytes
}

pub(crate) fn page_payload(project: ProjectId, role: u8, mut bytes: &[u8]) -> Result<&[u8]> {
    if !(HEADER_BYTES..=DOCUMENT_PAGE_MAX_BYTES as usize).contains(&bytes.len()) {
        return Err(damaged("document storage page size"));
    }
    if read_field::<4>(&mut bytes)? != PAGE_MAGIC
        || read_field::<2>(&mut bytes)? != [PAGE_VERSION, role]
        || read_field::<16>(&mut bytes)? != project.to_bytes()
    {
        return Err(damaged(
            "document storage page format, role or project mismatch",
        ));
    }
    Ok(bytes)
}

pub(crate) fn validate_page_ref(record: DocumentStorageRecordRef) -> Result<()> {
    record
        .validate(super::MAX_STORED_RECORD_BYTES)
        .map_err(|error| damaged(error.to_string()))
}

pub(crate) fn push_record(bytes: &mut Vec<u8>, record: DocumentStorageRecordRef) {
    bytes.extend(record.segment.as_bytes());
    bytes.extend(record.offset.to_le_bytes());
    bytes.extend(record.length.to_le_bytes());
    bytes.extend(record.digest.as_bytes());
}

pub(crate) fn read_record(bytes: &mut &[u8]) -> Result<DocumentStorageRecordRef> {
    Ok(DocumentStorageRecordRef {
        segment: BlobId::from_bytes(read_field(bytes)?),
        offset: u64::from_le_bytes(read_field(bytes)?),
        length: u32::from_le_bytes(read_field(bytes)?),
        digest: BlobId::from_bytes(read_field(bytes)?),
    })
}

fn read_asset(bytes: &mut &[u8]) -> Result<AssetId> {
    AssetId::from_bytes(read_field(bytes)?).map_err(|_| damaged("invalid directory asset ID"))
}

pub(crate) fn read_field<const N: usize>(bytes: &mut &[u8]) -> Result<[u8; N]> {
    let (field, remainder) = bytes
        .split_first_chunk::<N>()
        .ok_or_else(|| damaged("truncated document storage page"))?;
    *bytes = remainder;
    Ok(*field)
}
