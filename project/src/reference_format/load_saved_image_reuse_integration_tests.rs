//! The real Preserve fixture exercises three independent Saved-body resolvers.
//! Count actual Full openings, then inject faults at their observed fresh reads.
use super::*;
use std::sync::atomic::AtomicUsize;

struct SavedAdapter {
    enabled: bool,
    admitted: Arc<AtomicBool>,
    max_body: Arc<AtomicUsize>,
    opens: Arc<AtomicUsize>,
    observer: SavedFs,
}
impl ProjectDomainAdapter for SavedAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        Adapter.domain()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        Adapter.supports(kind)
    }
    fn create_document(&self, owner: AssetId) -> std::result::Result<Vec<u8>, ProjectCommandError> {
        Adapter.create_document(owner)
    }
    fn validate_document(&self, bytes: &[u8]) -> std::result::Result<(), ProjectCommandError> {
        Adapter.validate_document(bytes)
    }
    fn supports_noop_action(&self, request: &SemanticActionRequest) -> bool {
        Adapter.supports_noop_action(request)
    }
    fn working_state_schema(&self) -> Option<&str> {
        Adapter.working_state_schema()
    }
    fn persistence_descriptor(&self) -> Option<ProjectDomainPersistenceDescriptor> {
        let mut profile = Adapter.persistence_descriptor()?;
        profile.max_body_bytes = self.max_body.load(Ordering::SeqCst) as u64;
        Some(profile)
    }
    fn canonical_image_bytes(
        &self,
        owner: AssetId,
        bytes: &[u8],
    ) -> std::result::Result<Vec<u8>, ProjectCommandError> {
        let canonical = Adapter.canonical_image_bytes(owner, bytes)?;
        let mut reads = self.observer.reads.lock().unwrap();
        let witness = CanonicalWitness {
            owner,
            input: db::BlobId::for_bytes(bytes),
            output: db::BlobId::for_bytes(&canonical),
            n_seen: self.observer.n_seen.load(Ordering::SeqCst),
            causes: reducer_invocations() - self.observer.start_calls,
            saved_hits: refs::saved_image_reuse_probe(),
            raw_reads: reads.raw.len(),
        };
        reads.canonical.push(witness);
        Ok(canonical)
    }
    fn open_working_state(
        &self,
        owner: AssetId,
        bytes: &[u8],
    ) -> std::result::Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
        let opened = Adapter.open_working_state(owner, bytes)?;
        if opened.is_some() {
            self.opens.fetch_add(1, Ordering::SeqCst);
        }
        Ok(opened)
    }
    fn apply_action(
        &self,
        owner: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> std::result::Result<ProjectDomainApplyResult, ProjectCommandError> {
        Adapter.apply_action(owner, bytes, revision, request)
    }
    fn validate_persisted_delta(
        &self,
        owner: AssetId,
        schema: &str,
        value: &serde_json::Value,
    ) -> std::result::Result<&'static [&'static str], ProjectCommandError> {
        Adapter.validate_persisted_delta(owner, schema, value)
    }
    fn supports_same_job_saved_image_reuse(&self) -> bool {
        self.enabled && self.admitted.load(Ordering::SeqCst)
    }
}

