//! Opt-in action proofs must resolve the same saved-source closure as validation.
//! This is a generic Project-domain test, not a package/Library authority fixture.
use crate::{
    ProjectCommandError, ProjectDomainAdapter, ProjectDomainApplyResult,
    ProjectDomainAssetReference, ProjectDomainDescriptors, ProjectDomainRelationCheck,
    ProjectErrorCode, ProjectResourceState, ProjectWorkingCopy,
    domain_relations::{DomainSourceDocument, resolve_action_sources},
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticRef};
use cell_storage::{
    ByteRange, MemoryStorage, OperationContext, Storage, StorageCapabilities, StorageError,
    StorageMetadata, StorageScheme, VirtualPath,
};
use db::{AssetId, AssetKind, AssetRevisionId, BlobId};
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Default)]
struct Store {
    memory: MemoryStorage,
    reads: AtomicUsize,
    metadata: AtomicUsize,
}
impl Storage for Store {
    fn capabilities(&self, s: StorageScheme) -> Result<StorageCapabilities, StorageError> {
        self.memory.capabilities(s)
    }
    fn read(&self, p: &VirtualPath, c: &OperationContext) -> Result<Vec<u8>, StorageError> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.memory.read(p, c)
    }
    fn read_range(
        &self,
        p: &VirtualPath,
        r: ByteRange,
        c: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.memory.read_range(p, r, c)
    }
    fn write_atomic(
        &self,
        p: &VirtualPath,
        b: &[u8],
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.memory.write_atomic(p, b, c)
    }
    fn metadata(&self, p: &VirtualPath) -> Result<StorageMetadata, StorageError> {
        self.metadata.fetch_add(1, Ordering::Relaxed);
        self.memory.metadata(p)
    }
    fn list(&self, p: &VirtualPath) -> Result<Vec<StorageMetadata>, StorageError> {
        self.memory.list(p)
    }
    fn copy(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.memory.copy(a, b, c)
    }
    fn move_path(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.memory.move_path(a, b, c)
    }
    fn remove(&self, p: &VirtualPath) -> Result<(), StorageError> {
        self.memory.remove(p)
    }
    fn flush(&self, s: StorageScheme) -> Result<(), StorageError> {
        self.memory.flush(s)
    }
}

struct Adapter {
    opt_in: bool,
    references: Vec<ProjectDomainAssetReference>,
    validations: AtomicUsize,
    action_queries: AtomicUsize,
}
impl ProjectDomainAdapter for Adapter {
    fn domain(&self) -> SemanticName {
        "test.action_closure".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Custom("action-closure".into())
    }
    fn supports_noop_action(&self, _: &SemanticActionRequest) -> bool {
        self.opt_in
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(b"owner".to_vec())
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        if bytes == b"owner" {
            Ok(())
        } else {
            Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "invalid owner",
            ))
        }
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        panic!("source resolution must not execute the action")
    }
    fn validates_relations(&self) -> bool {
        true
    }
    fn validate_relations(
        &self,
        _: AssetId,
        _: &[u8],
        descriptors: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        self.validations.fetch_add(1, Ordering::Relaxed);
        // Deliberately discover sources only here, not in action/query hints.
        // One missing descriptor per round also exercises shared closure progress.
        match self
            .references
            .iter()
            .find(|r| descriptors.get(r.asset, r.pinned_revision).is_none())
        {
            Some(reference) => Ok(ProjectDomainRelationCheck::Require(vec![reference.clone()])),
            None => Ok(ProjectDomainRelationCheck::Complete),
        }
    }
    fn action_source_requirements(
        &self,
        _: AssetId,
        _: &[u8],
        _: &SemanticActionRequest,
        descriptors: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        self.action_queries.fetch_add(1, Ordering::Relaxed);
        if self.opt_in {
            for reference in &self.references {
                assert!(
                    descriptors
                        .get(reference.asset, reference.pinned_revision)
                        .is_some(),
                    "current closure must precede the action-specific hint"
                );
            }
        }
        Ok(ProjectDomainRelationCheck::Complete)
    }
}

