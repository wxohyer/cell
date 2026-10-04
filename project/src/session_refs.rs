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
    format_generation: String,
    schema_version: u32,
    revision: ProjectRevision,
    folders: BTreeSet<AssetPath>,
    tombstones: Vec<Retired>,
    entrypoints: BTreeMap<String, AssetId>,
    working_copies: BTreeMap<AssetId, DraftRef>,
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
        format_generation: db::CELL_FORMAT_GENERATION.to_owned(),
        schema_version: 1,
        revision,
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
    Ok(serde_json::from_slice::<Record>(bytes)? == record(state, revision))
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
    let value: serde_json::Value = serde_json::from_slice(session)?;
    let record: Record = serde_json::from_value(value)?;
    if record.schema_version != 1
        || record.format_generation != db::CELL_FORMAT_GENERATION
        || record.revision.value() != generation
    {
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
    Ok(crate::history::StoredProjectResourceState {
        schema_version: 1,
        revision: record.revision,
        state,
    })
}

fn error(message: &str) -> ProjectCommitError {
    ProjectCommitError::InvalidPlan(message.into())
}
