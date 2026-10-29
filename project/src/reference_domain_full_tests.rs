//! G0 独立身份 oracle；私有 Core fixture 后续在同文件补全 source/恢复拒绝门。
use crate::reference_format::{ImageId, derive_domain_allocation};
use crate::*;
use cell_id::{CellId, TypedCellId};
fn raw(byte: u8) -> CellId {
    CellId::from_bytes([byte; 16]).unwrap()
}
fn request() -> ProjectCommandRequest {
    ProjectCommandRequest {
        command_id: ProjectCommandId::from_raw(raw(2)),
        expected_revision: ProjectRevision::INITIAL,
        principal: cell_permission::PrincipalContext::new(cell_permission::PrincipalId::from_raw(
            raw(5),
        )),
        label: "independent allocation oracle".into(),
        merge_key: None,
        dry_run: false,
        command: ProjectCommand::Undo,
    }
}
fn independent_uuid(input: &[u8]) -> CellId {
    let hash = db::BlobId::for_bytes(input);
    let mut out = [0u8; 16];
    out.copy_from_slice(&hash.as_bytes()[..16]);
    out[6] = (out[6] & 0x0f) | 0x80;
    out[8] = (out[8] & 0x3f) | 0x80;
    CellId::from_bytes(out).unwrap()
}
#[test]
fn allocation_nonce_binds_raw_original_identity_order_and_uuid_v8() {
    let project = db::ProjectId::from_raw(raw(1));
    let owner = db::AssetId::from_raw(raw(3));
    let before = ImageId::from_raw(raw(4));
    let binding = db::BlobId::for_bytes(b"authorbinding");
    let request = request();
    let mut input = b"cell.project.domain-full-allocation.v1\0".to_vec();
    input.extend_from_slice(&[1; 16]);
    input.extend_from_slice(&[2; 16]);
    input.extend_from_slice(binding.as_bytes());
    input.extend_from_slice(&[3; 16]);
    input.extend_from_slice(&[4; 16]);
    let expected = independent_uuid(&input);
    assert_eq!(
        expected.as_bytes(),
        &[
            206, 58, 96, 212, 51, 222, 137, 236, 163, 203, 5, 183, 16, 67, 32, 222
        ]
    );
    let actual = derive_domain_allocation(project, &request, binding, owner, before);
    assert_eq!(actual, expected);
    assert_eq!(actual.as_bytes()[6] >> 4, 8);
    assert_eq!(actual.as_bytes()[8] >> 6, 2);
    let mut changed = request.clone();
    changed.command_id = ProjectCommandId::from_raw(raw(9));
    for other in [
        derive_domain_allocation(
            db::ProjectId::from_raw(raw(9)),
            &request,
            binding,
            owner,
            before,
        ),
        derive_domain_allocation(project, &changed, binding, owner, before),
        derive_domain_allocation(
            project,
            &request,
            db::BlobId::for_bytes(b"other"),
            owner,
            before,
        ),
        derive_domain_allocation(
            project,
            &request,
            binding,
            db::AssetId::from_raw(raw(9)),
            before,
        ),
        derive_domain_allocation(project, &request, binding, owner, ImageId::from_raw(raw(9))),
    ] {
        assert_ne!(actual, other);
    }
}
#[test]
fn local_identity_uses_exact_key_length_network_order_ordinal_and_separate_keys() {
    let nonce = raw(7);
    let mut seen = std::collections::BTreeSet::new();
    for key in ["ui/widget/node", "ui/widget/default-content"] {
        for ordinal in [0u64, 1, u64::MAX] {
            let mut input = b"cell.project.domain-full-local-id.v1\0".to_vec();
            input.extend_from_slice(nonce.as_bytes());
            input.extend_from_slice(&(key.len() as u32).to_be_bytes());
            input.extend_from_slice(key.as_bytes());
            input.extend_from_slice(&ordinal.to_be_bytes());
            let expected = independent_uuid(&input);
            let actual: db::AssetId = derive_domain_local_identity(nonce, key, ordinal).unwrap();
            assert_eq!(*actual.as_raw(), expected);
            assert!(seen.insert(actual));
        }
    }
    for key in ["", "界面"] {
        assert!(
            derive_domain_local_identity::<db::AssetId>(nonce, key, 0).is_err(),
            "invalid trusted key {key:?}"
        );
    }
}

