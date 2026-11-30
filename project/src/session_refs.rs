//! Current Session schema 1: immutable raw draft bodies, independently versioned from domain formats.
use crate::publication::ProjectPublisher;
use crate::staging::BorrowedStorage;
use crate::{
    ProjectCommitError, ProjectResourceState, ProjectResourceTombstone, ProjectRevision,
    ProjectWorkingCopy,
};
use cell_storage::AsyncStorage;
use db::{AssetId, AssetPath, BlobId};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct DraftRef {
    domain: String,
    revision: u64,
    blob: BlobId,
    len: u64,
    dirty: bool,
}
#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Retired {
    target: crate::ProjectEntryRef,
    folders: Vec<AssetPath>,
    assets: Vec<AssetId>,
    dependencies: Vec<db::DependencyEdge>,
    entrypoints: BTreeMap<String, AssetId>,
    working_copies: BTreeMap<AssetId, DraftRef>,
}
#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Record {
    schema_version: u32,
    revision: ProjectRevision,
    folders: BTreeSet<AssetPath>,
    tombstones: Vec<Retired>,
    entrypoints: BTreeMap<String, AssetId>,
    working_copies: BTreeMap<AssetId, DraftRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    retained_author: Option<RetainedRootRef>,
}
#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct RetainedRootRef {
    blob: BlobId,
    len: u64,
    session: crate::ProjectEditSessionId,
    seq: u64,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RetainedAuthor {
    pub(crate) catalog: db::ResourceCatalog,
    record: Record,
    pub(crate) session: crate::ProjectEditSessionId,
    pub(crate) seq: u64,
    pub(crate) saved_through: u64,
    pub(crate) undo: Vec<crate::session_recovery::RecoveryHistoryRecord>,
    pub(crate) redo: Vec<crate::session_recovery::RecoveryHistoryRecord>,
    pub(crate) accepted_ids: BTreeSet<crate::ProjectCommandId>,
}
fn references(copies: &BTreeMap<AssetId, ProjectWorkingCopy>) -> BTreeMap<AssetId, DraftRef> {
    copies
        .iter()
        .map(|(id, c)| {
            (
                *id,
                DraftRef {
                    domain: c.domain.clone(),
                    revision: c.revision,
                    blob: BlobId::for_bytes(&c.bytes),
                    len: c.bytes.len() as u64,
                    dirty: c.dirty,
                },
            )
        })
        .collect()
}
fn record(state: &ProjectResourceState, revision: ProjectRevision) -> Record {
    Record {
        schema_version: 1,
        revision,
        retained_author: None,
        folders: state.folders.clone(),
        entrypoints: state.entrypoints.clone(),
        working_copies: references(&state.working_copies),
        tombstones: state
            .tombstones
            .iter()
            .map(|t| Retired {
                target: t.target.clone(),
                folders: t.folders.clone(),
                assets: t.assets.clone(),
                dependencies: t.dependencies.clone(),
                entrypoints: t.entrypoints.clone(),
                working_copies: references(&t.working_copies),
            })
            .collect(),
    }
}
pub(crate) fn matches(
    bytes: &[u8],
    state: &ProjectResourceState,
    revision: ProjectRevision,
) -> Result<bool, ProjectCommitError> {
    let mut stored: Record = serde_json::from_slice(bytes)?;
    stored.retained_author = None;
    Ok(stored == record(state, revision))
}

pub(crate) async fn persist_readable<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    revision: ProjectRevision,
) -> Result<Vec<u8>, ProjectCommitError> {
    persist_with_encoding(storage, state, revision, true).await
}

async fn persist_with_encoding<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    revision: ProjectRevision,
    readable: bool,
) -> Result<Vec<u8>, ProjectCommitError> {
    let publisher = ProjectPublisher::new(BorrowedStorage(storage));
    for copy in state.working_copies.values().chain(
        state
            .tombstones
            .iter()
            .flat_map(|t| t.working_copies.values()),
    ) {
        publisher.store_object(&copy.bytes).await?;
    }
    let record = record(state, revision);
    if readable {
        crate::publication::readable_json_bytes(&record)
    } else {
        Ok(serde_json::to_vec(&record)?)
    }
}

#[cfg(feature = "memory-first-authoring")]
pub(crate) struct RetainedAuthorInput<'a> {
    pub(crate) published: &'a ProjectResourceState,
    pub(crate) author: &'a ProjectResourceState,
    pub(crate) revision: ProjectRevision,
    pub(crate) cursor: crate::ProjectEditCursor,
    pub(crate) saved_through: u64,
    pub(crate) history: &'a db::OperationHistory<crate::ProjectChangeSet>,
    pub(crate) accepted_ids: &'a BTreeSet<crate::ProjectCommandId>,
}

