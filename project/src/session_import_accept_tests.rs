//! Sealed imports join the accepted author root without publishing unrelated edits.
//! Fixture format follows tests/support/import_graph.rs; no resource CAS prefill.
use crate::*;
use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticRef, SemanticValue};
use cell_storage::{
    ByteRange, MemoryStorage, OperationContext, Storage, StorageCapabilities, StorageError,
    StorageMetadata, StorageMutation, StorageScheme, VirtualPath,
};
use db::{AssetId, AssetKind, AssetPath, AssetRecord, BlobId, BlobReference, HistoryLimits};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

type Session = ProjectResourceSession<ProbeStorage, SequenceIdGenerator>;
type Plan = PreparedProjectCommand<SequenceIdGenerator>;
const BLOCK_BYTES: usize = 512;
const BLOCK_BYTE: u8 = 42;

#[derive(Default)]
struct Backend {
    memory: MemoryStorage,
    payload_paths: Mutex<BTreeSet<VirtualPath>>,
    payload_reads: AtomicUsize,
    head_writes: AtomicUsize,
    content_writes: AtomicUsize,
}

#[derive(Clone, Default)]
struct ProbeStorage(Arc<Backend>);

fn path(value: &str) -> VirtualPath {
    VirtualPath::new(StorageScheme::Project, value).unwrap()
}

fn canonical(blob: BlobId) -> VirtualPath {
    crate::publication::resource_object_path(blob).unwrap()
}

