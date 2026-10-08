use super::*;
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_storage::{
    AsyncStorage, MemoryStorage as RawMemoryStorage, OperationContext, StorageScheme, VirtualPath,
};
use std::sync::atomic::{AtomicUsize, Ordering};

#[path = "incremental_group_move_tests.rs"]
mod group_move_tests;

#[derive(Default)]
struct MemoryStorage {
    inner: RawMemoryStorage,
    reads: AtomicUsize,
}
impl MemoryStorage {
    fn inject_next_write_failure(&self) {
        self.inner.inject_next_write_failure();
    }
}
impl cell_storage::Storage for MemoryStorage {
    fn capabilities(
        &self,
        scheme: StorageScheme,
    ) -> Result<cell_storage::StorageCapabilities, cell_storage::StorageError> {
        cell_storage::Storage::capabilities(&self.inner, scheme)
    }
    fn read(
        &self,
        path: &VirtualPath,
        context: &OperationContext,
    ) -> Result<Vec<u8>, cell_storage::StorageError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        cell_storage::Storage::read(&self.inner, path, context)
    }
    fn read_range(
        &self,
        path: &VirtualPath,
        range: cell_storage::ByteRange,
        context: &OperationContext,
    ) -> Result<Vec<u8>, cell_storage::StorageError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        cell_storage::Storage::read_range(&self.inner, path, range, context)
    }
    fn write_atomic(
        &self,
        path: &VirtualPath,
        bytes: &[u8],
        context: &OperationContext,
    ) -> Result<(), cell_storage::StorageError> {
        cell_storage::Storage::write_atomic(&self.inner, path, bytes, context)
    }
    fn apply_batch_atomic(
        &self,
        mutations: &[cell_storage::StorageMutation],
        context: &OperationContext,
    ) -> Result<(), cell_storage::StorageError> {
        cell_storage::Storage::apply_batch_atomic(&self.inner, mutations, context)
    }
    fn metadata(
        &self,
        path: &VirtualPath,
    ) -> Result<cell_storage::StorageMetadata, cell_storage::StorageError> {
        cell_storage::Storage::metadata(&self.inner, path)
    }
    fn list(
        &self,
        path: &VirtualPath,
    ) -> Result<Vec<cell_storage::StorageMetadata>, cell_storage::StorageError> {
        cell_storage::Storage::list(&self.inner, path)
    }
    fn copy(
        &self,
        source: &VirtualPath,
        target: &VirtualPath,
        context: &OperationContext,
    ) -> Result<(), cell_storage::StorageError> {
        cell_storage::Storage::copy(&self.inner, source, target, context)
    }
    fn move_path(
        &self,
        source: &VirtualPath,
        target: &VirtualPath,
        context: &OperationContext,
    ) -> Result<(), cell_storage::StorageError> {
        cell_storage::Storage::move_path(&self.inner, source, target, context)
    }
    fn remove(&self, path: &VirtualPath) -> Result<(), cell_storage::StorageError> {
        cell_storage::Storage::remove(&self.inner, path)
    }
    fn flush(&self, scheme: StorageScheme) -> Result<(), cell_storage::StorageError> {
        cell_storage::Storage::flush(&self.inner, scheme)
    }
}

struct CountingAdapter {
    inner: BlueprintProjectAdapter,
    full_calls: Arc<AtomicUsize>,
}
impl ProjectDomainAdapter for CountingAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        self.inner.domain()
    }
    fn supports(&self, kind: &db::AssetKind) -> bool {
        self.inner.supports(kind)
    }
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        self.inner.create_document(asset)
    }
    fn validates_relations(&self) -> bool {
        self.inner.validates_relations()
    }
    fn validate_relations(
        &self,
        asset: AssetId,
        bytes: &[u8],
        sources: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        self.full_calls.fetch_add(1, Ordering::SeqCst);
        self.inner.validate_relations(asset, bytes, sources)
    }
    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        self.full_calls.fetch_add(1, Ordering::SeqCst);
        self.inner.referenced_assets(bytes)
    }
    fn query_source_requirements(
        &self,
        asset: AssetId,
        bytes: &[u8],
        sources: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        self.full_calls.fetch_add(1, Ordering::SeqCst);
        self.inner.query_source_requirements(asset, bytes, sources)
    }
    fn action_source_requirements(
        &self,
        asset: AssetId,
        bytes: &[u8],
        request: &SemanticActionRequest,
        sources: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        self.full_calls.fetch_add(1, Ordering::SeqCst);
        self.inner
            .action_source_requirements(asset, bytes, request, sources)
    }
    fn working_state_schema(&self) -> Option<&str> {
        self.inner.working_state_schema()
    }
    fn open_working_state(
        &self,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
        self.full_calls.fetch_add(1, Ordering::SeqCst);
        self.inner.open_working_state(asset, bytes)
    }
    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        self.full_calls.fetch_add(1, Ordering::SeqCst);
        self.inner.apply_action(asset, bytes, revision, request)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.full_calls.fetch_add(1, Ordering::SeqCst);
        self.inner.validate_document(bytes)
    }
    fn query_snapshot_with_project(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<cell_semantics::SemanticSnapshot, ProjectCommandError> {
        self.full_calls.fetch_add(1, Ordering::SeqCst);
        self.inner
            .query_snapshot_with_project(project, asset, bytes, revision)
    }
}

