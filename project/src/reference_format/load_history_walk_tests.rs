//! The iterative traversal still reads and verifies real CAS history entries.
//! The small Settings fixture uses the production reversible operation and
//! identity producer; no cached entry, successful decoder, or reducer is faked.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{PolicyRule, PrincipalContext, SubjectSelector};
use cell_storage::{
    ByteRange, MemoryStorage, OperationContext, Storage, StorageCapabilities, StorageError,
    StorageMetadata, StorageMutation, StorageScheme, VirtualPath,
};
use db::ReversibleOperation;
use std::{
    cell::Cell,
    sync::Mutex,
    task::{Context, Poll, Waker},
};

fn actual_walk_bytes<'a, S: AsyncStorage + 'a, F: Future>(
    _: impl FnOnce(
        &'a mut Images<'a, S>,
        ObjectRef,
        &'a mut Budget,
        &'a mut BTreeSet<BlobId>,
        &'a mut BTreeSet<BlobId>,
    ) -> F,
) -> usize {
    size_of::<F>() + size_of::<Pin<Box<F>>>()
}

#[test]
fn actual_native_history_walk_future_and_frames_fit_original_limits() {
    type Native = crate::project_storage_host::ProjectStorageHost<cell_storage::DesktopFsStorage>;
    let walker_bytes = actual_walk_bytes(walk::<Native>);
    let frame_bytes = size_of::<Frame>();
    let frame_allocation_bytes = MAX_FRAMES as u64 * frame_bytes as u64 + 128;
    println!(
        "HISTORY_WALK_NATIVE walker_bytes={walker_bytes} frame_bytes={frame_bytes} frame_slots={MAX_FRAMES} frame_allocation_bytes={frame_allocation_bytes}"
    );
    assert!(walker_bytes > size_of::<Pin<Box<()>>>());
    assert!(
        walker_bytes <= 32 * 1024,
        "actual Native walker: {walker_bytes}"
    );
    assert_eq!(MAX_FRAMES, 33);
    assert!(frame_bytes > 0);

    // These are two actual independent Vec allocations from one budget. Dropping
    // the first does not refund its paid capacity to the second.
    let mut owner = Budget::cold();
    let mut b = owner
        .take_allowance(
            7,
            11,
            frame_allocation_bytes * 2,
            frame_allocation_bytes * 2,
            frame_allocation_bytes * 2,
        )
        .unwrap();
    for remaining_allocations in [1, 0] {
        let allocated = frames(&mut b).unwrap();
        assert_eq!(allocated.len(), 0);
        assert_eq!(allocated.capacity(), MAX_FRAMES);
        assert_eq!(
            allocated.capacity() as u64 * frame_bytes as u64 + 128,
            frame_allocation_bytes
        );
        drop(allocated);
        let remaining = b.remaining_allowance();
        let expected = remaining_allocations * frame_allocation_bytes;
        assert_eq!(
            (remaining.work, remaining.stage, remaining.resident),
            (expected, expected, expected)
        );
        assert_eq!((remaining.visits, remaining.logical_io), (7, 11));
    }
    assert!(frames(&mut b).is_err());

    for axis in 0..3 {
        let mut allowance = [frame_allocation_bytes; 3];
        allowance[axis] -= 1;
        let mut owner = Budget::cold();
        let mut b = owner
            .take_allowance(0, 0, allowance[0], allowance[1], allowance[2])
            .unwrap();
        let error = frames(&mut b)
            .err()
            .expect("each frame axis must admit first");
        assert_eq!(error.code, crate::ProjectErrorCode::BudgetExceeded);
        assert!(
            error
                .message
                .contains(["object pass work", "staging", "decoded resident"][axis]),
            "axis {axis}: {error:?}"
        );
        let remaining = b.remaining_allowance();
        let actual = [remaining.work, remaining.stage, remaining.resident];
        for index in 0..3 {
            assert_eq!(
                actual[index],
                if index < axis { 0 } else { allowance[index] }
            );
        }
    }
}