impl ProbeStorage {
    fn record(&self, p: &VirtualPath) {
        if p.path() == crate::publication::PROJECT_HEAD_PATH {
            self.0.head_writes.fetch_add(1, Ordering::SeqCst);
        }
        if p.path().starts_with("Content/") {
            self.0.content_writes.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn head(&self) -> Vec<u8> {
        self.0
            .memory
            .read(
                &path(crate::publication::PROJECT_HEAD_PATH),
                &OperationContext::default(),
            )
            .unwrap()
    }

    fn track(&self, blob: BlobId) {
        self.0.payload_paths.lock().unwrap().extend([
            canonical(blob),
            path(&format!(".cell/publication/objects/{}", blob.hex())),
        ]);
    }
}

impl Storage for ProbeStorage {
    fn capabilities(&self, scheme: StorageScheme) -> Result<StorageCapabilities, StorageError> {
        self.0.memory.capabilities(scheme)
    }
    fn read(&self, p: &VirtualPath, c: &OperationContext) -> Result<Vec<u8>, StorageError> {
        if self.0.payload_paths.lock().unwrap().contains(p) {
            assert!(
                c.byte_budget.is_some_and(|limit| limit <= 4 * 1024 * 1024),
                "sealed payload read must have a bounded budget: {p}"
            );
            self.0.payload_reads.fetch_add(1, Ordering::SeqCst);
        }
        self.0.memory.read(p, c)
    }
    fn read_range(
        &self,
        p: &VirtualPath,
        r: ByteRange,
        c: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        self.0.memory.read_range(p, r, c)
    }
    fn write_atomic(
        &self,
        p: &VirtualPath,
        b: &[u8],
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.0.memory.write_atomic(p, b, c)?;
        self.record(p);
        Ok(())
    }
    fn apply_batch_atomic(
        &self,
        mutations: &[StorageMutation],
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.0.memory.apply_batch_atomic(mutations, c)?;
        for mutation in mutations {
            self.record(mutation.path());
        }
        Ok(())
    }
    fn metadata(&self, p: &VirtualPath) -> Result<StorageMetadata, StorageError> {
        self.0.memory.metadata(p)
    }
    fn list(&self, p: &VirtualPath) -> Result<Vec<StorageMetadata>, StorageError> {
        self.0.memory.list(p)
    }
    fn copy(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.0.memory.copy(a, b, c)?;
        self.record(b);
        Ok(())
    }
    fn move_path(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.0.memory.move_path(a, b, c)?;
        self.record(b);
        Ok(())
    }
    fn remove(&self, p: &VirtualPath) -> Result<(), StorageError> {
        self.0.memory.remove(p)
    }
    fn flush(&self, s: StorageScheme) -> Result<(), StorageError> {
        self.0.memory.flush(s)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    kind: AssetKind,
    asset: Option<AssetId>,
    blobs: Vec<BlobReference>,
    bindings: BTreeMap<String, ImportAssetIdentity>,
}

fn invalid(message: impl ToString) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message.to_string())
}

struct GraphAdapter;

impl ProjectDomainAdapter for GraphAdapter {
    fn persistence_descriptor(&self) -> Option<ProjectDomainPersistenceDescriptor> {
        Some(ProjectDomainPersistenceDescriptor {
            canonical_codec: "test.import_graph",
            canonical_version: 1,
            working_schema: reference_import_native_tests::WORKING,
            delta_version: 1,
            operations: &[],
            max_body_bytes: reference_import_native_tests::MAX as u64,
            max_delta_bytes: 1024,
            max_paired_diff_bytes: 65536,
        })
    }
    fn working_state_schema(&self) -> Option<&str> {
        Some(reference_import_native_tests::WORKING)
    }
    fn conservative_working_state_open_budget(&self) -> bool {
        true
    }
    fn working_state_open_upper_bound(
        &self,
        _: AssetId,
        source: &[u8],
        budget: &mut dyn ProjectDomainPreparationBudget,
    ) -> Result<Option<ProjectDomainWorkingStateOpenUpperBound>, ProjectCommandError> {
        let scan = source.len() as u64 * 8 + 4096;
        budget.reserve(scan, scan, scan)?;
        // 此测试codec只有闭合四字段记录、固定宽度ID及有限序列，不含默认图/目录展开。
        let upper = source.len() as u64 * 64 + 4096;
        Ok(Some(ProjectDomainWorkingStateOpenUpperBound {
            work_units: upper,
            staged_bytes: upper,
            resident_bytes: upper,
        }))
    }
    fn canonical_document_size_upper_bound(
        &self,
        source: &[u8],
        budget: &mut dyn ProjectDomainPreparationBudget,
    ) -> Result<Option<usize>, ProjectCommandError> {
        let scan = source.len() as u64 * 8 + 4096;
        budget.reserve(scan, scan, scan)?;
        Ok(Some(
            source
                .len()
                .checked_mul(64)
                .and_then(|n| n.checked_add(4096))
                .ok_or_else(|| invalid("fixture canonical upper overflow"))?,
        ))
    }
    fn open_working_state(
        &self,
        owner: AssetId,
        bytes: &[u8],
    ) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
        reference_import_native_tests::GraphRoot::open(owner, bytes)
            .map(|root| Some(Arc::new(root) as Arc<dyn ProjectDomainWorkingState>))
    }
    fn canonical_image_bytes(
        &self,
        owner: AssetId,
        bytes: &[u8],
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let root = reference_import_native_tests::GraphRoot::open(owner, bytes)?;
        Ok(root.encode())
    }
    fn duplicate_document_size_upper_bound(&self, bytes: usize) -> Option<usize> {
        Some(bytes)
    }
    fn duplicate_document_with_identities(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut document: Document = serde_json::from_slice(bytes).map_err(invalid)?;
        if document.asset != Some(source) || identities.assets.get(&source) != Some(&destination) {
            return Err(invalid("fixture duplicate owner mapping"));
        }
        document.asset = Some(destination);
        for identity in document.bindings.values_mut() {
            *identity = identities.remap(*identity)?;
        }
        serde_json::to_vec(&document).map_err(invalid)
    }
    fn begin_import_blob_validation(
        &self,
        _: &AssetKind,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
    ) -> Result<Option<Box<dyn ProjectImportBlobValidator>>, ProjectCommandError> {
        let document: Document = serde_json::from_slice(bytes).map_err(invalid)?;
        if document.blobs != context.blobs {
            return Err(invalid("fixture exact auxiliary coverage"));
        }
        Ok(None)
    }
    fn domain(&self) -> SemanticName {
        "test.import_graph".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        matches!(kind, AssetKind::Model | AssetKind::Material)
    }
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(serde_json::to_vec(&Document {
            kind: AssetKind::Material,
            asset: Some(asset),
            blobs: vec![],
            bindings: BTreeMap::new(),
        })
        .unwrap())
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        let document: Document = serde_json::from_slice(bytes).map_err(invalid)?;
        if document.asset.is_none() || !self.supports(&document.kind) {
            return Err(invalid("invalid canonical import document"));
        }
        Ok(())
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "import-only test domain",
        ))
    }
    fn prepare_import_document(
        &self,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut document: Document = serde_json::from_slice(bytes).map_err(invalid)?;
        if document.kind != *context.kind
            || context.bindings.keys().any(|slot| slot != "material")
            || context
                .blobs
                .iter()
                .any(|blob| context.kind != &AssetKind::Model || blob.role != "geometry/0")
        {
            return Err(invalid("invalid candidate kind, binding or blob role"));
        }
        document.asset = Some(context.identity.asset);
        document.blobs = context.blobs.to_vec();
        document.bindings = context.bindings.clone();
        Ok(serde_json::to_vec(&document).unwrap())
    }
    fn validate_import_blob(
        &self,
        kind: &AssetKind,
        document: &[u8],
        role: &str,
        bytes: &[u8],
    ) -> Result<(), ProjectCommandError> {
        let document: Document = serde_json::from_slice(document).map_err(invalid)?;
        let reference = document
            .blobs
            .iter()
            .find(|b| b.role == role)
            .ok_or_else(|| invalid("unknown blob"))?;
        if kind != &AssetKind::Model
            || role != "geometry/0"
            || reference.len != bytes.len() as u64
            || reference.blob != BlobId::for_bytes(bytes)
            || bytes.iter().any(|byte| *byte != BLOCK_BYTE)
        {
            return Err(invalid("invalid sealed geometry"));
        }
        Ok(())
    }
    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        let document: Document = serde_json::from_slice(bytes).map_err(invalid)?;
        document
            .bindings
            .iter()
            .map(|(slot, identity)| {
                if slot != "material" {
                    return Err(invalid("unknown canonical binding"));
                }
                Ok(ProjectDomainAssetReference {
                    asset: identity.asset,
                    expected_kind: Some(AssetKind::Material),
                    pinned_revision: identity.revision,
                })
            })
            .collect()
    }
}

