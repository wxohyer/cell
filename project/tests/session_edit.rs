#![cfg(not(target_arch = "wasm32"))]
#![cfg(all(not(target_arch = "wasm32"), feature = "memory-first-authoring"))]

use std::sync::Arc;

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::session_recovery::RecoveryLog;
use cell_project::{
    ProjectAccessMode, ProjectAuthorDocumentRequest, ProjectCommand, ProjectCommandError,
    ProjectCommandRequest, ProjectCommandStatus, ProjectDomainAdapter, ProjectDomainApplyResult,
    ProjectDomainAssetReference, ProjectEditCursor, ProjectErrorCode, ProjectResourceSession,
    ProjectResourceState, ProjectRevision, ProjectSessionEditRequest, ProjectSessionEditStatus,
    ProjectWorkingCopy,
};
use cell_semantics::{
    SemanticActionRequest, SemanticName, SemanticPath, SemanticRef, SemanticValue,
};
use cell_storage::{
    ByteRange, MemoryStorage, OperationContext, Storage, StorageCapabilities, StorageError,
    StorageMetadata, StorageMutation, StorageScheme, VirtualPath,
};
use db::{AssetId, AssetKind, AssetPath, AssetRecord, HistoryLimits, ResourceCatalog};

struct CounterAdapter;

struct LinkAdapter {
    target: AssetId,
}

impl ProjectDomainAdapter for LinkAdapter {
    fn domain(&self) -> SemanticName {
        "test.link".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(b"clear".to_vec())
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        if bytes == b"linked" || bytes == b"clear" {
            Ok(())
        } else {
            Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "bad link",
            ))
        }
    }
    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        Ok(if bytes == b"linked" {
            vec![ProjectDomainAssetReference {
                asset: self.target,
                expected_kind: Some(AssetKind::Binary),
                pinned_revision: None,
            }]
        } else {
            Vec::new()
        })
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        let Some(SemanticValue::Text(value)) =
            request.arguments.get(&"test.value".parse().unwrap())
        else {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "missing value",
            ));
        };
        Ok(ProjectDomainApplyResult {
            bytes: value.as_bytes().to_vec(),
            diff: Default::default(),
            reverse_diff: Default::default(),
        })
    }
}

#[derive(Clone)]
struct SharedStorage(Arc<MemoryStorage>);
impl Storage for SharedStorage {
    fn capabilities(&self, scheme: StorageScheme) -> Result<StorageCapabilities, StorageError> {
        self.0.capabilities(scheme)
    }
    fn read(
        &self,
        path: &VirtualPath,
        context: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        self.0.read(path, context)
    }
    fn read_range(
        &self,
        path: &VirtualPath,
        range: ByteRange,
        context: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        self.0.read_range(path, range, context)
    }
    fn write_atomic(
        &self,
        path: &VirtualPath,
        bytes: &[u8],
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        self.0.write_atomic(path, bytes, context)
    }
    fn apply_batch_atomic(
        &self,
        mutations: &[StorageMutation],
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        self.0.apply_batch_atomic(mutations, context)
    }
    fn metadata(&self, path: &VirtualPath) -> Result<StorageMetadata, StorageError> {
        self.0.metadata(path)
    }
    fn list(&self, path: &VirtualPath) -> Result<Vec<StorageMetadata>, StorageError> {
        self.0.list(path)
    }
    fn copy(
        &self,
        from: &VirtualPath,
        to: &VirtualPath,
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        self.0.copy(from, to, context)
    }
    fn move_path(
        &self,
        from: &VirtualPath,
        to: &VirtualPath,
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        self.0.move_path(from, to, context)
    }
    fn remove(&self, path: &VirtualPath) -> Result<(), StorageError> {
        self.0.remove(path)
    }
    fn flush(&self, scheme: StorageScheme) -> Result<(), StorageError> {
        self.0.flush(scheme)
    }
}

impl ProjectDomainAdapter for CounterAdapter {
    fn domain(&self) -> SemanticName {
        "test.counter".parse().unwrap()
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
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        if request.expected_revision != Some(revision) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "stale author revision",
            ));
        }
        let Some(SemanticValue::Integer(value)) =
            request.arguments.get(&"test.value".parse().unwrap())
        else {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "missing value",
            ));
        };
        Ok(ProjectDomainApplyResult {
            bytes: value.to_string().into_bytes(),
            diff: Default::default(),
            reverse_diff: Default::default(),
        })
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        if std::str::from_utf8(bytes)
            .ok()
            .and_then(|text| text.parse::<i64>().ok())
            .is_some()
        {
            Ok(())
        } else {
            Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "bad counter",
            ))
        }
    }
}