// 正式fixture复用父测试模块；仅测试Adapter明确新增一个无typed delta的操作。
use super::*;
const FULL_OP: &str = "scalar.full";
#[derive(Clone)]
struct FullBody(Body);
impl ProjectDomainWorkingState for FullBody {
    fn schema(&self) -> &str {
        WORKING
    }
    fn encoded_size_upper_bound(&self) -> usize {
        MAX as usize
    }
    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        &[]
    }
    fn encode(&self) -> Vec<u8> {
        self.0.encode()
    }
    fn prepare_action(
        &self,
        owner: AssetId,
        revision: u64,
        r: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if r.operation.as_str() == FULL_OP {
            Ok(None)
        } else {
            self.0.prepare_action(owner, revision, r)
        }
    }
    fn transition(
        &self,
        value: &serde_json::Value,
        reverse: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        let bytes = self.0.transition(value, reverse)?.encode();
        Ok(Arc::new(Self(Body::checked(&bytes)?)))
    }
}
thread_local! {
    static UPPER_BEHAVIOR:std::cell::Cell<u8>=const{std::cell::Cell::new(0)};
    static FULL_APPLY_CALLS:std::cell::Cell<u64>=const{std::cell::Cell::new(0)};
}
struct FullAdapter;
impl ProjectDomainAdapter for FullAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        Adapter.domain()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        Adapter.supports(kind)
    }
    fn create_document(&self, owner: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Adapter.create_document(owner)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        Adapter.validate_document(bytes)
    }
    fn working_state_schema(&self) -> Option<&str> {
        Some(WORKING)
    }
    fn open_working_state(
        &self,
        owner: AssetId,
        bytes: &[u8],
    ) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
        let body = Body::checked(bytes)?;
        if body.owner != owner {
            return Err(bad());
        }
        Ok(Some(Arc::new(FullBody(body))))
    }
    fn supports_full_action(&self, r: &SemanticActionRequest) -> bool {
        matches!(r.operation.as_str(), FULL_OP | OP)
    }
    fn full_action_upper_bound(
        &self,
        _: AssetId,
        _: &dyn ProjectDomainWorkingState,
        _: u64,
        _: &SemanticActionRequest,
        _: u64,
    ) -> Result<Option<ProjectDomainFullActionUpperBound>, ProjectCommandError> {
        if UPPER_BEHAVIOR.with(std::cell::Cell::get) == 1 {
            return Ok(None);
        }
        if UPPER_BEHAVIOR.with(std::cell::Cell::get) == 2 {
            return Ok(Some(ProjectDomainFullActionUpperBound {
                admission_work_units: u64::MAX,
                admission_staged_bytes: u64::MAX,
                admission_resident_bytes: u64::MAX,
                output_bytes: u64::MAX,
                paired_diff_bytes: u64::MAX,
                work_units: u64::MAX,
                staged_bytes: u64::MAX,
                resident_bytes: u64::MAX,
            }));
        }
        Ok(Some(ProjectDomainFullActionUpperBound {
            admission_work_units: 16 << 10,
            admission_staged_bytes: 16 << 10,
            admission_resident_bytes: 16 << 10,
            output_bytes: MAX,
            paired_diff_bytes: MAX,
            work_units: 256 << 10,
            staged_bytes: 128 << 10,
            resident_bytes: 128 << 10,
        }))
    }
    fn apply_action(
        &self,
        owner: AssetId,
        bytes: &[u8],
        revision: u64,
        r: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        FULL_APPLY_CALLS.with(|x| x.set(x.get() + 1));
        let mut lowered = r.clone();
        if lowered.operation.as_str() == FULL_OP {
            lowered.operation = OP.parse().unwrap();
        }
        Adapter.apply_action(owner, bytes, revision, &lowered)
    }
    fn persistence_descriptor(&self) -> Option<ProjectDomainPersistenceDescriptor> {
        let mut p = Adapter.persistence_descriptor().unwrap();
        p.operations = &[OP, FULL_OP];
        Some(p)
    }
    fn canonical_image_bytes(
        &self,
        owner: AssetId,
        bytes: &[u8],
    ) -> Result<Vec<u8>, ProjectCommandError> {
        Adapter.canonical_image_bytes(owner, bytes)
    }
    fn validate_persisted_delta(
        &self,
        owner: AssetId,
        schema: &str,
        value: &serde_json::Value,
    ) -> Result<&'static [&'static str], ProjectCommandError> {
        Adapter.validate_persisted_delta(owner, schema, value)
    }
}
async fn full_fixture() -> Fixture {
    let Fixture {
        _temp,
        root,
        session: prior,
        principal,
        a,
        b,
        original_b,
    } = Fixture::new().await;
    drop(prior);
    // 正式重开从注册Adapter建立FullBody；替换registry不应篡改旧root。
    let workspace = db::ProjectWorkspace::open(&root).unwrap();
    let lease = Arc::new(Mutex::new(
        ProjectWriteLease::acquire(workspace.layout(), workspace.manifest().project_id).unwrap(),
    ));
    let guard = ProjectReferenceWriterGuard::native(lease);
    let session = ProjectResourceSession::open_with_domains(
        FaultFs::new(&root),
        ProjectAccessMode::Writable,
        SystemIdGenerator,
        db::HistoryLimits::default(),
        vec![Arc::new(FullAdapter)],
        Some(guard),
    )
    .await
    .unwrap();
    Fixture {
        _temp,
        root,
        session,
        principal,
        a,
        b,
        original_b,
    }
}
async fn full_request(f: &Fixture, next: u64) -> ProjectSessionEditRequest {
    let mut r = f.request(f.a, next).await;
    if let ProjectCommand::ApplySemanticAction { request, .. } = &mut r.command.command {
        request.operation = FULL_OP.parse().unwrap();
    }
    r
}
async fn persisted_effect(f: &Fixture) -> crate::reference_format::Effect {
    let runtime = f.session.reference.as_ref().unwrap();
    let project = runtime.project;
    let wal = runtime
        .head
        .head
        .root_view
        .wal_tip
        .as_ref()
        .expect("flushed accepted effect WAL");
    let frame: crate::reference_format::WalFrame = crate::reference_format::read_mixed(
        &f.session.storage,
        &crate::reference_format::ObjectBatch::default(),
        wal,
        project,
        crate::reference_format::Role::WalFrame,
        &mut crate::reference_format::Budget::cold(),
    )
    .await
    .unwrap();
    // 逐一读取实际声明对象，而非按操作名推断持久分支。
    for object in &frame.new_objects {
        if object.role == crate::reference_format::Role::Effect {
            return crate::reference_format::read_mixed(
                &f.session.storage,
                &crate::reference_format::ObjectBatch::default(),
                object,
                project,
                crate::reference_format::Role::Effect,
                &mut crate::reference_format::Budget::cold(),
            )
            .await
            .unwrap();
        }
    }
    panic!("actual WAL omitted effect object")
}
#[test]
fn formal_full_and_typed_history_use_distinct_effects_and_cold_same_body() {
    pollster::block_on(async {
        let mut f = full_fixture().await;
        let typed = f.request(f.a, 1).await;
        f.accept(&typed).await;
        f.session.flush_recovery().await.unwrap();
        assert!(matches!(
            persisted_effect(&f).await,
            crate::reference_format::Effect::Domain { .. }
        ));
        let full = full_request(&f, 2).await;
        f.accept(&full).await;
        f.session.flush_recovery().await.unwrap();
        assert!(matches!(
            persisted_effect(&f).await,
            crate::reference_format::Effect::DomainFull {
                allocation: None,
                ..
            }
        ));
        let typed = f.request(f.a, 3).await;
        f.accept(&typed).await;
        let expected = f
            .author(f.a)
            .await
            .bytes
            .materialize(MAX as usize)
            .unwrap()
            .to_vec();
        f.session.flush_recovery().await.unwrap();
        f.assert_b_unchanged().await;
        let cold = ProjectResourceSession::open_with_domains(
            FaultFs::new(&f.root),
            ProjectAccessMode::ReadOnly,
            SystemIdGenerator,
            db::HistoryLimits::default(),
            vec![Arc::new(FullAdapter)],
            None,
        )
        .await
        .unwrap();
        let actual = cold.read_domain_document(&f.principal, f.a).await.unwrap();
        assert_eq!(actual.bytes.materialize(MAX as usize).unwrap(), expected);
        assert_eq!(cold.history_state(), f.session.history_state());
    });
}
#[test]
fn actual_full_wire_requires_both_nullable_keys_source_and_strict_fields() {
    pollster::block_on(async {
        let mut f = full_fixture().await;
        let request = full_request(&f, 1).await;
        f.accept(&request).await;
        f.session.flush_recovery().await.unwrap();
        let effect = persisted_effect(&f).await;
        assert!(matches!(
            effect,
            crate::reference_format::Effect::DomainFull { .. }
        ));
        let original = serde_json::to_value(&effect).unwrap();
        assert!(
            serde_json::from_value::<crate::reference_format::Effect>(original.clone()).is_ok()
        );
        for key in ["allocation", "saved_image_at_creation", "source"] {
            let mut altered = original.clone();
            assert!(altered.as_object_mut().unwrap().remove(key).is_some());
            assert!(
                serde_json::from_value::<crate::reference_format::Effect>(altered).is_err(),
                "missing key {key}"
            );
        }
        let mut unknown = original.clone();
        unknown
            .as_object_mut()
            .unwrap()
            .insert("delta".into(), serde_json::Value::Null);
        assert!(serde_json::from_value::<crate::reference_format::Effect>(unknown).is_err());
        let raw = serde_json::to_string(&effect).unwrap();
        let duplicate = format!("{{\"allocation\":null,{}", &raw[1..]);
        assert!(serde_json::from_str::<crate::reference_format::Effect>(&duplicate).is_err());
    });
}

