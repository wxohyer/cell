//! Real Save recovery: the independently validated frozen N borrows
//! only exact materials from after M. The original formal fixture creates every
//! object; these tests neither manufacture a private proof nor rewrite a head.
use super::*;
use std::sync::atomic::{AtomicU64, AtomicUsize};

struct FrozenAdapter {
    enabled: bool,
    checkpoint_enabled: bool,
    ready_epoch: Option<Arc<()>>,
    reject: Arc<AtomicBool>,
    max_body: Arc<AtomicUsize>,
}
impl ProjectDomainAdapter for FrozenAdapter {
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
        Adapter.canonical_image_bytes(owner, bytes)
    }
    fn open_working_state(
        &self,
        owner: AssetId,
        bytes: &[u8],
    ) -> std::result::Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
        Adapter.open_working_state(owner, bytes)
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
    ) -> std::result::Result<(), ProjectCommandError> {
        Adapter.validate_persisted_delta(owner, schema, value)
    }
    fn validate_persistent_action(
        &self,
        owner: AssetId,
        source: &dyn ProjectDomainWorkingState,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> std::result::Result<(), ProjectCommandError> {
        if self.reject.load(Ordering::SeqCst) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::PermissionDenied,
                "frozen N current validator revoked during fresh Request read",
            ));
        }
        Adapter.validate_persistent_action(owner, source, revision, request)
    }
    fn supports_retained_cause_validation(&self) -> bool {
        self.ready_epoch.is_some()
    }
    fn supports_ready_cold_material_reuse(&self) -> bool {
        self.ready_epoch.is_some()
    }
    fn cold_ready_rules_epoch(&self) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
        self.ready_epoch
            .clone()
            .map(|epoch| epoch as Arc<dyn std::any::Any + Send + Sync>)
    }
    fn supports_same_job_frozen_save_reuse(&self) -> bool {
        self.enabled
    }
    fn supports_same_job_checkpoint_save_reuse(&self) -> bool {
        self.checkpoint_enabled
    }
}

struct FrozenMaterials {
    state: VirtualPath,
    frozen_state_digest: BlobId,
    entry: BlobId,
    request: refs::ObjectRef,
    delta: refs::ObjectRef,
    full_ancestor: refs::ObjectRef,
}

async fn image_at(
    f: &Fixture,
    images: &refs::Index,
    id: refs::ImageId,
    b: &mut refs::Budget,
) -> (refs::ObjectRef, refs::Image) {
    let reference = images.get(&id.to_string(), b).unwrap().unwrap().clone();
    let image = refs::read_mixed(
        &f.session.storage,
        &refs::ObjectBatch::default(),
        &reference,
        f.session.reference.as_ref().unwrap().project,
        refs::Role::Image,
        b,
    )
    .await
    .unwrap();
    (reference, image)
}