struct SmallFuture(u64);
impl Future for SmallFuture {
    type Output = u64;
    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<u64> {
        Poll::Ready(self.0)
    }
}
struct OversizedFuture([u8; 32768]);
impl Future for OversizedFuture {
    type Output = u8;
    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<u8> {
        Poll::Ready(self.0[0])
    }
}

#[test]
fn history_inline_leaf_future_preserves_work_stage_admission_and_shared_resident() {
    let bytes = (size_of::<SmallFuture>() + size_of::<Pin<Box<SmallFuture>>>()) as u64;
    let calls = Cell::new(0);
    let mut b = Budget::cold();
    let before = b.remaining_allowance();
    let rejected = inline_entry_future(&mut b, |_| {
        calls.set(calls.get() + 1);
        OversizedFuture([0; 32768])
    });
    let error = rejected
        .err()
        .expect("the original 32 KiB child gate remains");
    assert!(error.message.contains("cold state future container limit"));
    assert_eq!(calls.get(), 0);
    let after = b.remaining_allowance();
    assert_eq!(
        (
            before.work,
            before.stage,
            before.resident,
            before.visits,
            before.logical_io
        ),
        (
            after.work,
            after.stage,
            after.resident,
            after.visits,
            after.logical_io
        )
    );

    for axis in 0..2 {
        let mut allowance = [bytes; 2];
        allowance[axis] -= 1;
        let mut owner = Budget::cold();
        let mut b = owner
            .take_allowance(0, 0, allowance[0], allowance[1], 0)
            .unwrap();
        let calls = Cell::new(0);
        let rejected = inline_entry_future(&mut b, |_| {
            calls.set(calls.get() + 1);
            SmallFuture(73)
        });
        let error = rejected
            .err()
            .expect("factory must wait for both original axes");
        assert!(
            error
                .message
                .contains(["object pass work", "staging"][axis])
        );
        assert_eq!(calls.get(), 0);
        let remaining = b.remaining_allowance();
        assert_eq!(remaining.work, if axis == 0 { bytes - 1 } else { 0 });
        assert_eq!(remaining.stage, allowance[1]);
        assert_eq!(remaining.resident, 0);
    }

    // The caller already owns the complete walker Future storage. Each inline
    // leaf still pays its old W/S, including Pin<Box> size, with no new Box/R.
    let mut owner = Budget::cold();
    let mut b = owner
        .take_allowance(7, 11, bytes * 2, bytes * 2, 0)
        .unwrap();
    let calls = Cell::new(0);
    for expected_calls in 1..=2 {
        let future = inline_entry_future(&mut b, |_| {
            calls.set(calls.get() + 1);
            SmallFuture(73)
        })
        .unwrap();
        assert_eq!(calls.get(), expected_calls);
        let mut future = std::pin::pin!(future);
        assert_eq!(
            future
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop())),
            Poll::Ready(73)
        );
        let remaining = b.remaining_allowance();
        let expected = bytes * (2 - expected_calls as u64);
        assert_eq!(
            (remaining.work, remaining.stage, remaining.resident),
            (expected, expected, 0)
        );
        assert_eq!((remaining.visits, remaining.logical_io), (7, 11));
    }
}