#[test]
fn typed_errors_cannot_fallback_and_full_stale_requests_leave_author_untouched() {
    pollster::block_on(async {
        let mut f = full_fixture().await;
        for full in [false, true] {
            let mut r = if full {
                full_request(&f, 1).await
            } else {
                f.request(f.a, 1).await
            };
            if let ProjectCommand::ApplySemanticAction { request, .. } = &mut r.command.command {
                if full {
                    request.expected_revision = Some(u64::MAX);
                } else {
                    request.arguments.insert(
                        "scalar.before".parse().unwrap(),
                        cell_semantics::SemanticValue::Integer(999),
                    );
                }
            }
            let before = (
                f.author(f.a)
                    .await
                    .bytes
                    .materialize(MAX as usize)
                    .unwrap()
                    .to_vec(),
                f.session.edit_cursor(),
                f.session.history_state(),
                f.session.state().catalog.clone(),
            );
            let result = f.session.accept_in_session(&r).await;
            assert_ne!(result.status, ProjectSessionEditStatus::AcceptedInSession);
            assert_eq!(
                before,
                (
                    f.author(f.a)
                        .await
                        .bytes
                        .materialize(MAX as usize)
                        .unwrap()
                        .to_vec(),
                    f.session.edit_cursor(),
                    f.session.history_state(),
                    f.session.state().catalog.clone()
                )
            );
        }
    });
}
#[test]
fn full_permission_revocation_checks_current_policy_before_acceptance() {
    pollster::block_on(async {
        let mut f = full_fixture().await;
        let r = full_request(&f, 1).await;
        let scope = db::project_scope(&f.session.state().catalog).unwrap();
        f.session
            .state
            .catalog
            .policies
            .insert(cell_permission::PolicyRule::new(
                SystemIdGenerator.generate(),
                cell_permission::SubjectSelector::Principal(f.principal.principal()),
                "project.domain.edit".parse().unwrap(),
                scope,
                cell_permission::Effect::Deny,
            ))
            .unwrap();
        let before = (
            f.author(f.a)
                .await
                .bytes
                .materialize(MAX as usize)
                .unwrap()
                .to_vec(),
            f.session.edit_cursor(),
            f.session.history_state(),
            f.session.state().catalog.clone(),
        );
        let result = f.session.accept_in_session(&r).await;
        assert_ne!(result.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(
            before,
            (
                f.author(f.a)
                    .await
                    .bytes
                    .materialize(MAX as usize)
                    .unwrap()
                    .to_vec(),
                f.session.edit_cursor(),
                f.session.history_state(),
                f.session.state().catalog.clone()
            )
        );
    });
}

#[test]
fn reference_version3_rejects_old_headers_and_manifest_capability_sets() {
    pollster::block_on(async {
        use crate::reference_format as refs;
        let mut f = full_fixture().await;
        let r = full_request(&f, 1).await;
        f.accept(&r).await;
        f.session.flush_recovery().await.unwrap();
        let effect = persisted_effect(&f).await;
        let project = f.session.state().catalog.project_id;
        let mut batch = refs::ObjectBatch::default();
        let legal = batch
            .put(
                project,
                refs::Role::Effect,
                &effect,
                &mut refs::Budget::cold(),
            )
            .unwrap();
        batch
            .persist(&f.session.storage, &mut refs::Budget::cold())
            .await
            .unwrap();
        let _: refs::Effect = refs::read_mixed(
            &f.session.storage,
            &refs::ObjectBatch::default(),
            &legal,
            project,
            refs::Role::Effect,
            &mut refs::Budget::cold(),
        )
        .await
        .unwrap();
        for version in [0, 1, 2, 4, u32::MAX] {
            let mut wrong = legal.clone();
            wrong.version = version;
            assert!(wrong.check(project, refs::Role::Effect).is_err());
            let envelope = refs::Envelope {
                role: refs::Role::Effect,
                version,
                project,
                payload: &effect,
            };
            let bytes = serde_json::to_vec(&envelope).unwrap();
            let digest = db::BlobId::for_bytes(&bytes);
            let hex = digest.hex();
            let path = cell_storage::VirtualPath::new(
                cell_storage::StorageScheme::Project,
                format!(".cell/objects/{}/{}", &hex[..2], hex),
            )
            .unwrap();
            f.session
                .storage
                .write_atomic_async(&path, &bytes, &cell_storage::OperationContext::default())
                .await
                .unwrap();
            let reference = refs::ObjectRef {
                role: refs::Role::Effect,
                version: 3,
                project,
                digest,
                length: bytes.len() as u64,
            };
            assert!(
                refs::read_mixed::<_, refs::Effect>(
                    &f.session.storage,
                    &refs::ObjectBatch::default(),
                    &reference,
                    project,
                    refs::Role::Effect,
                    &mut refs::Budget::cold()
                )
                .await
                .is_err()
            );
        }
        let mut bootstrap = db::ProjectBootstrap::new(project);
        assert!(bootstrap.validate().is_ok());
        for version in [1, 2, 4] {
            bootstrap.version = version;
            assert!(bootstrap.validate().is_err());
        }
        let mut manifest = db::ProjectManifest::new(project, "strict v3");
        assert!(manifest.validate().is_ok());
        manifest.required_capabilities = Some(Vec::new());
        assert!(manifest.validate().is_err());
        manifest.required_capabilities = Some(vec!["cell.project.ui-author-delta.v1".into()]);
        assert!(manifest.validate().is_err());
    });
}

#[test]
fn missing_or_overflowing_upper_rejects_before_reducer_and_preserves_prior_confirmed_body() {
    pollster::block_on(async {
        let mut f = full_fixture().await;
        let initial = full_request(&f, 1).await;
        f.accept(&initial).await;
        for mode in [1, 2] {
            let r = full_request(&f, 2).await;
            let before = (
                f.author(f.a)
                    .await
                    .bytes
                    .materialize(MAX as usize)
                    .unwrap()
                    .to_vec(),
                f.session.edit_cursor(),
                f.session.history_state(),
                f.session.state().catalog.clone(),
            );
            let calls = FULL_APPLY_CALLS.with(std::cell::Cell::get);
            UPPER_BEHAVIOR.with(|v| v.set(mode));
            let result = f.session.accept_in_session(&r).await;
            UPPER_BEHAVIOR.with(|v| v.set(0));
            assert_ne!(result.status, ProjectSessionEditStatus::AcceptedInSession);
            assert_eq!(
                FULL_APPLY_CALLS.with(std::cell::Cell::get),
                calls,
                "admission refuses before full reducer"
            );
            assert_eq!(
                before,
                (
                    f.author(f.a)
                        .await
                        .bytes
                        .materialize(MAX as usize)
                        .unwrap()
                        .to_vec(),
                    f.session.edit_cursor(),
                    f.session.history_state(),
                    f.session.state().catalog.clone()
                )
            );
        }
    });
}

#[test]
fn full_source_publication_is_independent_of_rebound_request_and_nonce_and_reads_only_two_refs() {
    pollster::block_on(async {
        use crate::reference_format as refs;
        let mut f = full_fixture().await;
        let original = full_request(&f, 1).await;
        f.accept(&original).await;
        f.session.flush_recovery().await.unwrap();
        let effect = persisted_effect(&f).await;
        let refs::Effect::DomainFull {
            source,
            before,
            owner,
            ..
        } = effect
        else {
            panic!("actual Full source required")
        };
        let probe = ReadProbe {
            storage: &f.session.storage,
            reads: std::sync::atomic::AtomicUsize::new(0),
        };
        let verified = refs::verify_full_source_publication(
            &probe,
            &refs::ObjectBatch::default(),
            f.session.state().catalog.project_id,
            &source,
            original.command.expected_revision,
            &mut refs::Budget::cold(),
        )
        .await
        .unwrap();
        assert_eq!(
            probe.reads.load(std::sync::atomic::Ordering::SeqCst),
            2,
            "exact two source verification payload reads, no history expansion"
        );
        assert!(verified.refs.is_empty());
        assert!(verified.objects.is_empty());
        assert_eq!(
            verified.ledger_facts.len(),
            3,
            "two shallow verification leaves plus one non-wire grouping fact"
        );
        let mut forged = original.clone();
        forged.command.expected_revision = original.command.expected_revision.next().unwrap();
        let forged_binding = refs::author_binding(&forged, &mut refs::Budget::cold())
            .unwrap_or_else(|_| panic!("syntactically valid rebound original request"));
        let _rebound_nonce = refs::derive_domain_allocation(
            f.session.state().catalog.project_id,
            &forged.command,
            forged_binding,
            owner,
            before,
        );
        assert!(
            refs::verify_full_source_publication(
                &f.session.storage,
                &refs::ObjectBatch::default(),
                f.session.state().catalog.project_id,
                &source,
                forged.command.expected_revision,
                &mut refs::Budget::cold()
            )
            .await
            .is_err(),
            "rehashing caller cause cannot manufacture observed publication revision"
        );
        for version in [1, 2, 4] {
            let mut changed = source.clone();
            changed.header.history.version = version;
            assert!(
                refs::verify_full_source_publication(
                    &f.session.storage,
                    &refs::ObjectBatch::default(),
                    f.session.state().catalog.project_id,
                    &changed,
                    original.command.expected_revision,
                    &mut refs::Budget::cold()
                )
                .await
                .is_err()
            );
        }
    });
}

struct ReadProbe<'a> {
    storage: &'a FaultFs,
    reads: std::sync::atomic::AtomicUsize,
}
impl cell_storage::Storage for ReadProbe<'_> {
    fn capabilities(
        &self,
        s: cell_storage::StorageScheme,
    ) -> Result<cell_storage::StorageCapabilities, cell_storage::StorageError> {
        self.storage.capabilities(s)
    }
    fn read(
        &self,
        p: &cell_storage::VirtualPath,
        c: &cell_storage::OperationContext,
    ) -> Result<Vec<u8>, cell_storage::StorageError> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.storage.read(p, c)
    }
    fn read_range(
        &self,
        p: &cell_storage::VirtualPath,
        r: cell_storage::ByteRange,
        c: &cell_storage::OperationContext,
    ) -> Result<Vec<u8>, cell_storage::StorageError> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.storage.read_range(p, r, c)
    }
    fn metadata(
        &self,
        p: &cell_storage::VirtualPath,
    ) -> Result<cell_storage::StorageMetadata, cell_storage::StorageError> {
        self.storage.metadata(p)
    }
    fn list(
        &self,
        p: &cell_storage::VirtualPath,
    ) -> Result<Vec<cell_storage::StorageMetadata>, cell_storage::StorageError> {
        self.storage.list(p)
    }
    fn write_atomic(
        &self,
        _: &cell_storage::VirtualPath,
        _: &[u8],
        _: &cell_storage::OperationContext,
    ) -> Result<(), cell_storage::StorageError> {
        panic!("source verifier wrote storage")
    }
    fn copy(
        &self,
        _: &cell_storage::VirtualPath,
        _: &cell_storage::VirtualPath,
        _: &cell_storage::OperationContext,
    ) -> Result<(), cell_storage::StorageError> {
        panic!("source verifier copied storage")
    }
    fn move_path(
        &self,
        _: &cell_storage::VirtualPath,
        _: &cell_storage::VirtualPath,
        _: &cell_storage::OperationContext,
    ) -> Result<(), cell_storage::StorageError> {
        panic!("source verifier moved storage")
    }
    fn remove(&self, _: &cell_storage::VirtualPath) -> Result<(), cell_storage::StorageError> {
        panic!("source verifier removed storage")
    }
    fn flush(&self, _: cell_storage::StorageScheme) -> Result<(), cell_storage::StorageError> {
        panic!("source verifier flushed storage")
    }
}