async fn frozen_materials(f: &Fixture) -> FrozenMaterials {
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
    assert_eq!(proof.history, refs::SavePolicy::Preserve);
    assert!(proof.tail.is_empty() && proof.checkpoint_entry.is_none());
    let frozen: refs::StateRoot = refs::read_mixed(
        &f.session.storage,
        &refs::ObjectBatch::default(),
        &proof.frozen_state,
        runtime.project,
        refs::Role::StateRoot,
        &mut b,
    )
    .await
    .unwrap();
    let images = refs::Index::load(&f.session.storage, &frozen.images, runtime.project, &mut b)
        .await
        .unwrap();
    let latest = runtime.owners[&f.a].image;
    let (after_ref, after) = image_at(f, &runtime.images, latest, &mut b).await;
    let (frozen_ref, before_save) = image_at(f, &images, latest, &mut b).await;
    assert_ne!(after_ref, frozen_ref);
    assert!(matches!(
        after.representation,
        refs::Representation::Full { .. }
    ));
    assert!(matches!(
        before_save.representation,
        refs::Representation::Delta { .. }
    ));

    let entry = f
        .session
        .history
        .iter_undo()
        .filter_map(|change| {
            let stored = change.reference_entry().unwrap();
            match &stored.effect {
                refs::Effect::Domain {
                    before_revision,
                    source: None,
                    saved_image_at_creation: Some(_),
                    ..
                } => Some((*before_revision, stored)),
                _ => None,
            }
        })
        .min_by_key(|(revision, _)| *revision)
        .unwrap()
        .1;
    let refs::Effect::Domain { before, delta, .. } = &entry.effect else {
        unreachable!()
    };
    let mut id = *before;
    let full_ancestor = loop {
        let (reference, image) = image_at(f, &images, id, &mut b).await;
        assert_eq!(
            runtime.images.get(&id.to_string(), &mut b).unwrap(),
            Some(&reference),
            "the selected ancestor has an exact complete reference in both M and N"
        );
        match image.representation {
            refs::Representation::Full { body, .. } => break body,
            refs::Representation::Delta { base, .. } => id = base,
        }
    };
    assert_eq!(full_ancestor.role, refs::Role::RawBody);
    FrozenMaterials {
        state: crate::publication::resource_object_path(proof.frozen_state.digest).unwrap(),
        frozen_state_digest: proof.frozen_state.digest,
        entry: entry.reference.digest,
        request: entry.request.clone(),
        delta: delta.clone(),
        full_ancestor,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Fault {
    None,
    Missing,
    Corrupt,
    RevokeValidator,
    NarrowBody,
}

/// The exact N StateRoot read arms this observer only after all eight M causes
/// have completed. Earlier ordinary/exact-state reuse cannot satisfy its oracle.
#[derive(Clone)]
struct FrozenFaultFs {
    inner: FaultFs,
    state: VirtualPath,
    target: VirtualPath,
    fault: Fault,
    final_ready_only: bool,
    moved_ready_only: bool,
    start_calls: u64,
    calls_at_n: Arc<AtomicU64>,
    probe_at_n: Arc<Mutex<Option<(u64, u64, u64)>>>,
    armed: Arc<AtomicBool>,
    fired: Arc<AtomicBool>,
    mutated: Arc<AtomicBool>,
    reject: Arc<AtomicBool>,
    max_body: Arc<AtomicUsize>,
}
impl FrozenFaultFs {
    fn new(
        f: &Fixture,
        materials: &FrozenMaterials,
        target: &refs::ObjectRef,
        fault: Fault,
    ) -> Self {
        Self {
            inner: FaultFs::new(&f.root),
            state: materials.state.clone(),
            target: crate::publication::resource_object_path(target.digest).unwrap(),
            fault,
            final_ready_only: false,
            moved_ready_only: false,
            start_calls: reducer_invocations(),
            calls_at_n: Arc::new(AtomicU64::new(0)),
            probe_at_n: Arc::new(Mutex::new(None)),
            armed: Arc::new(AtomicBool::new(false)),
            fired: Arc::new(AtomicBool::new(false)),
            mutated: Arc::new(AtomicBool::new(false)),
            reject: Arc::new(AtomicBool::new(false)),
            max_body: Arc::new(AtomicUsize::new(MAX as usize)),
        }
    }
    fn observe(&self, p: &VirtualPath) -> std::result::Result<(), StorageError> {
        if self.moved_ready_only {
            if !refs::cold_ready_moved_reads_active() {
                return Ok(());
            }
            self.armed.store(true, Ordering::SeqCst);
        } else if self.final_ready_only {
            if !refs::cold_ready_final_reads_active() {
                return Ok(());
            }
            self.armed.store(true, Ordering::SeqCst);
        } else if p == &self.state && !self.armed.swap(true, Ordering::SeqCst) {
            let calls = reducer_invocations() - self.start_calls;
            assert_eq!(
                calls, 8,
                "all eight original M causes must complete before the real N read"
            );
            self.calls_at_n.store(calls, Ordering::SeqCst);
            *self.probe_at_n.lock().unwrap() = Some(refs::cold_reuse_probe());
        }
        if !self.armed.load(Ordering::SeqCst)
            || p != &self.target
            || self.fired.swap(true, Ordering::SeqCst)
        {
            return Ok(());
        }
        match self.fault {
            Fault::None => {}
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
            Fault::RevokeValidator => self.reject.store(true, Ordering::SeqCst),
            Fault::NarrowBody => self.max_body.store(1, Ordering::SeqCst),
        }
        Ok(())
    }
    fn assert_n_read(&self) {
        assert!(self.armed.load(Ordering::SeqCst));
        assert_eq!(self.calls_at_n.load(Ordering::SeqCst), 8);
        assert!(
            self.fired.load(Ordering::SeqCst),
            "the exact target must be freshly read inside N"
        );
    }
}
impl Storage for FrozenFaultFs {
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

struct RestoreMaterial {
    fs: FrozenFaultFs,
    bytes: Vec<u8>,
}
impl RestoreMaterial {
    fn restore(&self) {
        if self.fs.mutated.swap(false, Ordering::SeqCst) {
            self.fs
                .inner
                .fs
                .write_atomic(&self.fs.target, &self.bytes, &OperationContext::default())
                .unwrap();
        }
    }
}
impl Drop for RestoreMaterial {
    fn drop(&mut self) {
        self.restore();
    }
}

async fn open_frozen(
    fs: &FrozenFaultFs,
    enabled: bool,
) -> std::result::Result<
    ProjectResourceSession<FrozenFaultFs, SystemIdGenerator>,
    ProjectResourceSessionError,
> {
    ProjectResourceSession::open_with_domains(
        fs.clone(),
        ProjectAccessMode::ReadOnly,
        SystemIdGenerator,
        db::HistoryLimits::default(),
        vec![Arc::new(FrozenAdapter {
            enabled,
            checkpoint_enabled: false,
            ready_epoch: (fs.final_ready_only || fs.moved_ready_only).then_some(Arc::new(())),
            reject: fs.reject.clone(),
            max_body: fs.max_body.clone(),
        })],
        None,
    )
    .await
}

fn assert_same_session<S: AsyncStorage, T: AsyncStorage>(
    a: &ProjectResourceSession<S, SystemIdGenerator>,
    b: &ProjectResourceSession<T, SystemIdGenerator>,
) {
    assert_eq!(
        a.state, b.state,
        "complete author bodies, metadata and dirty flags"
    );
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
    assert_eq!(ar.catalog_value, br.catalog_value);
    assert_eq!(
        ar.selected_resource_catalog_value,
        br.selected_resource_catalog_value
    );
    assert_eq!(ar.history_baseline, br.history_baseline);
    for (left, right) in a
        .history
        .iter_undo()
        .chain(a.history.iter_redo())
        .zip(b.history.iter_undo().chain(b.history.iter_redo()))
    {
        assert_eq!(left.label, right.label);
        assert_eq!(left.merge_key, right.merge_key);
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
fn ready_final_audit_rereads_old_save_material_and_rejects_corruption() {
    pollster::block_on(async {
        let limits = db::HistoryLimits::new(4, db::HistoryLimits::default().max_bytes()).unwrap();
        let mut f = Fixture::new_with_limits(None, limits).await;
        for value in 1..=4 {
            let request = f.request(f.a, value).await;
            f.accept(&request).await;
        }
        fixture_save(&mut f, ProjectSessionSaveHistory::Checkpoint).await;
        for value in 5..=8 {
            let request = f.request(f.a, value).await;
            f.accept(&request).await;
        }
        fixture_save(&mut f, ProjectSessionSaveHistory::Preserve).await;
        let materials = frozen_materials(&f).await;

        let accepted = f.request(f.a, 9).await;
        f.accept(&accepted).await;
        f.session.request_reference_maintenance().unwrap();
        let batch = f
            .session
            .freeze_recovery_batch()
            .unwrap()
            .unwrap()
            .prepare()
            .unwrap();
        batch.persist(&f.session.storage).await.unwrap();
        f.session.ack_recovery_batch(batch).unwrap();
        let accepted = f.request(f.a, 10).await;
        f.accept(&accepted).await;
        f.session.flush_recovery().await.unwrap();
        let moved = f
            .session
            .history
            .next_undo()
            .unwrap()
            .reference_entry()
            .unwrap()
            .reference
            .clone();
        let mut undo = f.request(f.a, 11).await;
        undo.command.command = ProjectCommand::Undo;
        f.accept(&undo).await;
        let mut redo = f.request(f.a, 12).await;
        redo.command.command = ProjectCommand::Redo;
        f.accept(&redo).await;
        f.session.flush_recovery().await.unwrap();
        assert!(
            !f.session.history.iter_undo().any(|change| change
                .reference_entry()
                .unwrap()
                .reference
                .digest
                == materials.entry)
        );
        refs::expect_ready_final_source_receipt(materials.frozen_state_digest, materials.entry);
        let runtime = f.session.reference.as_ref().unwrap();
        assert!(
            runtime.head.head.root_view.last_sequence
                > runtime.head.head.root_view.covered_sequence
        );
        let head_before =
            std::fs::read(f.root.join(crate::publication::PROJECT_HEAD_PATH)).unwrap();

        let mut fs = FrozenFaultFs::new(&f, &materials, &materials.request, Fault::Corrupt);
        fs.final_ready_only = true;
        let original = fs
            .inner
            .fs
            .read(&fs.target, &OperationContext::default())
            .unwrap();
        let restore = RestoreMaterial {
            fs: fs.clone(),
            bytes: original,
        };
        let rejected = open_frozen(&fs, true).await;
        assert!(
            fs.fired.load(Ordering::SeqCst),
            "real Ready final audit must read the old object"
        );
        assert!(
            rejected.is_err(),
            "final same-length corruption cannot return a session"
        );
        restore.restore();
        assert_eq!(
            std::fs::read(f.root.join(crate::publication::PROJECT_HEAD_PATH)).unwrap(),
            head_before
        );

        let mut moved_fault = FrozenFaultFs::new(&f, &materials, &moved, Fault::Corrupt);
        moved_fault.moved_ready_only = true;
        let original = moved_fault
            .inner
            .fs
            .read(&moved_fault.target, &OperationContext::default())
            .unwrap();
        let restore_moved = RestoreMaterial {
            fs: moved_fault.clone(),
            bytes: original,
        };
        assert!(open_frozen(&moved_fault, true).await.is_err());
        assert!(
            moved_fault.fired.load(Ordering::SeqCst),
            "actual moved Entry must be fresh at its WAL seam"
        );
        restore_moved.restore();
        refs::take_cold_ready_moved_verified();

        let mut healthy = FrozenFaultFs::new(&f, &materials, &materials.request, Fault::None);
        healthy.final_ready_only = true;
        let restored = open_frozen(&healthy, true).await.unwrap();
        assert!(healthy.fired.load(Ordering::SeqCst));
        let (hits, frozen_only_receipt) = refs::cold_ready_final_receipt();
        assert!(hits[0] > 0 && hits[1] > 0, "real Ready carry: {hits:?}");
        assert!(
            frozen_only_receipt,
            "Ready final rules include the trimmed cause's frozen N context"
        );
        assert_same_session(&f.session, &restored);
        assert_eq!(
            refs::take_cold_ready_moved_verified(),
            2,
            "the original Undo and Redo each reused one exact moved cause"
        );

        // Make the registered profile narrower during the last storage
        // await itself. A prior stamp check or successful final material
        // read cannot authorize returning this project.
        let mut revoked = FrozenFaultFs::new(&f, &materials, &materials.request, Fault::NarrowBody);
        revoked.final_ready_only = true;
        revoked.target = VirtualPath::new(
            StorageScheme::Project,
            crate::publication::PROJECT_HEAD_PATH,
        )
        .unwrap();
        let result = open_frozen(&revoked, true).await;
        assert!(
            revoked.fired.load(Ordering::SeqCst),
            "last HEAD read reached"
        );
        let error = result
            .err()
            .expect("profile changed after final CAS verification");
        assert!(format!("{error:?}").contains("Ready final current domain/epoch/profile"));
        assert_eq!(
            std::fs::read(f.root.join(crate::publication::PROJECT_HEAD_PATH)).unwrap(),
            head_before
        );
        let runtime = f.session.reference.as_ref().unwrap();
        let original_head = runtime.head.head.clone();
        let mut budget = refs::Budget::cold();
        let mut forged: refs::WalFrame = refs::read_mixed(
            &f.session.storage,
            &refs::ObjectBatch::default(),
            original_head.root_view.wal_tip.as_ref().unwrap(),
            runtime.project,
            refs::Role::WalFrame,
            &mut budget,
        )
        .await
        .unwrap();
        assert!(matches!(forged.kind, refs::WalKind::Redo));
        assert_eq!(forged.entry.as_ref(), Some(&moved));
        let non_top = f
            .session
            .history
            .iter_undo()
            .filter_map(|change| change.reference_entry())
            .find(|stored| stored.reference != moved)
            .expect("real distinct older immutable history Entry")
            .reference
            .clone();
        let mut mismatched = moved.clone();
        mismatched.length += 1;
        for invalid in [mismatched, non_top] {
            let mut forged = forged.clone();
            forged.entry = Some(invalid);
            let mut objects = refs::ObjectBatch::default();
            let forged_ref = objects
                .put(runtime.project, refs::Role::WalFrame, &forged, &mut budget)
                .unwrap();
            let forged_path = crate::publication::resource_object_path(forged_ref.digest).unwrap();
            let context = OperationContext::default();
            f.session
                .storage
                .write_atomic(&forged_path, &objects.objects[&forged_ref.digest], &context)
                .unwrap();
            let mut forged_head = original_head.clone();
            forged_head.root_view.wal_tip = Some(forged_ref);
            let head_path = VirtualPath::new(
                StorageScheme::Project,
                crate::publication::PROJECT_HEAD_PATH,
            )
            .unwrap();
            f.session
                .storage
                .write_atomic(
                    &head_path,
                    &serde_json::to_vec(&forged_head).unwrap(),
                    &context,
                )
                .unwrap();
            let rejected = open_frozen(&healthy, true)
                .await
                .err()
                .expect("wrong complete Ref or non-top moved Entry must fail");
            assert!(format!("{rejected:?}").contains("WAL exact entry/move reference"));
            f.session
                .storage
                .write_atomic(&head_path, &head_before, &context)
                .unwrap();
            f.session.storage.remove(&forged_path).unwrap();
        }
    });
}

#[test]
fn frozen_checkpoint_save_reuses_only_the_closed_history_intersection() {
    pollster::block_on(async {
        let limits = db::HistoryLimits::new(4, db::HistoryLimits::default().max_bytes()).unwrap();
        let mut f = Fixture::new_with_limits(None, limits).await;
        let request = f.request(f.a, 1).await;
        f.accept(&request).await;
        fixture_save(&mut f, ProjectSessionSaveHistory::Checkpoint).await;
        for value in 2..=5 {
            let request = f.request(f.a, value).await;
            f.accept(&request).await;
        }
        let frozen_entries = identities(&f.session);
        fixture_save(&mut f, ProjectSessionSaveHistory::Checkpoint).await;
        let saved_entries = identities(&f.session);
        assert_eq!(frozen_entries.len(), 4);
        assert_eq!(saved_entries.len(), 4);
        let intersection = frozen_entries
            .iter()
            .filter(|entry| saved_entries.contains(entry))
            .count();
        assert_eq!(intersection, 3, "the real Save trims one old Entry");

        let runtime = f.session.reference.as_ref().unwrap();
        let mut budget = refs::Budget::cold();
        let checkpoint: refs::Checkpoint = refs::read_mixed(
            &f.session.storage,
            &refs::ObjectBatch::default(),
            &runtime.head.head.root_view.checkpoint,
            runtime.project,
            refs::Role::Checkpoint,
            &mut budget,
        )
        .await
        .unwrap();
        let save_ref = checkpoint.save_proof.as_ref().unwrap();
        let frame: refs::WalFrame = refs::read_mixed(
            &f.session.storage,
            &refs::ObjectBatch::default(),
            save_ref,
            runtime.project,
            refs::Role::WalFrame,
            &mut budget,
        )
        .await
        .unwrap();
        let proof = frame.save.unwrap();
        assert_eq!(proof.history, refs::SavePolicy::Checkpoint);
        assert!(proof.checkpoint_entry.is_some() && proof.tail.is_empty());
        assert_eq!(checkpoint.state, frame.state);
        assert_eq!(checkpoint.covered_frame_id, Some(save_ref.digest));
        assert_eq!(checkpoint.covered_sequence, frame.sequence);
        assert_eq!(
            runtime.head.head.root_view.last_sequence,
            checkpoint.covered_sequence,
        );

        let open = |enabled, has_stamp: bool| {
            ProjectResourceSession::open_with_domains(
                f.session.storage.clone(),
                ProjectAccessMode::ReadOnly,
                SystemIdGenerator,
                limits,
                vec![Arc::new(FrozenAdapter {
                    enabled,
                    checkpoint_enabled: false,
                    ready_epoch: has_stamp.then(|| Arc::new(())),
                    reject: Arc::new(AtomicBool::new(false)),
                    max_body: Arc::new(AtomicUsize::new(MAX as usize)),
                })],
                None,
            )
        };
        refs::reset_cold_reuse_probe();
        let ordinary = open(false, true).await.unwrap();
        let (_, entries, images) = refs::cold_reuse_probe();
        assert_eq!((entries, images), (0, 0));
        refs::reset_cold_reuse_probe();
        let unstamped = open(true, false).await.unwrap();
        let (_, entries, images) = refs::cold_reuse_probe();
        assert_eq!((entries, images), (0, 0));
        assert_same_session(&ordinary, &unstamped);
        refs::reset_cold_reuse_probe();
        let reused = open(true, true).await.unwrap();
        let (_, entries, images) = refs::cold_reuse_probe();
        assert!(entries > 0 && entries <= intersection as u64 && images > 0);
        assert_same_session(&ordinary, &reused);
        assert_eq!(identities(&reused), saved_entries);
    });
}

#[test]
fn checkpoint_save_proof_borrows_exact_history_and_keeps_complete_state() {
    pollster::block_on(async {
        let mut f = exact_save_fixture().await;
        let accepted = f.request(f.a, 9).await;
        f.accept(&accepted).await;
        f.session.request_reference_maintenance().unwrap();
        let batch = f
            .session
            .freeze_recovery_batch()
            .unwrap()
            .unwrap()
            .prepare()
            .unwrap();
        batch.persist(&f.session.storage).await.unwrap();
        f.session.ack_recovery_batch(batch).unwrap();
        let runtime = f.session.reference.as_ref().unwrap();
        let mut budget = refs::Budget::cold();
        let checkpoint: refs::Checkpoint = refs::read_mixed(
            &f.session.storage,
            &refs::ObjectBatch::default(),
            &runtime.head.head.root_view.checkpoint,
            runtime.project,
            refs::Role::Checkpoint,
            &mut budget,
        )
        .await
        .unwrap();
        let frame: refs::WalFrame = refs::read_mixed(
            &f.session.storage,
            &refs::ObjectBatch::default(),
            checkpoint.save_proof.as_ref().unwrap(),
            runtime.project,
            refs::Role::WalFrame,
            &mut budget,
        )
        .await
        .unwrap();
        assert_ne!(checkpoint.state, frame.state);
        assert!(frame.sequence < checkpoint.covered_sequence);
        assert_eq!(
            runtime.head.head.root_view.last_sequence,
            checkpoint.covered_sequence
        );

        let open = |checkpoint_enabled| {
            ProjectResourceSession::open_with_domains(
                f.session.storage.clone(),
                ProjectAccessMode::ReadOnly,
                SystemIdGenerator,
                db::HistoryLimits::default(),
                vec![Arc::new(FrozenAdapter {
                    enabled: false,
                    checkpoint_enabled,
                    ready_epoch: None,
                    reject: Arc::new(AtomicBool::new(false)),
                    max_body: Arc::new(AtomicUsize::new(MAX as usize)),
                })],
                None,
            )
        };
        refs::reset_cold_reuse_probe();
        let ordinary = open(false).await.unwrap();
        assert_eq!(refs::cold_reuse_probe(), (0, 0, 0));
        refs::reset_cold_reuse_probe();
        let checked = open(true).await.unwrap();
        let (_, entries, images) = refs::cold_reuse_probe();
        assert!(
            entries > 0 && images > 0,
            "checkpoint Save proof must actually borrow both inputs"
        );
        assert_same_session(&ordinary, &checked);
    });
}

#[test]
fn frozen_save_exact_intersection_hits_preserve_complete_state_and_latest_endpoint_falls_back() {
    pollster::block_on(async {
        let f = exact_save_fixture().await;
        let materials = frozen_materials(&f).await;
        let files = full_tree_hashes(&f.root);
        assert!(!Adapter.supports_same_job_frozen_save_reuse());
        refs::reset_cold_reuse_probe();
        let off = FrozenFaultFs::new(&f, &materials, &materials.request, Fault::None);
        let original = open_frozen(&off, false).await.unwrap();
        off.assert_n_read();
        assert_eq!(
            reducer_invocations() - off.start_calls,
            16,
            "opt-out keeps both complete eight-cause passes"
        );
        let before = off.probe_at_n.lock().unwrap().unwrap();
        let after = refs::cold_reuse_probe();
        assert_eq!(
            (after.1, after.2),
            (before.1, before.2),
            "opt-out has no N Entry/root reuse"
        );

        refs::reset_cold_reuse_probe();
        let on = FrozenFaultFs::new(&f, &materials, &materials.request, Fault::None);
        let reused = open_frozen(&on, true).await.unwrap();
        on.assert_n_read();
        let before = on.probe_at_n.lock().unwrap().unwrap();
        let after = refs::cold_reuse_probe();
        assert!(
            after.1 > before.1 && after.2 > before.2,
            "N must hit both Entry and root reuse: before={before:?}, after={after:?}"
        );
        assert_eq!(
            reducer_invocations() - on.start_calls,
            9,
            "M validates eight causes; N still replays the changed Full/Delta endpoint cause"
        );
        assert_same_session(&original, &reused);
        assert_eq!(reused.state, f.session.state);
        assert_eq!(identities(&reused), identities(&f.session));
        assert_eq!(
            full_tree_hashes(&f.root),
            files,
            "both read-only opens preserve every project file"
        );
    });
}

#[derive(Clone, Copy, Debug)]
enum Target {
    Request,
    Delta,
    FullAncestor,
}
async fn assert_frozen_failure(target_kind: Target, faults: &[Fault]) {
    let f = exact_save_fixture().await;
    let materials = frozen_materials(&f).await;
    let target = match target_kind {
        Target::Request => &materials.request,
        Target::Delta => &materials.delta,
        Target::FullAncestor => &materials.full_ancestor,
    };
    let path = crate::publication::resource_object_path(target.digest).unwrap();
    let original = f
        .session
        .storage
        .read(&path, &OperationContext::default())
        .unwrap();
    let files = full_tree_hashes(&f.root);
    // A genuine same-files positive control must reach N and read this target.
    for fault in std::iter::once(Fault::None).chain(faults.iter().copied()) {
        refs::reset_cold_reuse_probe();
        let fs = FrozenFaultFs::new(&f, &materials, target, fault);
        let restore = RestoreMaterial {
            fs: fs.clone(),
            bytes: original.clone(),
        };
        let opened = open_frozen(&fs, true).await;
        fs.assert_n_read();
        if fault == Fault::None {
            let opened = opened.unwrap();
            let before = fs.probe_at_n.lock().unwrap().unwrap();
            let after = refs::cold_reuse_probe();
            assert!(
                after.1 > before.1 && after.2 > before.2,
                "the positive control must exercise frozen Entry/root reuse"
            );
            assert_eq!(opened.state, f.session.state);
        } else {
            let error = opened
                .err()
                .expect("fresh N material or current-rule failure must reject after M succeeds");
            let ProjectResourceSessionError::Command(command) = &error else {
                panic!("expected N validation error for {target_kind:?}/{fault:?}: {error:?}");
            };
            assert!(
                command
                    .message
                    .contains("cold Save frozen state validation: "),
                "the failure must come from independent N, not an earlier M pass: {error:?}"
            );
            if fault == Fault::RevokeValidator {
                assert!(
                    command
                        .message
                        .contains("frozen N current validator revoked"),
                    "{error:?}"
                );
            }
            if fault == Fault::NarrowBody {
                assert!(
                    command
                        .message
                        .contains("frozen Save reuse rules changed after validation began"),
                    "the fresh-read guard itself must reject the changed profile: {error:?}"
                );
            }
        }
        restore.restore();
        assert_eq!(
            full_tree_hashes(&f.root),
            files,
            "reader never repairs/writes; only explicit injected bytes are restored"
        );
    }
}

#[test]
fn frozen_save_fresh_request_missing_and_same_length_corruption_are_rejected() {
    pollster::block_on(assert_frozen_failure(
        Target::Request,
        &[Fault::Missing, Fault::Corrupt],
    ));
}
#[test]
fn frozen_save_fresh_delta_missing_and_same_length_corruption_are_rejected() {
    pollster::block_on(assert_frozen_failure(
        Target::Delta,
        &[Fault::Missing, Fault::Corrupt],
    ));
}
#[test]
fn frozen_save_fresh_full_ancestor_missing_and_same_length_corruption_are_rejected() {
    pollster::block_on(assert_frozen_failure(
        Target::FullAncestor,
        &[Fault::Missing, Fault::Corrupt],
    ));
}
#[test]
fn frozen_save_current_validator_revoked_during_fresh_request_is_rejected() {
    pollster::block_on(assert_frozen_failure(
        Target::Request,
        &[Fault::RevokeValidator],
    ));
}
#[test]
fn frozen_save_current_body_profile_narrowed_during_fresh_request_is_rejected() {
    pollster::block_on(assert_frozen_failure(Target::Request, &[Fault::NarrowBody]));
}