struct Fixture {
    state: ProjectResourceState,
    storage: Store,
    principal: PrincipalContext,
    ids: SequenceIdGenerator,
    owner: AssetId,
    source: AssetId,
    pin: AssetRevisionId,
    hash: BlobId,
    request: SemanticActionRequest,
}
impl Fixture {
    fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(917_000_000);
        let principal = PrincipalContext::new(ids.generate());
        let catalog = db::ResourceCatalog::new(ids.generate(), "Action current sources");
        let owner: AssetId = ids.generate();
        let source: AssetId = ids.generate();
        let pin: AssetRevisionId = ids.generate();
        let mut f = Self {
            state: ProjectResourceState::new(catalog, Default::default()).unwrap(),
            storage: Store::default(),
            principal,
            owner,
            source,
            pin,
            hash: BlobId::for_bytes(b"saved0"),
            request: SemanticActionRequest {
                request_id: ids.generate(),
                target: SemanticRef::persistent(
                    "test.action_closure".parse().unwrap(),
                    *owner.as_raw(),
                ),
                operation: "test.same_mode".parse().unwrap(),
                arguments: Default::default(),
                expected_revision: Some(0),
                dry_run: false,
            },
            ids,
        };
        f.asset(f.owner, AssetKind::Custom("action-closure".into()), None);
        f.asset(f.source, AssetKind::Binary, Some(f.pin));
        f.revision(f.source, f.pin, None, b"saved0");
        f.policy(f.owner, "project.domain.edit", Effect::Allow);
        f.policy(f.owner, "asset.view", Effect::Deny);
        f.policy(f.source, "asset.view", Effect::Allow);
        f.state.validate().unwrap();
        f
    }
    fn asset(&mut self, id: AssetId, kind: AssetKind, revision: Option<AssetRevisionId>) {
        let now = chrono::Utc::now();
        self.state.catalog.assets.insert(
            id,
            db::AssetRecord {
                id,
                kind,
                path: db::AssetPath::new(format!("source-{}.bin", self.state.catalog.assets.len()))
                    .unwrap(),
                display_name: "Source fixture".into(),
                tags: Default::default(),
                current_revision: revision,
                created_at: now,
                updated_at: now,
            },
        );
    }
    fn revision(
        &mut self,
        asset: AssetId,
        revision: AssetRevisionId,
        parent: Option<AssetRevisionId>,
        bytes: &[u8],
    ) {
        let hash = BlobId::for_bytes(bytes);
        self.state.catalog.revisions.insert(
            revision,
            db::AssetRevision {
                id: revision,
                asset_id: asset,
                parent,
                author: self.principal.principal(),
                created_at: chrono::Utc::now(),
                message: "Actual saved descriptor".into(),
                blobs: vec![db::BlobReference {
                    role: "content".into(),
                    blob: hash,
                    len: bytes.len() as u64,
                }],
            },
        );
        self.storage
            .write_atomic(&path(hash), bytes, &OperationContext::default())
            .unwrap();
    }
    fn policy(&mut self, asset: AssetId, capability: &str, effect: Effect) {
        self.state
            .catalog
            .policies
            .insert(PolicyRule::new(
                self.ids.generate(),
                SubjectSelector::Principal(self.principal.principal()),
                capability.parse().unwrap(),
                db::asset_scope(&self.state.catalog, asset).unwrap(),
                effect,
            ))
            .unwrap();
    }
    fn adapter(&self, opt_in: bool) -> Adapter {
        Adapter {
            opt_in,
            references: vec![ProjectDomainAssetReference {
                asset: self.source,
                expected_kind: Some(AssetKind::Binary),
                pinned_revision: Some(self.pin),
            }],
            validations: AtomicUsize::new(0),
            action_queries: AtomicUsize::new(0),
        }
    }
    fn resolve(
        &self,
        adapter: &Adapter,
        context: &OperationContext,
    ) -> Result<ProjectDomainDescriptors, ProjectCommandError> {
        // This is the already-authorized action lane, not a query lane. Prove
        // the fixture has edit permission and explicitly lacks owner-view permission.
        crate::external_plan::authorize(
            &self.state,
            &self.principal,
            "project.domain.edit",
            Some(self.owner),
        )
        .unwrap();
        assert_eq!(
            crate::external_plan::authorize(
                &self.state,
                &self.principal,
                "asset.view",
                Some(self.owner)
            )
            .unwrap_err()
            .code,
            ProjectErrorCode::PermissionDenied
        );
        pollster::block_on(resolve_action_sources(
            &self.storage,
            &self.state,
            &self.principal,
            &[],
            DomainSourceDocument {
                adapter,
                asset: self.owner,
                bytes: b"owner",
            },
            &self.request,
            context,
        ))
    }
    fn no_reads(&self) {
        assert_eq!(self.storage.reads.load(Ordering::Relaxed), 0);
        assert_eq!(self.storage.metadata.load(Ordering::Relaxed), 0);
    }
}
fn path(hash: BlobId) -> VirtualPath {
    let hex = hash.hex();
    VirtualPath::new(
        StorageScheme::Project,
        format!(".cell/objects/{}/{hex}", &hex[..2]),
    )
    .unwrap()
}