struct CounterAdapter;

impl ProjectDomainAdapter for CounterAdapter {
    fn domain(&self) -> SemanticName {
        "test.import.other".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(b"0".to_vec())
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        std::str::from_utf8(bytes)
            .ok()
            .and_then(|text| text.parse::<u64>().ok())
            .map(|_| ())
            .ok_or_else(|| invalid("invalid counter"))
    }
    fn apply_action(
        &self,
        asset: AssetId,
        _: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        if request.target
            != SemanticRef::persistent("test.counter".parse().unwrap(), *asset.as_raw())
            || request.expected_revision != Some(revision)
        {
            return Err(invalid("counter identity/revision mismatch"));
        }
        let Some(SemanticValue::Integer(value)) = request.arguments.get(
            &"test.value"
                .parse::<cell_semantics::SemanticName>()
                .unwrap(),
        ) else {
            return Err(invalid("counter requires an integer"));
        };
        Ok(ProjectDomainApplyResult {
            bytes: value.to_string().into_bytes(),
            diff: Default::default(),
            reverse_diff: Default::default(),
        })
    }
}

struct Fixture {
    session: Session,
    storage: ProbeStorage,
    principal: PrincipalContext,
    other: AssetId,
    commands: SequenceIdGenerator,
}

impl Fixture {
    async fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(21_300_000);
        let project = ids.generate();
        let other = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = db::ResourceCatalog::new(project, "Accepted sealed import");
        for capability in [
            "project.view",
            "asset.view",
            "project.resource.import",
            "project.resource.create",
            "project.resource.delete",
            "project.resource.restore",
            "project.domain.edit",
            "project.domain.commit",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    db::project_scope(&catalog).unwrap(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let now = chrono::Utc::now();
        catalog.assets.insert(
            other,
            AssetRecord {
                id: other,
                kind: AssetKind::Binary,
                path: AssetPath::new("other.bin").unwrap(),
                display_name: "Other author document".into(),
                tags: Default::default(),
                current_revision: None,
                created_at: now,
                updated_at: now,
            },
        );
        let mut state = ProjectResourceState::new(catalog, BTreeMap::new()).unwrap();
        state.working_copies.insert(
            other,
            ProjectWorkingCopy {
                domain: "test.import.other".into(),
                revision: 0,
                bytes: b"0".to_vec().into(),
                dirty: false,
            },
        );
        let storage = ProbeStorage::default();
        let mut session = Session::create(
            storage.clone(),
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(21_400_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        register(&mut session);
        Self {
            session,
            storage,
            principal,
            other,
            commands: ids,
        }
    }

    fn request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: self.commands.generate(),
            expected_revision: self.session.revision(),
            principal: self.principal.clone(),
            label: "Accepted sealed import regression".into(),
            merge_key: None,
            dry_run: false,
            command,
        }
    }

    async fn accept(&mut self, command: ProjectCommand) {
        let command = self.request(command);
        let result = self
            .session
            .accept_in_session(&ProjectSessionEditRequest {
                expected: self.session.edit_cursor(),
                command,
            })
            .await;
        accepted(&result);
    }

    async fn edit_other(&mut self, value: i64) {
        let request = SemanticActionRequest {
            request_id: self.commands.generate(),
            target: SemanticRef::persistent("test.counter".parse().unwrap(), *self.other.as_raw()),
            operation: "test.counter.set".parse().unwrap(),
            arguments: BTreeMap::from([(
                "test.value".parse().unwrap(),
                SemanticValue::Integer(value),
            )]),
            expected_revision: Some(self.session.state.working_copies[&self.other].revision),
            dry_run: false,
        };
        self.accept(ProjectCommand::ApplySemanticAction {
            asset: self.other,
            request,
        })
        .await;
    }

    async fn prepare(&mut self) -> (Plan, ImportRun, StagedBlob) {
        let context = OperationContext::default();
        let run = self
            .session
            .begin_import(
                &self.principal,
                self.session.revision(),
                ImportBudget::default(),
                &context,
            )
            .await
            .unwrap();
        let blob = self
            .session
            .stage_import_blob(&run, &self.principal, &[BLOCK_BYTE; BLOCK_BYTES], &context)
            .await
            .unwrap();
        self.storage.track(blob.blob_id());
        let seal = self
            .session
            .seal_import(&run, &self.principal, &context)
            .await
            .unwrap();
        let mut model = candidate("model", AssetKind::Model);
        model.blobs.push(ImportCandidateBlob {
            role: "geometry/0".into(),
            blob: blob.clone(),
        });
        model.bindings.insert(
            "material".into(),
            ImportAssetTarget::Candidate {
                key: key("material"),
                pinned: true,
            },
        );
        let graph = ImportCandidateGraph {
            assets: vec![model, candidate("material", AssetKind::Material)],
            ..Default::default()
        };
        let request = self.request(ProjectCommand::ImportResourceGraph {
            destination: ProjectEntryRef::Project {
                id: self.session.state.catalog.project_id,
            },
        });
        let prepared = self
            .session
            .prepare_import_graph(&request, seal, graph, &context)
            .await
            .unwrap();
        (prepared, run, blob)
    }

    async fn reopen(&self, mode: ProjectAccessMode) -> Session {
        let mut session = Session::open(
            self.storage.clone(),
            mode,
            SequenceIdGenerator::new(21_900_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        register(&mut session);
        session
    }
}

#[test]
fn sealed_import_original_ticket_returns_full_accepted_receipt_and_disk_only_retirement_stays_unknown()
 {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let (plan, run, _) = f.prepare().await;
        let ticket = plan.outcome_ticket();
        let other_preparation = f
            .session
            .prepared_outcomes
            .ticket(f.session.state.catalog.project_id, &plan.request);
        let mut different_request = plan.request.clone();
        different_request.label = "different request sharing command ID".into();
        let different_preparation = f
            .session
            .prepared_outcomes
            .ticket(f.session.state.catalog.project_id, &different_request);
        let cursor = f.session.edit_cursor();
        let head = f.storage.head();
        assert!(
            f.session
                .prepared_session_edit_outcome(&f.principal, &ticket, cursor)
                .unwrap()
                .is_none()
        );
        let result = f.session.accept_prepared_in_session(plan, cursor).await;
        accepted(&result);
        assert_eq!(f.storage.head(), head);
        let original = f
            .session
            .prepared_session_edit_outcome(&f.principal, &ticket, cursor)
            .unwrap()
            .unwrap();
        assert_eq!(
            original, result,
            "complete original Diff, IDs, history and cursor must come from authority"
        );
        assert!(
            f.session
                .prepared_session_edit_outcome(&f.principal, &other_preparation, cursor)
                .unwrap()
                .is_none()
        );
        assert!(
            f.session
                .prepared_session_edit_outcome(&f.principal, &different_preparation, cursor)
                .unwrap()
                .is_none()
        );
        let stranger = PrincipalContext::new(f.commands.generate());
        assert_eq!(
            f.session
                .prepared_session_edit_outcome(&stranger, &ticket, cursor)
                .unwrap_err()
                .code,
            ProjectErrorCode::PermissionDenied
        );
        assert!(
            f.session
                .prepared_session_edit_outcome(&f.principal, &ticket, result.to)
                .unwrap()
                .is_none()
        );
        assert!(
            !f.session
                .retire_import_if_not_published(&run, &f.principal, &OperationContext::default())
                .await
                .unwrap(),
            "unchanged disk Head cannot disprove memory acceptance"
        );
        assert!(
            f.session
                .cancel_import(&run, &f.principal, &OperationContext::default())
                .await
                .is_err()
        );
        let reopened = f.reopen(ProjectAccessMode::ReadOnly).await;
        assert!(
            reopened
                .prepared_session_edit_outcome(&f.principal, &ticket, cursor)
                .unwrap()
                .is_none()
        );
        let affected = *f
            .session
            .state
            .catalog
            .assets
            .keys()
            .find(|id| **id != f.other)
            .unwrap();
        let deny = PolicyRule::new(
            f.commands.generate(),
            SubjectSelector::Principal(f.principal.principal()),
            "asset.view".parse().unwrap(),
            db::asset_scope(&f.session.state.catalog, affected).unwrap(),
            Effect::Deny,
        );
        // Inject a policy revocation at the authority boundary without publishing
        // the pending import; the original receipt must not disclose denied assets.
        f.session.state.catalog.policies.insert(deny).unwrap();
        assert_eq!(
            f.session
                .prepared_session_edit_outcome(&f.principal, &ticket, cursor)
                .unwrap_err()
                .code,
            ProjectErrorCode::PermissionDenied
        );
        assert_eq!(f.storage.head(), head);
        f.session.edit_receipts.remove(&result.command_id);
        assert!(
            f.session
                .prepared_session_edit_outcome(&f.principal, &ticket, cursor)
                .unwrap()
                .is_none(),
            "expired complete receipt is unknown; unchanged revision cannot reconstruct success or NotApplied"
        );
    });
}

fn register(session: &mut Session) {
    session
        .register_domain_adapter(Arc::new(GraphAdapter))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(CounterAdapter))
        .unwrap();
}

