//! Same logical archive cases on real Desktop files and real browser IndexedDB.
//! These sentinels test IO isolation, not author admission, browser-cold or fsync.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator, TypedCellId};
use cell_semantics::{SemanticChange, SemanticDiff, SemanticRef, SemanticValue};
use cell_storage::{
    AsyncStorage, ByteRange, OperationContext, StorageCapabilities, StorageError, StorageFuture,
    StorageMetadata, StorageMutation, StorageScheme, VirtualPath,
};
use chrono::{TimeZone, Utc};
use std::{
    cell::RefCell,
    collections::BTreeSet,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::*;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test_configure!(run_in_browser);

const TASK_ROOT: &str = "/Volumes/App/codex/cell-large-document-p2-p3-20261025";
const HEAD_SENTINEL: &[u8] = b"transport-test-only-head-not-a-project";
const AUTHOR_SENTINEL: &[u8] = b"transport-test-only-author-not-a-session";
fn vp(s: &str) -> VirtualPath {
    s.parse().unwrap()
}
fn object_path(hash: BlobId) -> VirtualPath {
    crate::publication::object_path(hash).unwrap()
}
fn id<T: TypedCellId>(seed: u128) -> T {
    SequenceIdGenerator::new(seed).generate()
}
fn project() -> db::ProjectId {
    id(7_300_001)
}
fn asset() -> AssetId {
    id(7_300_002)
}
fn time() -> chrono::DateTime<Utc> {
    Utc.timestamp_opt(1_700_000_000, 0).unwrap()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Point {
    Read,
    Write,
    Flush,
    Parent,
}
#[derive(Clone, Copy)]
struct Failure {
    point: Point,
    index: usize,
    after: bool,
}
#[derive(Default)]
struct Trace {
    reads: Vec<VirtualPath>,
    writes: Vec<VirtualPath>,
    flushes: usize,
    parents: usize,
    successful_writes: usize,
    written_paths: BTreeSet<VirtualPath>,
    fail: Option<Failure>,
}
impl Trace {
    fn count(&self, point: Point) -> usize {
        match point {
            Point::Read => self.reads.len(),
            Point::Write => self.writes.len(),
            Point::Flush => self.flushes,
            Point::Parent => self.parents,
        }
    }
    fn begin(&mut self, point: Point, path: Option<&VirtualPath>) -> usize {
        match point {
            Point::Read => self.reads.push(path.unwrap().clone()),
            Point::Write => self.writes.push(path.unwrap().clone()),
            Point::Flush => self.flushes += 1,
            Point::Parent => self.parents += 1,
        }
        self.count(point)
    }
    fn check(
        &mut self,
        point: Point,
        index: usize,
        after: bool,
    ) -> std::result::Result<(), StorageError> {
        if self
            .fail
            .is_some_and(|f| f.point == point && f.index == index && f.after == after)
        {
            self.fail = None;
            Err(StorageError::InjectedFailure(
                "transport test before/after awaited delegate",
            ))
        } else {
            Ok(())
        }
    }
}
struct Probe<S> {
    inner: S,
    trace: Rc<RefCell<Trace>>,
}
impl<S> Probe<S> {
    fn new(inner: S, trace: Rc<RefCell<Trace>>) -> Self {
        Self { inner, trace }
    }
    fn arm(&self, point: Point, after: bool) {
        let mut t = self.trace.borrow_mut();
        t.fail = Some(Failure {
            point,
            index: t.count(point) + 1,
            after,
        });
    }
    fn begin(
        &self,
        point: Point,
        path: Option<&VirtualPath>,
    ) -> std::result::Result<usize, StorageError> {
        let mut t = self.trace.borrow_mut();
        let n = t.begin(point, path);
        t.check(point, n, false)?;
        Ok(n)
    }
    fn end(&self, point: Point, n: usize) -> std::result::Result<(), StorageError> {
        self.trace.borrow_mut().check(point, n, true)
    }
}
impl<S: AsyncStorage> AsyncStorage for Probe<S> {
    fn capabilities_async(&self, s: StorageScheme) -> StorageFuture<'_, StorageCapabilities> {
        self.inner.capabilities_async(s)
    }
    fn read_async<'a>(
        &'a self,
        p: &'a VirtualPath,
        c: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>> {
        Box::pin(async move {
            let n = self.begin(Point::Read, Some(p))?;
            let v = self.inner.read_async(p, c).await?;
            self.end(Point::Read, n)?;
            Ok(v)
        })
    }
    fn read_range_async<'a>(
        &'a self,
        p: &'a VirtualPath,
        r: ByteRange,
        c: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>> {
        self.inner.read_range_async(p, r, c)
    }
    fn write_atomic_async<'a>(
        &'a self,
        p: &'a VirtualPath,
        b: &'a [u8],
        c: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let n = self.begin(Point::Write, Some(p))?;
            self.inner.write_atomic_async(p, b, c).await?;
            {
                let mut t = self.trace.borrow_mut();
                t.successful_writes += 1;
                t.written_paths.insert(p.clone());
            }
            self.end(Point::Write, n)
        })
    }
    fn apply_batch_atomic_async<'a>(
        &'a self,
        m: &'a [StorageMutation],
        c: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        self.inner.apply_batch_atomic_async(m, c)
    }
    fn metadata_async<'a>(&'a self, p: &'a VirtualPath) -> StorageFuture<'a, StorageMetadata> {
        self.inner.metadata_async(p)
    }
    fn list_async<'a>(&'a self, p: &'a VirtualPath) -> StorageFuture<'a, Vec<StorageMetadata>> {
        self.inner.list_async(p)
    }
    fn copy_async<'a>(
        &'a self,
        a: &'a VirtualPath,
        b: &'a VirtualPath,
        c: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        self.inner.copy_async(a, b, c)
    }
    fn move_path_async<'a>(
        &'a self,
        a: &'a VirtualPath,
        b: &'a VirtualPath,
        c: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        self.inner.move_path_async(a, b, c)
    }
    fn remove_async<'a>(&'a self, p: &'a VirtualPath) -> StorageFuture<'a, ()> {
        self.inner.remove_async(p)
    }
    fn flush_async(&self, s: StorageScheme) -> StorageFuture<'_, ()> {
        Box::pin(async move {
            let n = self.begin(Point::Flush, None)?;
            self.inner.flush_async(s).await?;
            self.end(Point::Flush, n)
        })
    }
    fn flush_parent_async<'a>(&'a self, p: &'a VirtualPath) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let n = self.begin(Point::Parent, Some(p))?;
            self.inner.flush_parent_async(p).await?;
            self.end(Point::Parent, n)
        })
    }
}
#[cfg(not(target_arch = "wasm32"))]
type Backend = cell_storage::DesktopFsStorage;
#[cfg(target_arch = "wasm32")]
type Backend = cell_storage::WebStorage;
type Publisher = crate::publication::ProjectPublisher<Probe<Backend>>;
struct Fixture {
    publisher: Publisher,
    #[cfg(not(target_arch = "wasm32"))]
    directory: tempfile::TempDir,
    #[cfg(target_arch = "wasm32")]
    database: String,
}
impl Fixture {
    async fn new(case: &str) -> Self {
        let trace = Rc::new(RefCell::new(Trace::default()));
        #[cfg(not(target_arch = "wasm32"))]
        let f = {
            let parent = std::path::Path::new(TASK_ROOT).join("object-io-tests/native");
            std::fs::create_dir_all(&parent).unwrap();
            let directory = tempfile::Builder::new()
                .prefix(case)
                .tempdir_in(parent)
                .unwrap();
            let inner = Backend::builder()
                .mount(StorageScheme::Project, directory.path())
                .build()
                .unwrap();
            println!(
                "transport backend=DesktopFsStorage mount={} reopen=same-process-new-backend",
                directory.path().display()
            );
            Self {
                publisher: crate::publication::ProjectPublisher::new(Probe::new(inner, trace)),
                directory,
            }
        };
        #[cfg(target_arch = "wasm32")]
        let f = {
            let database = format!(
                "cell-p3-record-transport-{case}-{}-{}",
                js_sys::Date::now(),
                js_sys::Math::random()
            );
            let inner = Backend::open(&database).await.unwrap();
            println!(
                "transport backend=IndexedDB database={database} reopen=same-browser-new-connection not-browser-cold"
            );
            Self {
                publisher: crate::publication::ProjectPublisher::new(Probe::new(inner, trace)),
                database,
            }
        };
        for (p, b) in [
            (
                vp(&format!(
                    "project://{}",
                    crate::publication::PROJECT_HEAD_PATH
                )),
                HEAD_SENTINEL,
            ),
            (vp("project://.cell/session.json"), AUTHOR_SENTINEL),
        ] {
            f.publisher
                .storage()
                .write_atomic_async(&p, b, &OperationContext::default())
                .await
                .unwrap();
        }
        f
    }
    async fn reopen(&self) -> Publisher {
        #[cfg(not(target_arch = "wasm32"))]
        let inner = Backend::builder()
            .mount(StorageScheme::Project, self.directory.path())
            .build()
            .unwrap();
        #[cfg(target_arch = "wasm32")]
        let inner = Backend::open(&self.database).await.unwrap();
        crate::publication::ProjectPublisher::new(Probe::new(
            inner,
            self.publisher.storage().trace.clone(),
        ))
    }
    async fn guards(&self) {
        for (p, b) in [
            (
                vp(&format!(
                    "project://{}",
                    crate::publication::PROJECT_HEAD_PATH
                )),
                HEAD_SENTINEL,
            ),
            (vp("project://.cell/session.json"), AUTHOR_SENTINEL),
        ] {
            assert_eq!(
                self.publisher
                    .storage()
                    .inner
                    .read_async(&p, &OperationContext::default())
                    .await
                    .unwrap(),
                b
            );
        }
        assert!(
            self.publisher
                .storage()
                .trace
                .borrow()
                .writes
                .iter()
                .all(
                    |p| p.parent() == object_path(BlobId::for_bytes(b"namespace guard")).parent()
                        || p.path() == crate::publication::PROJECT_HEAD_PATH
                        || p.path() == ".cell/session.json"
                )
        );
    }
    async fn cleanup(&self) {
        self.publisher.storage().trace.borrow_mut().fail = None;
        let paths = self
            .publisher
            .storage()
            .trace
            .borrow()
            .written_paths
            .iter()
            .cloned()
            .collect::<Vec<_>>();
        for p in paths {
            match self.publisher.storage().inner.remove_async(&p).await {
                Ok(()) | Err(StorageError::NotFound(_)) => {}
                Err(e) => panic!("owned-key cleanup failed: {e}"),
            }
            self.publisher
                .storage()
                .inner
                .flush_parent_async(&p)
                .await
                .unwrap();
            assert!(matches!(
                self.publisher.storage().inner.metadata_async(&p).await,
                Err(StorageError::NotFound(_))
            ));
        }
        // Empty task-owned IDB containers are named in output; no broad DB deletion.
    }
}
macro_rules! backend_case {
    ($name:ident,$logic:ident) => {
        #[cfg(not(target_arch = "wasm32"))]
        #[test]
        fn $name() {
            pollster::block_on(async {
                let f = Fixture::new(stringify!($name)).await;
                $logic(&f).await;
                f.guards().await;
                f.cleanup().await;
            });
        }
        #[cfg(target_arch = "wasm32")]
        #[wasm_bindgen_test(async)]
        async fn $name() {
            let f = Fixture::new(stringify!($name)).await;
            $logic(&f).await;
            f.guards().await;
            f.cleanup().await;
        }
    };
}

