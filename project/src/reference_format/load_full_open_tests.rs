//! 只验证Cold Full opener接线与完整资格；不冒称作者/历史/实际存储证明。
use super::{super::history_walk::retained_entry_future, *};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_storage::{MemoryStorage, OperationContext, Storage};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
struct Body;
impl crate::ProjectDomainWorkingState for Body {
    fn schema(&self) -> &str {
        "test.full-open.working"
    }
    fn encoded_size_upper_bound(&self) -> usize {
        4
    }
    fn encode(&self) -> Vec<u8> {
        b"body".to_vec()
    }
    fn referenced_assets(&self) -> &[crate::ProjectDomainAssetReference] {
        &[]
    }
    fn preparation_metrics(&self) -> Option<crate::ProjectDomainPreparationMetrics> {
        Some(crate::ProjectDomainPreparationMetrics {
            canonical_bytes: 4,
            snapshot_bytes: 8,
            snapshot_rows: 1,
            retained_bytes: 128,
            static_schema_bytes: 8,
            style_projection_bytes: 0,
            style_work_units: 0,
            style_staged_bytes: 0,
        })
    }
    fn prepare_action(
        &self,
        _: AssetId,
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<Option<crate::ProjectDomainDeltaResult>> {
        Ok(None)
    }
    fn transition(
        &self,
        _: &serde_json::Value,
        _: bool,
    ) -> Result<Arc<dyn crate::ProjectDomainWorkingState>> {
        Err(invalid("not an author fixture"))
    }
}
struct OpeningAdapter {
    calls: Arc<AtomicUsize>,
    denied: Arc<AtomicBool>,
    enabled: bool,
    combined: Option<Arc<CombinedOpeningCalls>>,
}

#[derive(Default)]
struct CombinedOpeningCalls {
    current: AtomicUsize,
    exact: AtomicUsize,
    standalone_canonical: AtomicUsize,
    extra_capacity: AtomicUsize,
    changed_current_canonical: AtomicBool,
    changed_combined_canonical: AtomicBool,
    retained_root: AtomicUsize,
}

impl ProjectDomainAdapter for OpeningAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        "test.full_open".parse().unwrap()
    }
    fn supports(&self, _: &db::AssetKind) -> bool {
        true
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>> {
        Err(invalid("not an author fixture"))
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<()> {
        require(
            bytes == b"body" || (self.combined.is_some() && (bytes == b"old!" || bytes == b"diff")),
            "test opener complete bytes",
        )
    }
    fn open_working_state(
        &self,
        _: AssetId,
        bytes: &[u8],
    ) -> Result<Option<Arc<dyn crate::ProjectDomainWorkingState>>> {
        self.validate_document(bytes)?;
        if self.denied.load(Ordering::SeqCst) {
            return Err(invalid("current opener revoked"));
        }
        Ok(Some(Arc::new(Body)))
    }
    fn canonical_image_bytes(&self, _: AssetId, bytes: &[u8]) -> Result<Vec<u8>> {
        self.validate_document(bytes)?;
        if let Some(combined) = &self.combined {
            combined.standalone_canonical.fetch_add(1, Ordering::SeqCst);
            return Ok(
                if combined.changed_current_canonical.load(Ordering::SeqCst) {
                    b"diff".to_vec()
                } else {
                    b"body".to_vec()
                },
            );
        }
        Ok(bytes.to_vec())
    }
    fn full_image_open_upper_bound(
        &self,
        _: AssetId,
        _: &[u8],
        _: ProjectDomainFullImageOpenKind,
        _: &mut dyn crate::ProjectDomainPreparationBudget,
    ) -> Result<Option<crate::ProjectDomainWorkingStateOpenUpperBound>> {
        Ok(self
            .combined
            .as_ref()
            .map(|_| crate::ProjectDomainWorkingStateOpenUpperBound {
                work_units: 1024,
                staged_bytes: 1024,
                resident_bytes: 1024,
            }))
    }
    fn open_full_image(
        &self,
        _: AssetId,
        bytes: &[u8],
        kind: ProjectDomainFullImageOpenKind,
    ) -> Result<ProjectDomainFullImageOpening> {
        let calls = self.combined.as_ref().expect("combined fixture opt-in");
        match kind {
            ProjectDomainFullImageOpenKind::Current => {
                require(bytes == b"body", "combined fixture current bytes")?;
                calls.current.fetch_add(1, Ordering::SeqCst);
            }
            ProjectDomainFullImageOpenKind::Exact => {
                require(bytes == b"old!", "combined fixture history bytes")?;
                calls.exact.fetch_add(1, Ordering::SeqCst);
            }
        }
        let mut canonical = Vec::with_capacity(4 + calls.extra_capacity.load(Ordering::SeqCst));
        canonical.extend_from_slice(if calls.changed_combined_canonical.load(Ordering::SeqCst) {
            b"diff"
        } else {
            b"body"
        });
        Ok(ProjectDomainFullImageOpening {
            working_state: Arc::new(Body),
            canonical,
        })
    }
    fn full_image_open_retained_root_upper_bound(
        &self,
        _: AssetId,
        _: ProjectDomainFullImageOpenKind,
        _: &dyn crate::ProjectDomainWorkingState,
    ) -> Option<u64> {
        let bytes = self.combined.as_ref()?.retained_root.load(Ordering::SeqCst);
        (bytes != 0).then_some(bytes as u64)
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult> {
        Err(invalid("not an author fixture"))
    }
    fn persistence_descriptor(&self) -> Option<crate::ProjectDomainPersistenceDescriptor> {
        Some(crate::ProjectDomainPersistenceDescriptor {
            canonical_codec: "test.full-open.codec",
            canonical_version: 1,
            working_schema: "test.full-open.working",
            delta_version: 1,
            operations: &[],
            max_body_bytes: 64,
            max_delta_bytes: 64,
            max_paired_diff_bytes: 64,
        })
    }
    fn supports_retained_working_state_open(&self) -> bool {
        self.enabled
    }
    fn working_state_open_upper_bound(
        &self,
        _: AssetId,
        _: &[u8],
        budget: &mut dyn crate::ProjectDomainPreparationBudget,
    ) -> Result<Option<crate::ProjectDomainWorkingStateOpenUpperBound>> {
        budget.reserve(1, 1, 1)?;
        Ok(Some(crate::ProjectDomainWorkingStateOpenUpperBound {
            work_units: 1 << 20,
            staged_bytes: 1 << 20,
            resident_bytes: 1 << 20,
        }))
    }
    fn validate_retained_working_state_open(
        &self,
        _: AssetId,
        bytes: &[u8],
        root: &dyn crate::ProjectDomainWorkingState,
    ) -> Result<Option<(BlobId, u64)>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.denied.load(Ordering::SeqCst) {
            return Err(invalid("current opener revoked"));
        }
        require(bytes == root.encode(), "actual current bytes differ")?;
        Ok(Some((BlobId::for_bytes(bytes), bytes.len() as u64)))
    }
}
struct Fixture {
    storage: MemoryStorage,
    project: db::ProjectId,
    state: ProjectResourceState,
    index: Index,
    domains: Vec<Arc<dyn ProjectDomainAdapter>>,
    owner: AssetId,
    raw: ObjectRef,
    codec: CodecIdentity,
    calls: Arc<AtomicUsize>,
    denied: Arc<AtomicBool>,
}
impl Fixture {
    fn new(enabled: bool) -> Self {
        let mut ids = SequenceIdGenerator::new(0x0f011);
        let project = ids.generate();
        let owner = ids.generate();
        let calls = Arc::new(AtomicUsize::new(0));
        let denied = Arc::new(AtomicBool::new(false));
        let domains: Vec<Arc<dyn ProjectDomainAdapter>> = vec![Arc::new(OpeningAdapter {
            calls: calls.clone(),
            denied: denied.clone(),
            enabled,
            combined: None,
        })];
        let codec = runtime::descriptor(domains[0].as_ref()).unwrap();
        let mut catalog = db::ResourceCatalog::new(project, "primitive");
        catalog.assets.insert(
            owner,
            db::AssetRecord {
                id: owner,
                kind: db::AssetKind::Binary,
                path: db::AssetPath::new("memory.bin").unwrap(),
                display_name: "memory".into(),
                tags: Default::default(),
                current_revision: None,
                created_at: catalog.created_at,
                updated_at: catalog.updated_at,
            },
        );
        Self {
            storage: MemoryStorage::default(),
            project,
            state: ProjectResourceState::new(catalog, BTreeMap::new()).unwrap(),
            index: Index::default(),
            domains,
            owner,
            raw: ObjectRef {
                role: Role::RawBody,
                version: VERSION,
                project,
                length: 4,
                digest: BlobId::for_bytes(b"body"),
            },
            codec,
            calls,
            denied,
        }
    }
    fn images(&self) -> Images<'_, MemoryStorage> {
        let id = SequenceIdGenerator::new(0x0f012).generate();
        let body = ProjectDocumentBytes::with_baseline(Arc::new(Body), b"body".to_vec());
        let found = ResolvedImage {
            record: image_record::retain(
                Image {
                    pinned_content: Vec::new(),
                    auxiliary: Vec::new(),
                    id,
                    owner: self.owner,
                    author_revision: 1,
                    codec: self.codec.clone(),
                    representation: Representation::Full {
                        body: self.raw.clone(),
                        semantic_digest: self.raw.digest,
                    },
                },
                &mut Budget::cold(),
            )
            .unwrap(),
            body,
            canonical_len: Some(4),
            opened_by: Some(self.domains[0].clone()),
            transition_proof: None,
        };
        Images {
            storage: &self.storage,
            project: self.project,
            state: &self.state,
            domains: &self.domains,
            index: Some(&self.index),
            warm_images: None,
            catalogs: Some(cold_catalog::ColdCatalogs::default()),
            resolved: BTreeMap::from([(id, found)]),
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
#[test]
fn cold_full_same_complete_body_uses_current_opener_and_keeps_same_root_identity() {
    let f = Fixture::new(true);
    let images = f.images();
    let before = images
        .resolved
        .values()
        .next()
        .unwrap()
        .body
        .root_identity();
    let found = images
        .retained_full_open(
            f.owner,
            &f.codec,
            &f.raw,
            f.raw.digest,
            b"body",
            &f.domains[0],
            &mut Budget::cold(),
        )
        .unwrap()
        .unwrap();
    assert_eq!(found.0.root_identity(), before);
    assert_eq!(found.1, 4);
    assert_eq!(f.calls.load(Ordering::SeqCst), 1);
    f.denied.store(true, Ordering::SeqCst);
    assert!(
        images
            .retained_full_open(
                f.owner,
                &f.codec,
                &f.raw,
                f.raw.digest,
                b"body",
                &f.domains[0],
                &mut Budget::cold()
            )
            .is_err()
    );
    assert_eq!(f.calls.load(Ordering::SeqCst), 2);
}
#[test]
fn cold_full_complete_owner_codec_raw_ref_semantic_and_adapter_identity_are_required() {
    let f = Fixture::new(true);
    let images = f.images();
    let other: Arc<dyn ProjectDomainAdapter> = Arc::new(OpeningAdapter {
        calls: f.calls.clone(),
        denied: f.denied.clone(),
        enabled: true,
        combined: None,
    });
    assert!(
        images
            .retained_full_open(
                f.owner,
                &f.codec,
                &f.raw,
                f.raw.digest,
                b"body",
                &other,
                &mut Budget::cold()
            )
            .unwrap()
            .is_none()
    );
    let wrong_owner = SequenceIdGenerator::new(0x0f013).generate();
    assert!(
        images
            .retained_full_open(
                wrong_owner,
                &f.codec,
                &f.raw,
                f.raw.digest,
                b"body",
                &f.domains[0],
                &mut Budget::cold()
            )
            .unwrap()
            .is_none()
    );
    let mut codec = f.codec.clone();
    codec.delta_version += 1;
    assert!(
        images
            .retained_full_open(
                f.owner,
                &codec,
                &f.raw,
                f.raw.digest,
                b"body",
                &f.domains[0],
                &mut Budget::cold()
            )
            .unwrap()
            .is_none()
    );
    assert!(
        images
            .retained_full_open(
                f.owner,
                &f.codec,
                &f.raw,
                BlobId::for_bytes(b"other-semantic"),
                b"body",
                &f.domains[0],
                &mut Budget::cold()
            )
            .unwrap()
            .is_none()
    );
    for field in 0..5 {
        let mut raw = f.raw.clone();
        match field {
            0 => raw.length += 1,
            1 => raw.role = Role::Image,
            2 => raw.version += 1,
            3 => raw.project = SequenceIdGenerator::new(0x0f014).generate(),
            _ => raw.digest = BlobId::for_bytes(b"other-raw"),
        }
        assert!(
            images
                .retained_full_open(
                    f.owner,
                    &f.codec,
                    &raw,
                    f.raw.digest,
                    b"body",
                    &f.domains[0],
                    &mut Budget::cold()
                )
                .unwrap_or(None)
                .is_none()
        );
    }
    assert_eq!(f.calls.load(Ordering::SeqCst), 0);
}
#[test]
fn cold_full_default_off_and_warm_paths_do_not_borrow_roots() {
    let f = Fixture::new(false);
    let images = f.images();
    assert!(
        images
            .retained_full_open(
                f.owner,
                &f.codec,
                &f.raw,
                f.raw.digest,
                b"body",
                &f.domains[0],
                &mut Budget::cold()
            )
            .unwrap()
            .is_none()
    );
    let f = Fixture::new(true);
    let mut images = f.images();
    images.index = None;
    assert!(
        images
            .retained_full_open(
                f.owner,
                &f.codec,
                &f.raw,
                f.raw.digest,
                b"body",
                &f.domains[0],
                &mut Budget::cold()
            )
            .unwrap()
            .is_none()
    );
    assert_eq!(f.calls.load(Ordering::SeqCst), 0);
}

#[test]
fn cold_full_resolver_fresh_image_and_raw_cas_are_required_even_with_a_matching_root() {
    pollster::block_on(async {
        let mut f = Fixture::new(true);
        let mut ids = SequenceIdGenerator::new(0x0f016);
        let mut batch = ObjectBatch::default();
        let raw = batch
            .raw(
                f.project,
                Arc::from(b"body".as_slice()),
                &mut Budget::cold(),
            )
            .unwrap();
        assert_eq!(raw, f.raw);
        let mut slots = Vec::new();
        for revision in 2..=4 {
            let id: ImageId = ids.generate();
            let record = Image {
                pinned_content: Vec::new(),
                auxiliary: Vec::new(),
                id,
                owner: f.owner,
                author_revision: revision,
                codec: f.codec.clone(),
                representation: Representation::Full {
                    body: raw.clone(),
                    semantic_digest: raw.digest,
                },
            };
            let reference = batch
                .put(f.project, Role::Image, &record, &mut Budget::cold())
                .unwrap();
            f.index = f
                .index
                .put(id.to_string(), reference.clone(), &mut Budget::cold())
                .unwrap();
            slots.push((id, reference));
        }
        batch
            .persist(&f.storage, &mut Budget::cold())
            .await
            .unwrap();
        let mut images = f.images();
        let old_identity = images
            .resolved
            .values()
            .next()
            .unwrap()
            .body
            .root_identity();
        let first = images
            .get(slots[0].0, f.owner, &mut Budget::cold())
            .await
            .unwrap();
        assert_eq!(first.body.root_identity(), old_identity);
        assert_eq!(first.record.author_revision, 2);
        assert_eq!(f.calls.load(Ordering::SeqCst), 1);
        let raw_path = crate::publication::resource_object_path(raw.digest).unwrap();
        f.storage.remove(&raw_path).unwrap();
        assert!(
            images
                .get(slots[1].0, f.owner, &mut Budget::cold())
                .await
                .is_err()
        );
        assert_eq!(
            f.calls.load(Ordering::SeqCst),
            1,
            "missing physical RawBody fails before the retained opener"
        );
        f.storage
            .write_atomic(&raw_path, b"b0dy", &OperationContext::default())
            .unwrap();
        assert!(
            images
                .get(slots[1].0, f.owner, &mut Budget::cold())
                .await
                .is_err()
        );
        assert_eq!(
            f.calls.load(Ordering::SeqCst),
            1,
            "same-length corrupt RawBody cannot use RAM bytes"
        );
        f.storage
            .write_atomic(&raw_path, b"body", &OperationContext::default())
            .unwrap();
        let image_path = crate::publication::resource_object_path(slots[2].1.digest).unwrap();
        f.storage.remove(&image_path).unwrap();
        assert!(
            images
                .get(slots[2].0, f.owner, &mut Budget::cold())
                .await
                .is_err()
        );
        assert_eq!(
            f.calls.load(Ordering::SeqCst),
            1,
            "a missing new Image cannot be fabricated from an old owning root"
        );
    });
}

async fn combined_full_fixture() -> (Fixture, Arc<CombinedOpeningCalls>, ImageId, ObjectRef) {
    let mut f = Fixture::new(false);
    let calls = Arc::new(CombinedOpeningCalls::default());
    f.domains[0] = Arc::new(OpeningAdapter {
        enabled: false,
        calls: f.calls.clone(),
        denied: f.denied.clone(),
        combined: Some(calls.clone()),
    });
    let id: ImageId = SequenceIdGenerator::new(0x0f017).generate();
    let mut batch = ObjectBatch::default();
    let mut b = Budget::cold();
    let mut image = |bytes: &[u8]| {
        let body = batch.raw(f.project, Arc::from(bytes), &mut b).unwrap();
        let record = Image {
            id,
            owner: f.owner,
            author_revision: 1,
            codec: f.codec.clone(),
            pinned_content: Vec::new(),
            auxiliary: Vec::new(),
            representation: Representation::Full {
                body,
                semantic_digest: f.raw.digest,
            },
        };
        batch.put(f.project, Role::Image, &record, &mut b).unwrap()
    };
    let current = image(b"body");
    let exact = image(b"old!");
    f.index = f.index.put(id.to_string(), current, &mut b).unwrap();
    batch.persist(&f.storage, &mut b).await.unwrap();
    (f, calls, id, exact)
}

#[test]
fn combined_full_reuses_only_verified_old_canonical_and_recomputes_current() {
    pollster::block_on(async {
        let (f, calls, id, exact) = combined_full_fixture().await;
        let mut images = f.images();
        let resolved = images
            .get_exact(&exact, id, f.owner, &mut Budget::cold())
            .await
            .unwrap();
        assert_eq!(resolved.body.materialize(4).unwrap(), b"old!");
        assert_eq!(calls.current.load(Ordering::SeqCst), 1);
        assert_eq!(calls.exact.load(Ordering::SeqCst), 1);
        assert_eq!(calls.standalone_canonical.load(Ordering::SeqCst), 1);

        calls
            .changed_current_canonical
            .store(true, Ordering::SeqCst);
        let mut images = f.images();
        let error = images
            .get_exact(&exact, id, f.owner, &mut Budget::cold())
            .await
            .err()
            .unwrap();
        assert!(
            error
                .message
                .contains("exact historical/current image canonical equivalence")
        );
        assert!(images.exact.is_empty());
        assert_eq!(calls.standalone_canonical.load(Ordering::SeqCst), 2);
    });
}

#[test]
fn combined_full_rejects_excess_canonical_capacity_and_wrong_semantic_digest() {
    pollster::block_on(async {
        let (f, calls, id, exact) = combined_full_fixture().await;
        calls.extra_capacity.store(256, Ordering::SeqCst);
        let mut images = f.images();
        let error = images
            .get(id, f.owner, &mut Budget::cold())
            .await
            .err()
            .unwrap();
        assert!(
            error
                .message
                .contains("combined Full canonical returned capacity")
        );
        assert!(!images.resolved.contains_key(&id));

        calls.extra_capacity.store(134, Ordering::SeqCst);
        let error = images
            .get_exact(&exact, id, f.owner, &mut Budget::cold())
            .await
            .err()
            .unwrap();
        assert!(
            error
                .message
                .contains("combined Full canonical returned capacity")
        );
        assert!(images.resolved.contains_key(&id));
        assert!(images.exact.is_empty());
        assert_eq!(calls.standalone_canonical.load(Ordering::SeqCst), 0);

        calls.extra_capacity.store(0, Ordering::SeqCst);
        calls
            .changed_combined_canonical
            .store(true, Ordering::SeqCst);
        let mut images = f.images();
        let error = images
            .get(id, f.owner, &mut Budget::cold())
            .await
            .err()
            .unwrap();
        assert!(
            error
                .message
                .contains("combined Full semantic image digest")
        );
        assert!(!images.resolved.contains_key(&id));
    });
}

#[test]
fn combined_full_resident_settles_after_core_checks_and_keeps_full_peak_admission() {
    use crate::domain_preparation::{charge, with_full_image_open_budget};
    const PEAK: u64 = 1024;
    const RETAINED: usize = 128;
    const CAPACITY: u64 = 16;
    let (f, calls, _, _) = pollster::block_on(combined_full_fixture());
    let adapter = f.domains[0].as_ref();
    let profile = adapter.persistence_descriptor().unwrap();
    calls
        .extra_capacity
        .store((CAPACITY - 4) as usize, Ordering::SeqCst);
    for (kind, bytes) in [
        (ProjectDomainFullImageOpenKind::Current, b"body"),
        (ProjectDomainFullImageOpenKind::Exact, b"old!"),
    ] {
        for (reported, reject) in [
            (0, false),
            (1024, false),
            (RETAINED, false),
            (RETAINED, true),
        ] {
            calls.retained_root.store(reported, Ordering::SeqCst);
            let mut b = Budget::cold();
            let before = b.remaining_allowance();
            let bytes = bytes.to_vec();
            let raw = bytes.capacity() as u64;
            if kind == ProjectDomainFullImageOpenKind::Exact {
                b.resident(bytes.len() as u64).unwrap();
            }
            let result = with_full_image_open_budget(
                adapter,
                f.owner,
                bytes,
                kind,
                profile,
                &mut b,
                |b, _, opened| {
                    assert_eq!(opened.canonical.capacity() as u64, CAPACITY);
                    assert_eq!(
                        b.remaining_allowance().resident,
                        before.resident - raw - PEAK
                    );
                    charge(b, 3, 5, 7)?;
                    require(!reject, "fixture Core output check")
                },
                |_, _, _| panic!("combined opening may not fall back"),
            );
            assert_eq!(result.is_err(), reject);
            let after = b.remaining_allowance();
            let settled = if reported == RETAINED && !reject {
                RETAINED as u64 + CAPACITY
            } else {
                PEAK
            };
            assert_eq!(before.work - after.work, PEAK + 3);
            assert_eq!(before.stage - after.stage, PEAK + 5);
            assert_eq!(before.resident - after.resident, raw + settled + 7);
        }
    }

    let mut b = Budget::cold();
    let before = b.remaining_allowance();
    let raw = b"bad!".to_vec();
    let raw_capacity = raw.capacity() as u64;
    let rejected = with_full_image_open_budget(
        adapter,
        f.owner,
        raw,
        ProjectDomainFullImageOpenKind::Current,
        profile,
        &mut b,
        |_, _, _| -> Result<()> { panic!("failed opener must not finish") },
        |_, _, _| panic!("failed opener must not fall back"),
    );
    assert!(rejected.is_err());
    let after = b.remaining_allowance();
    assert_eq!(before.work - after.work, PEAK);
    assert_eq!(before.stage - after.stage, PEAK);
    assert_eq!(before.resident - after.resident, PEAK + raw_capacity);

    let mut b = Budget::cold();
    let raw = b"body".to_vec();
    b.resident(b.remaining_allowance().resident - (PEAK + raw.capacity() as u64 - 1))
        .unwrap();
    let before = calls.current.load(Ordering::SeqCst);
    let rejected = with_full_image_open_budget(
        adapter,
        f.owner,
        raw,
        ProjectDomainFullImageOpenKind::Current,
        profile,
        &mut b,
        |_, _, _| -> Result<()> { panic!("peak must be prepaid") },
        |_, _, _| panic!("failed peak must not fall back"),
    );
    assert!(rejected.is_err());
    assert_eq!(calls.current.load(Ordering::SeqCst), before);
}

#[test]
fn absent_prior_state_checks_entry_identity_without_allocating_a_reuse_future() {
    let fixture = Fixture::new(false);
    let mut images = fixture.images();
    assert!(images.entry_reuse.is_none());
    let mut reference = fixture.raw.clone();
    reference.role = Role::HistoryEntry;
    let mut owner = Budget::cold();
    let mut zero = owner.take_allowance(0, 0, 0, 0, 0).unwrap();
    let before = zero.remaining_allowance();
    let pending = retained_entry_future(&mut images, &reference, &mut zero).unwrap();
    assert!(pending.is_none());
    drop(pending);
    assert_eq!(zero.remaining_allowance(), before);
    for field in 0..5 {
        let mut invalid_reference = reference.clone();
        match field {
            0 => invalid_reference.role = Role::RawBody,
            1 => invalid_reference.version += 1,
            2 => invalid_reference.project = SequenceIdGenerator::new(0xf0e2).generate(),
            3 => invalid_reference.length = 0,
            _ => invalid_reference.length = Role::HistoryEntry.cap() + 1,
        }
        match retained_entry_future(&mut images, &invalid_reference, &mut zero) {
            Err(error) => assert_eq!(error.code, crate::ProjectErrorCode::InvalidRequest),
            Ok(_) => panic!("absent prior must still reject invalid entry field {field}"),
        }
        assert_eq!(zero.remaining_allowance(), before);
    }
    assert_eq!(fixture.calls.load(Ordering::SeqCst), 0);
}

#[path = "load_saved_baseline_tests.rs"]
mod saved_baseline_tests;