fn key(name: &str) -> CandidateAssetKey {
    CandidateAssetKey::new(name).unwrap()
}

fn candidate(name: &str, kind: AssetKind) -> ImportCandidateAsset {
    ImportCandidateAsset {
        key: key(name),
        kind: kind.clone(),
        path: AssetPath::new(format!("Imported/{name}.celltest")).unwrap(),
        display_name: name.into(),
        tags: Default::default(),
        document: serde_json::to_vec(&Document {
            kind,
            asset: None,
            blobs: vec![],
            bindings: BTreeMap::new(),
        })
        .unwrap(),
        blobs: vec![],
        bindings: BTreeMap::new(),
    }
}

fn accepted(result: &ProjectSessionEditResult) {
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{:?}",
        result.diagnostics
    );
}

fn history(session: &Session) -> serde_json::Value {
    let (undo, redo) = session.history.entries_for_backup();
    serde_json::json!({
        "undo": undo.iter().map(ProjectChangeSet::recovery_record).collect::<Vec<_>>(),
        "redo": redo.iter().map(ProjectChangeSet::recovery_record).collect::<Vec<_>>(),
    })
}

#[derive(Debug, PartialEq)]
struct Root {
    state: ProjectResourceState,
    published: Option<ProjectResourceState>,
    cursor: ProjectEditCursor,
    revision: ProjectRevision,
    epoch: u64,
    saved: u64,
    synced: u64,
    history: serde_json::Value,
    frontier: cell_id::CellId,
    recovery_required: bool,
    head: Vec<u8>,
    head_writes: usize,
    content_writes: usize,
}