struct CountedBody {
    bytes: Vec<u8>,
    encodes: Arc<AtomicUsize>,
}
impl crate::ProjectDomainWorkingState for CountedBody {
    fn schema(&self) -> &str {
        "cell.test.transport-observed-working.v1"
    }
    fn encoded_size_upper_bound(&self) -> usize {
        self.bytes.len()
    }
    fn prepare_action(
        &self,
        _: AssetId,
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> std::result::Result<Option<crate::ProjectDomainDeltaResult>, crate::ProjectCommandError>
    {
        panic!("transport must not prepare author actions")
    }
    fn transition(
        &self,
        _: &serde_json::Value,
        _: bool,
    ) -> std::result::Result<Arc<dyn crate::ProjectDomainWorkingState>, crate::ProjectCommandError>
    {
        panic!("transport must not replay author effects")
    }
    fn encode(&self) -> Vec<u8> {
        self.encodes.fetch_add(1, Ordering::SeqCst);
        self.bytes.clone()
    }
    fn referenced_assets(&self) -> &[crate::ProjectDomainAssetReference] {
        &[]
    }
}
fn semantic(text: String) -> ProjectChange {
    ProjectChange::Semantic {
        asset: asset(),
        diff: SemanticDiff {
            changes: vec![SemanticChange::PropertyChanged {
                target: SemanticRef::persistent(
                    "test.transport".parse().unwrap(),
                    *asset().as_raw(),
                ),
                property: "transport.record".parse().unwrap(),
                before: Some(SemanticValue::Text("before".into())),
                after: Some(SemanticValue::Text(text)),
            }],
        },
        before_author_revision: Some(9),
        after_author_revision: Some(10),
    }
}
fn copy(bytes: ProjectDocumentBytes, revision: u64) -> ProjectWorkingCopy {
    ProjectWorkingCopy {
        domain: "opaque.test.body".into(),
        revision,
        bytes,
        dirty: revision % 2 == 1,
    }
}
fn option_matrix(op: ProjectResourceOperation) -> Vec<ProjectResourceOperation> {
    use ProjectResourceOperation::*;
    let mut out = Vec::new();
    for (has_before, has_after) in [(true, true), (false, true), (true, false), (false, false)] {
        let mut next = op.clone();
        match &mut next {
            SetCheckpoint { before, after, .. } => {
                if !has_before {
                    *before = None
                }
                if !has_after {
                    *after = None
                }
            }
            SetProjectMetadata { before, after, .. } => {
                if !has_before {
                    *before = None
                }
                if !has_after {
                    *after = None
                }
            }
            SetAsset { before, after, .. } | SetRetiredAsset { before, after, .. } => {
                if !has_before {
                    *before = None
                }
                if !has_after {
                    *after = None
                }
            }
            SetTombstone { before, after, .. } => {
                if !has_before {
                    *before = None
                }
                if !has_after {
                    *after = None
                }
            }
            SetEntrypoint { before, after, .. } => {
                if !has_before {
                    *before = None
                }
                if !has_after {
                    *after = None
                }
            }
            SetWorkingCopy { before, after, .. } => {
                if !has_before {
                    *before = None
                }
                if !has_after {
                    *after = None
                }
            }
            SetRevisionRecord { before, after, .. } => {
                if !has_before {
                    *before = None
                }
                if !has_after {
                    *after = None
                }
            }
            _ => return vec![op],
        }
        out.push(next);
    }
    out
}
fn packet(
    bytes: Vec<u8>,
    delta: serde_json::Value,
    forward: Vec<ProjectChange>,
    reverse: Vec<ProjectChange>,
) -> (ProjectChangeSet, RecoveryHistoryRecord, Arc<AtomicUsize>) {
    let project = project();
    let a = asset();
    let b: AssetId = id(7_300_003);
    let rev: db::AssetRevisionId = id(7_300_004);
    let checkpoint: db::ProjectCheckpointId = id(7_300_005);
    let encodes = Arc::new(AtomicUsize::new(0));
    let body = ProjectDocumentBytes::from_working_state(Arc::new(CountedBody {
        bytes: bytes.clone(),
        encodes: encodes.clone(),
    }));
    let first = copy(body, 9);
    let second = copy(ProjectDocumentBytes::from(bytes), 10);
    let record = db::AssetRecord {
        id: a,
        kind: db::AssetKind::Binary,
        path: db::AssetPath::new("Assets/Transport.bin").unwrap(),
        display_name: "unchanged raw metadata".into(),
        tags: BTreeSet::from(["tag-one".into(), "tag-two".into()]),
        current_revision: Some(rev),
        created_at: time(),
        updated_at: time(),
    };
    let revision = db::AssetRevision {
        id: rev,
        asset_id: a,
        parent: None,
        author: id(7_300_006),
        created_at: time(),
        message: "unresolved revision".into(),
        blobs: vec![db::BlobReference {
            role: "content".into(),
            blob: BlobId::for_bytes(b"not resolved by transport"),
            len: 12345,
        }],
    };
    let deps = vec![db::DependencyEdge {
        source: a,
        target: b,
        pinned_revision: Some(rev),
        role: "literal/pin".into(),
    }];
    let tomb = crate::ProjectResourceTombstone {
        target: crate::ProjectEntryRef::Asset { id: a },
        folders: vec![db::AssetPath::new("Assets/Retired").unwrap()],
        assets: vec![a, b],
        dependencies: deps.clone(),
        entrypoints: BTreeMap::from([("main".into(), a)]),
        working_copies: BTreeMap::from([(a, first.clone()), (b, second.clone())]),
    };
    let cp = db::ProjectCheckpoint {
        id: checkpoint,
        created_at: time(),
        author: id(7_300_006),
        message: "opaque checkpoint".into(),
        revisions: BTreeMap::from([(a, rev), (b, rev)]),
    };
    let settings = db::ProjectSettingsMetadata {
        description: "s".repeat(16 * 1024),
        author: "transport author".into(),
        version: "1.0".into(),
        icon: "book".into(),
        raytracing_enabled: true,
    };
    let base = vec![
        ProjectResourceOperation::SetCheckpoint {
            id: checkpoint,
            before: Some(Box::new(cp.clone())),
            after: Some(Box::new(cp)),
        },
        ProjectResourceOperation::SetProjectMetadata {
            before_name: "before name".into(),
            after_name: "after name".into(),
            before: Some(settings.clone()),
            after: Some(settings),
        },
        ProjectResourceOperation::SetFolder {
            path: db::AssetPath::new("Assets/ExactFolder").unwrap(),
            before: false,
            after: true,
        },
        ProjectResourceOperation::SetAsset {
            id: a,
            before: Some(Box::new(record.clone())),
            after: Some(Box::new(record.clone())),
        },
        ProjectResourceOperation::SetRetiredAsset {
            id: a,
            before: Some(Box::new(record.clone())),
            after: Some(Box::new(record)),
        },
        ProjectResourceOperation::SetDependencies {
            before: deps.clone(),
            after: deps,
        },
        ProjectResourceOperation::SetTombstone {
            target: tomb.target.clone(),
            before: Some(Box::new(tomb.clone())),
            after: Some(Box::new(tomb)),
        },
        ProjectResourceOperation::SetEntrypoint {
            role: "main".into(),
            before: Some(a),
            after: Some(b),
        },
        ProjectResourceOperation::SetCatalogUpdatedAt {
            before: time(),
            after: time() + chrono::Duration::seconds(7),
        },
        ProjectResourceOperation::SetWorkingCopy {
            asset: a,
            before: Some(Box::new(first)),
            after: Some(Box::new(second)),
        },
        ProjectResourceOperation::ApplyDomainDelta {
            asset: a,
            schema: "opaque.delta.v7".into(),
            before: RecoveryCopyMeta {
                domain: "opaque.test.body".into(),
                revision: 9,
                dirty: true,
            },
            after: RecoveryCopyMeta {
                domain: "opaque.test.body".into(),
                revision: 10,
                dirty: false,
            },
            delta,
            reversed: true,
        },
        ProjectResourceOperation::SetRevisionRecord {
            id: rev,
            before: Some(Box::new(revision.clone())),
            after: Some(Box::new(revision)),
        },
        ProjectResourceOperation::InjectedFailure {
            message: "inert archive data: NEVER RUN".into(),
        },
    ];
    assert_eq!(base.len(), 13);
    assert_eq!(
        base.iter()
            .map(std::mem::discriminant)
            .collect::<std::collections::HashSet<_>>()
            .len(),
        13
    );
    let operations = base.into_iter().flat_map(option_matrix).collect::<Vec<_>>();
    let state = crate::ProjectResourceState::new(
        db::ResourceCatalog::new(project, "transport-only fixture"),
        BTreeMap::new(),
    )
    .unwrap();
    let mut change = ProjectChangeSet::from_states(
        id(7_300_007),
        "exact record label",
        Some("merge.transport".into()),
        &state,
        &state,
        forward.clone(),
        reverse.clone(),
        "project.settings.edit",
        crate::ProjectDependencyImpact {
            affected_assets: vec![a, b],
            blocking_dependents: vec![],
        },
    );
    for op in &operations {
        change.append_operation(op.clone());
    }
    change = change.with_additional_requirements(vec![crate::AuthorizationRequirement::asset(
        &state.catalog,
        "asset.view",
        a,
    )]);
    let declared = BlobId::for_bytes(b"declaration precedence");
    change.staged_objects = Arc::new(BTreeMap::from([(declared, 11)]));
    change = change.with_new_objects(BTreeMap::from([(declared, b"new declaration".to_vec())]));
    change.relation_evidence.objects.insert(declared, 333);
    let expected = RecoveryHistoryRecord {
        id: change.id,
        label: "exact record label".into(),
        merge_key: Some("merge.transport".into()),
        affected_assets: vec![a, b],
        operations,
        forward_changes: forward,
        reverse_changes: reverse,
        capability: "project.settings.edit".into(),
        forward_requirements: change.authorization_requirements(false).to_vec(),
        reverse_requirements: change.authorization_requirements(true).to_vec(),
        objects: BTreeMap::from([(declared, 333)]),
    };
    (change, expected, encodes)
}
fn complete_changes() -> Vec<ProjectChange> {
    let a = asset();
    let target = crate::ProjectEntryRef::Asset { id: a };
    let cp = id(7_300_005);
    let settings = db::ProjectSettings {
        name: "settings before".into(),
        author: "author".into(),
        description: "complete settings Diff".into(),
        version: "1".into(),
        icon: "cube".into(),
        raytracing_enabled: false,
        main: Some(a),
    };
    let mut after = settings.clone();
    after.name = "settings after".into();
    after.raytracing_enabled = true;
    vec![
        ProjectChange::ProjectSettingsChanged {
            before: Box::new(settings),
            after: Box::new(after),
        },
        ProjectChange::EntryCreated {
            entry: Box::new(crate::ProjectEntrySnapshot {
                key: target.clone(),
                parent: Some(crate::ProjectEntryRef::Project { id: project() }),
                display_name: "complete entry".into(),
                relative_path: Some(db::AssetPath::new("Assets/Transport.bin").unwrap()),
                kind: crate::ProjectEntryKind::Asset {
                    asset_kind: db::AssetKind::Binary,
                },
                state: crate::ProjectEntryState::Dirty,
            }),
        },
        ProjectChange::EntryRemoved {
            target: target.clone(),
        },
        ProjectChange::EntryRenamed {
            target: target.clone(),
            before: "literal before".into(),
            after: "literal after".into(),
        },
        ProjectChange::EntryMoved {
            target,
            before_parent: None,
            after_parent: Some(crate::ProjectEntryRef::Project { id: project() }),
        },
        ProjectChange::AssetRevisionChanged {
            asset: a,
            before: None,
            after: Some(id(7_300_004)),
        },
        ProjectChange::AssetDependenciesChanged {
            asset: a,
            before: vec![],
            after: vec![db::DependencyEdge {
                source: a,
                target: id(7_300_003),
                pinned_revision: Some(id(7_300_004)),
                role: "exact Diff edge".into(),
            }],
        },
        semantic("complete original semantic metadata".into()),
        ProjectChange::WorkingCopyChanged {
            asset: a,
            dirty: true,
        },
        ProjectChange::EntrypointChanged {
            role: "main".into(),
            before: Some(a),
            after: None,
        },
        ProjectChange::CheckpointCreated { checkpoint: cp },
        ProjectChange::CheckpointRemoved { checkpoint: cp },
        ProjectChange::SessionStateChanged {
            before: crate::ProjectSessionState::Writable,
            after: crate::ProjectSessionState::Dirty,
        },
    ]
}
fn small_packet() -> (ProjectChangeSet, RecoveryHistoryRecord, Arc<AtomicUsize>) {
    let forward = complete_changes();
    let mut reverse = forward.clone();
    reverse.reverse();
    packet(
        b" {\n\"raw\" : true } \n".to_vec(),
        serde_json::json!({"before":1,"after":2}),
        forward,
        reverse,
    )
}
fn observed_copies(record: &RecoveryHistoryRecord) -> Vec<&ProjectWorkingCopy> {
    let mut out = vec![];
    for op in &record.operations {
        match op {
            ProjectResourceOperation::SetWorkingCopy { before, after, .. } => {
                out.extend(before.iter().chain(after.iter()).map(|v| v.as_ref()))
            }
            ProjectResourceOperation::SetTombstone { before, after, .. } => {
                for tomb in before.iter().chain(after.iter()) {
                    out.extend(tomb.working_copies.values());
                }
            }
            _ => {}
        }
    }
    out
}
fn assert_record(expected: &RecoveryHistoryRecord, got: &ResolvedRecoveryTransportV1) {
    assert_eq!(
        &got.record, expected,
        "entire formal projection and ordered vectors must survive"
    );
    let copies = observed_copies(&got.record);
    assert!(copies.len() > 4);
    assert!(
        copies.iter().all(|c| c.bytes.working_state().is_none()),
        "labels must not recreate typed state"
    );
    assert!(
        copies.iter().all(|c| c.bytes.ptr_eq(&copies[0].bytes)),
        "duplicate body slots must hydrate ONE shared immutable handle"
    );
    let labels = observed_copies(expected)
        .iter()
        .map(|c| c.bytes.working_state().map(|s| s.schema().to_owned()))
        .collect::<Vec<_>>();
    assert_eq!(got.observed_working_schemas, labels);
}
async fn read(
    f: &Fixture,
    root: &RecoveryTransportManifestRefV1,
    limits: TransportLimits,
) -> Result<ResolvedRecoveryTransportV1> {
    io::read(
        &f.publisher,
        project(),
        root,
        limits,
        &OperationContext::default(),
    )
    .await
}
async fn put(
    f: &Fixture,
    plan: &PreparedRecoveryTransportV1,
    barrier: bool,
) -> Result<RecoveryTransportReceiptV1> {
    io::persist(
        &f.publisher,
        plan,
        PersistOptions {
            parent_barrier: barrier,
        },
        &OperationContext::default(),
    )
    .await
}

async fn roundtrip_shared_and_reopened(f: &Fixture) {
    let (change, expected, encodes) = small_packet();
    let frozen = change.freeze_recovery_projection();
    assert_eq!(encodes.load(Ordering::SeqCst), 0, "capture cannot encode");
    let plan = prepare_recovery_transport(&frozen, project(), TransportLimits::default()).unwrap();
    assert_eq!(
        encodes.load(Ordering::SeqCst),
        1,
        "same typed body materializes once"
    );
    assert_eq!(
        plan.manifest.bodies.len(),
        1,
        "distinct wrappers with exact equal bytes dedup"
    );
    assert_eq!(
        plan.objects.len(),
        6,
        "one body plus four distinct data objects and one manifest"
    );
    let writes = f.publisher.storage().trace.borrow().successful_writes;
    let receipt = put(f, &plan, false).await.unwrap();
    assert_eq!(receipt.root, plan.root);
    assert!(!receipt.parent_barrier_completed);
    assert_eq!(receipt.durable_flush, cfg!(not(target_arch = "wasm32")));
    assert_eq!(
        f.publisher.storage().trace.borrow().successful_writes - writes,
        plan.objects.len()
    );
    let first_read = f.publisher.storage().trace.borrow().reads.len();
    let got = read(f, &plan.root, TransportLimits::default())
        .await
        .unwrap();
    assert_eq!(
        f.publisher.storage().trace.borrow().reads[first_read..]
            .iter()
            .filter(|p| **p == object_path(plan.manifest.bodies[0].blob))
            .count(),
        1,
        "each unique body is fetched exactly once before shared hydration"
    );
    assert_record(&expected, &got);
    let writes = f.publisher.storage().trace.borrow().successful_writes;
    put(f, &plan, false).await.unwrap();
    assert_eq!(
        f.publisher.storage().trace.borrow().successful_writes,
        writes,
        "repeat immutable packet performs zero new writes"
    );
    let reopened = f.reopen().await;
    let again = io::read(
        &reopened,
        project(),
        &plan.root,
        TransportLimits::default(),
        &OperationContext::default(),
    )
    .await
    .unwrap();
    assert_record(&expected, &again);
    let barriers = f.publisher.storage().trace.borrow().parents;
    let barrier = put(f, &plan, true).await.unwrap();
    assert!(barrier.parent_barrier_completed);
    assert!(f.publisher.storage().trace.borrow().parents > barriers);
    println!(
        "transport receipt StoredAndReadBack durable_flush={} parent_barrier_completed={} unique_objects={} copies={} not-RecoverySynced not-author-ACK",
        barrier.durable_flush,
        barrier.parent_barrier_completed,
        barrier.usage.unique_objects,
        got.usage.copies
    );
    assert_eq!(encodes.load(Ordering::SeqCst), 1);
}
backend_case!(
    all_thirteen_opaque_variants_shared_body_and_real_reopen,
    roundtrip_shared_and_reopened
);

async fn capture_fork(f: &Fixture) {
    let (mut change, expected, encodes) = small_packet();
    let frozen = change.freeze_recovery_projection();
    change.label.push_str("-caller-COW-fork");
    change.append_operation(ProjectResourceOperation::InjectedFailure {
        message: "fork only inert".into(),
    });
    assert_eq!(
        encodes.load(Ordering::SeqCst),
        0,
        "capture and COW metadata fork must stay lazy"
    );
    assert_eq!(frozen.parts().label, expected.label);
    assert_eq!(frozen.parts().operations.len(), expected.operations.len());
    let plan = prepare_recovery_transport(&frozen, project(), TransportLimits::default()).unwrap();
    put(f, &plan, false).await.unwrap();
    assert_record(
        &expected,
        &read(f, &plan.root, TransportLimits::default())
            .await
            .unwrap(),
    );
    assert_eq!(change.label, "exact record label-caller-COW-fork");
    assert_eq!(change.operations().len(), expected.operations.len() + 1);
}
backend_case!(
    capture_is_lazy_and_frozen_projection_survives_cow_fork,
    capture_fork
);

async fn raw_bodies(f: &Fixture) {
    for (n, bytes) in [
        b" \n{ \"not-canonical\" : 1 }\t".to_vec(),
        vec![0, 255, 128, 0, 10, 13, 42],
        b"CELLOBZ1raw opaque body not a physical envelope".to_vec(),
    ]
    .into_iter()
    .enumerate()
    {
        let (mut change, expected, _) = packet(
            bytes.clone(),
            serde_json::json!({"opaque":n}),
            vec![],
            vec![],
        );
        change.label.push_str(&format!("raw-{n}"));
        let mut expected = expected;
        expected.label = change.label.clone();
        let plan = prepare_recovery_transport(
            &change.freeze_recovery_projection(),
            project(),
            TransportLimits::default(),
        )
        .unwrap();
        put(f, &plan, false).await.unwrap();
        let got = read(f, &plan.root, TransportLimits::default())
            .await
            .unwrap();
        assert_record(&expected, &got);
        assert_eq!(
            observed_copies(&got.record)[0]
                .bytes
                .materialize(bytes.len())
                .unwrap(),
            bytes
        );
    }
}
backend_case!(
    json_binary_and_marker_prefixed_bodies_remain_exact,
    raw_bodies
);

fn changes_sized(bytes: usize) -> Vec<ProjectChange> {
    let empty = vec![semantic(String::new())];
    let overhead = serde_json::to_vec(&empty).unwrap().len();
    let out = vec![semantic("x".repeat(bytes - overhead))];
    assert_eq!(serde_json::to_vec(&out).unwrap().len(), bytes);
    out
}
async fn large_packet(f: &Fixture) {
    let overhead = serde_json::to_vec(&serde_json::json!({"large":""}))
        .unwrap()
        .len();
    let delta = serde_json::json!({"large":"d".repeat(4*1024*1024-overhead)});
    assert_eq!(serde_json::to_vec(&delta).unwrap().len(), 4 * 1024 * 1024);
    let forward = changes_sized(4 * 1024 * 1024);
    let reverse = changes_sized(4 * 1024 * 1024);
    let (change, expected, _) = packet(b"opaque-body".to_vec(), delta, forward, reverse);
    let frozen = change.freeze_recovery_projection();
    let mut too_small = TransportLimits::default();
    too_small.operations_bytes = MIB;
    let writes = f.publisher.storage().trace.borrow().successful_writes;
    assert!(prepare_recovery_transport(&frozen, project(), too_small).is_err());
    assert_eq!(
        f.publisher.storage().trace.borrow().successful_writes,
        writes
    );
    let plan = prepare_recovery_transport(&frozen, project(), TransportLimits::default()).unwrap();
    assert!(plan.manifest.operations.logical_length > 4 * MIB);
    assert!(
        plan.manifest.forward_changes.logical_length + plan.manifest.reverse_changes.logical_length
            > 8 * MIB
    );
    put(f, &plan, false).await.unwrap();
    assert_record(
        &expected,
        &read(f, &plan.root, TransportLimits::default())
            .await
            .unwrap(),
    );
    println!(
        "transport synthetic-size-only delta4MiB pairedchanges8MiB settings16KiB; no domain-capacity admission"
    );
}
backend_case!(
    large_delta_complete_paired_changes_and_settings_are_not_control_limited,
    large_packet
);

async fn aggregate_before_fetch(f: &Fixture) {
    let (change, _, _) = small_packet();
    let plan = prepare_recovery_transport(
        &change.freeze_recovery_projection(),
        project(),
        TransportLimits::default(),
    )
    .unwrap();
    put(f, &plan, false).await.unwrap();
    let inv = plan
        .manifest
        .inventory(&plan.root, TransportLimits::default())
        .unwrap();
    for kind in [0, 1, 2] {
        let mut l = TransportLimits::default();
        match kind {
            0 => l.unique_bytes = plan.root.logical_length + 1,
            1 => l.unique_objects = 5,
            _ => l.staging = inv.u + 4 * inv.l + 2 * inv.j + 65536 - 1,
        }
        let start = f.publisher.storage().trace.borrow().reads.len();
        assert!(read(f, &plan.root, l).await.is_err());
        let reads = f.publisher.storage().trace.borrow().reads[start..].to_vec();
        assert_eq!(
            reads,
            vec![object_path(plan.root.blob)],
            "aggregate must reject after manifest and BEFORE referenced data/body reads"
        );
    }
    let mut l = TransportLimits::default();
    l.work = 1;
    let start = f.publisher.storage().trace.borrow().reads.len();
    assert!(read(f, &plan.root, l).await.is_err());
    assert_eq!(
        f.publisher.storage().trace.borrow().reads.len(),
        start,
        "work reservation precedes first IO"
    );
    let mut l = TransportLimits::default();
    l.copies = 1;
    assert!(read(f, &plan.root, l).await.is_err());
    let mut l = TransportLimits::default();
    l.operations = 1;
    assert!(read(f, &plan.root, l).await.is_err());
}
backend_case!(
    aggregate_and_pass_budgets_reject_before_referenced_fetch,
    aggregate_before_fetch
);

async fn store_manifest(
    f: &Fixture,
    manifest: &RecoveryRecordTransportManifestV1,
) -> RecoveryTransportManifestRefV1 {
    let bytes = serde_json::to_vec(manifest).unwrap();
    let hash = f
        .publisher
        .store_object_bounded(
            &bytes,
            &OperationContext::default().with_budget(bytes.len() as u64),
        )
        .await
        .unwrap();
    RecoveryTransportManifestRefV1 {
        project: manifest.project,
        blob: hash,
        logical_length: bytes.len() as u64,
    }
}
async fn store_manifest_raw(f: &Fixture, bytes: &[u8]) -> RecoveryTransportManifestRefV1 {
    let hash = f
        .publisher
        .store_object_bounded(
            bytes,
            &OperationContext::default().with_budget(bytes.len() as u64),
        )
        .await
        .unwrap();
    RecoveryTransportManifestRefV1 {
        project: project(),
        blob: hash,
        logical_length: bytes.len() as u64,
    }
}
async fn store_operations_raw(
    f: &Fixture,
    plan: &PreparedRecoveryTransportV1,
    bytes: &[u8],
) -> RecoveryTransportManifestRefV1 {
    let hash = f
        .publisher
        .store_object_bounded(
            bytes,
            &OperationContext::default().with_budget(bytes.len() as u64),
        )
        .await
        .unwrap();
    let mut manifest = plan.manifest.clone();
    manifest.operations.blob = hash;
    manifest.operations.logical_length = bytes.len() as u64;
    store_manifest(f, &manifest).await
}
fn replace_once(bytes: &[u8], old: &str, new: &str) -> Vec<u8> {
    let text = std::str::from_utf8(bytes).unwrap();
    assert!(text.contains(old), "expected canonical fixture token {old}");
    text.replacen(old, new, 1).into_bytes()
}
async fn refs_and_canonical_data(f: &Fixture) {
    let (change, _, _) = small_packet();
    let plan = prepare_recovery_transport(
        &change.freeze_recovery_projection(),
        project(),
        TransportLimits::default(),
    )
    .unwrap();
    put(f, &plan, false).await.unwrap();
    for kind in 0..8 {
        let mut m = plan.manifest.clone();
        match kind {
            0 => m.schema_version = 2,
            1 => m.project = id(99_001),
            2 => m.operations.kind = DataKind::ForwardChanges,
            3 => m.bodies.push(m.bodies[0].clone()),
            4 => m.bodies[0].logical_length += 1,
            5 => m.metadata.blob = BlobId::for_bytes(b"missing metadata object"),
            6 => m.operations.logical_length += 1,
            _ => {
                m.forward_changes.blob = m.operations.blob;
                m.forward_changes.logical_length = m.operations.logical_length;
            }
        }
        let mut reference = store_manifest(f, &m).await;
        if kind == 1 {
            reference.project = project();
        } // actual object project mismatch, not only root-ref fast rejection
        assert!(
            read(f, &reference, TransportLimits::default())
                .await
                .is_err(),
            "ref case {kind}"
        );
    }
    let manifest = plan.objects.get(&plan.root.blob).unwrap().bytes().unwrap();
    for bad in [
        replace_once(manifest, "\"publication_cas\"", "\"resource_cas\""),
        replace_once(
            manifest,
            "\"canonical_recovery_projection_v1\"",
            "\"unreviewed_profile\"",
        ),
        replace_once(
            manifest,
            "\"recovery_record_manifest\"",
            "\"recovery_record_data\"",
        ),
    ] {
        let reference = store_manifest_raw(f, &bad).await;
        assert!(
            read(f, &reference, TransportLimits::default())
                .await
                .is_err()
        );
    }
    let operations = plan
        .objects
        .get(&plan.manifest.operations.blob)
        .unwrap()
        .bytes()
        .unwrap();
    let encoded_project = serde_json::to_string(&project()).unwrap();
    let other_project = serde_json::to_string(&id::<db::ProjectId>(99_022)).unwrap();
    let bads = [
        replace_once(
            operations,
            &format!("\"project\":{encoded_project}"),
            &format!("\"project\":{other_project}"),
        ),
        replace_once(
            operations,
            "\"recovery_record_data\"",
            "\"recovery_record_manifest\"",
        ),
        replace_once(
            operations,
            "\"canonical_recovery_projection_v1\"",
            "\"wrong_profile\"",
        ),
        replace_once(operations, "\"body_index\":0", "\"body_index\":999999"),
        replace_once(
            operations,
            "\"role\":\"recovery_record_data\"",
            "\"role\":\"recovery_record_data\",\"role\":\"recovery_record_data\"",
        ),
        replace_once(
            operations,
            "\"role\":\"recovery_record_data\"",
            "\"role\":\"recovery_record_data\",\"unregistered\":true",
        ),
        replace_once(operations, "{\"role\"", "{ \"role\""),
        replace_once(operations, "\"schema_version\":1", "\"schema_version\":2"),
        replace_once(operations, ",\"observed_working_schema\":null", ""),
    ];
    for (n, bytes) in bads.into_iter().enumerate() {
        let reference = store_operations_raw(f, &plan, &bytes).await;
        assert!(
            read(f, &reference, TransportLimits::default())
                .await
                .is_err(),
            "data case {n}"
        );
    }
    let mut wrong = plan.root.clone();
    wrong.project = id(99_009);
    assert!(read(f, &wrong, TransportLimits::default()).await.is_err());
    let mut wrong = plan.root.clone();
    wrong.logical_length += 1;
    assert!(read(f, &wrong, TransportLimits::default()).await.is_err());
    let mut wrong = plan.root.clone();
    wrong.blob = BlobId::for_bytes(b"missing manifest");
    assert!(read(f, &wrong, TransportLimits::default()).await.is_err());
}
backend_case!(
    canonical_data_and_exact_reference_faults_do_not_admit_records,
    refs_and_canonical_data
);

async fn corrupt_existing(f: &Fixture) {
    let (change, _, _) = packet(
        vec![b'x'; 8192],
        serde_json::json!({"before":1,"after":2}),
        vec![],
        vec![],
    );
    let plan = prepare_recovery_transport(
        &change.freeze_recovery_projection(),
        project(),
        TransportLimits::default(),
    )
    .unwrap();
    put(f, &plan, false).await.unwrap();
    let body = &plan.manifest.bodies[0];
    let path = object_path(body.blob);
    let mut physical = f
        .publisher
        .storage()
        .inner
        .read_async(&path, &OperationContext::default())
        .await
        .unwrap();
    assert_eq!(&physical[..8], b"CELLOBZ1");
    let original = physical.clone();
    f.publisher
        .storage()
        .inner
        .write_atomic_async(
            &path,
            b"wrong logical hash under the original path",
            &OperationContext::default(),
        )
        .await
        .unwrap();
    assert!(
        read(f, &plan.root, TransportLimits::default())
            .await
            .is_err()
    );
    assert!(put(f, &plan, false).await.is_err());
    assert_eq!(
        f.publisher
            .storage()
            .inner
            .read_async(&path, &OperationContext::default())
            .await
            .unwrap(),
        b"wrong logical hash under the original path"
    );
    // Restore only this test-owned injected fixture, then probe a separate forged size.
    f.publisher
        .storage()
        .inner
        .write_atomic_async(&path, &original, &OperationContext::default())
        .await
        .unwrap();
    physical[8..16].copy_from_slice(&(512 * MIB + 1).to_le_bytes());
    f.publisher
        .storage()
        .inner
        .write_atomic_async(&path, &physical, &OperationContext::default())
        .await
        .unwrap();
    assert!(
        read(f, &plan.root, TransportLimits::default())
            .await
            .is_err()
    );
    assert!(
        put(f, &plan, false).await.is_err(),
        "corrupt existing immutable bytes must not be replaced"
    );
    assert_eq!(
        f.publisher
            .storage()
            .inner
            .read_async(&path, &OperationContext::default())
            .await
            .unwrap(),
        physical
    );
}
backend_case!(
    corrupt_compressed_existing_body_is_never_overwritten,
    corrupt_existing
);

async fn delegated_failures(f: &Fixture) {
    for (index, (point, after)) in [
        (Point::Write, false),
        (Point::Write, true),
        (Point::Read, false),
        (Point::Read, true),
        (Point::Parent, false),
        (Point::Parent, true),
    ]
    .into_iter()
    .enumerate()
    {
        let (mut change, _, _) = small_packet();
        change.label.push_str(&format!("-fault-{index}"));
        let frozen = change.freeze_recovery_projection();
        let plan =
            prepare_recovery_transport(&frozen, project(), TransportLimits::default()).unwrap();
        let root = plan.root.clone();
        let before_ops = frozen.parts().operations.len();
        let before_label = frozen.parts().label.to_owned();
        f.publisher.storage().arm(point, after);
        assert!(
            put(f, &plan, point == Point::Parent).await.is_err(),
            "fault {point:?}/{after} cannot return completed receipt"
        );
        assert!(
            f.publisher.storage().trace.borrow().fail.is_none(),
            "must actually hit selected delegated boundary"
        );
        assert_eq!(plan.root, root);
        assert_eq!(frozen.parts().operations.len(), before_ops);
        assert_eq!(frozen.parts().label, before_label);
        if point == Point::Write && after {
            let path = f
                .publisher
                .storage()
                .trace
                .borrow()
                .writes
                .last()
                .unwrap()
                .clone();
            let object = plan
                .objects
                .values()
                .find(|o| object_path(o.hash) == path)
                .unwrap();
            let present = f
                .publisher
                .object_bounded(object.hash, object.len, &OperationContext::default())
                .await
                .unwrap();
            assert_eq!(
                present,
                object.bytes().unwrap(),
                "after-delegate error can leave the exact object present"
            );
        }
        // Read-only original-ref probes, never author command/apply/retry or deletion.
        let _ = f
            .publisher
            .object_bounded(root.blob, root.logical_length, &OperationContext::default())
            .await;
        f.guards().await;
    }
}
backend_case!(
    before_after_await_errors_keep_original_plan_without_author_retry,
    delegated_failures
);

fn declaration_only_projection() -> ProjectChangeSet {
    let state = crate::ProjectResourceState::new(
        db::ResourceCatalog::new(project(), "early union admission"),
        BTreeMap::new(),
    )
    .unwrap();
    let mut change = ProjectChangeSet::from_states(
        id(7_400_001),
        "borrowed unresolved declaration tables",
        None,
        &state,
        &state,
        vec![],
        vec![],
        "project.settings.edit",
        crate::ProjectDependencyImpact::default(),
    );
    let hash = |n: usize| BlobId::for_bytes(format!("unresolved declaration {n}").as_bytes());
    change.staged_objects = Arc::new((0..4096).map(|n| (hash(n), 17)).collect());
    change = change.with_new_objects((2048..6144).map(|n| (hash(n), vec![1, 2, 3])).collect());
    change.relation_evidence.objects = (4096..8192).map(|n| (hash(n), 29)).collect();
    assert!(change.operations().is_empty());
    change
}

async fn nonfinite_and_limits(f: &Fixture) {
    let declarations = declaration_only_projection();
    let frozen_declarations = declarations.freeze_recovery_projection();
    // Borrowed parts must not themselves collect a shadow union table.
    assert!(std::ptr::eq(
        frozen_declarations.parts().staged,
        declarations.staged_objects.as_ref()
    ));
    assert!(std::ptr::eq(
        frozen_declarations.parts().new_objects,
        declarations.new_objects().as_ref()
    ));
    assert!(std::ptr::eq(
        frozen_declarations.parts().relation,
        &declarations.relation_evidence.objects
    ));
    assert_eq!(
        frozen_declarations.parts().staged.len()
            + frozen_declarations.parts().new_objects.len()
            + frozen_declarations.parts().relation.len(),
        12_288
    );
    let io_before = {
        let t = f.publisher.storage().trace.borrow();
        (
            t.reads.len(),
            t.writes.len(),
            t.successful_writes,
            t.flushes,
            t.parents,
        )
    };
    for (kind, reason) in [
        (0, "declaration occurrences"),
        (1, "work"),
        (2, "declaration metadata bytes"),
    ] {
        let mut limits = TransportLimits::default();
        match kind {
            0 => limits.items = 1,
            1 => limits.work = 1,
            _ => limits.metadata_bytes = 1,
        }
        // No await between reset, synchronous prepare and observation: Native
        // parallel cases and browser tasks cannot reset this invocation's probe.
        reset_union_construction_probe();
        let result = prepare_recovery_transport(&frozen_declarations, project(), limits);
        assert!(
            matches!(result, Err(TransportError::Budget(actual)) if actual == reason),
            "early gate {kind} must win before union construction"
        );
        assert_eq!(
            union_constructed_entries(),
            0,
            "clone/insert/extend must not begin on early rejection"
        );
        let t = f.publisher.storage().trace.borrow();
        assert_eq!(
            (
                t.reads.len(),
                t.writes.len(),
                t.successful_writes,
                t.flushes,
                t.parents
            ),
            io_before
        );
    }
    // Positive control proves that this probe is on the actual construction
    // path, rather than an unwired counter that always reports zero.
    reset_union_construction_probe();
    let admitted =
        prepare_recovery_transport(&frozen_declarations, project(), TransportLimits::default())
            .unwrap();
    assert_eq!(union_constructed_entries(), 12_288);
    assert!(admitted.manifest.bodies.is_empty());
    assert_eq!(
        admitted.objects.len(),
        5,
        "8192 unresolved declarations are metadata, not 8192 transport CAS objects"
    );
    {
        let t = f.publisher.storage().trace.borrow();
        assert_eq!(
            (
                t.reads.len(),
                t.writes.len(),
                t.successful_writes,
                t.flushes,
                t.parents
            ),
            io_before
        );
    }

    let bad = ProjectChange::Semantic {
        asset: asset(),
        diff: SemanticDiff {
            changes: vec![SemanticChange::PropertyChanged {
                target: SemanticRef::persistent(
                    "test.transport".parse().unwrap(),
                    *asset().as_raw(),
                ),
                property: "transport.nonfinite".parse().unwrap(),
                before: None,
                after: Some(SemanticValue::Number(f64::NAN)),
            }],
        },
        before_author_revision: None,
        after_author_revision: None,
    };
    let (change, _, _) = packet(
        b"raw".to_vec(),
        serde_json::json!({"x":0}),
        vec![bad],
        vec![],
    );
    let writes = f.publisher.storage().trace.borrow().successful_writes;
    assert!(
        prepare_recovery_transport(
            &change.freeze_recovery_projection(),
            project(),
            TransportLimits::default()
        )
        .is_err(),
        "NaN cannot silently serialize as null"
    );
    let (change, _, _) = small_packet();
    let frozen = change.freeze_recovery_projection();
    for kind in 0..5 {
        let mut l = TransportLimits::default();
        match kind {
            0 => l.metadata_bytes = 1,
            1 => l.operations = 1,
            2 => l.copies = 1,
            3 => l.staging = 1,
            _ => l.work = 1,
        }
        assert!(prepare_recovery_transport(&frozen, project(), l).is_err());
    }
    assert_eq!(
        f.publisher.storage().trace.borrow().successful_writes,
        writes
    );
    // Also exercise a valid real backend packet in this cross-platform case.
    let plan = prepare_recovery_transport(&frozen, project(), TransportLimits::default()).unwrap();
    put(f, &plan, false).await.unwrap();
}
backend_case!(
    nonfinite_and_independent_prepare_limits_reject_without_writes,
    nonfinite_and_limits
);

fn nested_json(n: usize) -> serde_json::Value {
    let mut value = serde_json::json!(0);
    for _ in 0..n {
        value = serde_json::json!({"next":value});
    }
    value
}
/// Independent raw container counter: braces inside quoted strings do not count.
fn raw_json_depth(bytes: &[u8]) -> usize {
    let (mut depth, mut max, mut quoted, mut escape) = (0usize, 0usize, false, false);
    for &b in bytes {
        if quoted {
            if escape {
                escape = false
            } else if b == b'\\' {
                escape = true
            } else if b == b'"' {
                quoted = false
            }
            continue;
        }
        match b {
            b'"' => quoted = true,
            b'{' | b'[' => {
                depth += 1;
                max = max.max(depth)
            }
            b'}' | b']' => depth -= 1,
            _ => {}
        }
    }
    assert_eq!(depth, 0);
    assert!(!quoted);
    max
}
fn standalone_delta_wire(delta: &serde_json::Value) -> Vec<u8> {
    let meta = RecoveryCopyMeta {
        domain: "opaque.test.body".into(),
        revision: 1,
        dirty: true,
    };
    let value = RecoveryRecordDataObjectV1 {
        role: DataRole::RecoveryRecordData,
        schema_version: 1,
        project: project(),
        profile: Profile::CanonicalRecoveryProjectionV1,
        data: RecoveryRecordDataV1::Operations {
            operations: vec![TransportOperationV1::ApplyDomainDelta {
                asset: asset(),
                schema: Cow::Borrowed("opaque.delta.v7"),
                before: Cow::Owned(meta.clone()),
                after: Cow::Owned(meta),
                delta: Cow::Borrowed(delta),
                reversed: false,
            }],
        },
    };
    serde_json::to_vec(&value).unwrap()
}
async fn wrapped_depth_boundary(f: &Fixture) {
    let n = (0..128)
        .find(|n| raw_json_depth(&standalone_delta_wire(&nested_json(*n))) == 127)
        .expect("exact typed wire layout must reach declared raw127 boundary");
    let (change, expected, _) = packet(b"deep raw body".to_vec(), nested_json(n), vec![], vec![]);
    let mut limits = TransportLimits::default();
    limits.depth = 127;
    let plan = prepare_recovery_transport(&change.freeze_recovery_projection(), project(), limits)
        .unwrap();
    let operations = plan
        .objects
        .get(&plan.manifest.operations.blob)
        .unwrap()
        .bytes()
        .unwrap();
    assert_eq!(
        raw_json_depth(operations),
        127,
        "all wrapper containers included"
    );
    put(f, &plan, false).await.unwrap();
    assert_record(&expected, &read(f, &plan.root, limits).await.unwrap());
    let beyond = standalone_delta_wire(&nested_json(n + 1));
    assert_eq!(raw_json_depth(&beyond), 128);
    let reference = store_operations_raw(f, &plan, &beyond).await;
    assert!(
        matches!(
            read(f, &reference, limits).await,
            Err(TransportError::Budget(_))
        ),
        "one beyond boundary must fail lexical budget before later unused-body checks"
    );
    let (change, _, _) = packet(
        b"deep raw body".to_vec(),
        nested_json(n + 1),
        vec![],
        vec![],
    );
    assert!(
        prepare_recovery_transport(&change.freeze_recovery_projection(), project(), limits)
            .is_err()
    );
    println!("transport tested raw JSON containers accepted127/rejected128; not unbounded_depth");
}
backend_case!(
    wrapped_data_depth127_and_one_beyond_use_actual_typed_io,
    wrapped_depth_boundary
);