#[test]
fn opted_in_action_completes_current_saved_closure_before_narrow_action_hint() {
    let mut f = Fixture::new();
    let current = f.ids.generate();
    f.revision(f.source, current, Some(f.pin), b"saved1");
    f.state
        .catalog
        .assets
        .get_mut(&f.source)
        .unwrap()
        .current_revision = Some(current);
    f.state.working_copies.insert(
        f.source,
        ProjectWorkingCopy {
            domain: "test.unrelated".into(),
            revision: 12,
            dirty: true,
            bytes: b"dirty!".to_vec().into(),
        },
    );
    let second = f.ids.generate();
    let second_revision = f.ids.generate();
    f.asset(second, AssetKind::Binary, Some(second_revision));
    f.revision(second, second_revision, None, b"second");
    f.policy(second, "asset.view", Effect::Allow);
    let mut adapter = f.adapter(true);
    adapter.references.push(ProjectDomainAssetReference {
        asset: second,
        expected_kind: Some(AssetKind::Binary),
        pinned_revision: None,
    });
    let before = f.state.clone();
    let descriptors = f.resolve(&adapter, &OperationContext::default()).unwrap();
    let saved = descriptors.get(f.source, Some(f.pin)).unwrap();
    assert_eq!(saved.asset, f.source);
    assert_eq!(saved.revision, f.pin);
    assert_eq!(saved.hash, f.hash);
    assert_eq!(saved.bytes.as_ref(), b"saved0");
    assert!(
        descriptors.get(f.source, None).is_none(),
        "old pin must not become a floating current image"
    );
    assert_eq!(
        descriptors.get(second, None).unwrap().bytes.as_ref(),
        b"second"
    );
    assert_eq!(descriptors.asset_ids().len(), 2);
    assert_eq!(adapter.validations.load(Ordering::Relaxed), 3);
    assert_eq!(adapter.action_queries.load(Ordering::Relaxed), 1);
    assert_eq!(f.state, before);
    assert!(f.storage.reads.load(Ordering::Relaxed) >= 2);
}

#[test]
fn current_closure_source_view_denial_is_not_hidden_by_complete_action_hint() {
    let mut f = Fixture::new();
    f.policy(f.source, "asset.view", Effect::Deny);
    let adapter = f.adapter(true);
    let error = f
        .resolve(&adapter, &OperationContext::default())
        .unwrap_err();
    assert_eq!(error.code, ProjectErrorCode::PermissionDenied);
    assert_eq!(adapter.action_queries.load(Ordering::Relaxed), 0);
    f.no_reads();
}

