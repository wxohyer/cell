//! Current-Index declaration scans use real CAS reads and the real Images
//! resolver. No test pre-populates the resolved map or grants a byte proof.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_storage::{MemoryStorage, OperationContext, Storage};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const SCHEMA: &str = "test.image-inventory.working";

struct Body;
impl crate::ProjectDomainWorkingState for Body {
    fn schema(&self) -> &str {
        SCHEMA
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
        Err(invalid("Image inventory is not an author-command fixture"))
    }
    fn requires_transition_budget(&self) -> bool {
        true
    }
    fn retained_root_upper_bound(&self) -> Option<u64> {
        Some(128)
    }
    fn transition_upper_bound(
        &self,
        _: &serde_json::Value,
        _: bool,
        _: u64,
    ) -> Result<Option<crate::ProjectDomainTypedActionUpperBound>> {
        Ok(Some(crate::ProjectDomainTypedActionUpperBound {
            work_units: 1 << 20,
            staged_bytes: 1 << 20,
            resident_bytes: 1 << 20,
        }))
    }
    fn transition(
        &self,
        delta: &serde_json::Value,
        _: bool,
    ) -> Result<Arc<dyn crate::ProjectDomainWorkingState>> {
        require(
            *delta == serde_json::json!({"keep":true}),
            "complete fixture delta",
        )?;
        Ok(Arc::new(Self))
    }
}