fn copy_full_tree(source: &std::path::Path, destination: &std::path::Path) {
    std::fs::create_dir_all(destination).unwrap();
    for row in std::fs::read_dir(source).unwrap() {
        let row = row.unwrap();
        let target = destination.join(row.file_name());
        if row.file_type().unwrap().is_dir() {
            copy_full_tree(&row.path(), &target)
        } else {
            assert!(row.file_type().unwrap().is_file());
            std::fs::copy(row.path(), target).unwrap();
        }
    }
}
fn full_tree_hashes(root: &std::path::Path) -> BTreeMap<std::path::PathBuf, db::BlobId> {
    fn visit(
        root: &std::path::Path,
        dir: &std::path::Path,
        out: &mut BTreeMap<std::path::PathBuf, db::BlobId>,
    ) {
        for row in std::fs::read_dir(dir).unwrap() {
            let p = row.unwrap().path();
            if p.is_dir() {
                visit(root, &p, out)
            } else {
                out.insert(
                    p.strip_prefix(root).unwrap().to_owned(),
                    db::BlobId::for_bytes(&std::fs::read(p).unwrap()),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    visit(root, root, &mut out);
    out
}
fn typed_envelope_bytes(role: crate::reference_format::Role, value: serde_json::Value) -> Vec<u8> {
    use crate::reference_format as r;
    macro_rules! encode {
        ($t:ty) => {
            serde_json::to_vec(&serde_json::from_value::<r::Envelope<$t>>(value).unwrap()).unwrap()
        };
    }
    match role {
        r::Role::Effect => encode!(r::Effect),
        r::Role::HistoryEntry => encode!(r::Entry),
        r::Role::HistoryNode => encode!(r::HistoryNode),
        r::Role::HistoryRoot => encode!(r::HistoryRoot),
        r::Role::StateRoot => encode!(r::StateRoot),
        r::Role::TerminalResult => encode!(r::TerminalResult),
        r::Role::WalFrame => encode!(r::WalFrame),
        r::Role::Image => encode!(r::Image),
        r::Role::IndexNode => encode!(r::IndexNode),
        r::Role::AuthorOwner => encode!(r::AuthorOwner),
        r::Role::SavedOwner => encode!(r::SavedOwner),
        r::Role::PublishedCommit => encode!(r::PublishedCommit),
        r::Role::Checkpoint => encode!(r::Checkpoint),
        _ => panic!("unreviewed rehash ancestor {role:?}"),
    }
}
fn replace_exact_object_refs(
    value: &mut serde_json::Value,
    replacements: &BTreeMap<db::BlobId, crate::reference_format::ObjectRef>,
) {
    use crate::reference_format::ObjectRef;
    if let Ok(reference) = serde_json::from_value::<ObjectRef>(value.clone()) {
        if let Some(replacement) = replacements.get(&reference.digest) {
            assert_eq!(
                (reference.role, reference.project, reference.version),
                (replacement.role, replacement.project, replacement.version)
            );
            *value = serde_json::to_value(replacement).unwrap();
            return;
        }
    }
    match value {
        serde_json::Value::Array(values) => {
            for v in values {
                replace_exact_object_refs(v, replacements)
            }
        }
        serde_json::Value::Object(fields) => {
            for v in fields.values_mut() {
                replace_exact_object_refs(v, replacements)
            }
        }
        _ => {}
    }
}
fn write_cas(root: &std::path::Path, bytes: &[u8]) {
    let hex = db::BlobId::for_bytes(bytes).hex();
    let path = root.join(".cell/objects").join(&hex[..2]).join(hex);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}
/// Rehash exact ancestors using original Rust payload types. A Value-only encoder would
/// reorder struct fields and create a false noncanonical rejection unrelated to the mutation.
fn rehash_full_ancestors(
    root: &std::path::Path,
    seed: crate::reference_format::ObjectRef,
    bytes: Vec<u8>,
) {
    use crate::reference_format as r;
    let mut records = Vec::new();
    let mut dirs = vec![root.join(".cell/objects")];
    while let Some(dir) = dirs.pop() {
        for row in std::fs::read_dir(dir).unwrap() {
            let path = row.unwrap().path();
            if path.is_dir() {
                dirs.push(path)
            } else {
                let data = std::fs::read(path).unwrap();
                if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&data) {
                    if let Some(role) = v
                        .get("role")
                        .and_then(|v| serde_json::from_value::<r::Role>(v.clone()).ok())
                    {
                        records.push((db::BlobId::for_bytes(&data), role, v));
                    }
                }
            }
        }
    }
    let mut replacement = seed.clone();
    replacement.digest = db::BlobId::for_bytes(&bytes);
    replacement.length = bytes.len() as u64;
    write_cas(root, &bytes);
    let mut replacements = BTreeMap::from([(seed.digest, replacement)]);
    let mut converged = false;
    for _ in 0..64 {
        let mut changed = false;
        for (old, role, original) in &records {
            if *old == seed.digest {
                continue;
            }
            let mut next = original.clone();
            replace_exact_object_refs(&mut next, &replacements);
            if &next == original {
                continue;
            }
            let bytes = typed_envelope_bytes(*role, next);
            let reference = r::ObjectRef {
                role: *role,
                version: r::VERSION,
                project: seed.project,
                digest: db::BlobId::for_bytes(&bytes),
                length: bytes.len() as u64,
            };
            if replacements.get(old) != Some(&reference) {
                write_cas(root, &bytes);
                replacements.insert(*old, reference);
                changed = true;
            }
        }
        if !changed {
            converged = true;
            break;
        }
    }
    assert!(converged, "bounded mutation DAG rehash must converge");
    let path = root.join(crate::publication::PROJECT_HEAD_PATH);
    let mut head =
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(&path).unwrap()).unwrap();
    replace_exact_object_refs(&mut head, &replacements);
    let head: r::Head = serde_json::from_value(head).unwrap();
    head.validate().unwrap();
    std::fs::write(path, serde_json::to_vec(&head).unwrap()).unwrap();
}
async fn full_readonly(root: &std::path::Path) -> Result<Session, ProjectResourceSessionError> {
    ProjectResourceSession::open_with_domains(
        FaultFs::new(root),
        ProjectAccessMode::ReadOnly,
        SystemIdGenerator,
        db::HistoryLimits::default(),
        vec![Arc::new(FullAdapter)],
        None,
    )
    .await
}
#[test]
fn valid_hash_full_nonce_source_body_diff_and_actual_object_mutations_refuse_cold_install() {
    pollster::block_on(async {
        use crate::reference_format as r;
        let mut f = full_fixture().await;
        let request = full_request(&f, 1).await;
        f.accept(&request).await;
        f.session.flush_recovery().await.unwrap();
        let original_hashes = full_tree_hashes(&f.root);
        let head = f.session.reference.as_ref().unwrap().head.head.clone();
        let wal = head.root_view.wal_tip.clone().unwrap();
        let frame: r::WalFrame = r::read_mixed(
            &f.session.storage,
            &r::ObjectBatch::default(),
            &wal,
            head.project,
            r::Role::WalFrame,
            &mut r::Budget::cold(),
        )
        .await
        .unwrap();
        let effect_ref = frame
            .new_objects
            .iter()
            .find(|r| r.role == r::Role::Effect)
            .unwrap()
            .clone();
        let effect = persisted_effect(&f).await;
        let scratch =
            tempfile::tempdir_in("/Volumes/App/codex/cell-r4d-domain-full-20261029/qa/tmp")
                .unwrap()
                .keep();
        let baseline = scratch.join("baseline.cell");
        copy_full_tree(&f.root, &baseline);
        let normal = full_readonly(&baseline)
            .await
            .expect("same independent baseline must cold-open before mutations");
        assert_eq!(normal.edit_cursor(), f.session.edit_cursor());
        drop(normal);
        for case in ["nonce", "source", "body", "diff", "new_objects", "label"] {
            let altered = scratch.join(format!("{case}.cell"));
            copy_full_tree(&f.root, &altered);
            match case {
                "nonce" | "source" => {
                    let mut changed = effect.clone();
                    let r::Effect::DomainFull {
                        allocation, source, ..
                    } = &mut changed
                    else {
                        panic!("actual Full")
                    };
                    if case == "nonce" {
                        *allocation = Some(raw(99));
                    } else {
                        source.header.cursor.seq = source.header.cursor.seq.checked_add(1).unwrap();
                    }
                    let bytes = serde_json::to_vec(&r::Envelope {
                        role: r::Role::Effect,
                        version: r::VERSION,
                        project: head.project,
                        payload: changed,
                    })
                    .unwrap();
                    rehash_full_ancestors(&altered, effect_ref.clone(), bytes);
                }
                "body" => {
                    let reference = frame
                        .new_objects
                        .iter()
                        .find(|r| r.role == r::Role::RawBody)
                        .unwrap()
                        .clone();
                    let bytes = Body {
                        value: 777,
                        ..Body::initial(f.a)
                    }
                    .encode();
                    rehash_full_ancestors(&altered, reference, bytes);
                }
                "diff" => {
                    let r::Effect::DomainFull { forward_diff, .. } = &effect else {
                        panic!("actual Full")
                    };
                    let bytes = serde_json::to_vec(&r::Envelope {
                        role: r::Role::Diff,
                        version: r::VERSION,
                        project: head.project,
                        payload: Vec::<ProjectChange>::new(),
                    })
                    .unwrap();
                    rehash_full_ancestors(&altered, forward_diff.clone(), bytes);
                }
                "label" => {
                    let reference = frame.entry.as_ref().unwrap().clone();
                    let mut entry: r::Entry = r::read_mixed(
                        &f.session.storage,
                        &r::ObjectBatch::default(),
                        &reference,
                        head.project,
                        r::Role::HistoryEntry,
                        &mut r::Budget::cold(),
                    )
                    .await
                    .unwrap();
                    entry.label.push_str(" / invalid independent label");
                    let bytes = serde_json::to_vec(&r::Envelope {
                        role: r::Role::HistoryEntry,
                        version: r::VERSION,
                        project: head.project,
                        payload: entry,
                    })
                    .unwrap();
                    rehash_full_ancestors(&altered, reference, bytes);
                }
                "new_objects" => {
                    let mut changed = frame.clone();
                    assert!(!changed.new_objects.is_empty());
                    changed.new_objects.clear();
                    let bytes = serde_json::to_vec(&r::Envelope {
                        role: r::Role::WalFrame,
                        version: r::VERSION,
                        project: head.project,
                        payload: changed,
                    })
                    .unwrap();
                    rehash_full_ancestors(&altered, wal.clone(), bytes);
                }
                _ => unreachable!(),
            }
            let before = full_tree_hashes(&altered);
            let result = full_readonly(&altered).await;
            println!(
                "valid_hash_full_mutation={case} rejected={} error={:?}",
                result.is_err(),
                result.as_ref().err()
            );
            assert!(
                result.is_err(),
                "semantically tampered {case} must not install any Session"
            );
            drop(result);
            assert_eq!(
                full_tree_hashes(&altered),
                before,
                "readonly rejection cannot repair or discard original history"
            );
            assert_eq!(full_tree_hashes(&f.root), original_hashes);
        }
        println!("valid_hash_full_mutation_artifacts={}", scratch.display());
    });
}