#[derive(Clone)]
struct Node {
    reference: ObjectRef,
    count: u64,
    charge: u64,
    height: u32,
}
struct Fixture {
    storage: MemoryStorage,
    project: db::ProjectId,
    publication: ObjectRef,
    states: Vec<ProjectResourceState>,
    changes: Vec<crate::ProjectChangeSet>,
    wires: Vec<Entry>,
    entries: Vec<ObjectRef>,
    leaves: Vec<Node>,
}
impl Fixture {
    async fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(0x4849_5354_5750);
        let project = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = db::ResourceCatalog::new(project, "walk 0");
        for capability in ["project.view", "project.settings.edit"] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    db::project_scope(&catalog).unwrap(),
                    cell_permission::Effect::Allow,
                ))
                .unwrap();
        }
        let mut state = ProjectResourceState::new(catalog, BTreeMap::new()).unwrap();
        state.catalog.project_metadata = Some(crate::settings::current_settings(&state).metadata());
        state.validate().unwrap();
        let mut states = vec![state.clone()];
        let storage = MemoryStorage::default();
        let mut objects = ObjectBatch::default();
        let mut b = Budget::cold();
        let folders = objects
            .put(
                project,
                Role::Folders,
                &Folders { paths: Vec::new() },
                &mut b,
            )
            .unwrap();
        let archive = objects
            .put(
                project,
                Role::ResourceArchive,
                &ResourceArchive {
                    entries: Vec::new(),
                },
                &mut b,
            )
            .unwrap();
        let initial_catalog = objects
            .put(project, Role::Catalog, &state.catalog, &mut b)
            .unwrap();
        let initial_settings = objects
            .put(
                project,
                Role::Settings,
                &crate::settings::current_settings(&state),
                &mut b,
            )
            .unwrap();
        let publication = objects
            .put(
                project,
                Role::PublishedCommit,
                &PublishedCommit {
                    archive: archive.clone(),
                    folders: Some(folders.clone()),
                    parent: None,
                    publication_generation: 1,
                    catalog: initial_catalog,
                    settings: initial_settings,
                    owners: IndexRoot {
                        tree: None,
                        count: 0,
                    },
                    principal: principal.clone(),
                    at: state.catalog.created_at,
                },
                &mut b,
            )
            .unwrap();
        let session = ids.generate();
        let mut changes = Vec::new();
        let mut wires = Vec::new();
        let mut entries = Vec::new();
        let mut leaves = Vec::new();
        for step in 0..4 {
            let before = objects
                .put(
                    project,
                    Role::Settings,
                    &crate::settings::current_settings(&state),
                    &mut b,
                )
                .unwrap();
            let before_catalog = objects
                .put(project, Role::Catalog, &state.catalog, &mut b)
                .unwrap();
            let mut settings = crate::settings::current_settings(&state);
            settings.name = format!("walk {}", step + 1);
            let request = crate::ProjectSessionEditRequest {
                expected: crate::ProjectEditCursor { session, seq: step },
                command: crate::ProjectCommandRequest {
                    command_id: ids.generate(),
                    expected_revision: crate::ProjectRevision::INITIAL,
                    principal: principal.clone(),
                    label: format!("walk settings {step}"),
                    merge_key: None,
                    dry_run: false,
                    command: crate::ProjectCommand::UpdateProjectSettings {
                        settings: settings.clone(),
                        expected_manifest: before.digest,
                    },
                },
            };
            let id =
                crate::history::reference_settings::logical_id(project, &request, &before, &mut b)
                    .unwrap();
            let change =
                crate::settings::settings_change(&state, &settings, id, &request.command.label)
                    .unwrap();
            let candidate = crate::settings::settings_candidate(&state, &settings).unwrap();
            let after = objects
                .put(project, Role::Settings, &settings, &mut b)
                .unwrap();
            let after_catalog = objects
                .put(project, Role::Catalog, &candidate.catalog, &mut b)
                .unwrap();
            let effect = Effect::Settings {
                before_archive: archive.clone(),
                before_folders: folders.clone(),
                before_catalog,
                after_catalog,
                before,
                after,
                forward_diff: objects
                    .put(project, Role::Diff, &change.forward_changes(), &mut b)
                    .unwrap(),
                reverse_diff: objects
                    .put(project, Role::Diff, &change.reverse_changes(), &mut b)
                    .unwrap(),
            };
            let producer = crate::entry_origin::EntryProducer::from_validated_request(
                project,
                &request.command,
                crate::entry_origin::ProducerKind::SessionCommand,
                Some(request.expected.into()),
            );
            let change = change.with_fresh_entry_producer(producer).unwrap();
            let request_ref = objects
                .put(
                    project,
                    Role::Request,
                    &RequestDataBorrowed::Author { value: &request },
                    &mut b,
                )
                .unwrap();
            let wire = Entry {
                logical_id: change.id,
                label: change.label.clone(),
                origin: Origin::Single {
                    request: request_ref.clone(),
                },
                effect: objects.put(project, Role::Effect, &effect, &mut b).unwrap(),
                forward_requirements: change.authorization_requirements(false).to_vec(),
                reverse_requirements: change.authorization_requirements(true).to_vec(),
                charge: change.estimated_bytes() as u64,
            };
            let entry = objects
                .put(project, Role::HistoryEntry, &wire, &mut b)
                .unwrap();
            let leaf = objects
                .put(
                    project,
                    Role::HistoryNode,
                    &HistoryNode::Leaf {
                        entry: entry.clone(),
                    },
                    &mut b,
                )
                .unwrap();
            changes.push(change.with_reference_entry(history::StoredEntry {
                reference: entry.clone(),
                effect,
                request: request_ref,
            }));
            leaves.push(Node {
                reference: leaf,
                count: 1,
                charge: wire.charge,
                height: 1,
            });
            entries.push(entry);
            wires.push(wire);
            state = candidate;
            states.push(state.clone());
        }
        objects.persist(&storage, &mut b).await.unwrap();
        Self {
            storage,
            project,
            publication,
            states,
            changes,
            wires,
            entries,
            leaves,
        }
    }
    async fn put<T: serde::Serialize>(&self, role: Role, value: &T) -> ObjectRef {
        let mut objects = ObjectBatch::default();
        let mut b = Budget::cold();
        let reference = objects.put(self.project, role, value, &mut b).unwrap();
        objects.persist(&self.storage, &mut b).await.unwrap();
        reference
    }
    async fn branch(&self, left: &Node, right: &Node) -> Node {
        let count = left.count + right.count;
        let charge = left.charge + right.charge;
        let height = 1 + left.height.max(right.height);
        let reference = self
            .put(
                Role::HistoryNode,
                &HistoryNode::Branch {
                    left: left.reference.clone(),
                    right: right.reference.clone(),
                    count,
                    charge,
                    height,
                },
            )
            .await;
        Node {
            reference,
            count,
            charge,
            height,
        }
    }
    fn root(&self, undo: Option<&Node>, redo: Option<&Node>) -> HistoryRoot {
        HistoryRoot {
            undo: undo.map(|n| n.reference.clone()),
            redo: redo.map(|n| n.reference.clone()),
            undo_count: undo.map_or(0, |n| n.count),
            redo_count: redo.map_or(0, |n| n.count),
            charged_bytes: undo.map_or(0, |n| n.charge) + redo.map_or(0, |n| n.charge),
            publication_context: self.publication.clone(),
        }
    }
    fn images<'a, S: AsyncStorage>(&'a self, storage: &'a S) -> Images<'a, S> {
        Images {
            storage,
            project: self.project,
            state: &self.states[3],
            domains: &[],
            index: None,
            warm_images: None,
            catalogs: Some(cold_catalog::ColdCatalogs::default()),
            resolved: BTreeMap::new(),
            exact: BTreeMap::new(),
            saved: BTreeMap::new(),
            ledger: ObjectBatch::default(),
            retained_images: BTreeMap::new(),
            retained_canonical_bytes: 0,
            causes: Default::default(),
            entry_reuse: None,
            pin_capture: None,
            descriptor_roots: Default::default(),
            transition_scope: None,
            diff_source: None,
        }
    }
}

