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

#[cfg(all(test, not(target_arch = "wasm32")))]
mod retained_reader_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_storage::{MemoryStorage, Storage};
    use db::{AssetKind, AssetRecord, HistoryLimits};
    struct Fixture {
        store: MemoryStorage,
        public: ProjectResourceState,
        author: ProjectResourceState,
        value: serde_json::Value,
        session: crate::ProjectEditSessionId,
        revision: ProjectRevision,
    }
    async fn fixture() -> Fixture {
        let mut ids = SequenceIdGenerator::new(93_000_000);
        let public = ProjectResourceState::new(
            db::ResourceCatalog::new(ids.generate(), "Retained reader"),
            Default::default(),
        )
        .unwrap();
        let store = MemoryStorage::default();
        let session = crate::ProjectResourceSession::create(
            BorrowedStorage(&store),
            public.clone(),
            crate::ProjectAccessMode::Writable,
            ids.clone(),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        let revision = ProjectRevision::new(session.revision().value() + 1);
        drop(session);
        let mut author = public.clone();
        let asset = ids.generate();
        let now = chrono::Utc::now();
        author.catalog.assets.insert(
            asset,
            AssetRecord {
                id: asset,
                kind: AssetKind::Binary,
                path: AssetPath::new("Blueprints/retained.bin").unwrap(),
                display_name: "retained.bin".into(),
                tags: Default::default(),
                current_revision: None,
                created_at: now,
                updated_at: now,
            },
        );
        author.working_copies.insert(
            asset,
            ProjectWorkingCopy {
                domain: "test.retained".into(),
                revision: 7,
                bytes: b"retained-body".to_vec().into(),
                dirty: true,
            },
        );
        persist_readable(&store, &author, revision).await.unwrap();
        let edit_session = ids.generate();
        let root = RetainedAuthor {
            catalog: author.catalog.clone(),
            record: record(&author, revision),
            session: edit_session,
            seq: 2,
            saved_through: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            accepted_ids: Default::default(),
        };
        Fixture {
            store,
            public,
            author,
            value: serde_json::to_value(root).unwrap(),
            session: edit_session,
            revision,
        }
    }
    async fn envelope(f: &Fixture, value: &serde_json::Value) -> Vec<u8> {
        let bytes = crate::publication::readable_json_bytes(value).unwrap();
        let publisher = ProjectPublisher::new(BorrowedStorage(&f.store));
        let blob = publisher.store_object(&bytes).await.unwrap();
        let mut header = record(&f.public, f.revision);
        header.retained_author = Some(RetainedRootRef {
            blob,
            len: bytes.len() as u64,
            session: f.session,
            seq: 2,
        });
        crate::publication::readable_json_bytes(&header).unwrap()
    }
    async fn read(
        f: &Fixture,
        header: &[u8],
    ) -> Result<crate::history::StoredProjectResourceState, ProjectCommitError> {
        decode(
            &f.store,
            f.revision.value(),
            &crate::publication::readable_json_bytes(&f.public.catalog).unwrap(),
            header,
        )
        .await
    }
    #[test]
    fn retained_reader_current_schema_one_and_default_feature_real_open() {
        pollster::block_on(async {
            let f = fixture().await;
            let header = envelope(&f, &f.value).await;
            let publisher = ProjectPublisher::new(BorrowedStorage(&f.store));
            let before = publisher.head().await.unwrap().unwrap();
            let plan = publisher
                .prepare(
                    cell_id::SystemIdGenerator.generate(),
                    Some(&before),
                    f.revision.value(),
                    &crate::publication::readable_json_bytes(&f.public.catalog).unwrap(),
                    &header,
                    &[],
                )
                .await
                .unwrap();
            publisher.publish(plan).await.unwrap();
            let opened = crate::ProjectResourceSession::open(
                BorrowedStorage(&f.store),
                crate::ProjectAccessMode::ReadOnly,
                SequenceIdGenerator::new(94_000_000),
                HistoryLimits::default(),
            )
            .await
            .unwrap();
            assert_eq!(opened.state(), &f.author);
            assert!(opened.has_unpublished_edits());
            assert_eq!(opened.edit_cursor().session, f.session);
            assert_eq!(opened.edit_cursor().seq, 2);
            assert_eq!(opened.saved_through_seq(), 0);
            let plain =
                crate::publication::readable_json_bytes(&record(&f.public, f.revision)).unwrap();
            assert!(read(&f, &plain).await.unwrap().retained.is_none());
            let mut nullable: serde_json::Value = serde_json::from_slice(&plain).unwrap();
            nullable["retained_author"] = serde_json::Value::Null;
            assert!(
                read(&f, &serde_json::to_vec(&nullable).unwrap())
                    .await
                    .unwrap()
                    .retained
                    .is_none()
            );
        });
    }
    #[test]
    fn retained_reader_rejects_invalid_chained_budget_digest_and_full_identity_without_writes() {
        pollster::block_on(async {
            let f = fixture().await;
            let good = envelope(&f, &f.value).await;
            let head = f
                .store
                .read(
                    &cell_storage::VirtualPath::new(
                        cell_storage::StorageScheme::Project,
                        crate::publication::PROJECT_HEAD_PATH,
                    )
                    .unwrap(),
                    &Default::default(),
                )
                .unwrap();
            for label in [
                "foreign-project",
                "foreign-session",
                "wrong-seq",
                "wrong-generation",
                "unknown-inner-version",
                "missing-inner-version",
                "saved-prefix",
                "chained",
            ] {
                let mut value = f.value.clone();
                match label {
                    "foreign-project" => {
                        value["catalog"]["project_id"] = serde_json::to_value(
                            cell_id::SystemIdGenerator.generate::<db::ProjectId>(),
                        )
                        .unwrap()
                    }
                    "foreign-session" => {
                        value["session"] = serde_json::to_value(
                            cell_id::SystemIdGenerator.generate::<crate::ProjectEditSessionId>(),
                        )
                        .unwrap()
                    }
                    "wrong-seq" => value["seq"] = 3.into(),
                    "wrong-generation" => {
                        value["record"]["revision"] =
                            serde_json::to_value(ProjectRevision::new(f.revision.value() + 1))
                                .unwrap()
                    }
                    "unknown-inner-version" => value["record"]["schema_version"] = 2.into(),
                    "missing-inner-version" => {
                        value["record"]
                            .as_object_mut()
                            .unwrap()
                            .remove("schema_version");
                    }
                    "saved-prefix" => value["saved_through"] = 3.into(),
                    "chained" => {
                        value["record"]["retained_author"] = serde_json::from_slice::<
                            serde_json::Value,
                        >(&good)
                        .unwrap()["retained_author"]
                            .clone()
                    }
                    _ => unreachable!(),
                }
                let image = envelope(&f, &value).await;
                assert!(read(&f, &image).await.is_err(), "accepted {label}");
            }
            for label in [
                "budget",
                "length",
                "unknown-field",
                "malformed",
                "missing-version",
                "unknown-version",
            ] {
                let mut value: serde_json::Value = serde_json::from_slice(&good).unwrap();
                match label {
                    "budget" => value["retained_author"]["len"] = (512u64 * 1024 * 1024 + 1).into(),
                    "length" => value["retained_author"]["len"] = 1.into(),
                    "unknown-field" => value["retained_author"]["extra"] = true.into(),
                    "malformed" => value["retained_author"]["blob"] = "asset:not-a-blob".into(),
                    "missing-version" => {
                        value.as_object_mut().unwrap().remove("schema_version");
                    }
                    "unknown-version" => value["schema_version"] = 2.into(),
                    _ => unreachable!(),
                }
                assert!(
                    read(&f, &serde_json::to_vec(&value).unwrap())
                        .await
                        .is_err(),
                    "accepted {label}"
                );
            }
            let duplicate = String::from_utf8(good.clone()).unwrap().replace(
                "\"retained_author\":",
                "\"retained_author\": null, \"retained_author\":",
            );
            assert!(read(&f, duplicate.as_bytes()).await.is_err());
            let value: serde_json::Value = serde_json::from_slice(&good).unwrap();
            let blob: BlobId =
                serde_json::from_value(value["retained_author"]["blob"].clone()).unwrap();
            let object = cell_storage::VirtualPath::new(
                cell_storage::StorageScheme::Project,
                format!(".cell/publication/objects/{}", blob.hex()),
            )
            .unwrap();
            f.store
                .write_atomic(&object, b"corrupt", &Default::default())
                .unwrap();
            assert!(read(&f, &good).await.is_err());
            f.store.remove(&object).unwrap();
            assert!(read(&f, &good).await.is_err());
            assert_eq!(
                f.store
                    .read(
                        &cell_storage::VirtualPath::new(
                            cell_storage::StorageScheme::Project,
                            crate::publication::PROJECT_HEAD_PATH
                        )
                        .unwrap(),
                        &Default::default()
                    )
                    .unwrap(),
                head
            );
        });
    }
}

