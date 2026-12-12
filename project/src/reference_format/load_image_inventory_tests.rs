//! Current-Index declaration scans use real CAS reads and the real Images
//! resolver. No test pre-populates the resolved map or grants a byte proof.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_storage::{
    ByteRange, MemoryStorage, OperationContext, Storage, StorageCapabilities, StorageError,
    StorageMetadata, StorageMutation, StorageScheme, VirtualPath,
};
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
    max_body: Arc<AtomicUsize>,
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
            max_body_bytes: self.max_body.load(Ordering::SeqCst) as u64,
            max_delta_bytes: 64,
            max_paired_diff_bytes: 64,
        })
    }
    fn validate_persisted_delta(
        &self,
        _: AssetId,
        schema: &str,
        delta: &serde_json::Value,
    ) -> Result<()> {
        require(schema == SCHEMA, "inventory delta schema")?;
        require(
            *delta == serde_json::json!({"keep":true}),
            "complete fixture delta",
        )?;
        Ok(())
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
    max_body: Arc<AtomicUsize>,
}
impl Fixture {
    async fn new(count: usize) -> Self {
        let mut ids = SequenceIdGenerator::new(0x494d_4753_1000);
        let project = ids.generate();
        let owner = ids.generate();
        let opens = Arc::new(AtomicUsize::new(0));
        let denied = Arc::new(AtomicBool::new(false));
        let max_body = Arc::new(AtomicUsize::new(64));
        let domains: Vec<Arc<dyn ProjectDomainAdapter>> = vec![Arc::new(Adapter {
            opens: opens.clone(),
            denied: denied.clone(),
            max_body: max_body.clone(),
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
            max_body,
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
        self.images_with_storage(&self.storage)
    }
    fn images_with_storage<'a, S: AsyncStorage>(&'a self, storage: &'a S) -> Images<'a, S> {
        Images {
            storage,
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

    /// Build real CAS roots and run the unmodified cold state validator. In
    /// particular, neither the resolved map nor its closure ledger is supplied
    /// by this fixture: state() earns both from the stored Image and RawBody.
    async fn validated_source(&mut self) -> ValidatedState {
        let mut ids = SequenceIdGenerator::new(0x494d_4753_5000);
        let revision = ids.generate();
        let principal = cell_permission::PrincipalContext::new(ids.generate());
        let at = self.state.catalog.updated_at;
        self.state.catalog.revisions.insert(
            revision,
            db::AssetRevision {
                id: revision,
                asset_id: self.owner,
                parent: None,
                author: principal.principal(),
                created_at: at,
                message: "inventory source baseline".into(),
                blobs: vec![db::BlobReference {
                    role: "content".into(),
                    blob: self.raw.digest,
                    len: self.raw.length,
                }],
            },
        );
        self.state
            .catalog
            .assets
            .get_mut(&self.owner)
            .unwrap()
            .current_revision = Some(revision);
        let settings = db::ProjectSettings {
            name: self.state.catalog.project_name.clone(),
            author: String::new(),
            description: String::new(),
            version: String::new(),
            icon: "cube".into(),
            raytracing_enabled: false,
            main: None,
        };
        self.state.catalog.project_metadata = Some(settings.metadata());
        let mut b = Budget::cold();
        let mut batch = ObjectBatch::default();
        let catalog = batch
            .put(self.project, Role::Catalog, &self.state.catalog, &mut b)
            .unwrap();
        let settings = batch
            .put(self.project, Role::Settings, &settings, &mut b)
            .unwrap();
        let folders = batch
            .put(
                self.project,
                Role::Folders,
                &Folders { paths: Vec::new() },
                &mut b,
            )
            .unwrap();
        let archive = batch
            .put(
                self.project,
                Role::ResourceArchive,
                &ResourceArchive {
                    entries: Vec::new(),
                },
                &mut b,
            )
            .unwrap();
        let author = batch
            .put(
                self.project,
                Role::AuthorOwner,
                &AuthorOwner {
                    pinned_content: Vec::new(),
                    auxiliary: Vec::new(),
                    owner: self.owner,
                    image: self.slots[0].0,
                    revision: 1,
                },
                &mut b,
            )
            .unwrap();
        let saved = batch
            .put(
                self.project,
                Role::SavedOwner,
                &SavedOwner {
                    author_revision: 1,
                    owner: self.owner,
                    image: self.slots[0].0,
                    revision,
                    updated_at: at,
                },
                &mut b,
            )
            .unwrap();
        let author = Index::default()
            .put(self.owner.to_string(), author, &mut b)
            .unwrap()
            .project(self.project, &mut batch, &mut b)
            .unwrap();
        let saved = Index::default()
            .put(self.owner.to_string(), saved, &mut b)
            .unwrap()
            .project(self.project, &mut batch, &mut b)
            .unwrap();
        let publication = batch
            .put(
                self.project,
                Role::PublishedCommit,
                &PublishedCommit {
                    archive: archive.clone(),
                    folders: Some(folders.clone()),
                    parent: None,
                    publication_generation: 1,
                    catalog: catalog.clone(),
                    settings: settings.clone(),
                    owners: saved.clone(),
                    principal,
                    at,
                },
                &mut b,
            )
            .unwrap();
        let history = batch
            .put(
                self.project,
                Role::HistoryRoot,
                &HistoryRoot {
                    undo: None,
                    redo: None,
                    undo_count: 0,
                    redo_count: 0,
                    charged_bytes: 0,
                    publication_context: publication.clone(),
                },
                &mut b,
            )
            .unwrap();
        let cursor = crate::ProjectEditCursor {
            session: ids.generate(),
            seq: 0,
        };
        let root = StateRoot {
            selected_resource_catalog: catalog.clone(),
            archive: archive.clone(),
            selected_archive: archive,
            folders: Some(folders.clone()),
            selected_folders: Some(folders),
            selected_settings: Some(settings.clone()),
            expired_result_snapshots_through: 0,
            author,
            saved,
            images: self
                .index
                .project(self.project, &mut batch, &mut b)
                .unwrap(),
            results: Index::default()
                .project(self.project, &mut batch, &mut b)
                .unwrap(),
            history,
            catalog,
            settings,
            cursor,
            saved_through: cursor,
        };
        let reference = batch
            .put(self.project, Role::StateRoot, &root, &mut b)
            .unwrap();
        batch.persist(&self.storage, &mut b).await.unwrap();
        let source = state(
            &self.storage,
            self.project,
            &reference,
            &publication,
            1,
            &self.domains,
            db::HistoryLimits::default(),
            &mut Budget::cold(),
        )
        .await
        .unwrap();
        assert_eq!(source.resolved_images.len(), self.slots.len());
        assert!(source.history.iter_undo().next().is_none());
        assert!(source.history.iter_redo().next().is_none());
        for (id, reference) in &self.slots {
            assert_eq!(
                source.images.get(&id.to_string(), &mut b).unwrap(),
                Some(reference)
            );
            assert_eq!(
                source.resolved_images[id].body.materialize(64).unwrap(),
                b"body"
            );
        }
        source
    }

    fn forward_images<'a, S: AsyncStorage>(
        &'a self,
        source: &'a ValidatedState,
        index: &'a Index,
        storage: &'a S,
    ) -> Images<'a, S> {
        // Only the Forward context gate is exercised here. Its terminal is
        // not consumed as a WAL proof. All borrowed records/roots/ledger facts
        // come from the real state() above, never this navigation context.
        let mut ids = SequenceIdGenerator::new(0x494d_4753_5001);
        let frame = WalFrame {
            save: None,
            source: source.reference.clone(),
            entry: None,
            new_objects: Vec::new(),
            epoch: source.root.cursor.session,
            sequence: 1,
            previous: None,
            command_id: ids.generate(),
            binding: BlobId::for_bytes(b"inventory Forward context"),
            kind: WalKind::ResultOnly,
            from: source.root.cursor,
            to: source.root.cursor,
            state: source.reference.clone(),
            terminal: ObjectRef {
                role: Role::TerminalResult,
                version: VERSION,
                project: self.project,
                digest: BlobId::for_bytes(b"unused inventory context terminal"),
                length: 0,
            },
        };
        let mut images = self.images_with_storage(storage);
        images.index = Some(index);
        images.entry_reuse = entry_reuse::EntryReuse::new(
            source,
            &frame,
            &source.root,
            &source.publication,
            source.generation,
            &self.domains,
            index,
            &mut Budget::cold(),
        )
        .unwrap();
        images
    }
}

// Compact field names, UUIDs and digests expand into text. Measure just
// the typed decode, independently of resolver, cache and storage charges.
fn image_decode_resident(f: &Fixture, reference: &ObjectRef) -> u64 {
    let path = crate::publication::resource_object_path(reference.digest).unwrap();
    let bytes = f.storage.read(&path, &OperationContext::default()).unwrap();
    assert_eq!(bytes.len() as u64, reference.length);
    let mut b = Budget::cold();
    let before = b.remaining_allowance().resident;
    let _: Image = codec::decode_envelope(&bytes, f.project, Role::Image, &mut b).unwrap();
    let decoded = before - b.remaining_allowance().resident;
    assert!(
        decoded > reference.length,
        "fixture must exercise compact text"
    );
    decoded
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

/// Observe the first physical scan read, before get can validate its current
/// profile. Every byte operation delegates to the same real MemoryStorage.
struct InventoryReads<'a> {
    inner: &'a MemoryStorage,
    target: VirtualPath,
    target_checks: AtomicUsize,
    target_reads: AtomicUsize,
    narrow_on_first_read: bool,
    max_body: &'a AtomicUsize,
}
impl<'a> InventoryReads<'a> {
    fn new(f: &'a Fixture, reference: &ObjectRef, narrow: bool) -> Self {
        Self {
            inner: &f.storage,
            target: crate::publication::resource_object_path(reference.digest).unwrap(),
            target_checks: AtomicUsize::new(0),
            target_reads: AtomicUsize::new(0),
            narrow_on_first_read: narrow,
            max_body: &f.max_body,
        }
    }
    fn observe(&self, path: &VirtualPath) {
        if path == &self.target
            && self.target_reads.fetch_add(1, Ordering::SeqCst) == 0
            && self.narrow_on_first_read
        {
            self.max_body.store(3, Ordering::SeqCst);
        }
    }
}
impl Storage for InventoryReads<'_> {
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
        self.observe(path);
        self.inner.read(path, context)
    }
    fn read_range(
        &self,
        path: &VirtualPath,
        range: ByteRange,
        context: &OperationContext,
    ) -> std::result::Result<Vec<u8>, StorageError> {
        self.observe(path);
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
        if path == &self.target {
            self.target_checks.fetch_add(1, Ordering::SeqCst);
        }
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

// The previous declaration loop, retained solely as a measured control. Both
// sides use today's real get, current validators and exact same verified prior.
async fn original_inventory_scan<S: AsyncStorage>(
    images: &mut Images<'_, S>,
    key: &str,
    reference: &ObjectRef,
    catalog: &db::ResourceCatalog,
    b: &mut Budget,
) -> Result<()> {
    let id: ImageId = key.parse().map_err(io)?;
    let owner = {
        let record: Image =
            codec::read(images.storage, reference, images.project, Role::Image, b).await?;
        require(
            record.id == id
                && (catalog.assets.contains_key(&record.owner)
                    || catalog.retired_assets.contains_key(&record.owner)),
            "image index identity/owner",
        )?;
        record.owner
    };
    images.get(id, owner, b).await?;
    Ok(())
}

fn inventory_cost(before: BudgetAllowance, after: BudgetAllowance) -> BudgetAllowance {
    BudgetAllowance {
        visits: before.visits - after.visits,
        logical_io: before.logical_io - after.logical_io,
        work: before.work - after.work,
        stage: before.stage - after.stage,
        resident: before.resident - after.resident,
    }
}

#[test]
fn forward_inventory_hint_saves_real_decode_and_preserves_fresh_order_and_fallbacks() {
    pollster::block_on(async {
        let mut f = Fixture::new(3).await;
        let source = f.validated_source().await;
        let (id, reference) = &f.slots[1];
        let key = id.to_string();
        assert!(key.starts_with("authorimage:"));
        assert_eq!(key.len(), 48);
        assert_eq!(
            key,
            super::super::warm_image_lookup::image_key(*id, &mut Budget::cold()).unwrap()
        );
        let opens = f.opens.load(Ordering::SeqCst);

        let legacy_reads = InventoryReads::new(&f, reference, false);
        let mut legacy = f.forward_images(&source, &f.index, &legacy_reads);
        assert!(legacy.entry_reuse.is_some());
        assert!(legacy.resolved.is_empty());
        let mut b = Budget::cold();
        let start = b.remaining_allowance();
        original_inventory_scan(&mut legacy, &key, reference, &f.state.catalog, &mut b)
            .await
            .unwrap();
        let old = inventory_cost(start, b.remaining_allowance());
        assert!(Arc::ptr_eq(
            &legacy.resolved[id].record,
            &source.resolved_images[id].record
        ));

        let fresh_reads = InventoryReads::new(&f, reference, false);
        let mut current = f.forward_images(&source, &f.index, &fresh_reads);
        assert!(current.resolved.is_empty());
        assert_eq!(
            current
                .entry_reuse
                .as_ref()
                .unwrap()
                .inventory_owner_hint(&f.index, &key, *id, reference, &mut Budget::cold())
                .unwrap(),
            Some(f.owner),
            "the real prefixed key must hit; success through fallback is insufficient"
        );
        let mut b = Budget::cold();
        let start = b.remaining_allowance();
        current
            .verify_declared_image(&key, reference, &f.state.catalog, &mut b)
            .await
            .unwrap();
        let new = inventory_cost(start, b.remaining_allowance());
        let decode = image_decode_resident(&f, reference);
        assert_eq!(old.resident - new.resident, decode);
        assert_eq!(old.logical_io, new.logical_io);
        assert!(old.logical_io >= 2 * reference.length + f.raw.length);
        assert_eq!(
            legacy_reads.target_reads.load(Ordering::SeqCst),
            fresh_reads.target_reads.load(Ordering::SeqCst)
        );
        assert!(fresh_reads.target_reads.load(Ordering::SeqCst) >= 2);
        assert!(Arc::ptr_eq(
            &current.resolved[id].record,
            &source.resolved_images[id].record
        ));
        assert!(
            current.resolved[id]
                .body
                .ptr_eq(&source.resolved_images[id].body)
        );
        assert_eq!(f.opens.load(Ordering::SeqCst), opens);
        println!(
            "FORWARD_INVENTORY real_state_images={} old_resident={} hinted_resident={} saved_decode={} unchanged_fresh_io={} old_stage={} hinted_stage={}",
            source.resolved_images.len(),
            old.resident,
            new.resident,
            decode,
            new.logical_io,
            old.stage,
            new.stage
        );

        // No source, a changed complete Ref, and a noncanonical same-ID alias
        // retain the original decode path. The current canonical mapping is
        // never replaced with an invented bare UUID to make the hint pass.
        let mut batch = ObjectBatch::default();
        let changed_record = f.full(*id, 2);
        let changed = batch
            .put(f.project, Role::Image, &changed_record, &mut Budget::cold())
            .unwrap();
        let changed_index = f
            .index
            .put(key.clone(), changed.clone(), &mut Budget::cold())
            .unwrap();
        let alias = key.replace('-', "");
        assert_ne!(alias, key);
        assert_eq!(alias.parse::<ImageId>().unwrap(), *id);
        let alias_index = f
            .index
            .put(alias.clone(), reference.clone(), &mut Budget::cold())
            .unwrap();
        batch
            .persist(&f.storage, &mut Budget::cold())
            .await
            .unwrap();
        for (name, index, scan_key, scan_ref) in [
            ("no prior", &f.index, key.as_str(), reference),
            (
                "changed complete Ref",
                &changed_index,
                key.as_str(),
                &changed,
            ),
            ("same-ID alias", &alias_index, alias.as_str(), reference),
        ] {
            let make = || {
                if name == "no prior" {
                    f.images()
                } else {
                    f.forward_images(&source, index, &f.storage)
                }
            };
            let mut original = make();
            let mut actual = make();
            if name == "same-ID alias" {
                assert_eq!(
                    actual
                        .entry_reuse
                        .as_ref()
                        .unwrap()
                        .inventory_owner_hint(index, scan_key, *id, scan_ref, &mut Budget::cold())
                        .unwrap(),
                    None
                );
            } else {
                assert!(actual.entry_reuse.is_none(), "{name}");
            }
            let mut old_budget = Budget::cold();
            let old_start = old_budget.remaining_allowance();
            original_inventory_scan(
                &mut original,
                scan_key,
                scan_ref,
                &f.state.catalog,
                &mut old_budget,
            )
            .await
            .unwrap();
            let old_cost = inventory_cost(old_start, old_budget.remaining_allowance());
            let mut new_budget = Budget::cold();
            let new_start = new_budget.remaining_allowance();
            actual
                .verify_declared_image(scan_key, scan_ref, &f.state.catalog, &mut new_budget)
                .await
                .unwrap();
            let new_cost = inventory_cost(new_start, new_budget.remaining_allowance());
            assert_eq!(old_cost.resident, new_cost.resident, "{name}");
            assert_eq!(old_cost.logical_io, new_cost.logical_io, "{name}");
            assert!(
                new_cost.resident >= scan_ref.length,
                "{name} must really decode"
            );
            assert_eq!(actual.resolved[id].body.materialize(64).unwrap(), b"body");
            assert_eq!(
                actual.resolved[id].record.author_revision,
                if name == "changed complete Ref" { 2 } else { 0 }
            );
        }

        for wrong_owner in [false, true] {
            let mut bad = f.full(*id, 0);
            if wrong_owner {
                bad.owner = SequenceIdGenerator::new(0x494d_4753_5002).generate();
            } else {
                bad.id = f.slots[2].0;
            }
            let mut batch = ObjectBatch::default();
            let bad_ref = batch
                .put(f.project, Role::Image, &bad, &mut Budget::cold())
                .unwrap();
            let bad_alias = f
                .index
                .put(alias.clone(), bad_ref.clone(), &mut Budget::cold())
                .unwrap();
            batch
                .persist(&f.storage, &mut Budget::cold())
                .await
                .unwrap();
            let mut actual = f.forward_images(&source, &bad_alias, &f.storage);
            assert!(actual.entry_reuse.is_some());
            let mut b = Budget::cold();
            let start = b.remaining_allowance();
            let error = actual
                .verify_declared_image(&alias, &bad_ref, &f.state.catalog, &mut b)
                .await
                .unwrap_err();
            assert!(
                error.message.contains("image index identity/owner"),
                "{error:?}"
            );
            assert!(start.resident - b.remaining_allowance().resident >= bad_ref.length);
            assert!(actual.resolved.is_empty());
        }

        let path = crate::publication::resource_object_path(reference.digest).unwrap();
        let original_bytes = f.storage.read(&path, &OperationContext::default()).unwrap();
        for corrupt in [false, true] {
            let reads = InventoryReads::new(&f, reference, false);
            let mut actual = f.forward_images(&source, &f.index, &reads);
            assert_eq!(
                actual
                    .entry_reuse
                    .as_ref()
                    .unwrap()
                    .inventory_owner_hint(&f.index, &key, *id, reference, &mut Budget::cold())
                    .unwrap(),
                Some(f.owner)
            );
            if corrupt {
                let mut damaged = original_bytes.clone();
                damaged[0] ^= 1;
                assert_eq!(damaged.len(), original_bytes.len());
                f.storage
                    .write_atomic(&path, &damaged, &OperationContext::default())
                    .unwrap();
            } else {
                f.storage.remove(&path).unwrap();
            }
            let failed = actual
                .verify_declared_image(&key, reference, &f.state.catalog, &mut Budget::cold())
                .await;
            f.storage
                .write_atomic(&path, &original_bytes, &OperationContext::default())
                .unwrap();
            let error = failed.unwrap_err();
            if corrupt {
                assert!(
                    error.message.contains("CAS original byte identity"),
                    "{error:?}"
                );
            }
            assert_eq!(reads.target_checks.load(Ordering::SeqCst), 1);
            assert_eq!(
                reads.target_reads.load(Ordering::SeqCst),
                usize::from(corrupt)
            );
            assert!(actual.resolved.is_empty());
        }

        let reads = InventoryReads::new(&f, reference, true);
        let mut actual = f.forward_images(&source, &f.index, &reads);
        assert_eq!(
            actual
                .entry_reuse
                .as_ref()
                .unwrap()
                .inventory_owner_hint(&f.index, &key, *id, reference, &mut Budget::cold())
                .unwrap(),
            Some(f.owner)
        );
        let opens = f.opens.load(Ordering::SeqCst);
        let failed = actual
            .verify_declared_image(&key, reference, &f.state.catalog, &mut Budget::cold())
            .await;
        assert_eq!(f.max_body.load(Ordering::SeqCst), 3);
        f.max_body.store(64, Ordering::SeqCst);
        let error = failed.unwrap_err();
        assert!(
            error.message.contains("domain full body budget"),
            "{error:?}"
        );
        assert_eq!(reads.target_reads.load(Ordering::SeqCst), 2);
        assert_eq!(f.opens.load(Ordering::SeqCst), opens);
        assert!(
            actual.resolved.is_empty(),
            "first scan read must precede current get validation"
        );
    });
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
        let decoded: u64 = f
            .slots
            .iter()
            .map(|(_, r)| image_decode_resident(&f, r))
            .sum();
        assert_eq!(
            old_spent, decoded,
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