/// Record physical reads, then delegate every byte and metadata operation to
/// real MemoryStorage. Filtering is solely for comparing the history DFS order.
struct Reads<'a> {
    inner: &'a MemoryStorage,
    reads: Mutex<Vec<VirtualPath>>,
}
impl<'a> Reads<'a> {
    fn new(inner: &'a MemoryStorage) -> Self {
        Self {
            inner,
            reads: Mutex::new(Vec::new()),
        }
    }
    fn selected(&self, refs: &[ObjectRef]) -> Vec<BlobId> {
        let paths: BTreeMap<_, _> = refs
            .iter()
            .map(|r| {
                (
                    crate::publication::resource_object_path(r.digest).unwrap(),
                    r.digest,
                )
            })
            .collect();
        self.reads
            .lock()
            .unwrap()
            .iter()
            .filter_map(|p| paths.get(p).copied())
            .collect()
    }
}
impl Storage for Reads<'_> {
    fn capabilities(
        &self,
        scheme: StorageScheme,
    ) -> std::result::Result<StorageCapabilities, StorageError> {
        self.inner.capabilities(scheme)
    }
    fn read(
        &self,
        path: &VirtualPath,
        context: &OperationContext,
    ) -> std::result::Result<Vec<u8>, StorageError> {
        self.reads.lock().unwrap().push(path.clone());
        self.inner.read(path, context)
    }
    fn read_range(
        &self,
        path: &VirtualPath,
        range: ByteRange,
        context: &OperationContext,
    ) -> std::result::Result<Vec<u8>, StorageError> {
        self.reads.lock().unwrap().push(path.clone());
        self.inner.read_range(path, range, context)
    }
    fn write_atomic(
        &self,
        path: &VirtualPath,
        bytes: &[u8],
        context: &OperationContext,
    ) -> std::result::Result<(), StorageError> {
        self.inner.write_atomic(path, bytes, context)
    }
    fn apply_batch_atomic(
        &self,
        mutations: &[StorageMutation],
        context: &OperationContext,
    ) -> std::result::Result<(), StorageError> {
        self.inner.apply_batch_atomic(mutations, context)
    }
    fn metadata(&self, path: &VirtualPath) -> std::result::Result<StorageMetadata, StorageError> {
        self.inner.metadata(path)
    }
    fn list(&self, path: &VirtualPath) -> std::result::Result<Vec<StorageMetadata>, StorageError> {
        self.inner.list(path)
    }
    fn copy(
        &self,
        from: &VirtualPath,
        to: &VirtualPath,
        context: &OperationContext,
    ) -> std::result::Result<(), StorageError> {
        self.inner.copy(from, to, context)
    }
    fn move_path(
        &self,
        from: &VirtualPath,
        to: &VirtualPath,
        context: &OperationContext,
    ) -> std::result::Result<(), StorageError> {
        self.inner.move_path(from, to, context)
    }
    fn remove(&self, path: &VirtualPath) -> std::result::Result<(), StorageError> {
        self.inner.remove(path)
    }
    fn flush(&self, scheme: StorageScheme) -> std::result::Result<(), StorageError> {
        self.inner.flush(scheme)
    }
    fn flush_parent(&self, path: &VirtualPath) -> std::result::Result<(), StorageError> {
        self.inner.flush_parent(path)
    }
}