fn root(session: &Session, storage: &ProbeStorage) -> Root {
    Root {
        state: session.state.clone(),
        published: session.published_state.clone(),
        cursor: session.edit_cursor(),
        revision: session.revision(),
        epoch: session.state_epoch,
        saved: session.saved_through_seq(),
        synced: session.recovery_synced_seq(),
        history: history(session),
        frontier: session.ids.clone().next_raw(),
        recovery_required: session.recovery_required(),
        head: storage.head(),
        head_writes: storage.0.head_writes.load(Ordering::SeqCst),
        content_writes: storage.0.content_writes.load(Ordering::SeqCst),
    }
}

fn identities(session: &Session, expected: &BTreeMap<CandidateAssetKey, ImportAssetIdentity>) {
    assert_eq!(expected.len(), 2);
    for (key, identity) in expected {
        let asset = &session.state.catalog.assets[&identity.asset];
        assert_eq!(
            asset.path.as_str(),
            format!("Imported/{}.celltest", key.as_str())
        );
        assert_eq!(asset.current_revision, identity.revision);
        assert_eq!(
            session.state.catalog.revisions[&identity.revision.unwrap()].asset_id,
            identity.asset
        );
        assert!(!session.state.working_copies[&identity.asset].dirty);
        let document: Document =
            serde_json::from_slice(&session.state.working_copies[&identity.asset].bytes).unwrap();
        assert_eq!(document.asset, Some(identity.asset));
    }
    let model = expected[&key("model")];
    let material = expected[&key("material")];
    let document: Document =
        serde_json::from_slice(&session.state.working_copies[&model.asset].bytes).unwrap();
    assert_eq!(document.bindings["material"], material);
    assert!(session.state.catalog.dependencies.iter().any(|edge| {
        edge.source == model.asset
            && edge.target == material.asset
            && edge.pinned_revision == material.revision
    }));
}