#[test]
fn current_closure_missing_active_source_and_missing_exact_pin_are_rejected() {
    for missing_asset in [true, false] {
        let mut f = Fixture::new();
        if missing_asset {
            f.state.catalog.assets.remove(&f.source);
        } else {
            f.state.catalog.revisions.remove(&f.pin);
        }
        let adapter = f.adapter(true);
        let error = f
            .resolve(&adapter, &OperationContext::default())
            .unwrap_err();
        assert_eq!(error.code, ProjectErrorCode::TargetNotFound);
        assert_eq!(adapter.action_queries.load(Ordering::Relaxed), 0);
        f.no_reads();
    }
}

#[test]
fn current_closure_pin_cannot_belong_to_another_source() {
    let mut f = Fixture::new();
    f.state.catalog.revisions.get_mut(&f.pin).unwrap().asset_id = f.owner;
    let error = f
        .resolve(&f.adapter(true), &OperationContext::default())
        .unwrap_err();
    assert_eq!(error.code, ProjectErrorCode::InvalidTarget);
    f.no_reads();
}

#[test]
fn current_closure_missing_cas_is_rejected_before_action_hint() {
    let f = Fixture::new();
    f.storage.remove(&path(f.hash)).unwrap();
    let adapter = f.adapter(true);
    let error = f
        .resolve(&adapter, &OperationContext::default())
        .unwrap_err();
    assert_eq!(error.code, ProjectErrorCode::OperationFailed);
    assert_eq!(adapter.action_queries.load(Ordering::Relaxed), 0);
    assert_eq!(f.storage.reads.load(Ordering::Relaxed), 0);
    assert_eq!(f.storage.metadata.load(Ordering::Relaxed), 1);
}

#[test]
fn current_closure_rejects_same_length_digest_corruption_even_with_exact_cached_image() {
    for cached_image in [false, true] {
        let mut f = Fixture::new();
        f.storage
            .write_atomic(&path(f.hash), b"broken", &OperationContext::default())
            .unwrap();
        if cached_image {
            f.state.working_copies.insert(
                f.source,
                ProjectWorkingCopy {
                    domain: "test.source".into(),
                    revision: 0,
                    dirty: false,
                    bytes: b"saved0".to_vec().into(),
                },
            );
        }
        let error = f
            .resolve(&f.adapter(true), &OperationContext::default())
            .unwrap_err();
        assert_eq!(error.code, ProjectErrorCode::InvalidRequest);
        assert_eq!(error.message, "relation descriptor integrity mismatch");
        assert!(
            f.storage.reads.load(Ordering::Relaxed) > 0,
            "matching author bytes cannot substitute for intact stored CAS evidence"
        );
    }
}

#[test]
fn current_closure_checks_declared_length_and_budget_before_payload_reads() {
    for over_budget in [false, true] {
        let f = Fixture::new();
        let context = if over_budget {
            OperationContext::default().with_budget(1)
        } else {
            f.storage
                .write_atomic(&path(f.hash), b"short", &OperationContext::default())
                .unwrap();
            OperationContext::default()
        };
        let error = f.resolve(&f.adapter(true), &context).unwrap_err();
        assert_eq!(
            error.code,
            if over_budget {
                ProjectErrorCode::BudgetExceeded
            } else {
                ProjectErrorCode::InvalidRequest
            }
        );
        assert_eq!(f.storage.reads.load(Ordering::Relaxed), 0);
    }
}

#[test]
fn legacy_action_keeps_narrow_complete_hint_without_new_relation_callbacks_or_reads() {
    let mut f = Fixture::new();
    f.storage.remove(&path(f.hash)).unwrap();
    f.state.catalog.assets.remove(&f.source);
    let adapter = f.adapter(false);
    let descriptors = f.resolve(&adapter, &OperationContext::default()).unwrap();
    assert!(descriptors.asset_ids().is_empty());
    assert_eq!(adapter.validations.load(Ordering::Relaxed), 0);
    assert_eq!(adapter.action_queries.load(Ordering::Relaxed), 1);
    f.no_reads();
}