struct Adapter {
    opens: Arc<AtomicUsize>,
    denied: Arc<AtomicBool>,
}
impl ProjectDomainAdapter for Adapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        "test.image_inventory".parse().unwrap()
    }
    fn supports(&self, _: &db::AssetKind) -> bool {
        true
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>> {
        Err(invalid("Image inventory is not an author-command fixture"))
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<()> {
        require(
            !self.denied.load(Ordering::SeqCst),
            "current inventory validator revoked",
        )?;
        require(bytes == b"body", "complete inventory body")
    }
    fn open_working_state(
        &self,
        _: AssetId,
        bytes: &[u8],
    ) -> Result<Option<Arc<dyn crate::ProjectDomainWorkingState>>> {
        self.validate_document(bytes)?;
        self.opens.fetch_add(1, Ordering::SeqCst);
        Ok(Some(Arc::new(Body)))
    }
    fn canonical_image_bytes(&self, _: AssetId, bytes: &[u8]) -> Result<Vec<u8>> {
        self.validate_document(bytes)?;
        Ok(bytes.to_vec())
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult> {
        Err(invalid("Image inventory is not an author-command fixture"))
    }
    fn persistence_descriptor(&self) -> Option<crate::ProjectDomainPersistenceDescriptor> {
        Some(crate::ProjectDomainPersistenceDescriptor {
            canonical_codec: "test.image-inventory.codec",
            canonical_version: 1,
            working_schema: SCHEMA,
            delta_version: 1,
            operations: &[],
            max_body_bytes: 64,
            max_delta_bytes: 64,
            max_paired_diff_bytes: 64,
        })
    }
    fn validate_persisted_delta(
        &self,
        _: AssetId,
        schema: &str,
        delta: &serde_json::Value,
    ) -> Result<&'static [&'static str]> {
        require(schema == SCHEMA, "inventory delta schema")?;
        require(
            *delta == serde_json::json!({"keep":true}),
            "complete fixture delta",
        )?;
        Ok(&[])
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
    slots: Vec<(ImageId, ObjectRef)>,
    opens: Arc<AtomicUsize>,
    denied: Arc<AtomicBool>,
}
impl Fixture {
    async fn new(count: usize) -> Self {
        let mut ids = SequenceIdGenerator::new(0x494d_4753_1000);
        let project = ids.generate();
        let owner = ids.generate();
        let opens = Arc::new(AtomicUsize::new(0));
        let denied = Arc::new(AtomicBool::new(false));
        let domains: Vec<Arc<dyn ProjectDomainAdapter>> = vec![Arc::new(Adapter {
            opens: opens.clone(),
            denied: denied.clone(),
        })];
        let codec = runtime::descriptor(domains[0].as_ref()).unwrap();
        let mut catalog = db::ResourceCatalog::new(project, "inventory fixture");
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
        let storage = MemoryStorage::default();
        let mut batch = ObjectBatch::default();
        let mut b = Budget::cold();
        let raw = batch
            .raw(project, Arc::from(b"body".as_slice()), &mut b)
            .unwrap();
        let mut value = Self {
            storage,
            project,
            state: ProjectResourceState::new(catalog, BTreeMap::new()).unwrap(),
            index: Index::default(),
            domains,
            owner,
            raw,
            codec,
            slots: Vec::new(),
            opens,
            denied,
        };
        for ordinal in 0..count {
            let id = ids.generate();
            let record = value.full(id, u64::from(ordinal == 0));
            let reference = batch.put(project, Role::Image, &record, &mut b).unwrap();
            value.index = value
                .index
                .put(id.to_string(), reference.clone(), &mut b)
                .unwrap();
            value.slots.push((id, reference));
        }
        batch.persist(&value.storage, &mut b).await.unwrap();
        value
    }
    fn full(&self, id: ImageId, revision: u64) -> Image {
        Image {
            pinned_content: Vec::new(),
            auxiliary: Vec::new(),
            id,
            owner: self.owner,
            author_revision: revision,
            codec: self.codec.clone(),
            representation: Representation::Full {
                body: self.raw.clone(),
                semantic_digest: self.raw.digest,
            },
        }
    }
    fn images(&self) -> Images<'_, MemoryStorage> {
        Images {
            storage: &self.storage,
            project: self.project,
            state: &self.state,
            domains: &self.domains,
            index: Some(&self.index),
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

fn canonical_key_resident(id: ImageId) -> u64 {
    let mut b = Budget::cold();
    let before = b.remaining_allowance().resident;
    super::super::warm_image_lookup::image_key(id, &mut b).unwrap();
    before - b.remaining_allowance().resident
}
fn scan_budget(resident: u64) -> Budget {
    Budget::cold()
        .take_allowance(100_000, 1 << 20, 1 << 24, 1 << 20, resident)
        .unwrap()
}

#[test]
fn shared_image_record_charges_all_axes_and_moves_existing_payload_without_deep_clone() {
    pollster::block_on(async {
        let f = Fixture::new(1).await;
        let record = || {
            let mut value = f.full(f.slots[0].0, 1);
            value.pinned_content.push(db::BlobReference {
                role: "dependency.body".into(),
                blob: f.raw.digest,
                len: f.raw.length,
            });
            value.auxiliary.push(db::BlobReference {
                role: "sidecar".into(),
                blob: f.raw.digest,
                len: f.raw.length,
            });
            value
        };
        // Retain owns an already decoded record. Record construction and the
        // independent byte oracle are outside its fixed-carrier budget window.
        let owned = record();
        let expected = serde_json::to_vec(&owned).unwrap();
        let strings = [
            owned.codec.domain.as_ptr(),
            owned.codec.canonical_codec.as_ptr(),
            owned.codec.working_schema.as_ptr(),
            owned.pinned_content[0].role.as_ptr(),
            owned.auxiliary[0].role.as_ptr(),
        ];
        let vectors = [owned.pinned_content.as_ptr(), owned.auxiliary.as_ptr()];
        let capacities = [owned.pinned_content.capacity(), owned.auxiliary.capacity()];
        let mut b = Budget::cold();
        let before = b.remaining_allowance();
        let shared = image_record::retain(owned, &mut b).unwrap();
        let after = b.remaining_allowance();
        let charge = before.resident - after.resident;
        assert!(
            charge >= (std::mem::size_of::<Image>() + 2 * std::mem::size_of::<usize>() + 64) as u64,
            "the first Arc pays its Image carrier, control counters and original guard"
        );
        assert_eq!(before.work - after.work, charge);
        assert_eq!(before.stage - after.stage, charge);
        assert_eq!(before.visits, after.visits);
        assert_eq!(before.logical_io, after.logical_io);
        assert_eq!(Arc::strong_count(&shared), 1);
        assert_eq!(serde_json::to_vec(shared.as_ref()).unwrap(), expected);
        assert_eq!(
            [
                shared.codec.domain.as_ptr(),
                shared.codec.canonical_codec.as_ptr(),
                shared.codec.working_schema.as_ptr(),
                shared.pinned_content[0].role.as_ptr(),
                shared.auxiliary[0].role.as_ptr(),
            ],
            strings,
            "moving into the paid Arc preserves all existing String buffers"
        );
        assert_eq!(
            [shared.pinned_content.as_ptr(), shared.auxiliary.as_ptr()],
            vectors,
            "moving the record does not deep-clone either Vec"
        );
        assert_eq!(
            [
                shared.pinned_content.capacity(),
                shared.auxiliary.capacity()
            ],
            capacities
        );

        // Exercise the actual budget failures and their existing charge order.
        // This is not an allocator event counter: the separate source review
        // verifies that retain calls Arc::new only after all three charges.
        for axis in 0..3 {
            let owned = record();
            let mut available = [charge; 3];
            available[axis] -= 1;
            let mut limited = Budget::cold()
                .take_allowance(7, 11, available[0], available[1], available[2])
                .unwrap();
            let error = image_record::retain(owned, &mut limited).unwrap_err();
            assert_eq!(error.code, crate::ProjectErrorCode::BudgetExceeded);
            let expected = ["object pass work", "staging", "decoded resident"][axis];
            assert!(error.message.contains(expected), "axis {axis}: {error:?}");
            let left = limited.remaining_allowance();
            let actual = [left.work, left.stage, left.resident];
            for index in 0..3 {
                assert_eq!(
                    actual[index],
                    if index < axis { 0 } else { available[index] }
                );
            }
            assert_eq!((left.visits, left.logical_io), (7, 11));
        }
        let owned = record();
        let mut exact = Budget::cold()
            .take_allowance(7, 11, charge, charge, charge)
            .unwrap();
        let retained = image_record::retain(owned, &mut exact).unwrap();
        assert_eq!(serde_json::to_vec(retained.as_ref()).unwrap(), expected);
        let left = exact.remaining_allowance();
        assert_eq!((left.work, left.stage, left.resident), (0, 0, 0));
        assert_eq!((left.visits, left.logical_io), (7, 11));
        println!(
            "IMAGE_RECORD_RETAIN paid_work={charge} paid_stage={charge} paid_resident={charge} moved_strings=5 moved_vectors=2"
        );
    });
}

#[test]
fn current_resolved_inventory_keeps_fresh_io_and_eliminates_exact_repeated_decode_charge() {
    pollster::block_on(async {
        let f = Fixture::new(16).await;
        let mut images = f.images();
        for (id, _) in &f.slots {
            let opened = images.get(*id, f.owner, &mut Budget::cold()).await.unwrap();
            assert!(Arc::ptr_eq(&opened.record, &images.resolved[id].record));
            let mut cached_budget = Budget::cold().take_allowance(0, 0, 0, 0, 0).unwrap();
            let cached = images.get(*id, f.owner, &mut cached_budget).await.unwrap();
            assert!(Arc::ptr_eq(&opened.record, &cached.record));
            assert_eq!(
                opened.record.codec.domain.as_ptr(),
                cached.record.codec.domain.as_ptr()
            );
            assert_eq!(
                opened.record.codec.canonical_codec.as_ptr(),
                cached.record.codec.canonical_codec.as_ptr()
            );
            assert_eq!(
                opened.record.codec.working_schema.as_ptr(),
                cached.record.codec.working_schema.as_ptr()
            );
            let left = cached_budget.remaining_allowance();
            assert_eq!(
                (
                    left.visits,
                    left.logical_io,
                    left.work,
                    left.stage,
                    left.resident
                ),
                (0, 0, 0, 0, 0),
                "actual cached get returns the shared record without new budget charges"
            );
        }
        assert_eq!(f.opens.load(Ordering::SeqCst), f.slots.len());
        let mut legacy = Budget::cold();
        let old = legacy.remaining_allowance();
        for (id, reference) in &f.slots {
            let record: Image =
                codec::read(&f.storage, reference, f.project, Role::Image, &mut legacy)
                    .await
                    .unwrap();
            assert_eq!(
                serde_json::to_vec(&record).unwrap(),
                serde_json::to_vec(images.resolved[id].record.as_ref()).unwrap()
            );
            images.get(*id, record.owner, &mut legacy).await.unwrap();
        }
        let old_spent = old.resident - legacy.remaining_allowance().resident;
        let wire: u64 = f.slots.iter().map(|(_, reference)| reference.length).sum();
        assert_eq!(
            old_spent, wire,
            "original second decode's exact resident charge"
        );
        let keys: u64 = f
            .slots
            .iter()
            .map(|(id, _)| canonical_key_resident(*id))
            .sum();
        assert!(
            keys < wire,
            "bounded canonical lookup remains cheaper than repeated Image decoding"
        );
        let mut borrowed = scan_budget(keys);
        let before = borrowed.remaining_allowance();
        for (id, reference) in &f.slots {
            let identity = images.resolved[id].body.root_identity();
            let record = images.resolved[id].record.clone();
            images
                .verify_declared_image(&id.to_string(), reference, &f.state.catalog, &mut borrowed)
                .await
                .unwrap();
            assert_eq!(images.resolved[id].body.root_identity(), identity);
            assert!(Arc::ptr_eq(&record, &images.resolved[id].record));
        }
        let after = borrowed.remaining_allowance();
        assert_eq!(before.resident, keys);
        assert_eq!(
            after.resident, 0,
            "only canonical key metadata is allocated, with no duplicate record decode or clone credit"
        );
        assert_eq!(
            before.logical_io - after.logical_io,
            wire,
            "every current Ref still physically read"
        );
        assert!(before.visits - after.visits >= f.slots.len() as u64);
        assert_eq!(f.opens.load(Ordering::SeqCst), f.slots.len());
        println!(
            "IMAGE_INVENTORY_BUDGET images={} original_decode_resident={old_spent} borrowed_decode_resident=0 charged_key_resident={keys} net_resident_saved={} unchanged_fresh_io={wire}",
            f.slots.len(),
            old_spent - keys
        );
    });
}

#[test]
fn already_resolved_image_still_rejects_fresh_missing_and_equal_length_corruption() {
    pollster::block_on(async {
        for corrupt in [false, true] {
            let f = Fixture::new(1).await;
            let (id, reference) = &f.slots[0];
            let mut images = f.images();
            images.get(*id, f.owner, &mut Budget::cold()).await.unwrap();
            let path = crate::publication::resource_object_path(reference.digest).unwrap();
            let original = f.storage.read(&path, &OperationContext::default()).unwrap();
            if corrupt {
                let mut altered = original.clone();
                altered[0] ^= 1;
                assert_eq!(altered.len(), original.len());
                f.storage
                    .write_atomic(&path, &altered, &OperationContext::default())
                    .unwrap();
            } else {
                f.storage.remove(&path).unwrap();
            }
            let error = images
                .verify_declared_image(
                    &id.to_string(),
                    reference,
                    &f.state.catalog,
                    &mut scan_budget(canonical_key_resident(*id)),
                )
                .await
                .unwrap_err();
            if corrupt {
                assert!(error.message.contains("CAS original byte identity"));
            }
            assert_eq!(f.opens.load(Ordering::SeqCst), 1);
            f.storage
                .write_atomic(&path, &original, &OperationContext::default())
                .unwrap();
            images
                .verify_declared_image(
                    &id.to_string(),
                    reference,
                    &f.state.catalog,
                    &mut scan_budget(canonical_key_resident(*id)),
                )
                .await
                .unwrap();
        }
    });
}

#[test]
fn unresolved_extra_declarations_keep_identity_lineage_and_current_domain_validation() {
    pollster::block_on(async {
        for mode in [
            "valid",
            "wrong id",
            "unknown owner",
            "cycle",
            "revoked validator",
        ] {
            let mut f = Fixture::new(1).await;
            let mut ids = SequenceIdGenerator::new(0x494d_4753_2000);
            let extra = ids.generate();
            let mut record = f.full(extra, 2);
            let mut batch = ObjectBatch::default();
            match mode {
                "wrong id" => record.id = f.slots[0].0,
                "unknown owner" => record.owner = ids.generate(),
                "cycle" => {
                    let delta = batch
                        .put(
                            f.project,
                            Role::Delta,
                            &serde_json::json!({"keep":true}),
                            &mut Budget::cold(),
                        )
                        .unwrap();
                    record.representation = Representation::Delta {
                        base: extra,
                        delta,
                        reverse: false,
                    };
                }
                _ => {}
            }
            let reference = batch
                .put(f.project, Role::Image, &record, &mut Budget::cold())
                .unwrap();
            f.index = f
                .index
                .put(extra.to_string(), reference.clone(), &mut Budget::cold())
                .unwrap();
            batch
                .persist(&f.storage, &mut Budget::cold())
                .await
                .unwrap();
            let mut images = f.images();
            images
                .get(f.slots[0].0, f.owner, &mut Budget::cold())
                .await
                .unwrap();
            assert!(!images.resolved.contains_key(&extra));
            if mode == "revoked validator" {
                f.denied.store(true, Ordering::SeqCst);
            }
            let mut b = Budget::cold();
            let before = b.remaining_allowance();
            let result = images
                .verify_declared_image(&extra.to_string(), &reference, &f.state.catalog, &mut b)
                .await;
            assert!(
                before.resident - b.remaining_allowance().resident >= reference.length,
                "extra declaration must really decode: {mode}"
            );
            match mode {
                "valid" => {
                    result.unwrap();
                    assert_eq!(
                        images.resolved[&extra]
                            .body
                            .working_state()
                            .unwrap()
                            .encode(),
                        b"body".to_vec()
                    );
                    assert_eq!(f.opens.load(Ordering::SeqCst), 2);
                }
                "wrong id" | "unknown owner" => assert!(
                    result
                        .unwrap_err()
                        .message
                        .contains("image index identity/owner")
                ),
                "cycle" => assert!(
                    result
                        .unwrap_err()
                        .message
                        .contains("image cycle/lineage budget")
                ),
                _ => assert!(
                    result
                        .unwrap_err()
                        .message
                        .contains("current inventory validator revoked")
                ),
            }
        }
    });
}

#[test]
fn cached_identity_cannot_authorize_other_complete_refs_or_unmapped_keys() {
    pollster::block_on(async {
        let f = Fixture::new(1).await;
        let (id, reference) = &f.slots[0];
        let mut images = f.images();
        images.get(*id, f.owner, &mut Budget::cold()).await.unwrap();
        for field in 0..5 {
            let mut different = reference.clone();
            match field {
                0 => different.role = Role::Delta,
                1 => different.version += 1,
                2 => different.project = SequenceIdGenerator::new(0x494d_4753_3000).generate(),
                3 => different.length += 1,
                _ => different.digest = BlobId::for_bytes(b"different Image representation"),
            }
            let error = images
                .verify_declared_image(
                    &id.to_string(),
                    &different,
                    &f.state.catalog,
                    &mut Budget::cold(),
                )
                .await
                .unwrap_err();
            assert!(
                error
                    .message
                    .contains("image inventory exact current Index binding")
            );
        }
        let absent: ImageId = SequenceIdGenerator::new(0x494d_4753_3001).generate();
        assert!(
            images
                .verify_declared_image(
                    &absent.to_string(),
                    reference,
                    &f.state.catalog,
                    &mut Budget::cold()
                )
                .await
                .unwrap_err()
                .message
                .contains("image inventory exact current Index binding")
        );
        let mut catalog = f.state.catalog.clone();
        let record = catalog.assets.remove(&f.owner).unwrap();
        assert!(
            images
                .verify_declared_image(&id.to_string(), reference, &catalog, &mut Budget::cold())
                .await
                .unwrap_err()
                .message
                .contains("image index identity/owner")
        );
        catalog.retired_assets.insert(f.owner, record);
        images
            .verify_declared_image(
                &id.to_string(),
                reference,
                &catalog,
                &mut scan_budget(canonical_key_resident(*id)),
            )
            .await
            .unwrap();
        for wrong_owner in [false, true] {
            let mut f = Fixture::new(1).await;
            let id = f.slots[0].0;
            let canonical = id.to_string();
            let (prefix, uuid) = canonical.split_once(':').unwrap();
            let alias = format!("{prefix}:{}", uuid.replace('-', ""));
            assert_ne!(alias, canonical);
            assert_eq!(alias.parse::<ImageId>().unwrap(), id);
            let mut altered = f.full(id, 1);
            let mut ids = SequenceIdGenerator::new(0x494d_4753_3002);
            if wrong_owner {
                altered.owner = ids.generate();
            } else {
                altered.id = ids.generate();
            }
            let mut batch = ObjectBatch::default();
            let alias_reference = batch
                .put(f.project, Role::Image, &altered, &mut Budget::cold())
                .unwrap();
            assert_ne!(alias_reference, f.slots[0].1);
            f.index = f
                .index
                .put(alias.clone(), alias_reference.clone(), &mut Budget::cold())
                .unwrap();
            batch
                .persist(&f.storage, &mut Budget::cold())
                .await
                .unwrap();
            let mut images = f.images();
            images.get(id, f.owner, &mut Budget::cold()).await.unwrap();
            let mut b = Budget::cold();
            let before = b.remaining_allowance().resident;
            let error = images
                .verify_declared_image(&alias, &alias_reference, &f.state.catalog, &mut b)
                .await
                .unwrap_err();
            assert!(error.message.contains("image index identity/owner"));
            assert!(
                before - b.remaining_allowance().resident >= alias_reference.length,
                "noncanonical alias must decode its different actual Ref"
            );
        }
    });
}

#[test]
fn exact_delta_alias_never_substitutes_for_current_full_declaration_or_its_fresh_read() {
    pollster::block_on(async {
        let f = Fixture::new(2).await;
        let (id, current) = &f.slots[0];
        let mut batch = ObjectBatch::default();
        let delta = batch
            .put(
                f.project,
                Role::Delta,
                &serde_json::json!({"keep":true}),
                &mut Budget::cold(),
            )
            .unwrap();
        let mut record = f.full(*id, 1);
        record.representation = Representation::Delta {
            base: f.slots[1].0,
            delta,
            reverse: false,
        };
        let exact = batch
            .put(f.project, Role::Image, &record, &mut Budget::cold())
            .unwrap();
        assert_ne!(exact, *current);
        batch
            .persist(&f.storage, &mut Budget::cold())
            .await
            .unwrap();
        let mut images = f.images();
        let historical = images
            .get_exact(&exact, *id, f.owner, &mut Budget::cold())
            .await
            .unwrap();
        assert!(matches!(
            &historical.record.representation,
            Representation::Delta { .. }
        ));
        assert!(images.exact.contains_key(&exact.digest));
        assert!(Arc::ptr_eq(
            &historical.record,
            &images.exact[&exact.digest].1.record
        ));
        assert!(!Arc::ptr_eq(
            &historical.record,
            &images.resolved[id].record
        ));
        let repeated = images
            .get_exact(&exact, *id, f.owner, &mut Budget::cold())
            .await
            .unwrap();
        assert!(Arc::ptr_eq(&historical.record, &repeated.record));
        assert!(matches!(
            &images.resolved[id].record.representation,
            Representation::Full { .. }
        ));
        assert!(
            images
                .verify_declared_image(
                    &id.to_string(),
                    &exact,
                    &f.state.catalog,
                    &mut Budget::cold()
                )
                .await
                .unwrap_err()
                .message
                .contains("image inventory exact current Index binding")
        );
        let path = crate::publication::resource_object_path(current.digest).unwrap();
        f.storage.remove(&path).unwrap();
        assert!(
            images
                .verify_declared_image(
                    &id.to_string(),
                    current,
                    &f.state.catalog,
                    &mut scan_budget(canonical_key_resident(*id))
                )
                .await
                .is_err(),
            "a valid independently decoded alias cannot excuse missing current CAS"
        );
    });
}