struct Materials {
    n_state: VirtualPath,
    raw: VirtualPath,
    delta: VirtualPath,
}
async fn materials(f: &Fixture) -> Materials {
    let runtime = f.session.reference.as_ref().unwrap();
    let mut b = refs::Budget::cold();
    let cp: refs::Checkpoint = refs::read_mixed(
        &f.session.storage,
        &refs::ObjectBatch::default(),
        &runtime.head.head.root_view.checkpoint,
        runtime.project,
        refs::Role::Checkpoint,
        &mut b,
    )
    .await
    .unwrap();
    let frame: refs::WalFrame = refs::read_mixed(
        &f.session.storage,
        &refs::ObjectBatch::default(),
        cp.save_proof.as_ref().unwrap(),
        runtime.project,
        refs::Role::WalFrame,
        &mut b,
    )
    .await
    .unwrap();
    let proof = frame.save.as_ref().unwrap();
    assert_eq!(cp.state, frame.state);
    assert_ne!(cp.state, proof.frozen_state);
    assert!(proof.tail.is_empty());
    assert_eq!(proof.history, refs::SavePolicy::Preserve);
    let row = proof
        .body_targets
        .iter()
        .find(|row| row.target.owner == f.a)
        .unwrap();
    let original: refs::Image = refs::read_mixed(
        &f.session.storage,
        &refs::ObjectBatch::default(),
        &row.target.reference,
        runtime.project,
        refs::Role::Image,
        &mut b,
    )
    .await
    .unwrap();
    let refs::Representation::Delta { delta, .. } = original.representation else {
        panic!("the actual original frozen endpoint must remain a Delta");
    };
    let current = runtime
        .images
        .get(&row.target.image.to_string(), &mut b)
        .unwrap()
        .unwrap();
    assert_ne!(current, &row.target.reference);
    let after: refs::Image = refs::read_mixed(
        &f.session.storage,
        &refs::ObjectBatch::default(),
        current,
        runtime.project,
        refs::Role::Image,
        &mut b,
    )
    .await
    .unwrap();
    let refs::Representation::Full { body, .. } = after.representation else {
        panic!("the published target must be an actual Full representation");
    };
    assert_eq!(body, row.content.content);
    let published: refs::PublishedCommit = refs::read_mixed(
        &f.session.storage,
        &refs::ObjectBatch::default(),
        &proof.published_commit,
        runtime.project,
        refs::Role::PublishedCommit,
        &mut b,
    )
    .await
    .unwrap();
    let archive: refs::ResourceArchive = refs::read_mixed(
        &f.session.storage,
        &refs::ObjectBatch::default(),
        &published.archive,
        runtime.project,
        refs::Role::ResourceArchive,
        &mut b,
    )
    .await
    .unwrap();
    assert!(
        archive.entries.is_empty(),
        "no later Archive resolver may read this target"
    );
    Materials {
        n_state: crate::publication::resource_object_path(proof.frozen_state.digest).unwrap(),
        raw: crate::publication::resource_object_path(body.digest).unwrap(),
        delta: crate::publication::resource_object_path(delta.digest).unwrap(),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Target {
    Raw,
    OriginalDelta,
}
#[derive(Clone, Copy, Debug)]
struct ReadWitness {
    ordinal: usize,
    n_seen: bool,
    causes: u64,
    saved_hits: u64,
}
#[derive(Clone, Copy, Debug)]
struct CanonicalWitness {
    owner: AssetId,
    input: db::BlobId,
    output: db::BlobId,
    n_seen: bool,
    causes: u64,
    saved_hits: u64,
    raw_reads: usize,
}
#[derive(Default)]
struct Reads {
    raw: Vec<ReadWitness>,
    delta: Vec<ReadWitness>,
    canonical: Vec<CanonicalWitness>,
}
impl Reads {
    fn target(&self, target: Target) -> &[ReadWitness] {
        match target {
            Target::Raw => &self.raw,
            Target::OriginalDelta => &self.delta,
        }
    }
}
#[derive(Clone, Copy, Debug)]
enum Fault {
    Missing,
    Corrupt,
    NarrowBody,
    RevokeCap,
}
#[derive(Clone, Copy)]
struct Trigger {
    target: Target,
    read: ReadWitness,
    fault: Fault,
}
#[derive(Clone)]
struct SavedFs {
    inner: FaultFs,
    n_state: VirtualPath,
    raw: VirtualPath,
    delta: VirtualPath,
    start_calls: u64,
    n_seen: Arc<AtomicBool>,
    reads: Arc<Mutex<Reads>>,
    trigger: Option<Trigger>,
    fired: Arc<AtomicBool>,
    mutated: Arc<AtomicBool>,
    admitted: Arc<AtomicBool>,
    max_body: Arc<AtomicUsize>,
    opens: Arc<AtomicUsize>,
}
impl SavedFs {
    fn new(f: &Fixture, materials: &Materials, trigger: Option<Trigger>) -> Self {
        Self {
            inner: FaultFs::new(&f.root),
            n_state: materials.n_state.clone(),
            raw: materials.raw.clone(),
            delta: materials.delta.clone(),
            start_calls: reducer_invocations(),
            n_seen: Arc::new(AtomicBool::new(false)),
            reads: Arc::new(Mutex::new(Reads::default())),
            trigger,
            fired: Arc::new(AtomicBool::new(false)),
            mutated: Arc::new(AtomicBool::new(false)),
            admitted: Arc::new(AtomicBool::new(true)),
            max_body: Arc::new(AtomicUsize::new(MAX as usize)),
            opens: Arc::new(AtomicUsize::new(0)),
        }
    }
    fn observe(&self, p: &VirtualPath) -> std::result::Result<(), StorageError> {
        let causes = reducer_invocations() - self.start_calls;
        if p == &self.n_state && !self.n_seen.swap(true, Ordering::SeqCst) {
            assert_eq!(
                causes, 8,
                "the real N root must follow eight successful M causes"
            );
        }
        let target = if p == &self.raw {
            Target::Raw
        } else if p == &self.delta {
            Target::OriginalDelta
        } else {
            return Ok(());
        };
        let mut reads = self.reads.lock().unwrap();
        let rows = match target {
            Target::Raw => &mut reads.raw,
            Target::OriginalDelta => &mut reads.delta,
        };
        let witness = ReadWitness {
            ordinal: rows.len() + 1,
            n_seen: self.n_seen.load(Ordering::SeqCst),
            causes,
            saved_hits: refs::saved_image_reuse_probe(),
        };
        rows.push(witness);
        drop(reads);
        let Some(trigger) = self.trigger else {
            return Ok(());
        };
        if trigger.target != target || trigger.read.ordinal != witness.ordinal {
            return Ok(());
        }
        assert!(witness.n_seen);
        assert_eq!(
            witness.causes, 16,
            "both complete M/N passes must precede this read"
        );
        assert_eq!(witness.saved_hits, trigger.read.saved_hits);
        assert!(!self.fired.swap(true, Ordering::SeqCst));
        match trigger.fault {
            Fault::Missing => {
                self.mutated.store(true, Ordering::SeqCst);
                self.inner.fs.remove(p)?;
            }
            Fault::Corrupt => {
                let context = OperationContext::default();
                let mut bytes = self.inner.fs.read(p, &context)?;
                assert!(!bytes.is_empty());
                bytes[0] ^= 1;
                self.mutated.store(true, Ordering::SeqCst);
                self.inner.fs.write_atomic(p, &bytes, &context)?;
            }
            Fault::NarrowBody => self.max_body.store(1, Ordering::SeqCst),
            Fault::RevokeCap => self.admitted.store(false, Ordering::SeqCst),
        }
        Ok(())
    }
}
impl Storage for SavedFs {
    fn capabilities(
        &self,
        s: StorageScheme,
    ) -> std::result::Result<StorageCapabilities, StorageError> {
        self.inner.capabilities(s)
    }
    fn read(
        &self,
        p: &VirtualPath,
        c: &OperationContext,
    ) -> std::result::Result<Vec<u8>, StorageError> {
        self.observe(p)?;
        self.inner.read(p, c)
    }
    fn read_range(
        &self,
        p: &VirtualPath,
        r: ByteRange,
        c: &OperationContext,
    ) -> std::result::Result<Vec<u8>, StorageError> {
        self.observe(p)?;
        self.inner.read_range(p, r, c)
    }
    fn write_atomic(
        &self,
        p: &VirtualPath,
        b: &[u8],
        c: &OperationContext,
    ) -> std::result::Result<(), StorageError> {
        self.inner.write_atomic(p, b, c)
    }
    fn apply_batch_atomic(
        &self,
        m: &[StorageMutation],
        c: &OperationContext,
    ) -> std::result::Result<(), StorageError> {
        self.inner.apply_batch_atomic(m, c)
    }
    fn metadata(&self, p: &VirtualPath) -> std::result::Result<StorageMetadata, StorageError> {
        self.inner.metadata(p)
    }
    fn list(&self, p: &VirtualPath) -> std::result::Result<Vec<StorageMetadata>, StorageError> {
        self.inner.list(p)
    }
    fn copy(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> std::result::Result<(), StorageError> {
        self.inner.copy(a, b, c)
    }
    fn move_path(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> std::result::Result<(), StorageError> {
        self.inner.move_path(a, b, c)
    }
    fn remove(&self, p: &VirtualPath) -> std::result::Result<(), StorageError> {
        self.inner.remove(p)
    }
    fn flush(&self, s: StorageScheme) -> std::result::Result<(), StorageError> {
        self.inner.flush(s)
    }
    fn flush_parent(&self, p: &VirtualPath) -> std::result::Result<(), StorageError> {
        self.inner.flush_parent(p)
    }
}

async fn open(
    fs: &SavedFs,
    enabled: bool,
) -> std::result::Result<
    ProjectResourceSession<SavedFs, SystemIdGenerator>,
    ProjectResourceSessionError,
> {
    refs::reset_cold_reuse_probe();
    refs::reset_saved_image_reuse_probe();
    ProjectResourceSession::open_with_domains(
        fs.clone(),
        ProjectAccessMode::ReadOnly,
        SystemIdGenerator,
        db::HistoryLimits::default(),
        vec![Arc::new(SavedAdapter {
            enabled,
            admitted: fs.admitted.clone(),
            max_body: fs.max_body.clone(),
            opens: fs.opens.clone(),
            observer: fs.clone(),
        })],
        None,
    )
    .await
}

fn assert_same(a: &ProjectResourceSession<SavedFs>, b: &ProjectResourceSession<SavedFs>) {
    assert_eq!(a.state, b.state);
    assert_eq!(a.published_state, b.published_state);
    assert_eq!(a.edit_cursor(), b.edit_cursor());
    assert_eq!(a.revision(), b.revision());
    assert_eq!(a.history_state(), b.history_state());
    assert_eq!(identities(a), identities(b));
    let ar = a.reference.as_ref().unwrap();
    let br = b.reference.as_ref().unwrap();
    assert_eq!(ar.owners, br.owners);
    assert_eq!(
        serde_json::to_value(&ar.selections).unwrap(),
        serde_json::to_value(&br.selections).unwrap()
    );
    assert_eq!(
        serde_json::to_value(&ar.physical_selections).unwrap(),
        serde_json::to_value(&br.physical_selections).unwrap()
    );
    assert_eq!(ar.saved_through, br.saved_through);
    assert_eq!(ar.history_baseline, br.history_baseline);
    for (left, right) in a
        .history
        .iter_undo()
        .chain(a.history.iter_redo())
        .zip(b.history.iter_undo().chain(b.history.iter_redo()))
    {
        assert_eq!(left.operations(), right.operations());
        assert_eq!(left.forward_changes(), right.forward_changes());
        assert_eq!(left.reverse_changes(), right.reverse_changes());
        assert_eq!(
            left.authorization_requirements(false),
            right.authorization_requirements(false)
        );
        assert_eq!(
            left.authorization_requirements(true),
            right.authorization_requirements(true)
        );
    }
}

#[test]
fn saved_image_opt_in_removes_five_full_openings_and_preserves_both_saved_views() {
    pollster::block_on(async {
        let f = exact_save_fixture().await;
        let materials = materials(&f).await;
        let files = full_tree_hashes(&f.root);
        assert!(!Adapter.supports_same_job_saved_image_reuse());
        let off = SavedFs::new(&f, &materials, None);
        let original = open(&off, false).await.unwrap();
        let old_probe = refs::cold_reuse_probe();
        assert_eq!(refs::saved_image_reuse_probe(), 0);
        assert_eq!(reducer_invocations() - off.start_calls, 16);
        let on = SavedFs::new(&f, &materials, None);
        let reused = open(&on, true).await.unwrap();
        assert_eq!(reducer_invocations() - on.start_calls, 16);
        assert_eq!(
            refs::cold_reuse_probe(),
            old_probe,
            "new image mode cannot pollute old N probes"
        );
        assert_eq!(
            refs::saved_image_reuse_probe(),
            5,
            "acted two roots, comparison one, physical two owners"
        );
        assert_eq!(
            on.opens.load(Ordering::SeqCst) + 5,
            off.opens.load(Ordering::SeqCst),
            "two acted Full openings, one comparison and two physical Full openings disappear"
        );
        assert_same(&original, &reused);
        assert_eq!(reused.state, f.session.state);
        assert_eq!(full_tree_hashes(&f.root), files);
    });
}

#[derive(Clone, Copy, Debug)]
enum Phase {
    Acted,
    Comparison,
    Physical,
}
impl Phase {
    fn prefix(self) -> &'static str {
        match self {
            Self::Acted => "cold Save acted body proof: ",
            Self::Comparison => "cold Save frozen body comparison: ",
            Self::Physical => "cold physical Saved content: ",
        }
    }
    fn witness(self, reads: &Reads, target: Target) -> ReadWitness {
        let rows = reads.target(target);
        let found = match (self, target) {
            (Self::Acted, _) => rows
                .iter()
                .find(|read| read.n_seen && read.causes == 16)
                .copied()
                .unwrap(),
            // An empty Archive makes physical Saved content the final resolver
            // to inspect this owner's RawBody. Its Image closure and Saved
            // anchor each independently read it; comparison is the preceding
            // resolver with the same two fresh reads. Exact error prefixes below
            // independently check that the selected read really has this caller.
            (Self::Comparison, Target::Raw) => rows[rows.len() - 4],
            (Self::Physical, Target::Raw) => rows[rows.len() - 2],
            _ => panic!("closed phase/target table"),
        };
        assert!(found.n_seen);
        assert_eq!(found.causes, 16);
        if matches!(self, Self::Physical) {
            assert!(
                found.saved_hits >= 3,
                "both Save body helpers must have completed"
            );
        }
        found
    }
}
struct Restore {
    fs: SavedFs,
    path: VirtualPath,
    bytes: Vec<u8>,
}
impl Restore {
    fn restore(&self) {
        if self.fs.mutated.swap(false, Ordering::SeqCst) {
            self.fs
                .inner
                .fs
                .write_atomic(&self.path, &self.bytes, &OperationContext::default())
                .unwrap();
        }
    }
}
impl Drop for Restore {
    fn drop(&mut self) {
        self.restore();
    }
}
async fn failures(phase: Phase, target: Target, faults: &[Fault]) {
    let f = exact_save_fixture().await;
    let materials = materials(&f).await;
    let files = full_tree_hashes(&f.root);
    let control = SavedFs::new(&f, &materials, None);
    let opened = open(&control, true).await.unwrap();
    assert_eq!(opened.state, f.session.state);
    assert_eq!(refs::saved_image_reuse_probe(), 5);
    let read = phase.witness(&control.reads.lock().unwrap(), target);
    let path = match target {
        Target::Raw => &materials.raw,
        Target::OriginalDelta => &materials.delta,
    };
    let original = f
        .session
        .storage
        .read(path, &OperationContext::default())
        .unwrap();
    for fault in faults {
        let fs = SavedFs::new(
            &f,
            &materials,
            Some(Trigger {
                target,
                read,
                fault: *fault,
            }),
        );
        let restore = Restore {
            fs: fs.clone(),
            path: path.clone(),
            bytes: original.clone(),
        };
        let result = open(&fs, true).await;
        assert!(
            fs.fired.load(Ordering::SeqCst),
            "the selected post-N read must occur"
        );
        let error = result
            .err()
            .expect("fresh body/proof/current admission failure must reject");
        let ProjectResourceSessionError::Command(command) = &error else {
            panic!("expected {phase:?}/{fault:?} Command failure: {error:?}");
        };
        assert!(
            command.message.contains(phase.prefix()),
            "the intended resolver itself must reject {target:?}/{fault:?}: {error:?}"
        );
        if matches!(fault, Fault::NarrowBody | Fault::RevokeCap) {
            assert!(
                command.message.contains(
                    "same-publication Saved image reuse rules changed after validation began"
                ),
                "the borrowed-root admission guard itself must reject: {error:?}"
            );
        }
        restore.restore();
        assert_eq!(
            full_tree_hashes(&f.root),
            files,
            "reader never repairs the project"
        );
    }
}

#[test]
fn saved_acted_fresh_body_missing_and_equal_length_corruption_are_rejected() {
    pollster::block_on(failures(
        Phase::Acted,
        Target::Raw,
        &[Fault::Missing, Fault::Corrupt],
    ));
}
#[test]
fn saved_comparison_fresh_body_missing_and_equal_length_corruption_are_rejected() {
    pollster::block_on(failures(
        Phase::Comparison,
        Target::Raw,
        &[Fault::Missing, Fault::Corrupt],
    ));
}
#[test]
fn final_physical_fresh_body_missing_and_equal_length_corruption_are_rejected() {
    pollster::block_on(failures(
        Phase::Physical,
        Target::Raw,
        &[Fault::Missing, Fault::Corrupt],
    ));
}
#[test]
fn saved_acted_original_delta_is_freshly_verified_again_after_complete_n() {
    pollster::block_on(failures(
        Phase::Acted,
        Target::OriginalDelta,
        &[Fault::Missing, Fault::Corrupt],
    ));
}
#[test]
fn saved_image_current_profile_and_cap_revocation_fail_closed_in_each_resolver() {
    pollster::block_on(async {
        for phase in [Phase::Acted, Phase::Comparison, Phase::Physical] {
            failures(phase, Target::Raw, &[Fault::NarrowBody, Fault::RevokeCap]).await;
        }
    });
}

#[path = "load_saved_canonical_handoff_integration_tests.rs"]
mod canonical_handoff_tests;