fn assert_state(actual: &ProjectResourceState, expected: &ProjectResourceState) {
    assert_eq!(actual.catalog, expected.catalog);
    assert_eq!(actual.folders, expected.folders);
    assert_eq!(actual.tombstones, expected.tombstones);
    assert_eq!(actual.entrypoints, expected.entrypoints);
    assert_eq!(actual.working_copies, expected.working_copies);
}

#[test]
fn history_walk_real_cas_preserves_postorder_totals_and_undo_redo_read_order() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let right = f.branch(&f.leaves[1], &f.leaves[2]).await;
        let undo = f.branch(&f.leaves[0], &right).await;
        let root = f
            .put(Role::HistoryRoot, &f.root(Some(&undo), Some(&f.leaves[3])))
            .await;
        let reads = Reads::new(&f.storage);
        let mut images = f.images(&reads);
        let mut history = super::super::load_history(
            &mut images,
            &root,
            &f.publication,
            db::HistoryLimits::default(),
            &mut Budget::cold(),
        )
        .await
        .unwrap();
        let expected_order = vec![
            root.clone(),
            undo.reference.clone(),
            f.leaves[0].reference.clone(),
            f.entries[0].clone(),
            right.reference.clone(),
            f.leaves[1].reference.clone(),
            f.entries[1].clone(),
            f.leaves[2].reference.clone(),
            f.entries[2].clone(),
            f.leaves[3].reference.clone(),
            f.entries[3].clone(),
        ];
        assert_eq!(
            reads.selected(&expected_order),
            expected_order.iter().map(|r| r.digest).collect::<Vec<_>>()
        );
        assert_eq!((history.undo_len(), history.redo_len()), (3, 1));
        for (actual, expected) in history
            .iter_undo()
            .chain(history.iter_redo())
            .zip(&f.changes)
        {
            assert_eq!(actual.id, expected.id);
            assert_eq!(
                actual.reference_entry().unwrap().reference,
                expected.reference_entry().unwrap().reference
            );
            assert_eq!(actual.forward_changes(), expected.forward_changes());
            assert_eq!(actual.reverse_changes(), expected.reverse_changes());
            assert_eq!(
                actual.authorization_requirements(false),
                expected.authorization_requirements(false)
            );
            assert_eq!(
                actual.authorization_requirements(true),
                expected.authorization_requirements(true)
            );
            assert_eq!(actual.estimated_bytes(), expected.estimated_bytes());
        }
        // The official projector must recover the identical complete CAS root,
        // including left/right tree shape, counts, charges, and publication Ref.
        let projected = history::HistoryProjection::default()
            .project(
                &history,
                f.project,
                f.publication.clone(),
                &mut ObjectBatch::default(),
                &mut Budget::cold(),
            )
            .unwrap();
        assert_eq!(projected, root);

        let mut state = f.states[3].clone();
        for index in (0..3).rev() {
            assert!(history.undo(&mut state).unwrap());
            assert_state(&state, &f.states[index]);
        }
        assert!(!history.undo(&mut state).unwrap());
        for index in 1..=4 {
            assert!(history.redo(&mut state).unwrap());
            assert_state(&state, &f.states[index]);
        }
        assert!(!history.redo(&mut state).unwrap());
    });
}