fn payload(storage: &ProbeStorage, blob: &StagedBlob) {
    let bytes = storage
        .read(
            &canonical(blob.blob_id()),
            &OperationContext::default().with_budget(blob.len()),
        )
        .unwrap();
    assert_eq!(bytes, [BLOCK_BYTE; BLOCK_BYTES]);
    assert_eq!(BlobId::for_bytes(&bytes), blob.blob_id());
}

#[test]
fn sealed_import_accepts_pending_root_once_with_original_ids_then_undo_redo_save_reopen() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.edit_other(9).await;
        let (plan, _, blob) = f.prepare().await;
        let expected = plan.imported_assets();
        let changes = plan.changes().to_vec();
        let import_id = plan.change.id;
        let before = root(&f.session, &f.storage);
        let other = f.session.state.working_copies[&f.other].clone();
        assert!(
            matches!(
                f.storage.metadata(&canonical(blob.blob_id())),
                Err(StorageError::NotFound(_))
            ),
            "fixture must not prefill resource CAS from sealed journal CAS"
        );
        let reads = f.storage.0.payload_reads.load(Ordering::SeqCst);
        let result = f
            .session
            .accept_prepared_in_session(plan, before.cursor)
            .await;
        accepted(&result);
        assert_eq!(result.from, before.cursor);
        assert_eq!(result.to.seq, before.cursor.seq + 1);
        assert_eq!(result.published_revision, before.revision);
        assert_eq!(result.changes, changes);
        assert_eq!(result.history.undo_len, 2);
        assert_eq!(result.history.redo_len, 0);
        assert_eq!(f.session.history.next_undo().unwrap().id, import_id);
        assert_eq!(f.session.ids.clone().next_raw(), before.frontier);
        assert_eq!(f.session.state.working_copies[&f.other], other);
        assert!(other.dirty);
        assert_eq!(
            f.session.state.catalog.assets[&f.other].current_revision,
            None
        );
        assert_eq!(f.session.saved_through_seq(), before.saved);
        assert_eq!(f.session.revision(), before.revision);
        assert_eq!(f.storage.head(), before.head);
        assert_eq!(
            f.storage.0.head_writes.load(Ordering::SeqCst),
            before.head_writes
        );
        assert_eq!(
            f.storage.0.content_writes.load(Ordering::SeqCst),
            before.content_writes
        );
        assert!(f.storage.0.payload_reads.load(Ordering::SeqCst) > reads);
        identities(&f.session, &expected);
        payload(&f.storage, &blob);
        let published = f.reopen(ProjectAccessMode::ReadOnly).await;
        assert_eq!(
            published.state.working_copies[&f.other].bytes.as_slice(),
            b"0"
        );
        for identity in expected.values() {
            assert!(!published.state.catalog.assets.contains_key(&identity.asset));
        }

        f.accept(ProjectCommand::Undo).await;
        assert_eq!(f.session.history_state().undo_len, 1);
        assert_eq!(f.session.history_state().redo_len, 1);
        assert_eq!(f.session.history.next_redo().unwrap().id, import_id);
        assert_eq!(f.session.state.working_copies[&f.other], other);
        for identity in expected.values() {
            assert!(!f.session.state.catalog.assets.contains_key(&identity.asset));
        }
        f.accept(ProjectCommand::Redo).await;
        identities(&f.session, &expected);
        assert_eq!(f.session.history.next_undo().unwrap().id, import_id);
        assert_eq!(f.session.history_state().undo_len, 2);
        assert_eq!(f.session.history_state().redo_len, 0);
        assert_eq!(f.session.state.working_copies[&f.other], other);
        assert_eq!(f.storage.head(), before.head);

        let cursor = f.session.edit_cursor();
        let request = f.request(ProjectCommand::SaveAll);
        let result = f.session.save_all_in_session(&request, cursor).await;
        assert_eq!(
            result.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.command.diagnostics
        );
        assert_eq!(result.saved_through, cursor);
        assert_eq!(f.session.revision(), before.revision.next().unwrap());
        assert_eq!(
            f.session.state.working_copies[&f.other].bytes.as_slice(),
            b"9"
        );
        assert!(!f.session.state.working_copies[&f.other].dirty);
        assert!(
            f.session.state.catalog.assets[&f.other]
                .current_revision
                .is_some()
        );
        identities(&f.session, &expected);
        let reopened = f.reopen(ProjectAccessMode::ReadOnly).await;
        assert_eq!(reopened.state, f.session.state);
        identities(&reopened, &expected);
        payload(&f.storage, &blob);
    });
}

