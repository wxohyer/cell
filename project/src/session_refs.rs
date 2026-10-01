//! Session schema 3: immutable raw draft bodies, independently versioned from domain formats.
use crate::publication::{ProjectHead, ProjectPublisher};
use crate::staging::BorrowedStorage;
use crate::{
    ProjectCommitError, ProjectResourceState, ProjectResourceTombstone, ProjectRevision,
    ProjectWorkingCopy,
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_storage::{AsyncStorage, OperationContext, StorageError, StorageScheme, VirtualPath};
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
        schema_version: 3,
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
pub(crate) async fn persist<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    revision: ProjectRevision,
) -> Result<Vec<u8>, ProjectCommitError> {
    persist_with_encoding(storage, state, revision, false).await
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

/// Ordinary publications may use readable JSON; migration barriers retain their recorded encoding.
pub(crate) async fn persist_readable_for_epoch<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    revision: ProjectRevision,
    epoch: u32,
) -> Result<Vec<u8>, ProjectCommitError> {
    if epoch < 4 {
        crate::managed::session_bytes_readable(state, revision)
    } else {
        persist_readable(storage, state, revision).await
    }
}
pub(crate) async fn persist_for_epoch<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    revision: ProjectRevision,
    epoch: u32,
) -> Result<Vec<u8>, ProjectCommitError> {
    if epoch < 4 {
        crate::managed::session_bytes(state, revision)
    } else {
        persist(storage, state, revision).await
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
    if value["schema_version"] == 2 {
        return crate::managed::decode_state(generation, catalog, session);
    }
    let record: Record = serde_json::from_value(value)?;
    if record.schema_version != 3 || record.revision.value() != generation {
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
    let state = ProjectResourceState {
        catalog: serde_json::from_slice(catalog)?,
        folders: record.folders,
        tombstones,
        entrypoints: record.entrypoints,
        working_copies: resolve(&publisher, record.working_copies).await?,
    };
    state.validate().map_err(|e| error(&e.to_string()))?;
    Ok(crate::history::StoredProjectResourceState {
        schema_version: 2,
        revision: record.revision,
        state,
    })
}
const INTENT: &str = ".cell/migrations/draft-refs/intent.json";
#[derive(Serialize, Deserialize)]
struct Upgrade {
    schema_version: u32,
    before: ProjectHead,
    barrier: crate::ProjectCommitId,
    final_id: crate::ProjectCommitId,
    session: BlobId,
    complete: bool,
}
fn path(s: &str) -> Result<VirtualPath, StorageError> {
    VirtualPath::new(StorageScheme::Project, s)
}
fn error(message: &str) -> ProjectCommitError {
    ProjectCommitError::RecoveryRequired {
        path: INTENT.into(),
        message: message.into(),
    }
}
async fn write<S: AsyncStorage>(storage: &S, intent: &Upgrade) -> Result<(), ProjectCommitError> {
    storage
        .write_atomic_async(
            &path(INTENT)?,
            &serde_json::to_vec(intent)?,
            &OperationContext::default(),
        )
        .await?;
    storage.flush_async(StorageScheme::Project).await?;
    Ok(())
}
/// Caller holds the writer lease. Before Head and its objects remain an exact rollback checkpoint.
pub(crate) async fn upgrade<S: AsyncStorage>(storage: &S) -> Result<(), ProjectCommitError> {
    let publisher = ProjectPublisher::new(BorrowedStorage(storage));
    let mut intent: Upgrade = match storage
        .read_async(&path(INTENT)?, &OperationContext::default())
        .await
    {
        Ok(bytes) => {
            let value: Upgrade = serde_json::from_slice(&bytes)?;
            if value.schema_version != 1 {
                return Err(error("unsupported draft migration intent"));
            }
            if value.complete {
                return Ok(());
            }
            value
        }
        Err(StorageError::NotFound(_)) => {
            let Some((head, catalog, session)) = publisher.load_state().await? else {
                return Ok(());
            };
            if head.schema_version >= 4 {
                return Ok(());
            }
            let decoded = decode(storage, head.generation, &catalog, &session).await?;
            let generation = head
                .generation
                .checked_add(2)
                .ok_or_else(|| error("migration generation overflow"))?;
            // Stage and validate references before installing a durable migration intent.
            let next = persist(storage, &decoded.state, ProjectRevision::new(generation)).await?;
            decode(storage, generation, &catalog, &next).await?;
            publisher.store_object(&serde_json::to_vec(&head)?).await?;
            let value = Upgrade {
                schema_version: 1,
                before: head,
                barrier: SystemIdGenerator.generate(),
                final_id: SystemIdGenerator.generate(),
                session: publisher.store_object(&next).await?,
                complete: false,
            };
            write(storage, &value).await?;
            value
        }
        Err(e) => return Err(e.into()),
    };
    let catalog = publisher.object(intent.before.catalog_hash).await?;
    let original = publisher.object(intent.before.session_hash).await?;
    let decoded = decode(storage, intent.before.generation, &catalog, &original).await?;
    let barrier_generation = intent
        .before
        .generation
        .checked_add(1)
        .ok_or_else(|| error("migration overflow"))?;
    let final_generation = barrier_generation
        .checked_add(1)
        .ok_or_else(|| error("migration overflow"))?;
    let next = publisher.object(intent.session).await?;
    if !matches(
        &next,
        &decoded.state,
        ProjectRevision::new(final_generation),
    )? {
        return Err(error("migration image changed"));
    }
    decode(storage, final_generation, &catalog, &next).await?;
    if publisher.head().await? == Some(intent.before.clone()) {
        let barrier = crate::managed::session_bytes(
            &decoded.state,
            ProjectRevision::new(barrier_generation),
        )?;
        let ready = publisher
            .prepare_format_barrier(
                intent.barrier,
                &intent.before,
                barrier_generation,
                &catalog,
                &barrier,
                4,
            )
            .await?;
        publisher.publish(ready).await?;
    }
    let head = publisher
        .head()
        .await?
        .ok_or_else(|| error("migration Head missing"))?;
    if head.commit_id == intent.barrier
        && head.generation == barrier_generation
        && head.schema_version == 4
    {
        let ready = publisher
            .resume_metadata(intent.final_id, &head, final_generation, &catalog, &next)
            .await?;
        publisher.publish(ready).await?;
    }
    let head = publisher
        .head()
        .await?
        .ok_or_else(|| error("migration result missing"))?;
    if head.commit_id != intent.final_id
        || head.schema_version != 4
        || head.generation != final_generation
        || head.catalog_hash != intent.before.catalog_hash
        || head.session_hash != intent.session
    {
        return Err(error("migration Head differs from plan"));
    }
    intent.complete = true;
    write(storage, &intent).await
}

pub(crate) async fn pending<S: AsyncStorage>(storage: &S) -> Result<bool, ProjectCommitError> {
    match storage
        .read_async(&path(INTENT)?, &OperationContext::default())
        .await
    {
        Ok(bytes) => {
            let value: Upgrade = serde_json::from_slice(&bytes)?;
            if value.schema_version != 1 {
                return Err(error("unsupported draft migration intent"));
            }
            Ok(!value.complete)
        }
        Err(StorageError::NotFound(_)) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::CrashStorage;
    use cell_id::SequenceIdGenerator;
    use cell_storage::Storage;
    use std::sync::atomic::Ordering;

    async fn legacy(storage: &CrashStorage) -> (ProjectResourceState, ProjectHead) {
        let mut ids = SequenceIdGenerator::new(500);
        let mut catalog = db::ResourceCatalog::new(ids.generate(), "Draft migration");
        let asset = ids.generate();
        let now = chrono::Utc::now();
        catalog.assets.insert(
            asset,
            db::AssetRecord {
                id: asset,
                kind: db::AssetKind::Binary,
                path: AssetPath::new("sample.bin").unwrap(),
                display_name: "sample".into(),
                tags: Default::default(),
                current_revision: None,
                created_at: now,
                updated_at: now,
            },
        );
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        state.working_copies.insert(
            asset,
            ProjectWorkingCopy {
                domain: "test.bytes".into(),
                revision: 11,
                bytes: vec![131; 4096].into(),
                dirty: true,
            },
        );
        let p = ProjectPublisher::new(BorrowedStorage(storage));
        let ready = p
            .prepare(
                ids.generate(),
                None,
                0,
                &serde_json::to_vec(&state.catalog).unwrap(),
                &crate::managed::session_bytes(&state, ProjectRevision::INITIAL).unwrap(),
                &[],
            )
            .await
            .unwrap();
        let mut head = p.publish(ready).await.unwrap();
        // Exact previous Head 3 / Session 2 shape, including its matching journal.
        head.schema_version = 3;
        let journal_path = path(&format!(
            ".cell/publication/archive/{}.json",
            head.commit_id.as_raw()
        ))
        .unwrap();
        let mut journal: serde_json::Value = serde_json::from_slice(
            &storage
                .read(&journal_path, &OperationContext::default())
                .unwrap(),
        )
        .unwrap();
        journal["after"] = serde_json::to_value(&head).unwrap();
        storage
            .write_atomic(
                &journal_path,
                &serde_json::to_vec(&journal).unwrap(),
                &OperationContext::default(),
            )
            .unwrap();
        storage
            .write_atomic(
                &path(crate::publication::PROJECT_HEAD_PATH).unwrap(),
                &serde_json::to_vec(&head).unwrap(),
                &OperationContext::default(),
            )
            .unwrap();
        (state, head)
    }
    #[test]
    fn compact_pending_draft_barrier_recovers_without_reencoding_its_recorded_objects() {
        pollster::block_on(async {
            for applying in [false, true] {
                let storage = CrashStorage::default();
                let (state, before) = legacy(&storage).await;
                let publisher = ProjectPublisher::new(BorrowedStorage(&storage));
                let mut ids = SequenceIdGenerator::new(7_700_000);
                let next = persist(&storage, &state, ProjectRevision::new(2))
                    .await
                    .unwrap();
                assert!(!next.contains(&b'\n'));
                let intent = Upgrade {
                    schema_version: 1,
                    before: before.clone(),
                    barrier: ids.generate(),
                    final_id: ids.generate(),
                    session: publisher.store_object(&next).await.unwrap(),
                    complete: false,
                };
                write(&storage, &intent).await.unwrap();
                let catalog = publisher.object(before.catalog_hash).await.unwrap();
                let barrier =
                    crate::managed::session_bytes(&state, ProjectRevision::new(1)).unwrap();
                let ready = publisher
                    .prepare_format_barrier(intent.barrier, &before, 1, &catalog, &barrier, 4)
                    .await
                    .unwrap();
                if applying {
                    let target = path(&format!(
                        ".cell/publication/journal/{}.json",
                        ready.0.as_raw()
                    ))
                    .unwrap();
                    let mut journal: serde_json::Value = serde_json::from_slice(
                        &storage.read(&target, &OperationContext::default()).unwrap(),
                    )
                    .unwrap();
                    journal["phase"] = "applying".into();
                    storage
                        .write_atomic(
                            &target,
                            &serde_json::to_vec(&journal).unwrap(),
                            &OperationContext::default(),
                        )
                        .unwrap();
                }
                upgrade(&storage).await.unwrap();
                let head = publisher.head().await.unwrap().unwrap();
                assert_eq!(head.generation, 2);
                assert_eq!(head.catalog_hash, before.catalog_hash);
                assert_eq!(head.session_hash, intent.session);
                assert_eq!(publisher.object(intent.session).await.unwrap(), next);
                assert_eq!(
                    publisher.object(before.catalog_hash).await.unwrap(),
                    catalog
                );
                assert_eq!(crate::managed::load(&storage).await.unwrap().state, state);
            }
        });
    }

    #[test]
    fn readable_session_keeps_author_bytes_in_exact_objects_and_compact_barriers_stable() {
        pollster::block_on(async {
            let storage = CrashStorage::default();
            let (state, _) = legacy(&storage).await;
            let revision = ProjectRevision::new(11);
            let compact = persist_for_epoch(&storage, &state, revision, 4)
                .await
                .unwrap();
            let readable = persist_readable_for_epoch(&storage, &state, revision, 4)
                .await
                .unwrap();
            assert!(readable.contains(&b'\n'));
            assert!(matches(&readable, &state, revision).unwrap());
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&compact).unwrap(),
                serde_json::from_slice::<serde_json::Value>(&readable).unwrap()
            );
            assert!(readable.len() < state.working_copies.values().map(|c| c.bytes.len()).sum());
            for copy in state.working_copies.values() {
                let publisher = ProjectPublisher::new(BorrowedStorage(&storage));
                assert_eq!(
                    publisher
                        .object(BlobId::for_bytes(&copy.bytes))
                        .await
                        .unwrap()
                        .as_slice(),
                    copy.bytes.as_ref()
                );
            }
            let compact_v2 = persist_for_epoch(&storage, &state, revision, 3)
                .await
                .unwrap();
            assert_eq!(
                compact_v2,
                crate::managed::session_bytes(&state, revision).unwrap()
            );
            let readable_v2 = persist_readable_for_epoch(&storage, &state, revision, 3)
                .await
                .unwrap();
            assert!(crate::managed::session_matches(&readable_v2, &state, revision).unwrap());
            let publisher = ProjectPublisher::new(BorrowedStorage(&storage));
            assert_eq!(
                decode(
                    &storage,
                    revision.value(),
                    &serde_json::to_vec(&state.catalog).unwrap(),
                    &readable
                )
                .await
                .unwrap()
                .state,
                state
            );
            assert_eq!(publisher.head().await.unwrap().unwrap().schema_version, 3);
        });
    }

    #[test]
    fn every_draft_upgrade_boundary_recovers_and_preserves_exact_before_image() {
        pollster::block_on(async {
            let mut count = 1;
            let mut fault = 0;
            while fault <= count {
                let storage = CrashStorage::default();
                let (state, before) = legacy(&storage).await;
                storage.writes.store(0, Ordering::SeqCst);
                storage.fail_at.store(fault, Ordering::SeqCst);
                let outcome = crate::managed::open_or_migrate(&storage).await;
                if fault == 0 {
                    outcome.unwrap();
                    count = storage.writes.load(Ordering::SeqCst);
                    assert!(count > 10);
                } else {
                    assert!(outcome.is_err(), "boundary {fault}");
                }
                if pending(&storage).await.unwrap() {
                    assert!(crate::managed::load(&storage).await.is_err());
                }
                storage.fail_at.store(0, Ordering::SeqCst);
                crate::managed::open_or_migrate(&storage)
                    .await
                    .unwrap_or_else(|e| panic!("boundary {fault}: {e}"));
                let loaded = crate::managed::load(&storage).await.unwrap();
                assert_eq!(loaded.state, state);
                assert_eq!(loaded.revision.value(), 2);
                let p = ProjectPublisher::new(BorrowedStorage(&storage));
                assert_eq!(p.head().await.unwrap().unwrap().schema_version, 4);
                let old = p.object(before.session_hash).await.unwrap();
                assert_eq!(
                    crate::managed::decode_state(
                        0,
                        &p.object(before.catalog_hash).await.unwrap(),
                        &old
                    )
                    .unwrap()
                    .state,
                    state
                );
                let (_, _, bytes) = p.load_state().await.unwrap().unwrap();
                assert!(bytes.len() < 2048);
                assert!(!String::from_utf8(bytes).unwrap().contains("\"bytes\""));
                let writes = storage.writes.load(Ordering::SeqCst);
                crate::managed::open_or_migrate(&storage).await.unwrap();
                assert_eq!(storage.writes.load(Ordering::SeqCst), writes);
                fault += 1;
            }
        });
    }
    #[test]
    fn corrupted_draft_is_rejected_and_retired_drafts_roundtrip() {
        pollster::block_on(async {
            let storage = CrashStorage::default();
            let (mut state, _) = legacy(&storage).await;
            let id = *state.working_copies.keys().next().unwrap();
            let copy = state.working_copies.remove(&id).unwrap();
            let asset = state.catalog.assets.remove(&id).unwrap();
            state.catalog.retired_assets.insert(id, asset);
            state.tombstones.push(ProjectResourceTombstone {
                target: crate::ProjectEntryRef::Asset { id },
                folders: vec![],
                assets: vec![id],
                dependencies: vec![],
                entrypoints: Default::default(),
                working_copies: BTreeMap::from([(id, copy.clone())]),
            });
            let bytes = persist(&storage, &state, ProjectRevision::INITIAL)
                .await
                .unwrap();
            let catalog = serde_json::to_vec(&state.catalog).unwrap();
            assert_eq!(
                decode(&storage, 0, &catalog, &bytes).await.unwrap().state,
                state
            );
            let hash = BlobId::for_bytes(&copy.bytes);
            storage
                .write_atomic(
                    &path(&format!(".cell/publication/objects/{}", hash.hex())).unwrap(),
                    b"corrupt",
                    &OperationContext::default(),
                )
                .unwrap();
            assert!(decode(&storage, 0, &catalog, &bytes).await.is_err());
        });
    }
}