async fn fixture(
    count: usize,
) -> (
    ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
    PrincipalContext,
    AssetId,
    BlueprintProgramDocument,
    Arc<AtomicUsize>,
) {
    let (asset, document) = document(count);
    let mut ids = SequenceIdGenerator::new(82_000_000);
    let principal = PrincipalContext::new(ids.generate());
    let mut catalog = db::ResourceCatalog::new(ids.generate(), "Incremental test");
    for capability in ["asset.view", "project.domain.edit", "project.domain.commit"] {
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
        asset,
        db::AssetRecord {
            id: asset,
            kind: db::AssetKind::Blueprint,
            path: db::AssetPath::new("Blueprints/incremental.bp").unwrap(),
            display_name: "Incremental".into(),
            tags: Default::default(),
            current_revision: None,
            created_at: now,
            updated_at: now,
        },
    );
    let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
    state.working_copies.insert(
        asset,
        ProjectWorkingCopy {
            domain: "cell.blueprint".into(),
            revision: 0,
            dirty: false,
            bytes: encode_program(&document).unwrap().into(),
        },
    );
    let mut session = ProjectResourceSession::create(
        MemoryStorage::default(),
        state,
        ProjectAccessMode::Writable,
        ids,
        db::HistoryLimits::default(),
    )
    .await
    .unwrap();
    let full_calls = Arc::new(AtomicUsize::new(0));
    session
        .register_domain_adapter(Arc::new(CountingAdapter {
            inner: BlueprintProjectAdapter::new(),
            full_calls: full_calls.clone(),
        }))
        .unwrap();
    (session, principal, asset, document, full_calls)
}
fn command(
    session: &ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
    principal: &PrincipalContext,
    command: ProjectCommand,
) -> ProjectSessionEditRequest {
    ProjectSessionEditRequest {
        expected: session.edit_cursor(),
        command: ProjectCommandRequest {
            command_id: cell_id::SystemIdGenerator.generate(),
            expected_revision: session.revision(),
            principal: principal.clone(),
            label: "Incremental edit".into(),
            merge_key: None,
            dry_run: false,
            command,
        },
    }
}
async fn accept(
    session: &mut ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
    principal: &PrincipalContext,
    command_value: ProjectCommand,
) -> ProjectSessionEditResult {
    let request = command(session, principal, command_value);
    let receipt = session.accept_in_session(&request).await;
    assert_eq!(
        receipt.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{:?}",
        receipt.diagnostics
    );
    receipt
}