#[test]
fn stale_cursor_epoch_cancelled_seal_and_readonly_reject_without_changing_current_root() {
    pollster::block_on(async {
        for rejection in ["cursor", "epoch", "seal", "readonly"] {
            let mut f = Fixture::new().await;
            f.edit_other(9).await;
            let (plan, run, _) = f.prepare().await;
            let original = f.session.edit_cursor();
            match rejection {
                "cursor" | "epoch" => f.edit_other(10).await,
                "seal" => f
                    .session
                    .cancel_import(&run, &f.principal, &OperationContext::default())
                    .await
                    .unwrap(),
                "readonly" => f.session = f.reopen(ProjectAccessMode::ReadOnly).await,
                _ => unreachable!(),
            }
            let before = root(&f.session, &f.storage);
            let expected = if rejection == "cursor" {
                original
            } else {
                before.cursor
            };
            let result = f.session.accept_prepared_in_session(plan, expected).await;
            let (status, code) = match rejection {
                "cursor" | "epoch" => (
                    ProjectSessionEditStatus::Conflict,
                    ProjectErrorCode::RevisionConflict,
                ),
                "seal" => (
                    ProjectSessionEditStatus::Rejected,
                    ProjectErrorCode::InvalidRequest,
                ),
                "readonly" => (
                    ProjectSessionEditStatus::Rejected,
                    ProjectErrorCode::PermissionDenied,
                ),
                _ => unreachable!(),
            };
            assert_eq!(
                result.status, status,
                "{rejection}: {:?}",
                result.diagnostics
            );
            assert!(
                result.diagnostics.iter().any(|d| d.code == code),
                "{rejection}: {:?}",
                result.diagnostics
            );
            assert_eq!(result.from, before.cursor);
            assert_eq!(result.to, before.cursor);
            assert_eq!(result.published_revision, before.revision);
            assert_eq!(
                root(&f.session, &f.storage),
                before,
                "{rejection} changed author/published root"
            );
        }
    });
}

#[test]
fn accepted_sealed_import_recovery_restores_original_ids_full_history_and_dirty_other() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.edit_other(9).await;
        let (plan, _, blob) = f.prepare().await;
        let expected = plan.imported_assets();
        let import_id = plan.change.id;
        let head = f.storage.head();
        let cursor = f.session.edit_cursor();
        let result = f.session.accept_prepared_in_session(plan, cursor).await;
        accepted(&result);
        assert_eq!(result.history.undo_len, 2);
        identities(&f.session, &expected);
        payload(&f.storage, &blob);
        let state = f.session.state.clone();
        let entries = history(&f.session);
        let cursor = f.session.edit_cursor();
        let revision = f.session.revision();
        assert_eq!(f.session.saved_through_seq(), 0);
        assert_eq!(f.session.flush_recovery().await.unwrap(), cursor.seq);
        assert_eq!(f.storage.head(), head);
        let candidates = f.session.recovery_candidates().await.unwrap();
        let candidate = candidates
            .iter()
            .find(|c| c.base_matches_current_head)
            .unwrap();
        assert_eq!(candidate.first_seq, 1);
        assert_eq!(candidate.last_seq, 2);
        let mut reopened = f.reopen(ProjectAccessMode::Writable).await;
        // Diagnostic replay stays on a clone. The real restore below retains all
        // operations and all body, policy, identity and history assertions.
        let mut diagnostic_state = reopened.state.clone();
        for segment in &candidate.paths {
            let bytes = f
                .storage
                .read(segment, &OperationContext::default())
                .unwrap();
            let decoded = crate::session_recovery::RecoveryLog::decode(&bytes).unwrap();
            eprintln!("sealed-import recovery header={:?}", decoded.log.header);
            for stored_frame in &decoded.log.frames {
                let frame = stored_frame.materialize(&f.storage).await.unwrap();
                let before = diagnostic_state.clone();
                frame.apply_to_state(&mut diagnostic_state).unwrap();
                if let Some(crate::session_recovery::RecoveryHistoryEffect::Execute { entry }) =
                    &frame.history
                {
                    let check = super::super::session_catalog::validate_catalog_transition(
                        &entry.capability,
                        &before,
                        &diagnostic_state,
                        &frame.operations,
                    );
                    let without_folders = frame
                        .operations
                        .iter()
                        .filter(|operation| {
                            !matches!(operation, ProjectResourceOperation::SetFolder { .. })
                        })
                        .cloned()
                        .collect::<Vec<_>>();
                    let without_folder_check =
                        super::super::session_catalog::validate_catalog_transition(
                            &entry.capability,
                            &before,
                            &diagnostic_state,
                            &without_folders,
                        );
                    let other = &diagnostic_state.working_copies[&f.other];
                    eprintln!(
                        "sealed-import recovery seq={} capability={} history={} operations={} validator={check:?} diagnostic_without_folders={without_folder_check:?} other_revision={} other_dirty={} other_saved={:?}",
                        frame.seq,
                        entry.capability,
                        entry.id,
                        serde_json::to_string(&frame.operations).unwrap(),
                        other.revision,
                        other.dirty,
                        diagnostic_state.catalog.assets[&f.other].current_revision,
                    );
                }
            }
        }
        reopened
            .restore_recovery_segments(&f.principal, &candidate.paths)
            .await
            .unwrap();
        assert_eq!(reopened.state, state);
        assert_eq!(reopened.edit_cursor(), cursor);
        assert_eq!(reopened.revision(), revision);
        assert_eq!(reopened.saved_through_seq(), 0);
        assert_eq!(history(&reopened), entries);
        assert_eq!(reopened.history.next_undo().unwrap().id, import_id);
        assert_eq!(
            reopened.state.working_copies[&f.other].bytes.as_slice(),
            b"9"
        );
        assert!(reopened.state.working_copies[&f.other].dirty);
        assert_eq!(
            reopened.state.catalog.assets[&f.other].current_revision,
            None
        );
        identities(&reopened, &expected);
        assert_eq!(f.storage.head(), head);
        f.session = reopened;
        f.accept(ProjectCommand::Undo).await;
        assert_eq!(f.session.history.next_redo().unwrap().id, import_id);
        assert_eq!(f.session.history_state().undo_len, 1);
        assert_eq!(f.session.history_state().redo_len, 1);
        for identity in expected.values() {
            assert!(!f.session.state.catalog.assets.contains_key(&identity.asset));
        }
        f.accept(ProjectCommand::Redo).await;
        identities(&f.session, &expected);
        assert_eq!(f.session.history.next_undo().unwrap().id, import_id);
        assert_eq!(history(&f.session), entries);
        assert_eq!(
            f.session.state.working_copies[&f.other].bytes.as_slice(),
            b"9"
        );
        assert!(f.session.state.working_copies[&f.other].dirty);
        payload(&f.storage, &blob);
        assert_eq!(f.storage.head(), head);
    });
}

