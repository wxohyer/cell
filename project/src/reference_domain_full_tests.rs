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
    static PAIRED_DIFF_BOUND:std::cell::Cell<Option<u64>>=const{std::cell::Cell::new(None)};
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
    fn initial_document_size_upper_bound(&self) -> Option<usize> {
        Some(MAX as usize)
    }
    fn supports_full_action(&self, r: &SemanticActionRequest) -> bool {
        matches!(r.operation.as_str(), FULL_OP | OP)
    }
    fn validate_persistent_action(
        &self,
        _: AssetId,
        _: &dyn ProjectDomainWorkingState,
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<(), ProjectCommandError> {
        if UPPER_BEHAVIOR.with(std::cell::Cell::get) == 4 {
            Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "generic persistent action rejected",
            ))
        } else {
            Ok(())
        }
    }
    fn typed_action_upper_bound(
        &self,
        _: AssetId,
        _: &dyn ProjectDomainWorkingState,
        _: u64,
        _: &SemanticActionRequest,
        _: u64,
    ) -> Result<Option<ProjectDomainTypedActionUpperBound>, ProjectCommandError> {
        let upper = if UPPER_BEHAVIOR.with(std::cell::Cell::get) == 3 {
            u64::MAX
        } else {
            16 << 10
        };
        Ok(Some(ProjectDomainTypedActionUpperBound {
            work_units: upper,
            staged_bytes: upper,
            resident_bytes: upper,
        }))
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
            paired_diff_bytes: PAIRED_DIFF_BOUND.with(std::cell::Cell::get).unwrap_or(MAX),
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
    ) -> Result<(), ProjectCommandError> {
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
fn full_paired_diff_counts_both_envelopes_before_accept_and_cold_reopens_inside_bound() {
    pollster::block_on(async {
        use crate::reference_format as refs;
        struct ResetBound;
        impl Drop for ResetBound {
            fn drop(&mut self) {
                PAIRED_DIFF_BOUND.with(|bound| bound.set(None));
            }
        }
        let _reset = ResetBound;
        let mut f = full_fixture().await;
        let mut stored_max = 0;
        let mut payload_pair = 0;
        let mut stored_pair = 0;
        // 两次真实Full取得稳定dirty=true、单数字revision/value的完整payload，
        // 包含最早dirty=false的较大Envelope，正例冷开也必须保留全部旧历史。
        for next in [1, 2] {
            let request = full_request(&f, next).await;
            f.accept(&request).await;
            f.session.flush_recovery().await.unwrap();
            let change = f.session.history.next_undo().unwrap();
            payload_pair = [change.forward_changes(), change.reverse_changes()]
                .into_iter()
                .map(|changes| {
                    refs::measure_payload_for_role(
                        changes,
                        refs::Role::Diff,
                        MAX,
                        &mut refs::Budget::cold(),
                    )
                    .unwrap()
                })
                .sum();
            let refs::Effect::DomainFull {
                forward_diff,
                reverse_diff,
                ..
            } = persisted_effect(&f).await
            else {
                panic!("actual Full effect required")
            };
            stored_pair = forward_diff.length + reverse_diff.length;
            assert!(stored_pair > payload_pair);
            stored_max = stored_max.max(stored_pair);
        }
        assert!(stored_max <= MAX);
        let request = full_request(&f, 3).await;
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
            f.session.reference.as_ref().unwrap().head.bytes.clone(),
        );
        let accepted_ids = f.session.accepted_edit_ids.clone();
        let history = f.session.history.clone();
        let calls = FULL_APPLY_CALLS.with(std::cell::Cell::get);
        // payload恰好落在原upper内，两份实际Envelope必然越界。
        PAIRED_DIFF_BOUND.with(|bound| bound.set(Some(payload_pair)));
        let rejected = f.session.accept_in_session(&request).await;
        assert_eq!(rejected.status, ProjectSessionEditStatus::Rejected);
        assert!(
            rejected.diagnostics.iter().any(|diagnostic| diagnostic
                .message
                .contains("Full persisted paired Diff bound")),
            "must reach stored Envelope guard after the payload boundary passed: {rejected:?}"
        );
        assert!(FULL_APPLY_CALLS.with(std::cell::Cell::get) > calls);
        assert_eq!(f.session.accepted_edit_ids, accepted_ids);
        assert!(f.session.history.shares_root_with(&history));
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
                f.session.state().catalog.clone(),
                f.session.reference.as_ref().unwrap().head.bytes.clone(),
            )
        );
        // 新CID正例使用相同领域端点，实际存储双Envelope落在真实upper内。
        PAIRED_DIFF_BOUND.with(|bound| bound.set(Some(stored_max)));
        let request = full_request(&f, 3).await;
        f.accept(&request).await;
        f.session.flush_recovery().await.unwrap();
        let refs::Effect::DomainFull {
            forward_diff,
            reverse_diff,
            ..
        } = persisted_effect(&f).await
        else {
            panic!("actual Full effect required")
        };
        assert_eq!(forward_diff.length + reverse_diff.length, stored_pair);
        assert!(forward_diff.length + reverse_diff.length <= stored_max);
        let expected = f
            .author(f.a)
            .await
            .bytes
            .materialize(MAX as usize)
            .unwrap()
            .to_vec();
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
        assert_eq!(
            cold.read_domain_document(&f.principal, f.a)
                .await
                .unwrap()
                .bytes
                .materialize(MAX as usize)
                .unwrap(),
            expected
        );
        assert_eq!(cold.history_state(), f.session.history_state());
        f.assert_b_unchanged().await;
    });
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn full_long_history_hot_visits_trace_uses_original_source_and_256_visit_job() {
    pollster::block_on(async {
        let mut f = full_fixture().await;
        for next in 1..=520 {
            let request = full_request(&f, next).await;
            let trace = crate::reference_format::Budget::trace_visits_for_test();
            let result = f.session.accept_in_session(&request).await;
            drop(trace);
            assert_eq!(
                result.status,
                ProjectSessionEditStatus::AcceptedInSession,
                "real Full sequence {next} must remain inside the original Hot source path: {result:?}"
            );
            if next % 4 == 0 {
                f.session.flush_recovery().await.unwrap();
            }
        }
        assert_eq!(f.session.history_state().undo_len, 520);
        assert_eq!(
            Body::checked(f.author(f.a).await.bytes.materialize(MAX as usize).unwrap())
                .unwrap()
                .value,
            520
        );
        f.assert_b_unchanged().await;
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
        for version in [0, 2, 3, 4, u32::MAX] {
            let mut wrong = legal.clone();
            wrong.version = version;
            assert!(wrong.check(project, refs::Role::Effect).is_err());
            let mut bytes = batch.objects[&legal.digest].to_vec();
            bytes[8] = u8::try_from(version).unwrap_or(u8::MAX);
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
                version: refs::VERSION,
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
        for version in [2, 3, 4] {
            bootstrap.version = version;
            assert!(bootstrap.validate().is_err());
        }
        let mut manifest = db::ProjectManifest::new(project, "strict v3");
        assert!(manifest.validate().is_ok());
        manifest
            .extensions
            .insert("required_capabilities".into(), serde_json::json!([]));
        assert!(manifest.validate().is_err());
        manifest.extensions.insert(
            "required_capabilities".into(),
            serde_json::json!(["cell.project.ui-author-delta.v1"]),
        );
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
        for version in [2, 3, 4] {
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

pub(super) fn copy_full_tree(source: &std::path::Path, destination: &std::path::Path) {
    std::fs::create_dir_all(destination).unwrap();
    for row in std::fs::read_dir(source).unwrap() {
        let row = row.unwrap();
        let name = row.file_name();
        // The source still has a live writer. Its unfinished atomic
        // heartbeat temporary can disappear while this fixture is copied.
        if source.ends_with(".cell/journal/lease-heartbeats")
            && name
                .to_str()
                .is_some_and(|name| name.starts_with(".heartbeat-") && name.ends_with(".tmp"))
        {
            continue;
        }
        let target = destination.join(name);
        if row.file_type().unwrap().is_dir() {
            copy_full_tree(&row.path(), &target)
        } else {
            assert!(row.file_type().unwrap().is_file());
            std::fs::copy(row.path(), target).unwrap();
        }
    }
}
pub(super) fn full_tree_hashes(root: &std::path::Path) -> BTreeMap<std::path::PathBuf, db::BlobId> {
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
fn typed_envelope_bytes(
    role: crate::reference_format::Role,
    value: serde_json::Value,
    replacements: &BTreeMap<db::BlobId, crate::reference_format::ObjectRef>,
) -> Vec<u8> {
    use crate::reference_format as r;
    macro_rules! encode {
        ($t:ty) => {
            r::encode_object_for_test(&serde_json::from_value::<r::Envelope<$t>>(value).unwrap())
                .unwrap()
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
        r::Role::Catalog => encode!(db::ResourceCatalog),
        r::Role::IndexNode => encode!(r::IndexNode),
        r::Role::AuthorOwner => encode!(r::AuthorOwner),
        r::Role::SavedOwner => encode!(r::SavedOwner),
        r::Role::PublishedCommit => encode!(r::PublishedCommit),
        r::Role::Checkpoint => encode!(r::Checkpoint),
        // PublicationPlan 是真实可达证明的封闭祖先。内部 source/final_head
        // 是 typed Head 字节，必须同时重算其摘要，不能仅改 roots 造假拒绝。
        r::Role::PublicationPlan => {
            let mut envelope: r::Envelope<r::PublicationPlan> =
                serde_json::from_value(value).unwrap();
            let rewrite = |bytes: &[u8]| {
                let mut head: serde_json::Value = serde_json::from_slice(bytes).unwrap();
                replace_exact_object_refs(&mut head, replacements);
                let head: r::Head = serde_json::from_value(head).unwrap();
                head.validate().unwrap();
                serde_json::to_vec(&head).unwrap()
            };
            if let Some(source) = envelope.payload.source.as_mut() {
                *source = rewrite(source);
                envelope.payload.source_digest = Some(db::BlobId::for_bytes(source));
            } else {
                assert!(envelope.payload.source_digest.is_none());
            }
            envelope.payload.final_head = rewrite(&envelope.payload.final_head);
            envelope.payload.final_digest = db::BlobId::for_bytes(&envelope.payload.final_head);
            r::encode_object_for_test(&envelope).unwrap()
        }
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
pub(super) fn rehash_full_ancestors(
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
                if let Ok(v) = r::inspect_packed_object_for_test(&data) {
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
            let bytes = typed_envelope_bytes(*role, next, &replacements);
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
                    let bytes = r::encode_object_for_test(&r::Envelope {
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
                    let bytes = r::encode_object_for_test(&r::Envelope {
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
                    let bytes = r::encode_object_for_test(&r::Envelope {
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
                    let bytes = r::encode_object_for_test(&r::Envelope {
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

#[test]
fn typed_some_ignores_full_upper_and_never_reads_full_only_publication() {
    pollster::block_on(async {
        let mut f = full_fixture().await;
        let published = f
            .session
            .reference
            .as_ref()
            .unwrap()
            .head
            .head
            .root_view
            .published_commit
            .clone();
        assert_eq!(
            published.role,
            crate::reference_format::Role::PublishedCommit
        );
        let digest = published.digest.hex();
        *f.session
            .storage
            .full_publication_read_guard
            .lock()
            .unwrap() = Some(
            VirtualPath::new(
                StorageScheme::Project,
                format!(".cell/objects/{}/{}", &digest[..2], digest),
            )
            .unwrap(),
        );
        for (next, full_mode) in [(1, 1), (2, 2)] {
            let request = f.request(f.a, next).await;
            let applies = FULL_APPLY_CALLS.with(std::cell::Cell::get);
            UPPER_BEHAVIOR.with(|mode| mode.set(full_mode));
            let result = f.session.accept_in_session(&request).await;
            UPPER_BEHAVIOR.with(|mode| mode.set(0));
            assert_eq!(
                result.status,
                ProjectSessionEditStatus::AcceptedInSession,
                "{result:?}"
            );
            assert_eq!(FULL_APPLY_CALLS.with(std::cell::Cell::get), applies);
            assert_eq!(
                f.session
                    .storage
                    .full_publication_read_attempts
                    .load(Ordering::SeqCst),
                0
            );
            assert_eq!(
                Body::checked(f.author(f.a).await.bytes.materialize(MAX as usize).unwrap())
                    .unwrap()
                    .value,
                next
            );
        }
        // 独立正对照：同一 PublishedCommit 确为真实 Full producer 必须读取的原来源。
        let request = full_request(&f, 3).await;
        let cursor = f.session.edit_cursor();
        let result = f.session.accept_in_session(&request).await;
        assert_ne!(result.status, ProjectSessionEditStatus::AcceptedInSession);
        assert!(
            f.session
                .storage
                .full_publication_read_attempts
                .load(Ordering::SeqCst)
                > 0
        );
        assert_eq!(f.session.edit_cursor(), cursor);
        f.assert_b_unchanged().await;
    });
}

#[test]
fn typed_try_budget_rejects_before_the_actual_reducer_and_preserves_confirmed_author() {
    pollster::block_on(async {
        let mut f = full_fixture().await;
        let first = f.request(f.a, 1).await;
        f.accept(&first).await;
        let before = (
            f.author(f.a)
                .await
                .bytes
                .materialize(MAX as usize)
                .unwrap()
                .to_vec(),
            f.session.edit_cursor(),
            f.session.history_state(),
        );
        let request = f.request(f.a, 2).await;
        let calls = reducer_invocations();
        let full_calls = FULL_APPLY_CALLS.with(std::cell::Cell::get);
        UPPER_BEHAVIOR.with(|mode| mode.set(3));
        let result = f.session.accept_in_session(&request).await;
        UPPER_BEHAVIOR.with(|mode| mode.set(0));
        assert_ne!(result.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(
            reducer_invocations(),
            calls,
            "A rejection must precede any real typed work"
        );
        assert_eq!(FULL_APPLY_CALLS.with(std::cell::Cell::get), full_calls);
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
            )
        );
    });
}

#[derive(Clone)]
struct RootOpenBudgetProbe {
    target: Option<AssetId>,
    scans: Arc<std::sync::atomic::AtomicUsize>,
    decodes: Arc<std::sync::atomic::AtomicUsize>,
}
impl RootOpenBudgetProbe {
    fn new(target: Option<AssetId>) -> Self {
        Self {
            target,
            scans: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            decodes: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        }
    }
    fn watches_bytes(&self, bytes: &[u8]) -> bool {
        self.target.is_none_or(|owner| {
            let text = owner.to_string();
            bytes
                .windows(text.len())
                .any(|part| part == text.as_bytes())
        })
    }
    fn observe_decode(&self, bytes: &[u8]) {
        if self.watches_bytes(bytes) {
            self.decodes.fetch_add(1, Ordering::SeqCst);
        }
    }
}
impl ProjectDomainAdapter for RootOpenBudgetProbe {
    fn domain(&self) -> cell_semantics::SemanticName {
        FullAdapter.domain()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        FullAdapter.supports(kind)
    }
    fn persistence_descriptor(&self) -> Option<ProjectDomainPersistenceDescriptor> {
        FullAdapter.persistence_descriptor()
    }
    fn initial_document_size_upper_bound(&self) -> Option<usize> {
        Some(MAX as usize)
    }
    fn create_document(&self, owner: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        FullAdapter.create_document(owner)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.observe_decode(bytes);
        FullAdapter.validate_document(bytes)
    }
    fn canonical_image_bytes(
        &self,
        owner: AssetId,
        bytes: &[u8],
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.observe_decode(bytes);
        FullAdapter.canonical_image_bytes(owner, bytes)
    }
    fn working_state_schema(&self) -> Option<&str> {
        Some(WORKING)
    }
    fn open_working_state(
        &self,
        owner: AssetId,
        bytes: &[u8],
    ) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
        self.observe_decode(bytes);
        FullAdapter.open_working_state(owner, bytes)
    }
    fn apply_action(
        &self,
        owner: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        FullAdapter.apply_action(owner, bytes, revision, request)
    }
    fn working_state_open_upper_bound(
        &self,
        owner: AssetId,
        _: &[u8],
        budget: &mut dyn ProjectDomainPreparationBudget,
    ) -> Result<Option<ProjectDomainWorkingStateOpenUpperBound>, ProjectCommandError> {
        if self.target.is_none_or(|target| target == owner) {
            self.scans.fetch_add(1, Ordering::SeqCst);
            // 使用真实原作业预算拒绝；不是在 validator 里模拟一个 BudgetExceeded。
            budget.reserve(u64::MAX, 0, 0)?;
            panic!("finite original job cannot fund u64::MAX root work");
        }
        Ok(None)
    }
}
struct RootOpenTemplate(RootOpenBudgetProbe);
impl ProjectCreationTemplate for RootOpenTemplate {
    fn profile_id(&self) -> &'static str {
        "qa.root-open-budget-order"
    }
    fn asset_specs(&self) -> Vec<ProjectTemplateAsset> {
        Template.asset_specs()
    }
    fn domain_adapters(&self) -> Vec<Arc<dyn ProjectDomainAdapter>> {
        vec![Arc::new(self.0.clone())]
    }
    fn create_document(
        &self,
        index: usize,
        owner: AssetId,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        Template.create_document(index, owner)
    }
}

#[test]
fn root_open_budget_precedes_template_initialization_and_create_asset_domain_decode() {
    pollster::block_on(async {
        let mut f = full_fixture().await;
        let temp = tempfile::tempdir().unwrap();
        let template_probe = RootOpenBudgetProbe::new(None);
        let provider =
            DesktopProjectStoreProvider::with_user_state_root(temp.path().join("user-state"));
        provider
            .register_creation_template(Arc::new(RootOpenTemplate(template_probe.clone())))
            .unwrap();
        let destination = temp.path().join("template.cell");
        let created = ProjectLifecycleCommands::trusted_local(&provider)
            .execute(ProjectLifecycleRequest::create_with_profile(
                ProjectCreateRequest {
                    name: "pre-decode budget".into(),
                    locator: Some(ProjectLocator::DesktopPath(destination.clone())),
                },
                "qa.root-open-budget-order".into(),
            ))
            .await
            .into_session();
        assert!(
            created.is_err(),
            "real template lifecycle cannot bypass rejected root admission"
        );
        assert_eq!(template_probe.scans.load(Ordering::SeqCst), 1);
        assert_eq!(template_probe.decodes.load(Ordering::SeqCst), 0);
        assert!(
            !destination.exists(),
            "failed template cannot publish its destination"
        );

        // 直接 Session 初始化也须在首次领域 decode 前受同一个原创建预算约束。
        let init_probe = RootOpenBudgetProbe::new(None);
        let project = f.session.state.catalog.project_id;
        let manifest =
            db::ProjectManifest::new(project, f.session.state.catalog.project_name.clone());
        let settings = manifest.settings();
        let staged = Arc::new(Mutex::new(
            db::ProjectWorkspace::stage(temp.path().join("initialize.cell"), manifest).unwrap(),
        ));
        let stage_root = staged.lock().unwrap().layout().root().to_owned();
        let initial = ProjectResourceSession::create_with_domains(
            FaultFs::new(&stage_root),
            f.session.state.clone(),
            settings,
            SystemIdGenerator,
            db::HistoryLimits::default(),
            vec![Arc::new(init_probe.clone())],
            f.principal.clone(),
            ProjectReferenceWriterGuard::unpublished_workspace(staged.clone()),
        )
        .await;
        assert!(initial.is_err());
        assert_eq!(init_probe.scans.load(Ordering::SeqCst), 1);
        assert_eq!(init_probe.decodes.load(Ordering::SeqCst), 0);
        assert!(
            !stage_root
                .join(crate::publication::PROJECT_HEAD_PATH)
                .exists()
        );

        let mut request = f.request(f.a, 1).await;
        let born = crate::history::reference_resources::reference_create_asset_id(
            request.command.command_id,
        );
        let create_probe = RootOpenBudgetProbe::new(Some(born));
        f.session.domain_adapters = vec![Arc::new(create_probe.clone())];
        request.command.command = ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Project { id: project },
            name: "budget-rejected.bin".into(),
            kind: AssetKind::Binary,
        };
        let before = (
            f.session.state.catalog.clone(),
            f.session.edit_cursor(),
            f.session.history_state(),
        );
        let result = f.session.accept_in_session(&request).await;
        assert_ne!(result.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(create_probe.scans.load(Ordering::SeqCst), 1);
        assert_eq!(create_probe.decodes.load(Ordering::SeqCst), 0);
        assert_eq!(
            before,
            (
                f.session.state.catalog.clone(),
                f.session.edit_cursor(),
                f.session.history_state()
            )
        );
        assert!(!f.session.state.catalog.assets.contains_key(&born));
    });
}

#[test]
fn generic_admission_rejection_is_equal_for_warm_full_and_cold_cause() {
    pollster::block_on(async {
        let mut f = full_fixture().await;
        let request = full_request(&f, 1).await;
        f.accept(&request).await;
        f.session.flush_recovery().await.unwrap();
        let original = full_tree_hashes(&f.root);
        let current = full_request(&f, 2).await;
        let before = (f.session.edit_cursor(), f.session.history_state());
        let calls = FULL_APPLY_CALLS.with(std::cell::Cell::get);
        UPPER_BEHAVIOR.with(|mode| mode.set(4));
        let warm = f.session.accept_in_session(&current).await;
        let cold = full_readonly(&f.root).await;
        UPPER_BEHAVIOR.with(|mode| mode.set(0));
        assert_ne!(warm.status, ProjectSessionEditStatus::AcceptedInSession);
        let error = match cold {
            Ok(_) => panic!("cold Full cause bypassed generic admission"),
            Err(error) => error,
        };
        assert!(
            format!("{error:?}").contains("generic persistent action rejected"),
            "{error:?}"
        );
        assert_eq!(FULL_APPLY_CALLS.with(std::cell::Cell::get), calls);
        assert_eq!((f.session.edit_cursor(), f.session.history_state()), before);
        assert_eq!(full_tree_hashes(&f.root), original);
        let healthy = full_readonly(&f.root).await.unwrap();
        assert_eq!(healthy.edit_cursor(), f.session.edit_cursor());
    });
}

#[test]
fn controlled_domain_shell_counts_both_long_labels_without_a_fixed_wrapper_guess() {
    pollster::block_on(async {
        let f = full_fixture().await;
        let mut request = f.request(f.a, 1).await;
        request.command.label = "s".into();
        let short = f
            .session
            .prepare_reference_intent(&request.command)
            .unwrap();
        // 普通命令入口仍受原1024-byte label门约束；这里独立验证私有
        // constructor的分配投影，不把更长字符串伪称可接受的作者命令。
        let label = "λ".repeat(2048);
        assert_eq!(label.len(), 4096);
        let operation = short.operations()[0].clone();
        let crate::ProjectResourceOperation::ApplyDomainDelta { delta, .. } = &operation else {
            panic!("typed operation");
        };
        let ProjectChange::Semantic { diff: forward, .. } = &short.forward_changes()[0] else {
            panic!("forward");
        };
        let ProjectChange::Semantic { diff: reverse, .. } = &short.reverse_changes()[0] else {
            panic!("reverse");
        };
        let applied = ProjectDomainDeltaResult {
            delta: delta.clone(),
            diff: forward.clone(),
            reverse_diff: reverse.clone(),
        };
        let long = ProjectChangeSet::from_domain_delta(
            short.id,
            &label,
            &f.session.state.catalog,
            operation,
            f.a,
            applied,
        );
        let short_bound = short.domain_replay_shell_allocation().unwrap();
        let long_bound = long.domain_replay_shell_allocation().unwrap();
        assert!(
            long_bound > 8192,
            "two labels alone exceed the historical 4096 wrapper guess"
        );
        assert!(long_bound >= short_bound + 2 * (4096 - 1));
        assert_eq!(short.forward_changes(), long.forward_changes());
        assert_eq!(short.reverse_changes(), long.reverse_changes());
        assert_eq!(
            f.session.edit_cursor().seq,
            0,
            "pure constructor proof does not install history"
        );
    });
}

#[test]
fn full_replay_rejects_equal_bytes_in_new_document_wrappers_or_new_roots() {
    pollster::block_on(async {
        use crate::reference_format::Budget;
        let mut f = full_fixture().await;
        let request = full_request(&f, 1).await;
        f.accept(&request).await;
        let (undo, _) = f.session.history.entries_for_backup();
        let change = (*undo.last().unwrap()).clone();
        let [
            ProjectResourceOperation::SetWorkingCopy {
                before: Some(before),
                after: Some(after),
                ..
            },
        ] = change.operations()
        else {
            panic!("actual Full owning operation");
        };
        // 无metrics的原测试域也要先核共享身份，再决定是否烧光未证明的原额度。
        crate::history::reference_domain_full::settle_cold_replay(
            &mut Budget::cold(),
            &before.bytes,
            &after.bytes,
            0,
            0,
            &mut change.clone(),
            |_| None,
        )
        .unwrap();
        let old_bytes = before.bytes.materialize(MAX as usize).unwrap().to_vec();
        let wrapper = ProjectDocumentBytes::with_baseline(
            before.bytes.working_state().unwrap().clone(),
            old_bytes.clone(),
        );
        assert_eq!(wrapper.materialize(MAX as usize).unwrap(), old_bytes);
        assert!(!wrapper.ptr_eq(&before.bytes));
        let new_bytes = after.bytes.materialize(MAX as usize).unwrap().to_vec();
        let independent = ProjectDocumentBytes::with_baseline(
            Arc::new(FullBody(Body::checked(&new_bytes).unwrap())),
            new_bytes.clone(),
        );
        assert_eq!(independent.materialize(MAX as usize).unwrap(), new_bytes);
        assert!(!independent.ptr_eq(&after.bytes));
        for (old, new) in [(&wrapper, &after.bytes), (&before.bytes, &independent)] {
            let mut budget = Budget::cold();
            let prior = budget.remaining_allowance();
            let error = crate::history::reference_domain_full::settle_cold_replay(
                &mut budget,
                old,
                new,
                0,
                0,
                &mut change.clone(),
                |_| None,
            )
            .unwrap_err();
            assert!(
                error
                    .message
                    .contains("reuse verified image root ownership"),
                "{error:?}"
            );
            assert_eq!(
                budget.remaining_allowance(),
                prior,
                "bad sharing cannot gain settlement credit"
            );
        }
    });
}

#[test]
fn legacy_none_typed_budget_two_natural_checkpoints_cold_identity_and_continue() {
    pollster::block_on(async {
        // 原正式Scalar fixture Adapter没有新A/metrics/Full opt-in；不是伪造UI工厂。
        let mut f = Fixture::new().await;
        if std::env::var_os("CELL_D1_KEEP_NONE_PROJECT").is_some() {
            f._temp.disable_cleanup(true);
            println!(
                "none_project_cleanup_disabled env=CELL_D1_KEEP_NONE_PROJECT root={} pid={}",
                std::fs::canonicalize(&f.root).unwrap().display(),
                std::process::id()
            );
        }
        let ids = |session: &Session| {
            let (undo, redo) = session.history.entries_for_backup();
            (
                undo.into_iter().map(|entry| entry.id).collect::<Vec<_>>(),
                redo.into_iter().map(|entry| entry.id).collect::<Vec<_>>(),
            )
        };
        type Observation = (crate::reference_format::HeadView, u64, u64, u128, bool);
        let observe = |session: &Session, phase: &str, round: usize, index: usize| -> Observation {
            let runtime = session.reference.as_ref().unwrap();
            let view = runtime.head.head.root_view.clone();
            let count = runtime.sequence.checked_sub(view.covered_sequence).unwrap();
            let bytes = runtime.wal_upper().unwrap();
            let natural = runtime.maintenance_required().unwrap();
            assert!(
                !runtime.maintenance_requested,
                "fixture never requests an explicit checkpoint"
            );
            if natural {
                assert!(
                    count >= 256 || bytes >= (8u128 << 20),
                    "natural trigger must use unchanged count or byte policy"
                );
            }
            println!(
                "none_observe phase={phase} round={round} index={index} sequence={} uncovered={count} wal_upper={bytes} natural={natural} covered={}",
                runtime.sequence, view.covered_sequence
            );
            (view, runtime.sequence, count, bytes, natural)
        };
        let disk_root = f.root.clone();
        let verify = |session: &Session,
                      before: &Observation,
                      checkpoints: &mut Vec<crate::reference_format::ObjectRef>,
                      phase: &str| {
            let runtime = session.reference.as_ref().unwrap();
            let physical: crate::reference_format::Head = serde_json::from_slice(
                &std::fs::read(disk_root.join(crate::publication::PROJECT_HEAD_PATH)).unwrap(),
            )
            .unwrap();
            assert_eq!(
                physical, runtime.head.head,
                "acknowledged cached HEAD must match actual filesystem HEAD"
            );
            let current = &runtime.head.head.root_view;
            if current.checkpoint != before.0.checkpoint {
                assert!(
                    before.4,
                    "checkpoint without observed natural trigger: phase={phase}"
                );
                assert!(before.2 >= 256 || before.3 >= (8u128 << 20));
                assert_eq!(
                    current.covered_sequence, before.1,
                    "natural checkpoint must cover the original observed prefix"
                );
                assert!(current.covered_sequence > before.0.covered_sequence);
                assert!(current.covered_sequence <= physical.root_view.last_sequence);
                assert!(
                    !checkpoints.contains(&current.checkpoint),
                    "distinct covered prefixes need distinct CP identity"
                );
                checkpoints.push(current.checkpoint.clone());
                println!(
                    "none_natural_checkpoint phase={phase} trigger_sequence={} trigger_uncovered={} trigger_wal_upper={} covered={} physical_last={}",
                    before.1,
                    before.2,
                    before.3,
                    current.covered_sequence,
                    physical.root_view.last_sequence
                );
            } else {
                assert!(
                    !before.4,
                    "observed natural trigger was not serviced: phase={phase}"
                );
            }
        };
        let mut checkpoints = Vec::new();
        let mut prior = f
            .session
            .reference
            .as_ref()
            .unwrap()
            .head
            .head
            .root_view
            .clone();
        for round in 0..2 {
            let prior_count = checkpoints.len();
            for index in 0..260 {
                let next = (round * 260 + index + 1) as u64;
                let request = f.request(f.a, next).await;
                let before = observe(&f.session, "accept", round, index);
                f.accept(&request).await;
                verify(&f.session, &before, &mut checkpoints, "accept");
                // Host节奏的普通ack，不强制maintenance/CP，不改变生产阈值。
                if (index + 1) % 16 == 0 {
                    let before = observe(&f.session, "ordinary_ack", round, index);
                    f.session.flush_recovery().await.unwrap();
                    verify(&f.session, &before, &mut checkpoints, "ordinary_ack");
                }
            }
            let before = observe(&f.session, "window_ack", round, 260);
            f.session.flush_recovery().await.unwrap();
            verify(&f.session, &before, &mut checkpoints, "window_ack");
            let current = f
                .session
                .reference
                .as_ref()
                .unwrap()
                .head
                .head
                .root_view
                .clone();
            let physical: crate::reference_format::Head = serde_json::from_slice(
                &std::fs::read(f.root.join(crate::publication::PROJECT_HEAD_PATH)).unwrap(),
            )
            .unwrap();
            assert_eq!(physical.root_view, current);
            println!(
                "none_round_complete round={round} previous_covered={} cached_covered={} physical_covered={} physical_last={} observed_natural_checkpoints={}",
                prior.covered_sequence,
                current.covered_sequence,
                physical.root_view.covered_sequence,
                physical.root_view.last_sequence,
                checkpoints.len()
            );
            // 8MiB可在count256之前合法触发；每个260窗口须有完整可归因的
            // 新自然CP，而非错误要求最后CP覆盖恰好前256条。
            assert!(checkpoints.len() > prior_count);
            assert!(current.covered_sequence > prior.covered_sequence);
            assert!(current.covered_sequence <= physical.root_view.last_sequence);
            assert_ne!(current.checkpoint, prior.checkpoint);
            assert_eq!(
                ids(&f.session).0.len(),
                (round + 1) * 260,
                "small valid None-path history must not be silently trimmed"
            );
            let expected = f
                .author(f.a)
                .await
                .bytes
                .materialize(MAX as usize)
                .unwrap()
                .to_vec();
            let resident_trace = crate::reference_format::Budget::trace_resident_for_test();
            let opened_result = ProjectResourceSession::open_with_domains(
                FaultFs::new(&f.root),
                ProjectAccessMode::ReadOnly,
                SystemIdGenerator,
                db::HistoryLimits::default(),
                vec![Arc::new(Adapter)],
                None,
            )
            .await;
            drop(resident_trace);
            let opened = opened_result.unwrap();
            assert_eq!(
                opened
                    .read_domain_document(&f.principal, f.a)
                    .await
                    .unwrap()
                    .bytes
                    .materialize(MAX as usize)
                    .unwrap(),
                expected
            );
            assert_eq!(ids(&opened), ids(&f.session));
            assert_eq!(opened.history_state(), f.session.history_state());
            assert_eq!(opened.edit_cursor(), f.session.edit_cursor());
            prior = current;
        }
        assert!(
            checkpoints.len() >= 2,
            "two windows require at least two distinct attributed natural checkpoints"
        );
        let expected_ids = ids(&f.session);
        let Fixture {
            _temp,
            root,
            session,
            principal,
            a,
            b,
            original_b,
        } = f;
        drop(session);
        let workspace = db::ProjectWorkspace::open(&root).unwrap();
        let lease = Arc::new(Mutex::new(
            ProjectWriteLease::acquire(workspace.layout(), workspace.manifest().project_id)
                .unwrap(),
        ));
        let session = ProjectResourceSession::open_with_domains(
            FaultFs::new(&root),
            ProjectAccessMode::Writable,
            SystemIdGenerator,
            db::HistoryLimits::default(),
            vec![Arc::new(Adapter)],
            Some(ProjectReferenceWriterGuard::native(lease)),
        )
        .await
        .unwrap();
        assert_eq!(ids(&session), expected_ids);
        let mut f = Fixture {
            _temp,
            root,
            session,
            principal,
            a,
            b,
            original_b,
        };
        let request = f.request(a, 521).await;
        let before = observe(&f.session, "cold_continue", 2, 0);
        f.accept(&request).await;
        verify(&f.session, &before, &mut checkpoints, "cold_continue");
        let before = observe(&f.session, "cold_continue_ack", 2, 0);
        f.session.flush_recovery().await.unwrap();
        verify(&f.session, &before, &mut checkpoints, "cold_continue_ack");
        assert_eq!(
            Body::checked(f.author(a).await.bytes.materialize(MAX as usize).unwrap())
                .unwrap()
                .value,
            521
        );
        assert_eq!(ids(&f.session).0.len(), 521);
        f.assert_b_unchanged().await;
    });
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "explicit retained None fixture path; read-only budget diagnostic, not a cold-pass gate"]
fn legacy_none_retained_project_readonly_resident_diagnostic() {
    use std::path::{Component, Path, PathBuf};

    fn assert_plain_tree(path: &Path, depth: usize) {
        assert!(depth <= 64, "retained diagnostic tree is too deep");
        let metadata = std::fs::symlink_metadata(path).unwrap();
        assert!(
            !metadata.file_type().is_symlink(),
            "retained diagnostic rejects symlinks"
        );
        if metadata.is_dir() {
            for row in std::fs::read_dir(path).unwrap() {
                assert_plain_tree(&row.unwrap().path(), depth + 1);
            }
        } else {
            assert!(
                metadata.is_file(),
                "retained diagnostic requires plain files"
            );
        }
    }

    let input = std::env::var_os("CELL_D1_NONE_PROJECT")
        .expect("set CELL_D1_NONE_PROJECT to the retained pending.cell directory");
    assert!(
        input.as_encoded_bytes().len() <= 4096,
        "diagnostic path too long"
    );
    let root = PathBuf::from(input);
    let allowed = Path::new("/Volumes/App/codex/cell-domain-full-d1-integration-20261029/qa");
    assert!(root.is_absolute() && root.starts_with(allowed));
    assert_eq!(root.file_name(), Some(std::ffi::OsStr::new("pending.cell")));
    let mut prefix = PathBuf::new();
    for component in root.components() {
        assert!(
            matches!(component, Component::RootDir | Component::Normal(_)),
            "diagnostic path must have canonical components"
        );
        prefix.push(component.as_os_str());
        assert!(
            !std::fs::symlink_metadata(&prefix)
                .unwrap()
                .file_type()
                .is_symlink(),
            "diagnostic path rejects symlink ancestors"
        );
    }
    assert_eq!(std::fs::canonicalize(&root).unwrap(), root);
    assert!(root.is_dir());
    assert_plain_tree(&root, 0);
    let before = full_tree_hashes(&root);
    println!(
        "none_readonly_diagnostic env=CELL_D1_NONE_PROJECT root={} pid={} files={}",
        root.display(),
        std::process::id(),
        before.len()
    );
    pollster::block_on(async {
        let trace = crate::reference_format::Budget::trace_resident_for_test();
        let visits = crate::reference_format::Budget::trace_visits_for_test();
        let opened = ProjectResourceSession::open_with_domains(
            FaultFs::new(&root),
            ProjectAccessMode::ReadOnly,
            SystemIdGenerator,
            db::HistoryLimits::default(),
            vec![Arc::new(Adapter)],
            None,
        )
        .await;
        drop(visits);
        drop(trace);
        match opened {
            Ok(session) => {
                // 只观察无权元数据，不从保留项目的权限声明派生Principal。
                println!(
                    "none_readonly_diagnostic result=ok cursor={:?} history={:?} author_count={}",
                    session.edit_cursor(),
                    session.history_state(),
                    session.state.working_copies.len()
                );
                for (asset, copy) in &session.state.working_copies {
                    println!(
                        "none_readonly_diagnostic author={} revision={} dirty={}",
                        asset, copy.revision, copy.dirty
                    );
                }
            }
            Err(error) => {
                println!("none_readonly_diagnostic result=error NOT_COLD_PASS error={error:?}")
            }
        }
    });
    assert_plain_tree(&root, 0);
    let after = full_tree_hashes(&root);
    assert_eq!(
        before, after,
        "read-only diagnostic must preserve every file hash"
    );
    println!(
        "none_readonly_diagnostic files_unchanged={} diagnostic_complete=true",
        after.len()
    );
}

#[path = "reference_domain_hot_tests.rs"]
mod hot;

#[path = "reference_domain_warm_tests.rs"]
mod warm;

#[path = "reference_format/load_entry_reuse_integration_tests.rs"]
mod cold_reuse_integration_tests;