/// Rebind the existing Session envelope to the migration publication while
/// preserving the complete author root, Undo/Redo and original command identities.
/// Writes only a fresh immutable retained-author object; the caller installs its
/// returned Session bytes through the migration intent protocol.
pub(crate) async fn migrate_envelope_session<S: AsyncStorage>(
    storage: &S,
    bytes: &[u8],
    old_generation: u64,
    new_generation: u64,
    new_manifest_hash: BlobId,
) -> Result<Vec<u8>, ProjectCommitError> {
    if old_generation.checked_add(1) != Some(new_generation) {
        return Err(ProjectCommitError::InvalidPlan(
            "migration revision must advance once".into(),
        ));
    }
    let mut record: Record = serde_json::from_slice(bytes)?;
    if record.schema_version != 1 || record.revision.value() != old_generation {
        return Err(ProjectCommitError::InvalidPlan(
            "migration Session source mismatch".into(),
        ));
    }
    let revision = ProjectRevision::new(new_generation);
    record.revision = revision;
    if let Some(reference) = record.retained_author.as_mut() {
        let publisher = ProjectPublisher::new(BorrowedStorage(storage));
        let retained_bytes = publisher.object(reference.blob).await?;
        if retained_bytes.len() as u64 != reference.len {
            return Err(ProjectCommitError::InvalidPlan(
                "migration retained author length mismatch".into(),
            ));
        }
        let mut retained: RetainedAuthor = serde_json::from_slice(&retained_bytes)?;
        if retained.session != reference.session
            || retained.seq != reference.seq
            || retained.record.schema_version != 1
            || retained.record.revision.value() != old_generation
            || retained.record.retained_author.is_some()
        {
            return Err(ProjectCommitError::InvalidPlan(
                "migration retained author source mismatch".into(),
            ));
        }
        retained.record.revision = revision;
        retained.catalog.project_manifest_hash = Some(new_manifest_hash);
        let after = crate::publication::readable_json_bytes(&retained)?;
        reference.blob = publisher.store_object(&after).await?;
        reference.len = after.len() as u64;
    }
    crate::publication::readable_json_bytes(&record)
}