#[test]
fn import_duplicate_recovery_folder_gate_rejects_unrelated_creation_and_reverse_deletion() {
    use crate::session_recovery::RecoveryLogError;
    use db::ReversibleOperation;

    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.edit_other(9).await;
        let (plan, _, _) = f.prepare().await;
        let before = f.session.state.clone();
        let mut after = before.clone();
        let mut change = plan.change.clone();
        change.apply(&mut after).unwrap();
        let operations = plan.change.operations().to_vec();
        let ancestor = AssetPath::new("Imported").unwrap();
        assert!(!before.folders.contains(&ancestor));
        assert!(after.folders.contains(&ancestor));

        for capability in ["project.resource.import", "project.resource.duplicate"] {
            super::super::session_catalog::validate_catalog_transition(
                capability,
                &before,
                &after,
                &operations,
            )
            .unwrap();

            let unrelated = AssetPath::new("Unrelated").unwrap();
            let mut forged_after = after.clone();
            forged_after.folders.insert(unrelated.clone());
            forged_after.validate().unwrap();
            let mut forged_operations = operations.clone();
            forged_operations.push(ProjectResourceOperation::SetFolder {
                path: unrelated,
                before: false,
                after: true,
            });
            assert!(
                matches!(
                    super::super::session_catalog::validate_catalog_transition(
                        capability,
                        &before,
                        &forged_after,
                        &forged_operations,
                    ),
                    Err(RecoveryLogError::Validation)
                ),
                "{capability} accepted an unrelated folder creation"
            );

            let retained = AssetPath::new("ExistingEmpty").unwrap();
            let mut reverse_before = before.clone();
            reverse_before.folders.insert(retained.clone());
            reverse_before.validate().unwrap();
            after.validate().unwrap();
            let mut reverse_operations = operations.clone();
            reverse_operations.push(ProjectResourceOperation::SetFolder {
                path: retained,
                before: true,
                after: false,
            });
            assert!(
                matches!(
                    super::super::session_catalog::validate_catalog_transition(
                        capability,
                        &reverse_before,
                        &after,
                        &reverse_operations,
                    ),
                    Err(RecoveryLogError::Validation)
                ),
                "{capability} accepted deletion of an existing folder"
            );
        }
    });
}

#[path = "reference_import_native_tests.rs"]
mod reference_import_native_tests;