#[test]
fn warm_project_scalar_move_and_history_use_no_full_codec_or_snapshot_even_recovery_flush() {
    pollster::block_on(async {
        let (mut session, principal, asset, document, full_calls) = fixture(2048).await;
        let head = VirtualPath::new(StorageScheme::Project, ".cell/HEAD.json").unwrap();
        let initial_head = session
            .storage()
            .read_async(&head, &OperationContext::default())
            .await
            .unwrap();
        accept(
            &mut session,
            &principal,
            ProjectCommand::ApplySemanticAction {
                asset,
                request: action(asset, &document, 0, 0, 1.),
            },
        )
        .await;
        reset_counts();
        full_calls.store(0, Ordering::SeqCst);
        session.storage().reads.store(0, Ordering::SeqCst);
        for index in 1..=32 {
            let request = action(
                asset,
                &document,
                index,
                session.state().working_copies[&asset].revision,
                index as f64 + 1.,
            );
            let receipt = accept(
                &mut session,
                &principal,
                ProjectCommand::ApplySemanticAction { asset, request },
            )
            .await;
            assert!(serde_json::to_vec(&receipt.changes).unwrap().len() < MAX_DIFF_BYTES);
            assert!(
                !session.state().working_copies[&asset]
                    .bytes
                    .is_materialized()
            );
            let lease = session
                .session_author_image(
                    &principal,
                    session.state().catalog.project_id,
                    asset,
                    session.revision(),
                    session.edit_cursor(),
                    MAX_BODY_BYTES as u64,
                )
                .unwrap();
            assert!(
                !lease.document.bytes.is_materialized(),
                "author-image budget checks must not encode"
            );
            let graph = project_working_graph(
                &lease.document.bytes,
                parse_node_target(&action(asset, &document, index, 0, 0.).target)
                    .unwrap()
                    .1,
            )
            .unwrap();
            assert_eq!(
                graph
                    .node(
                        document.attachment.inline_definition().unwrap().graphs[0]
                            .data
                            .nodes[index]
                            .id
                    )
                    .unwrap()
                    .property,
                NodeProperty::Float(index as f64 + 1.)
            );
        }
        let mut move_request = action(
            asset,
            &document,
            0,
            session.state().working_copies[&asset].revision,
            0.,
        );
        move_request.operation = name("blueprint.node_move");
        move_request.arguments = BTreeMap::from([
            (name("blueprint.position_x"), SemanticValue::Number(99.)),
            (name("blueprint.position_y"), SemanticValue::Number(55.)),
        ]);
        accept(
            &mut session,
            &principal,
            ProjectCommand::ApplySemanticAction {
                asset,
                request: move_request,
            },
        )
        .await;
        for _ in 0..16 {
            accept(&mut session, &principal, ProjectCommand::Undo).await;
        }
        for _ in 0..16 {
            accept(&mut session, &principal, ProjectCommand::Redo).await;
        }
        assert_eq!(session.revision(), ProjectRevision::INITIAL);
        assert_eq!(
            session.flush_recovery().await.unwrap(),
            session.edit_cursor().seq
        );
        assert_eq!(
            counts(),
            (0, 0),
            "real warm accept/undo/redo/recovery flush must not encode or decode"
        );
        assert_eq!(
            full_calls.load(Ordering::SeqCst),
            0,
            "real warm edits must not invoke the full adapter or snapshot"
        );
        assert_eq!(
            session.storage().reads.load(Ordering::SeqCst),
            0,
            "warm author edits, lease delivery, history and recovery flush perform no storage reads"
        );
        assert_eq!(
            session
                .storage()
                .read_async(&head, &OperationContext::default())
                .await
                .unwrap(),
            initial_head
        );
        let candidates = session.recovery_candidates().await.unwrap();
        let bytes = session
            .storage()
            .read_async(&candidates[0].paths[0], &OperationContext::default())
            .await
            .unwrap();
        let log = cell_project::session_recovery::RecoveryLog::decode(&bytes)
            .unwrap()
            .log;
        assert!(log.frames.iter().all(|frame| frame.copies.is_empty()
            && matches!(
                frame.operations.as_slice(),
                [ProjectResourceOperation::ApplyDomainDelta { .. }]
            )));
        let original_history = session.history_state();
        let original_cursor = session.edit_cursor();
        let storage = session.into_storage();
        let mut reopened = ProjectResourceSession::open(
            storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(83_000_000),
            db::HistoryLimits::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(CountingAdapter {
                inner: BlueprintProjectAdapter::new(),
                full_calls: full_calls.clone(),
            }))
            .unwrap();
        let report = reopened
            .restore_recovery_segments(&principal, &candidates[0].paths)
            .await
            .unwrap();
        assert_eq!(
            reopened.history_state(),
            original_history,
            "recovery retains the original per-command stack"
        );
        assert_eq!(reopened.edit_cursor(), original_cursor);
        assert_eq!(report.saved_through_seq, 0);
        assert_eq!(report.recovery_synced_seq, original_cursor.seq);
        reset_counts();
        full_calls.store(0, Ordering::SeqCst);
        reopened.storage().reads.store(0, Ordering::SeqCst);
        for _ in 0..16 {
            accept(&mut reopened, &principal, ProjectCommand::Undo).await;
        }
        for _ in 0..16 {
            accept(&mut reopened, &principal, ProjectCommand::Redo).await;
        }
        assert_eq!(
            counts(),
            (0, 0),
            "restored Undo/Redo also remain incremental"
        );
        assert_eq!(full_calls.load(Ordering::SeqCst), 0);
        assert_eq!(reopened.storage().reads.load(Ordering::SeqCst), 0);
        let copy = &reopened.state().working_copies[&asset];
        let restored = decode_program(&copy.bytes).unwrap();
        assert_eq!(
            restored.attachment.inline_definition().unwrap().graphs[0]
                .data
                .presentation
                .nodes[&document.attachment.inline_definition().unwrap().graphs[0]
                .data
                .nodes[0]
                .id]
                .position,
            [99., 55.]
        );
        assert_eq!(
            restored.attachment.inline_definition().unwrap().graphs[0]
                .data
                .nodes[32]
                .property,
            NodeProperty::Float(33.)
        );
    });
}