fn command(
    ids: &mut SequenceIdGenerator,
    principal: &PrincipalContext,
    asset: AssetId,
    author_revision: u64,
    value: i64,
) -> ProjectCommandRequest {
    ProjectCommandRequest {
        command_id: ids.generate(),
        expected_revision: ProjectRevision::INITIAL,
        principal: principal.clone(),
        label: "Set counter".into(),
        merge_key: None,
        dry_run: false,
        command: ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: ids.generate(),
                target: SemanticRef::document_path(
                    "test.counter".parse().unwrap(),
                    asset.into_raw(),
                    SemanticPath::new("value").unwrap(),
                ),
                operation: "test.set".parse().unwrap(),
                arguments: [("test.value".parse().unwrap(), SemanticValue::Integer(value))].into(),
                expected_revision: Some(author_revision),
                dry_run: false,
            },
        },
    }
}

#[test]
fn accepted_session_edits_are_distinct_from_publication_and_reopen() {
    pollster::block_on(async {
        let mut ids = SequenceIdGenerator::new(600_000);
        let project = ids.generate();
        let asset: AssetId = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(project, "Memory edits");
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
            AssetRecord {
                id: asset,
                kind: AssetKind::Binary,
                path: AssetPath::new("Blueprints/counter.bin").unwrap(),
                display_name: "Counter".into(),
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
                domain: "test.counter".into(),
                revision: 0,
                bytes: b"0".to_vec().into(),
                dirty: false,
            },
        );
        let initial_state = state.clone();
        let storage = Arc::new(MemoryStorage::default());
        let mut session = ProjectResourceSession::create(
            SharedStorage(storage.clone()),
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(700_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        session
            .register_domain_adapter(Arc::new(CounterAdapter))
            .unwrap();
        let head_path = VirtualPath::new(StorageScheme::Project, ".cell/HEAD.json").unwrap();
        let original_head = storage
            .read(&head_path, &OperationContext::default())
            .unwrap();
        storage.inject_next_write_failure();

        let first = ProjectSessionEditRequest {
            expected: session.edit_cursor(),
            command: command(&mut ids, &principal, asset, 0, 1),
        };
        let old_durable_plan = session.prepare_command(&first.command).await.unwrap();
        let accepted = session.accept_in_session(&first).await;
        assert_eq!(accepted.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(accepted.from.seq, 0);
        assert_eq!(accepted.to.seq, 1);
        assert_eq!(accepted.published_revision, ProjectRevision::INITIAL);
        assert!(session.has_unpublished_edits());
        assert_eq!(session.recovery_synced_seq(), 0);
        assert!(
            session.flush_recovery().await.is_err(),
            "accepted edit must leave the injected write failure for explicit recovery flush"
        );
        assert_eq!(session.recovery_synced_seq(), 0);
        assert_eq!(session.flush_recovery().await.unwrap(), 1);
        assert_eq!(session.accept_in_session(&first).await, accepted);
        assert_eq!(session.edit_cursor().seq, 1);
        let mut reused_id = first.clone();
        reused_id.command.label = "Different request".into();
        assert_eq!(
            session.accept_in_session(&reused_id).await.status,
            ProjectSessionEditStatus::Rejected
        );
        assert_eq!(
            session.apply_prepared(old_durable_plan).await.status,
            ProjectCommandStatus::Conflict
        );

        let stale = ProjectSessionEditRequest {
            expected: ProjectEditCursor {
                seq: 0,
                ..session.edit_cursor()
            },
            command: command(&mut ids, &principal, asset, 1, 2),
        };
        assert_eq!(
            session.accept_in_session(&stale).await.status,
            ProjectSessionEditStatus::Conflict
        );
        let second = ProjectSessionEditRequest {
            expected: session.edit_cursor(),
            command: command(&mut ids, &principal, asset, 1, 2),
        };
        assert_eq!(
            session.accept_in_session(&second).await.status,
            ProjectSessionEditStatus::AcceptedInSession
        );
        let other_principal = PrincipalContext::new(ids.generate());
        let denied = ProjectSessionEditRequest {
            expected: session.edit_cursor(),
            command: command(&mut ids, &other_principal, asset, 2, 3),
        };
        assert_eq!(
            session.accept_in_session(&denied).await.status,
            ProjectSessionEditStatus::Rejected
        );
        assert_eq!(session.edit_cursor().seq, 2);
        let author = session
            .read_author_document(
                &principal,
                &ProjectAuthorDocumentRequest {
                    project,
                    asset,
                    expected_project_revision: ProjectRevision::INITIAL,
                    max_bytes: 32,
                },
                &OperationContext::default(),
            )
            .await
            .unwrap();
        assert_eq!(author.document.bytes.as_slice(), b"2");
        assert_eq!(
            session
                .read_domain_document(&principal, asset)
                .await
                .unwrap()
                .bytes
                .as_slice(),
            b"2"
        );

        let undo = ProjectSessionEditRequest {
            expected: session.edit_cursor(),
            command: ProjectCommandRequest {
                command_id: ids.generate(),
                expected_revision: ProjectRevision::INITIAL,
                principal: principal.clone(),
                label: "Undo".into(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::Undo,
            },
        };
        assert_eq!(
            session.accept_in_session(&undo).await.status,
            ProjectSessionEditStatus::AcceptedInSession
        );
        let after_undo = session
            .read_author_document(
                &principal,
                &ProjectAuthorDocumentRequest {
                    project,
                    asset,
                    expected_project_revision: ProjectRevision::INITIAL,
                    max_bytes: 32,
                },
                &OperationContext::default(),
            )
            .await
            .unwrap();
        assert_eq!(after_undo.document.bytes.as_slice(), b"1");
        assert_eq!(session.flush_recovery().await.unwrap(), 3);
        let candidates = session.recovery_candidates().await.unwrap();
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].last_seq, 3);
        assert_eq!(candidates[0].paths.len(), 2);
        assert!(candidates[0].base_matches_current_head);
        let mut frames = Vec::new();
        let mut recovery_paths = Vec::new();
        for (first, last) in [(1, 1), (2, 3)] {
            let recovery_path = VirtualPath::new(
                StorageScheme::Project,
                format!(
                    ".cell/recovery/{}/{}/{}-{}.rec",
                    session.edit_cursor().session.as_raw(),
                    session.last_publication().unwrap().paths[".cell/HEAD.json"]
                        .unwrap()
                        .hex(),
                    first,
                    last,
                ),
            )
            .unwrap();
            let bytes = storage
                .read(&recovery_path, &OperationContext::default())
                .unwrap();
            recovery_paths.push(recovery_path);
            let decoded = RecoveryLog::decode(&bytes).unwrap();
            assert!(decoded.tail.is_empty());
            frames.extend(decoded.log.frames);
        }
        assert_eq!(frames.len(), 3);
        let mut replay = initial_state;
        for frame in &frames {
            frame.apply_to_state(&mut replay).unwrap();
        }
        assert_eq!(replay.working_copies[&asset].bytes.as_slice(), b"1");
        let mut restored = ProjectResourceSession::open(
            SharedStorage(storage.clone()),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(760_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        restored
            .register_domain_adapter(Arc::new(CounterAdapter))
            .unwrap();
        let first_segment = storage
            .read(&recovery_paths[0], &OperationContext::default())
            .unwrap();
        let mut damaged_segment = first_segment.clone();
        *damaged_segment.last_mut().unwrap() ^= 1;
        storage
            .write_atomic(
                &recovery_paths[0],
                &damaged_segment,
                &OperationContext::default(),
            )
            .unwrap();
        assert!(
            restored
                .restore_recovery_segments(&principal, &recovery_paths)
                .await
                .is_err()
        );
        assert_eq!(
            restored.edit_cursor().seq,
            0,
            "failed recovery must not install a candidate"
        );
        storage
            .write_atomic(
                &recovery_paths[0],
                &first_segment,
                &OperationContext::default(),
            )
            .unwrap();
        storage
            .write_atomic(&head_path, b"{}", &OperationContext::default())
            .unwrap();
        assert!(
            restored
                .restore_recovery_segments(&principal, &recovery_paths)
                .await
                .is_err()
        );
        assert_eq!(restored.edit_cursor().seq, 0);
        storage
            .write_atomic(&head_path, &original_head, &OperationContext::default())
            .unwrap();
        let report = restored
            .restore_recovery_segments(&principal, &recovery_paths)
            .await
            .unwrap();
        assert_eq!(report.restored_through_seq, 3);
        assert_eq!(report.frame_count, 3);
        assert_eq!(
            restored.edit_cursor().session,
            session.edit_cursor().session
        );
        assert!(restored.has_unpublished_edits());
        let restored_author = restored
            .read_author_document(
                &principal,
                &ProjectAuthorDocumentRequest {
                    project,
                    asset,
                    expected_project_revision: ProjectRevision::INITIAL,
                    max_bytes: 32,
                },
                &OperationContext::default(),
            )
            .await
            .unwrap();
        assert_eq!(restored_author.document.bytes.as_slice(), b"1");
        drop(restored);

        let durable = ProjectCommandRequest {
            command_id: ids.generate(),
            expected_revision: ProjectRevision::INITIAL,
            principal: principal.clone(),
            label: "Durable checkpoint".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::CreateCheckpoint {
                message: "No".into(),
            },
        };
        assert_eq!(
            session.execute(&durable).await.status,
            ProjectCommandStatus::Conflict
        );
        assert_eq!(
            storage
                .read(&head_path, &OperationContext::default())
                .unwrap(),
            original_head
        );

        let mut observer = ProjectResourceSession::open(
            SharedStorage(storage.clone()),
            ProjectAccessMode::ReadOnly,
            SequenceIdGenerator::new(750_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        observer
            .register_domain_adapter(Arc::new(CounterAdapter))
            .unwrap();
        let before_save = observer
            .read_author_document(
                &principal,
                &ProjectAuthorDocumentRequest {
                    project,
                    asset,
                    expected_project_revision: ProjectRevision::INITIAL,
                    max_bytes: 32,
                },
                &OperationContext::default(),
            )
            .await
            .unwrap();
        assert_eq!(before_save.document.bytes.as_slice(), b"0");
        drop(observer);

        let save = ProjectCommandRequest {
            command_id: ids.generate(),
            expected_revision: ProjectRevision::INITIAL,
            principal: principal.clone(),
            label: "Save All".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::SaveAll,
        };
        let saved = session
            .save_all_in_session(&save, session.edit_cursor())
            .await;
        assert_eq!(
            saved.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            saved.command.diagnostics
        );
        assert_eq!(saved.command.revision.value(), 1);
        assert_eq!(saved.saved_through.seq, 3);
        assert!(!session.has_unpublished_edits());
        assert_eq!(session.saved_through_seq(), 3);
        assert_eq!(session.recovery_synced_seq(), 3);
        assert!(session.recovery_candidates().await.unwrap().is_empty());
        assert_ne!(
            storage
                .read(&head_path, &OperationContext::default())
                .unwrap(),
            original_head
        );

        drop(session);
        let mut reopened = ProjectResourceSession::open(
            SharedStorage(storage),
            ProjectAccessMode::ReadOnly,
            SequenceIdGenerator::new(800_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(CounterAdapter))
            .unwrap();
        assert_eq!(reopened.edit_cursor().seq, 0);
        let durable_author = reopened
            .read_author_document(
                &principal,
                &ProjectAuthorDocumentRequest {
                    project,
                    asset,
                    expected_project_revision: ProjectRevision::new(1),
                    max_bytes: 32,
                },
                &OperationContext::default(),
            )
            .await
            .unwrap();
        assert_eq!(durable_author.document.bytes.as_slice(), b"1");
        assert!(!durable_author.document.dirty);
        assert!(durable_author.saved_revision.is_some());
    });
}

#[test]
fn session_edit_updates_domain_dependencies_when_last_reference_is_removed() {
    pollster::block_on(async {
        let mut ids = SequenceIdGenerator::new(900_000);
        let project = ids.generate();
        let owner: AssetId = ids.generate();
        let target: AssetId = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(project, "Links");
        for capability in ["asset.view", "project.domain.edit"] {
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
        for (asset, path) in [
            (owner, "Blueprints/owner.bin"),
            (target, "Blueprints/target.bin"),
        ] {
            catalog.assets.insert(
                asset,
                AssetRecord {
                    id: asset,
                    kind: AssetKind::Binary,
                    path: AssetPath::new(path).unwrap(),
                    display_name: path.into(),
                    tags: Default::default(),
                    current_revision: None,
                    created_at: now,
                    updated_at: now,
                },
            );
        }
        catalog.dependencies.push(db::DependencyEdge {
            source: owner,
            target,
            pinned_revision: None,
            role: "domain:test.link".into(),
        });
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        state.working_copies.insert(
            owner,
            ProjectWorkingCopy {
                domain: "test.link".into(),
                revision: 0,
                bytes: b"linked".to_vec().into(),
                dirty: false,
            },
        );
        let mut session = ProjectResourceSession::create(
            MemoryStorage::default(),
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(910_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        session
            .register_domain_adapter(Arc::new(LinkAdapter { target }))
            .unwrap();
        let result = session
            .accept_in_session(&ProjectSessionEditRequest {
                expected: session.edit_cursor(),
                command: ProjectCommandRequest {
                    command_id: ids.generate(),
                    expected_revision: ProjectRevision::INITIAL,
                    principal,
                    label: "Clear link".into(),
                    merge_key: None,
                    dry_run: false,
                    command: ProjectCommand::ApplySemanticAction {
                        asset: owner,
                        request: SemanticActionRequest {
                            request_id: ids.generate(),
                            target: SemanticRef::document_path(
                                "test.link".parse().unwrap(),
                                owner.into_raw(),
                                SemanticPath::new("value").unwrap(),
                            ),
                            operation: "test.set".parse().unwrap(),
                            arguments: [(
                                "test.value".parse().unwrap(),
                                SemanticValue::Text("clear".into()),
                            )]
                            .into(),
                            expected_revision: Some(0),
                            dry_run: false,
                        },
                    },
                },
            })
            .await;
        assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(
            session.state().working_copies[&owner].bytes.as_slice(),
            b"clear"
        );
        assert!(session.state().catalog.dependencies.is_empty());
        assert_eq!(session.revision(), ProjectRevision::INITIAL);
    });
}