#[cfg(feature = "memory-first-authoring")]
pub(crate) async fn persist_retained<S: AsyncStorage, F: FnOnce(BlobId)>(
    storage: &S,
    input: RetainedAuthorInput<'_>,
    root_before_store: F,
) -> Result<Vec<u8>, ProjectCommitError> {
    let RetainedAuthorInput {
        published,
        author,
        revision,
        cursor: crate::ProjectEditCursor { session, seq },
        saved_through,
        history,
        accepted_ids,
    } = input;
    persist_readable(storage, author, revision).await?;
    let (undo, redo) = history.entries_for_backup();
    let retained = RetainedAuthor {
        catalog: author.catalog.clone(),
        record: record(author, revision),
        session,
        seq,
        saved_through,
        undo: undo
            .iter()
            .map(crate::ProjectChangeSet::recovery_record)
            .collect(),
        redo: redo
            .iter()
            .map(crate::ProjectChangeSet::recovery_record)
            .collect(),
        accepted_ids: accepted_ids.clone(),
    };
    let bytes = crate::publication::readable_json_bytes(&retained)?;
    if bytes.len() > 512 * 1024 * 1024 {
        return Err(error("retained Settings author root exceeds budget"));
    }
    let publisher = ProjectPublisher::new(BorrowedStorage(storage));
    root_before_store(BlobId::for_bytes(&bytes));
    let hash = publisher.store_object(&bytes).await?;
    let mut published_record = record(published, revision);
    published_record.retained_author = Some(RetainedRootRef {
        blob: hash,
        len: bytes.len() as u64,
        session,
        seq,
    });
    crate::publication::readable_json_bytes(&published_record)
}

async fn resolve<S: AsyncStorage>(
    publisher: &ProjectPublisher<S>,
    refs: BTreeMap<AssetId, DraftRef>,
) -> Result<BTreeMap<AssetId, ProjectWorkingCopy>, ProjectCommitError> {
    let mut copies = BTreeMap::new();
    for (id, r) in refs {
        let bytes = publisher.object(r.blob).await?;
        if bytes.len() as u64 != r.len {
            return Err(error("draft length disagrees with object"));
        }
        copies.insert(
            id,
            ProjectWorkingCopy {
                domain: r.domain,
                revision: r.revision,
                bytes: bytes.into(),
                dirty: r.dirty,
            },
        );
    }
    Ok(copies)
}
pub(crate) async fn decode<S: AsyncStorage>(
    storage: &S,
    generation: u64,
    catalog: &[u8],
    session: &[u8],
) -> Result<crate::history::StoredProjectResourceState, ProjectCommitError> {
    let mut record: Record = serde_json::from_slice(session)?;
    let retained_hash = record.retained_author.take();
    if record.schema_version != 1 || record.revision.value() != generation {
        return Err(error("unsupported Session or generation mismatch"));
    }
    let publisher = ProjectPublisher::new(BorrowedStorage(storage));
    let mut tombstones = Vec::new();
    for t in record.tombstones {
        tombstones.push(ProjectResourceTombstone {
            target: t.target,
            folders: t.folders,
            assets: t.assets,
            dependencies: t.dependencies,
            entrypoints: t.entrypoints,
            working_copies: resolve(&publisher, t.working_copies).await?,
        });
    }
    let catalog: db::ResourceCatalog = serde_json::from_slice(catalog)?;
    db::validate_catalog(&catalog).map_err(|e| error(&e.to_string()))?;
    let state = ProjectResourceState {
        catalog,
        folders: record.folders,
        tombstones,
        entrypoints: record.entrypoints,
        working_copies: resolve(&publisher, record.working_copies).await?,
    };
    state.validate().map_err(|e| error(&e.to_string()))?;
    let (state, published_state, retained) = if let Some(reference) = retained_hash {
        let bytes = publisher
            .object_bounded(
                reference.blob,
                reference.len,
                &cell_storage::OperationContext::default().with_budget(512 * 1024 * 1024),
            )
            .await?;
        if bytes.len() > 512 * 1024 * 1024 {
            return Err(error("retained author root budget exceeded"));
        }
        let retained: RetainedAuthor = serde_json::from_slice(&bytes)?;
        if retained.session != reference.session
            || retained.seq != reference.seq
            || retained.catalog.project_id != state.catalog.project_id
            || retained.saved_through > retained.seq
            || retained.record.retained_author.is_some()
            || retained.record.revision.value() != generation
        {
            return Err(error("retained author identity or prefix mismatch"));
        }
        let author_catalog = crate::publication::readable_json_bytes(&retained.catalog)?;
        let author_record = crate::publication::readable_json_bytes(&retained.record)?;
        // The inner record has no retained pointer; one author root, never a chain.
        let author = Box::pin(decode(storage, generation, &author_catalog, &author_record))
            .await?
            .state;
        let unpublished = (author != state
            || retained.seq > retained.saved_through
            || author.has_dirty_author_copies())
        .then_some(state);
        (author, unpublished, Some(retained))
    } else {
        (state, None, None)
    };
    Ok(crate::history::StoredProjectResourceState {
        revision: record.revision,
        state,
        published_state,
        retained,
    })
}

fn error(message: &str) -> ProjectCommitError {
    ProjectCommitError::InvalidPlan(message.into())
}