#[test]
fn typed_save_failure_preserves_edits_and_save_reopen_and_save_undo_history() {
    pollster::block_on(async {
        let (mut session, principal, asset, document, _) = fixture(10).await;
        let request = command(
            &session,
            &principal,
            ProjectCommand::ApplySemanticAction {
                asset,
                request: action(asset, &document, 3, 0, 123.),
            },
        );
        let first = session.accept_in_session(&request).await;
        assert_eq!(first.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(
            session.accept_in_session(&request).await,
            first,
            "idempotent retry cannot apply a second delta"
        );
        let stale = command(
            &session,
            &principal,
            ProjectCommand::ApplySemanticAction {
                asset,
                request: action(asset, &document, 3, 0, 124.),
            },
        );
        assert_ne!(
            session.accept_in_session(&stale).await.status,
            ProjectSessionEditStatus::AcceptedInSession
        );
        let save = command(&session, &principal, ProjectCommand::SaveAll);
        session.storage().inject_next_write_failure();
        let failed = session
            .save_all_in_session(&save.command, save.expected)
            .await;
        assert_ne!(failed.command.status, ProjectCommandStatus::Applied);
        assert!(session.has_unpublished_edits());
        assert_eq!(session.edit_cursor(), save.expected);
        let saved = session
            .save_all_in_session(&save.command, save.expected)
            .await;
        assert_eq!(
            saved.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            saved.command.diagnostics
        );
        assert!(!session.has_unpublished_edits());
        let saved_revision = session.revision();
        let undo = command(&session, &principal, ProjectCommand::Undo);
        let durable_undo = session.execute(&undo.command).await;
        assert_eq!(durable_undo.status, ProjectCommandStatus::Applied);
        assert!(session.state().working_copies[&asset].dirty);
        assert_eq!(
            decode_program(&session.state().working_copies[&asset].bytes)
                .unwrap()
                .attachment
                .inline_definition()
                .unwrap()
                .graphs[0]
                .data
                .nodes[3]
                .property,
            NodeProperty::Float(123.)
        );
        let redo = command(&session, &principal, ProjectCommand::Redo);
        let redo_result = session.execute(&redo.command).await;
        assert_eq!(
            redo_result.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            redo_result.diagnostics
        );
        assert!(session.revision() > saved_revision);
        let storage = session.into_storage();
        let reopened = ProjectResourceSession::open(
            storage,
            ProjectAccessMode::ReadOnly,
            SequenceIdGenerator::new(84_000_000),
            db::HistoryLimits::default(),
        )
        .await
        .unwrap();
        assert_eq!(
            decode_program(&reopened.state().working_copies[&asset].bytes)
                .unwrap()
                .attachment
                .inline_definition()
                .unwrap()
                .graphs[0]
                .data
                .nodes[3]
                .property,
            NodeProperty::Float(123.)
        );
    });
}

#[test]
fn recovery_rejects_forged_history_direction_and_revoked_principal_atomically() {
    pollster::block_on(async {
        let (mut session, principal, asset, document, full_calls) = fixture(16).await;
        for (revision, value) in [(0, 40.), (1, 41.), (2, 42.)] {
            accept(
                &mut session,
                &principal,
                ProjectCommand::ApplySemanticAction {
                    asset,
                    request: action(asset, &document, 3, revision, value),
                },
            )
            .await;
        }
        accept(&mut session, &principal, ProjectCommand::Undo).await;
        session.flush_recovery().await.unwrap();
        let before_history = session.history_state();
        let candidates = session.recovery_candidates().await.unwrap();
        let path = &candidates[0].paths[0];
        let original = session
            .storage()
            .read_async(path, &OperationContext::default())
            .await
            .unwrap();
        let decoded = cell_project::session_recovery::RecoveryLog::decode(&original).unwrap();
        let mut forged =
            cell_project::session_recovery::RecoveryLog::new(decoded.log.header.clone());
        for mut frame in decoded.log.frames {
            if matches!(
                frame.history,
                Some(cell_project::session_recovery::RecoveryHistoryEffect::Undo { .. })
            ) {
                frame.history = Some(
                    cell_project::session_recovery::RecoveryHistoryEffect::Undo {
                        id: cell_id::SystemIdGenerator.generate(),
                    },
                );
            }
            forged.push(frame).unwrap();
        }
        session
            .storage()
            .write_atomic_async(
                path,
                &forged.encode().unwrap(),
                &OperationContext::default(),
            )
            .await
            .unwrap();
        let storage = session.into_storage();
        let mut reopened = ProjectResourceSession::open(
            storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(88_000_000),
            db::HistoryLimits::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(CountingAdapter {
                inner: BlueprintProjectAdapter::new(),
                full_calls,
            }))
            .unwrap();
        assert!(
            reopened
                .restore_recovery_segments(&principal, &candidates[0].paths)
                .await
                .is_err()
        );
        assert_eq!(reopened.edit_cursor().seq, 0);
        assert_eq!(reopened.history_state().undo_len, 0);
        assert!(!reopened.has_unpublished_edits());
        reopened
            .storage()
            .write_atomic_async(path, &original, &OperationContext::default())
            .await
            .unwrap();
        let unprivileged = PrincipalContext::new(cell_id::SystemIdGenerator.generate());
        assert!(
            reopened
                .restore_recovery_segments(&unprivileged, &candidates[0].paths)
                .await
                .is_err()
        );
        assert_eq!(reopened.edit_cursor().seq, 0);
        reopened
            .restore_recovery_segments(&principal, &candidates[0].paths)
            .await
            .unwrap();
        assert_eq!(
            reopened.history_state(),
            before_history,
            "redo stack remains a real original command, not a snapshot undo"
        );
        accept(&mut reopened, &principal, ProjectCommand::Redo).await;
        assert_eq!(
            decode_program(&reopened.state().working_copies[&asset].bytes)
                .unwrap()
                .attachment
                .inline_definition()
                .unwrap()
                .graphs[0]
                .data
                .nodes[3]
                .property,
            NodeProperty::Float(42.)
        );
        let history = reopened.history_state();
        let cursor = reopened.edit_cursor();
        let unauthorized = command(&reopened, &unprivileged, ProjectCommand::Undo);
        assert_ne!(
            reopened.accept_in_session(&unauthorized).await.status,
            ProjectSessionEditStatus::AcceptedInSession
        );
        assert_eq!(reopened.history_state(), history);
        assert_eq!(reopened.edit_cursor(), cursor);
    });
}

#[test]
fn recovery_preserves_session_undo_save_and_real_redo_checkpoint() {
    pollster::block_on(async {
        let (mut session, principal, asset, document, full_calls) = fixture(8).await;
        accept(
            &mut session,
            &principal,
            ProjectCommand::ApplySemanticAction {
                asset,
                request: action(asset, &document, 4, 0, 123.),
            },
        )
        .await;
        let save = command(&session, &principal, ProjectCommand::SaveAll);
        assert_eq!(
            session
                .save_all_in_session(&save.command, save.expected)
                .await
                .command
                .status,
            ProjectCommandStatus::Applied
        );
        accept(&mut session, &principal, ProjectCommand::Undo).await;
        assert!(session.state().working_copies[&asset].dirty);
        session.flush_recovery().await.unwrap();
        let history = session.history_state();
        assert_eq!(history.redo_len, 1);
        let candidates = session.recovery_candidates().await.unwrap();
        let mut reopened = ProjectResourceSession::open(
            session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(89_000_000),
            db::HistoryLimits::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(CountingAdapter {
                inner: BlueprintProjectAdapter::new(),
                full_calls,
            }))
            .unwrap();
        reopened
            .restore_recovery_segments(&principal, &candidates[0].paths)
            .await
            .unwrap();
        assert_eq!(reopened.history_state(), history);
        assert_eq!(
            decode_program(&reopened.state().working_copies[&asset].bytes)
                .unwrap()
                .attachment
                .inline_definition()
                .unwrap()
                .graphs[0]
                .data
                .nodes[4]
                .property,
            NodeProperty::Float(123.)
        );
        accept(&mut reopened, &principal, ProjectCommand::Redo).await;
        assert!(!reopened.state().working_copies[&asset].dirty);
        assert_eq!(
            decode_program(&reopened.state().working_copies[&asset].bytes)
                .unwrap()
                .attachment
                .inline_definition()
                .unwrap()
                .graphs[0]
                .data
                .nodes[4]
                .property,
            NodeProperty::Float(123.)
        );
    });
}
