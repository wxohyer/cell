use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, SubjectSelector};
use cell_semantics::{SemanticActionRequest, SemanticRef};
use cell_storage::{MemoryStorage, OperationContext, Storage, StorageScheme};
use db::{AssetId, AssetKind, AssetPath, AssetRecord, HistoryLimits, ResourceCatalog};
use std::sync::atomic::{AtomicBool, Ordering};

struct ByteAdapter(Arc<AtomicBool>);
impl ProjectDomainAdapter for ByteAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        "test.recovery".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(b"0".to_vec())
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        revision: u64,
        _: &SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult, ProjectCommandError> {
        Ok(crate::ProjectDomainApplyResult {
            bytes: (revision + 1).to_string().into_bytes(),
            diff: Default::default(),
            reverse_diff: Default::default(),
        })
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        if self.0.load(Ordering::SeqCst)
            || std::str::from_utf8(bytes)
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
                .is_none()
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "recovery domain rejected",
            ));
        }
        Ok(())
    }
}

type Session = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;
struct Fixture {
    source: Session,
    reopened: Session,
    principal: PrincipalContext,
    request: RecoveryReconciliationRequest,
    paths: Vec<VirtualPath>,
    asset: AssetId,
    reject_domain: Arc<AtomicBool>,
}

async fn fixture() -> Fixture {
    let mut ids = SequenceIdGenerator::new(9_600_000);
    let project = ids.generate();
    let asset = ids.generate();
    let principal = PrincipalContext::new(ids.generate());
    let mut catalog = ResourceCatalog::new(project, "Recovery reconciliation");
    for cap in ["asset.view", "project.domain.edit", "project.domain.commit"] {
        catalog
            .policies
            .insert(PolicyRule::new(
                ids.generate(),
                SubjectSelector::Principal(principal.principal()),
                cap.parse().unwrap(),
                db::project_scope(&catalog).unwrap(),
                Effect::Allow,
            ))
            .unwrap();
    }
    let now = chrono::Utc::now();
    catalog.assets.insert(
        asset,
        AssetRecord {
            id: asset,
            kind: AssetKind::Binary,
            path: AssetPath::new("Blueprints/recovery.bin").unwrap(),
            display_name: "Recovery".into(),
            tags: Default::default(),
            current_revision: None,
            created_at: now,
            updated_at: now,
        },
    );
    let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
    state.working_copies.insert(
        asset,
        crate::ProjectWorkingCopy {
            domain: "test.recovery".into(),
            revision: 0,
            bytes: b"0".to_vec().into(),
            dirty: false,
        },
    );
    let mut source = ProjectResourceSession::create(
        MemoryStorage::default(),
        state,
        ProjectAccessMode::Writable,
        SequenceIdGenerator::new(9_700_000),
        HistoryLimits::default(),
    )
    .await
    .unwrap();
    let reject_domain = Arc::new(AtomicBool::new(false));
    source
        .register_domain_adapter(Arc::new(ByteAdapter(reject_domain.clone())))
        .unwrap();
    for index in 0..2 {
        let command = ProjectCommandRequest {
            command_id: ids.generate(),
            expected_revision: source.revision(),
            principal: principal.clone(),
            label: "Edit recovery body".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::ApplySemanticAction {
                asset,
                request: SemanticActionRequest {
                    request_id: ids.generate(),
                    target: SemanticRef::persistent(
                        "test.document".parse().unwrap(),
                        *asset.as_raw(),
                    ),
                    operation: "test.edit".parse().unwrap(),
                    arguments: Default::default(),
                    expected_revision: Some(index),
                    dry_run: false,
                },
            },
        };
        let accepted = source
            .accept_in_session(&ProjectSessionEditRequest {
                expected: source.edit_cursor(),
                command,
            })
            .await;
        assert_eq!(
            accepted.status,
            crate::ProjectSessionEditStatus::AcceptedInSession
        );
        if index == 0 {
            let save = ProjectCommandRequest {
                command_id: ids.generate(),
                expected_revision: source.revision(),
                principal: principal.clone(),
                label: "Save prefix".into(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::SaveAll,
            };
            let cursor = source.edit_cursor();
            assert_eq!(
                source
                    .save_all_in_session(&save, cursor)
                    .await
                    .command
                    .status,
                ProjectCommandStatus::Applied
            );
        }
    }
    let undo = ProjectCommandRequest {
        command_id: ids.generate(),
        expected_revision: source.revision(),
        principal: principal.clone(),
        label: "Undo suffix".into(),
        merge_key: None,
        dry_run: false,
        command: ProjectCommand::Undo,
    };
    assert_eq!(
        source
            .accept_in_session(&ProjectSessionEditRequest {
                expected: source.edit_cursor(),
                command: undo,
            })
            .await
            .status,
        crate::ProjectSessionEditStatus::AcceptedInSession
    );
    source.flush_recovery().await.unwrap();
    let candidate = source
        .recovery_candidates()
        .await
        .unwrap()
        .into_iter()
        .find(|c| c.base_matches_current_head)
        .unwrap();
    let storage = std::mem::replace(
        &mut source.storage,
        crate::project_storage_host::ProjectStorageHost::new(MemoryStorage::default()),
    )
    .try_into_inner()
    .unwrap_or_else(|_| panic!("reopen fixture must exclusively own its original storage"));
    let mut reopened = ProjectResourceSession::open(
        storage,
        ProjectAccessMode::Writable,
        SequenceIdGenerator::new(9_800_000),
        HistoryLimits::default(),
    )
    .await
    .unwrap();
    reopened
        .register_domain_adapter(Arc::new(ByteAdapter(reject_domain.clone())))
        .unwrap();
    let request = RecoveryReconciliationRequest {
        project,
        expected_published_revision: reopened.revision(),
        before_cursor: reopened.edit_cursor(),
        expected_cursor: ProjectEditCursor {
            session: candidate.session,
            seq: candidate.last_seq,
        },
        base_head: candidate.base_head,
        first_seq: candidate.first_seq,
        segment_count: candidate.paths.len(),
        trailing_bytes: candidate.trailing_bytes,
    };
    Fixture {
        source,
        reopened,
        principal,
        request,
        paths: candidate.paths,
        asset,
        reject_domain,
    }
}

fn history(
    session: &Session,
) -> (
    Vec<crate::session_recovery::RecoveryHistoryRecord>,
    Vec<crate::session_recovery::RecoveryHistoryRecord>,
) {
    let (undo, redo) = session.history.entries_for_backup();
    (
        undo.iter().map(ProjectChangeSet::recovery_record).collect(),
        redo.iter().map(ProjectChangeSet::recovery_record).collect(),
    )
}

#[test]
fn lost_restore_reply_reconciles_real_saved_prefix_body_and_both_history_stacks_without_writes() {
    pollster::block_on(async {
        let mut f = fixture().await;
        assert_eq!(
            f.reopened
                .reconcile_session_recovery(&f.principal, &f.request)
                .await
                .unwrap_err()
                .code(),
            Code::RecoveryRequired
        );
        // Simulate losing the delivery after Core has installed the validated recovery.
        let actual = f
            .reopened
            .restore_recovery_segments(&f.principal, &f.paths)
            .await
            .unwrap();
        assert_eq!(actual.saved_through_seq, 1);
        assert_eq!(actual.restored_through_seq, 3);
        assert_eq!(history(&f.reopened), history(&f.source));
        let state = f.reopened.state.clone();
        let before_history = history(&f.reopened);
        let cursor = f.reopened.edit_cursor();
        let epoch = f.reopened.state_epoch;
        let head_path = VirtualPath::new(
            StorageScheme::Project,
            crate::publication::PROJECT_HEAD_PATH,
        )
        .unwrap();
        let head = f
            .reopened
            .storage()
            .read(&head_path, &OperationContext::default())
            .unwrap();
        let segments = f
            .paths
            .iter()
            .map(|p| {
                f.reopened
                    .storage()
                    .read(p, &OperationContext::default())
                    .unwrap()
            })
            .collect::<Vec<_>>();
        let mut ids_before = f.reopened.ids.clone();
        for _ in 0..2 {
            assert_eq!(
                f.reopened
                    .reconcile_session_recovery(&f.principal, &f.request)
                    .await
                    .unwrap(),
                actual
            );
        }
        assert_eq!(f.reopened.state, state);
        assert_eq!(history(&f.reopened), before_history);
        assert_eq!(f.reopened.edit_cursor(), cursor);
        assert_eq!(f.reopened.state_epoch, epoch);
        let mut ids_after = f.reopened.ids.clone();
        assert_eq!(
            ids_before.generate::<crate::ProjectCommandId>(),
            ids_after.generate::<crate::ProjectCommandId>()
        );
        assert_eq!(
            f.reopened
                .storage()
                .read(&head_path, &OperationContext::default())
                .unwrap(),
            head
        );
        for (path, bytes) in f.paths.iter().zip(segments) {
            assert_eq!(
                f.reopened
                    .storage()
                    .read(path, &OperationContext::default())
                    .unwrap(),
                bytes
            );
        }
    });
}

#[test]
fn reconciliation_rejects_each_incomplete_source_identity_and_unauthorized_observer() {
    pollster::block_on(async {
        let mut f = fixture().await;
        f.reopened
            .restore_recovery_segments(&f.principal, &f.paths)
            .await
            .unwrap();
        let mut ids = SequenceIdGenerator::new(9_900_000);
        let mut requests = Vec::new();
        let mut wrong = f.request.clone();
        wrong.project = ids.generate();
        requests.push(wrong);
        let mut wrong = f.request.clone();
        wrong.expected_published_revision = ProjectRevision::new(999);
        requests.push(wrong);
        let mut wrong = f.request.clone();
        wrong.before_cursor.session = ids.generate();
        requests.push(wrong);
        let mut wrong = f.request.clone();
        wrong.expected_cursor.session = ids.generate();
        requests.push(wrong);
        let mut wrong = f.request.clone();
        wrong.expected_cursor.seq += 1;
        requests.push(wrong);
        let mut wrong = f.request.clone();
        wrong.base_head = db::BlobId::for_bytes(b"other head");
        requests.push(wrong);
        let mut wrong = f.request.clone();
        wrong.first_seq += 1;
        requests.push(wrong);
        let mut wrong = f.request.clone();
        wrong.segment_count += 1;
        requests.push(wrong);
        let mut wrong = f.request.clone();
        wrong.trailing_bytes += 1;
        requests.push(wrong);
        let state = f.reopened.state.clone();
        let histories = history(&f.reopened);
        for request in requests {
            assert!(
                f.reopened
                    .reconcile_session_recovery(&f.principal, &request)
                    .await
                    .is_err()
            );
        }
        let stranger = PrincipalContext::new(ids.generate());
        assert_eq!(
            f.reopened
                .reconcile_session_recovery(&stranger, &f.request)
                .await
                .unwrap_err()
                .code(),
            Code::PermissionDenied
        );
        assert_eq!(f.reopened.state, state);
        assert_eq!(history(&f.reopened), histories);
    });
}

#[test]
fn reconciliation_revalidates_domain_and_rejects_cursor_only_history_or_body_matches() {
    pollster::block_on(async {
        let mut f = fixture().await;
        f.reopened
            .restore_recovery_segments(&f.principal, &f.paths)
            .await
            .unwrap();
        let cursor = f.reopened.edit_cursor();
        let state = f.reopened.state.clone();
        let histories = f.reopened.history.clone();
        f.reject_domain.store(true, Ordering::SeqCst);
        assert!(
            f.reopened
                .reconcile_session_recovery(&f.principal, &f.request)
                .await
                .is_err()
        );
        f.reject_domain.store(false, Ordering::SeqCst);
        f.reopened.history = OperationHistory::new(histories.limits());
        assert_eq!(
            f.reopened
                .reconcile_session_recovery(&f.principal, &f.request)
                .await
                .unwrap_err()
                .code(),
            Code::RecoveryRequired
        );
        f.reopened.history = histories;
        f.reopened
            .state
            .working_copies
            .get_mut(&f.asset)
            .unwrap()
            .bytes = b"7".to_vec().into();
        assert_eq!(
            f.reopened
                .reconcile_session_recovery(&f.principal, &f.request)
                .await
                .unwrap_err()
                .code(),
            Code::RecoveryRequired
        );
        assert_eq!(f.reopened.edit_cursor(), cursor);
        f.reopened.state = state;
        assert!(
            f.reopened
                .reconcile_session_recovery(&f.principal, &f.request)
                .await
                .is_ok()
        );
    });
}

#[test]
fn reconciliation_rejects_damaged_recovery_evidence_and_external_head_without_reapplying() {
    pollster::block_on(async {
        let mut f = fixture().await;
        f.reopened
            .restore_recovery_segments(&f.principal, &f.paths)
            .await
            .unwrap();
        let state = f.reopened.state.clone();
        let histories = history(&f.reopened);
        let bytes = f
            .reopened
            .storage()
            .read(&f.paths[0], &OperationContext::default())
            .unwrap();
        f.reopened
            .storage()
            .write_atomic(&f.paths[0], b"damaged", &OperationContext::default())
            .unwrap();
        assert_eq!(
            f.reopened
                .reconcile_session_recovery(&f.principal, &f.request)
                .await
                .unwrap_err()
                .code(),
            Code::RecoveryRequired
        );
        f.reopened
            .storage()
            .write_atomic(&f.paths[0], &bytes, &OperationContext::default())
            .unwrap();
        let head_path = VirtualPath::new(
            StorageScheme::Project,
            crate::publication::PROJECT_HEAD_PATH,
        )
        .unwrap();
        f.reopened
            .storage()
            .write_atomic(&head_path, b"external", &OperationContext::default())
            .unwrap();
        assert_eq!(
            f.reopened
                .reconcile_session_recovery(&f.principal, &f.request)
                .await
                .unwrap_err()
                .code(),
            Code::RevisionConflict
        );
        assert_eq!(
            f.reopened
                .storage()
                .read(&head_path, &OperationContext::default())
                .unwrap(),
            b"external"
        );
        assert_eq!(f.reopened.state, state);
        assert_eq!(history(&f.reopened), histories);
    });
}