async fn rejects(
    f: &Fixture,
    root: HistoryRoot,
    extra: &[ObjectRef],
    expected_tail: &[ObjectRef],
    expected_error: &str,
    limits: db::HistoryLimits,
) {
    let root = f.put(Role::HistoryRoot, &root).await;
    let reads = Reads::new(&f.storage);
    let mut images = f.images(&reads);
    let error = super::super::load_history(
        &mut images,
        &root,
        &f.publication,
        limits,
        &mut Budget::cold(),
    )
    .await
    .err()
    .expect("malformed real CAS history must reject");
    assert!(
        error.message.contains(expected_error),
        "expected {expected_error}: {error:?}"
    );
    let mut tracked = vec![root.clone()];
    tracked.extend(f.leaves.iter().map(|n| n.reference.clone()));
    tracked.extend(f.entries.iter().cloned());
    tracked.extend_from_slice(extra);
    let expected: Vec<_> = std::iter::once(root.digest)
        .chain(expected_tail.iter().map(|r| r.digest))
        .collect();
    assert_eq!(
        reads.selected(&tracked),
        expected,
        "read order for {expected_error}"
    );
}

#[test]
fn history_walk_real_cas_rejects_duplicate_depth_shape_and_charge_faults() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let limits = db::HistoryLimits::default();
        let a = &f.leaves[0];
        let b = &f.leaves[1];
        let pair = f.branch(a, b).await;
        let pair_tail = vec![
            pair.reference.clone(),
            a.reference.clone(),
            f.entries[0].clone(),
            b.reference.clone(),
            f.entries[1].clone(),
        ];

        // A real content-addressed self-cycle cannot be manufactured without a
        // hash preimage. Repeated child and cross-root aliases exercise the same
        // shared visited-node guard without bypassing CAS identity validation.
        let repeated = f.branch(a, a).await;
        rejects(
            &f,
            f.root(Some(&repeated), None),
            &[repeated.reference.clone()],
            &[
                repeated.reference.clone(),
                a.reference.clone(),
                f.entries[0].clone(),
            ],
            "history node cycle/repeated child/depth",
            limits,
        )
        .await;
        rejects(
            &f,
            f.root(Some(a), Some(a)),
            &[],
            &[a.reference.clone(), f.entries[0].clone()],
            "history node cycle/repeated child/depth",
            limits,
        )
        .await;

        // Identical Leaf payloads would have the same node digest and hit the
        // node guard first. Change a fixed Ref field while keeping Entry digest,
        // so the distinct real node must hit the Entry guard before Ref/read.
        let mut aliased_entry = f.entries[0].clone();
        aliased_entry.length += 1;
        let alias_ref = f
            .put(
                Role::HistoryNode,
                &HistoryNode::Leaf {
                    entry: aliased_entry,
                },
            )
            .await;
        assert_ne!(alias_ref.digest, a.reference.digest);
        let alias = Node {
            reference: alias_ref,
            count: 1,
            charge: a.charge,
            height: 1,
        };
        let duplicate_entry = f.branch(a, &alias).await;
        rejects(
            &f,
            f.root(Some(&duplicate_entry), None),
            &[duplicate_entry.reference.clone(), alias.reference.clone()],
            &[
                duplicate_entry.reference.clone(),
                a.reference.clone(),
                f.entries[0].clone(),
                alias.reference.clone(),
            ],
            "duplicate active immutable entry",
            limits,
        )
        .await;
        rejects(
            &f,
            f.root(Some(a), Some(&alias)),
            &[alias.reference.clone()],
            &[
                a.reference.clone(),
                f.entries[0].clone(),
                alias.reference.clone(),
            ],
            "duplicate active immutable entry",
            limits,
        )
        .await;

        // All branch metadata is checked only after both complete children.
        for (count, charge, height, message) in [
            (2, a.charge + b.charge, 3, "history AVL heights"),
            (3, a.charge + b.charge, 2, "history subtree count/charge"),
            (
                2,
                a.charge + b.charge + 1,
                2,
                "history subtree count/charge",
            ),
        ] {
            let reference = f
                .put(
                    Role::HistoryNode,
                    &HistoryNode::Branch {
                        left: a.reference.clone(),
                        right: b.reference.clone(),
                        count,
                        charge,
                        height,
                    },
                )
                .await;
            let bad = Node {
                reference,
                count,
                charge,
                height,
            };
            rejects(
                &f,
                f.root(Some(&bad), None),
                &[bad.reference.clone()],
                &[
                    bad.reference.clone(),
                    a.reference.clone(),
                    f.entries[0].clone(),
                    b.reference.clone(),
                    f.entries[1].clone(),
                ],
                message,
                limits,
            )
            .await;
        }
        let middle = f.branch(&f.leaves[1], &f.leaves[2]).await;
        let tall = f.branch(&middle, &f.leaves[3]).await;
        let unbalanced = f.branch(a, &tall).await;
        rejects(
            &f,
            f.root(Some(&unbalanced), None),
            &[
                unbalanced.reference.clone(),
                tall.reference.clone(),
                middle.reference.clone(),
            ],
            &[
                unbalanced.reference.clone(),
                a.reference.clone(),
                f.entries[0].clone(),
                tall.reference.clone(),
                middle.reference.clone(),
                b.reference.clone(),
                f.entries[1].clone(),
                f.leaves[2].reference.clone(),
                f.entries[2].clone(),
                f.leaves[3].reference.clone(),
                f.entries[3].clone(),
            ],
            "history AVL heights",
            limits,
        )
        .await;

        // Charge is re-derived by the unchanged real Settings entry loader. A
        // left-leaf failure must prevent any read of the right sibling.
        let mut wire = f.wires[0].clone();
        wire.charge += 1;
        let bad_entry = f.put(Role::HistoryEntry, &wire).await;
        let bad_leaf = Node {
            reference: f
                .put(
                    Role::HistoryNode,
                    &HistoryNode::Leaf {
                        entry: bad_entry.clone(),
                    },
                )
                .await,
            count: 1,
            charge: wire.charge,
            height: 1,
        };
        let bad_left = f.branch(&bad_leaf, b).await;
        rejects(
            &f,
            f.root(Some(&bad_left), None),
            &[
                bad_left.reference.clone(),
                bad_leaf.reference.clone(),
                bad_entry.clone(),
            ],
            &[
                bad_left.reference.clone(),
                bad_leaf.reference.clone(),
                bad_entry,
            ],
            "entry verified charge",
            limits,
        )
        .await;

        let mut wrong_root = f.root(Some(&pair), None);
        wrong_root.undo_count += 1;
        rejects(
            &f,
            wrong_root,
            &[pair.reference.clone()],
            &pair_tail,
            "history exact root totals",
            limits,
        )
        .await;
        let mut wrong_root = f.root(Some(&pair), None);
        wrong_root.charged_bytes += 1;
        rejects(
            &f,
            wrong_root,
            &[pair.reference.clone()],
            &pair_tail,
            "history exact root totals",
            limits,
        )
        .await;
        rejects(
            &f,
            f.root(Some(&pair), None),
            &[pair.reference.clone()],
            &pair_tail,
            "caller history limits cannot silently trim recovered root",
            db::HistoryLimits::new(1, 64 << 20).unwrap(),
        )
        .await;

        // Depth 0..32 branches are real, fresh CAS reads. The depth-33 left
        // child is rejected before insertion/read, and no right child is read.
        let mut child = a.reference.clone();
        let mut chain = Vec::new();
        for _ in 0..33 {
            child = f
                .put(
                    Role::HistoryNode,
                    &HistoryNode::Branch {
                        left: child,
                        right: b.reference.clone(),
                        count: 2,
                        charge: a.charge + b.charge,
                        height: 2,
                    },
                )
                .await;
            chain.push(child.clone());
        }
        let deep = Node {
            reference: child,
            count: 2,
            charge: a.charge + b.charge,
            height: 2,
        };
        let top_down: Vec<_> = chain.iter().rev().cloned().collect();
        rejects(
            &f,
            f.root(Some(&deep), None),
            &chain,
            &top_down,
            "history node cycle/repeated child/depth",
            limits,
        )
        .await;

        // Pay the actual complete parent Future, then leave one frame axis one
        // byte short. The failing frame admission must precede all CAS reads
        // and all visited-set changes; no wider cold budget is used.
        let walker = actual_walk_bytes(walk::<Reads<'_>>) as u64;
        let frame_cost = MAX_FRAMES as u64 * size_of::<Frame>() as u64 + 128;
        for axis in 0..3 {
            let reads = Reads::new(&f.storage);
            let mut images = f.images(&reads);
            let mut nodes = BTreeSet::new();
            let mut entries = BTreeSet::new();
            let mut allowance = [walker + frame_cost; 3];
            allowance[axis] -= 1;
            let mut owner = Budget::cold();
            let mut budget = owner
                .take_allowance(100, 1 << 20, allowance[0], allowance[1], allowance[2])
                .unwrap();
            let error = super::super::boxed_cold_state_future(&mut budget, |b| {
                walk(
                    &mut images,
                    pair.reference.clone(),
                    b,
                    &mut nodes,
                    &mut entries,
                )
            })
            .unwrap()
            .await
            .err()
            .expect("frame allowance must reject before IO");
            assert!(
                error
                    .message
                    .contains(["object pass work", "staging", "decoded resident"][axis]),
                "{error:?}"
            );
            assert!(reads.reads.lock().unwrap().is_empty());
            assert!(nodes.is_empty());
            assert!(entries.is_empty());
            let remaining = budget.remaining_allowance();
            assert_eq!((remaining.visits, remaining.logical_io), (100, 1 << 20));
        }
    });
}
