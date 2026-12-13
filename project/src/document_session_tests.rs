use super::*;
use crate::{
    DesktopProjectStoreProvider, ProjectChange, ProjectCommandStatus, ProjectCreateRequest,
    ProjectDomainApplyResult, ProjectDomainOperation, ProjectDomainSchema, ProjectHistoryState,
    ProjectLifecycleCommands, ProjectLocator, ProjectSessionErrorCode, ProjectStoreProvider,
    document_storage::{
        DocumentDirectorySource, DocumentStorageReadBudget, DocumentStorageReader,
        control::read_selected_head, segment_path,
    },
};
use cell_semantics::{
    ActionRisk, SemanticActionDescriptor, SemanticActionRequest, SemanticChange, SemanticDiff,
    SemanticName, SemanticRef, SemanticValue,
};
use cell_storage::OperationContext;
use db::{AssetImport, AssetKind, AssetPath};
use std::io::{Seek, Write};

#[path = "document_project_commands_tests.rs"]
mod project_commands;
#[path = "document_session_resource_tests.rs"]
mod resource_tests;

struct Adapter;
struct Working(Vec<u8>);

impl ProjectDomainWorkingState for Working {
    fn schema(&self) -> &str {
        "test.paged"
    }
    fn encoded_size_upper_bound(&self) -> usize {
        self.0.len()
    }
    fn prepare_action(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>> {
        if request.expected_revision != Some(revision) || request.target != target(asset) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "test source",
            ));
        }
        let diff = |before, after| SemanticDiff {
            changes: vec![SemanticChange::PropertyChanged {
                target: target(asset),
                property: "test.value".parse().unwrap(),
                before: Some(SemanticValue::Text(before)),
                after: Some(SemanticValue::Text(after)),
            }],
        };
        let before = String::from_utf8(self.0.clone()).unwrap();
        let after = if before == "after" { "again" } else { "after" }.to_string();
        Ok(Some(ProjectDomainDeltaResult {
            delta: serde_json::Value::String(after.clone()),
            diff: diff(before.clone(), after.clone()),
            reverse_diff: diff(after, before),
        }))
    }
    fn transition(
        &self,
        delta: &serde_json::Value,
        _: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>> {
        Ok(Arc::new(Working(
            delta.as_str().unwrap().as_bytes().to_vec(),
        )))
    }
    fn encode(&self) -> Vec<u8> {
        self.0.clone()
    }
    fn referenced_assets(&self) -> &[crate::ProjectDomainAssetReference] {
        &[]
    }
}

impl ProjectDomainAdapter for Adapter {
    fn supports_document_project_creation(&self) -> bool {
        true
    }

    fn domain(&self) -> SemanticName {
        "test.paged".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Document
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>> {
        Ok(b"initial".to_vec())
    }
    fn initial_document_size_upper_bound(&self) -> Option<usize> {
        Some(64)
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult> {
        Err(unsupported("test adapter requires page action"))
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<()> {
        std::str::from_utf8(bytes).map(|_| ()).map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
        })
    }
    fn operation_schema(&self) -> Result<ProjectDomainSchema> {
        Ok(ProjectDomainSchema {
            schema_version: cell_semantics::SEMANTIC_SCHEMA_VERSION,
            domain: self.domain(),
            operations: vec![ProjectDomainOperation {
                target_kinds: ["test.document".parse().unwrap()].into_iter().collect(),
                action: SemanticActionDescriptor {
                    operation: "test.edit".parse().unwrap(),
                    label: "Edit".into(),
                    description: None,
                    parameters: Vec::new(),
                    permission: None,
                    risk: ActionRisk::Reversible,
                    reversible: true,
                },
            }],
        })
    }
    fn encode_document_pages(
        &self,
        _: AssetId,
        _: &AssetKind,
        bytes: &[u8],
    ) -> Result<ProjectDocumentPages> {
        self.validate_document(bytes)?;
        Ok(ProjectDocumentPages {
            groups: vec![group(bytes.to_vec())],
        })
    }
    fn open_document_pages(
        &self,
        _: AssetId,
        _: &AssetKind,
        pages: &ProjectDocumentPages,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>> {
        let bytes = pages.groups[0].chunks[0].clone();
        self.validate_document(&bytes)?;
        Ok(Arc::new(Working(bytes)))
    }
    fn prepare_document_page_edit(
        &self,
        asset: AssetId,
        revision: u64,
        source: &Arc<dyn ProjectDomainWorkingState>,
        _: &ProjectDocumentPages,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDocumentPageEdit> {
        let result = source.prepare_action(asset, revision, request)?.unwrap();
        let candidate = source.transition(&result.delta, false)?;
        let replacement = Some((0, group(candidate.encode())));
        Ok(ProjectDocumentPageEdit {
            candidate,
            result,
            replacement,
        })
    }
}

fn group(bytes: Vec<u8>) -> ProjectDocumentPageGroup {
    ProjectDocumentPageGroup {
        role: 1,
        first: [0; 16],
        last: [0; 16],
        chunks: vec![bytes].into(),
    }
}

fn target(asset: AssetId) -> SemanticRef {
    SemanticRef::persistent("test.document".parse().unwrap(), asset.into_raw())
}

#[test]
fn selected_document_accept_recover_save_and_reopen() {
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("Document.cell");
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
        provider
            .register_domain_adapters(vec![Arc::new(Adapter)])
            .unwrap();
        let main: AssetId = SystemIdGenerator.generate();
        let unrelated: AssetId = SystemIdGenerator.generate();
        let request = ProjectCreateRequest {
            name: "Document".into(),
            locator: Some(ProjectLocator::DesktopPath(path.clone())),
        };
        let initial = || ProjectDocumentInitialState {
            main: Some(main),
            assets: [("Main", main), ("Other", unrelated)]
                .into_iter()
                .map(|(name, id)| AssetImport {
                    id,
                    kind: AssetKind::Document,
                    path: AssetPath::new(format!("{name}.test")).unwrap(),
                    display_name: name.into(),
                    tags: Default::default(),
                    message: "initial content".into(),
                    bytes: b"before".to_vec(),
                })
                .collect(),
        };
        let lifecycle = ProjectLifecycleCommands::trusted_local(&provider);
        let locator = ProjectLocator::DesktopPath(path.clone());
        assert!(matches!(
            provider.open_document_project(locator.clone(), ProjectAccessMode::Writable).await,
            Err(error) if error.code() == ProjectStoreErrorCode::NotFound
        ));
        assert!(!path.exists());
        let session = lifecycle
            .create_document_project(request.clone(), initial())
            .await
            .unwrap();
        assert!(matches!(
            lifecycle.create_document_project(request, initial()).await,
            Err(error) if error.code() == ProjectStoreErrorCode::AlreadyExists
        ));
        assert!(matches!(
            provider.open_document_project(locator.clone(), ProjectAccessMode::Writable).await,
            Err(error) if error.code() == ProjectStoreErrorCode::LeaseBusy
        ));

        // Damage a separate document's payload in the disposable fixture. The
        // selected document's read/write gate must remain independent of that body.
        let storage = mount(&path, ProjectAccessMode::ReadOnly).unwrap();
        let context = OperationContext::default();
        let (head, _) = read_selected_head(&storage, &context).await.unwrap();
        let reader = DocumentStorageReader::new(&storage, head.project, &context);
        let entry = reader
            .lookup(
                DocumentDirectorySource::Saved(head.saved_directory),
                unrelated,
                &mut DocumentStorageReadBudget::new(32 << 10, 8),
            )
            .await
            .unwrap()
            .unwrap();
        let segment = segment_path(entry.root.segment).unwrap();
        let mut corrupted = std::fs::OpenOptions::new()
            .write(true)
            .open(path.join(segment.path()))
            .unwrap();
        corrupted.seek(std::io::SeekFrom::Start(0)).unwrap();
        corrupted.write_all(b"x").unwrap();
        drop(corrupted);

        let saved_preview = session.open_saved_document(main).await.unwrap();
        session
            .recheck_saved_document(saved_preview.baseline)
            .await
            .unwrap();
        assert!(
            session
                .authorize_document_edit(saved_preview.baseline)
                .is_err()
        );
        let initial = session.open_document(main).await.unwrap();
        assert!(Arc::ptr_eq(&initial.working, &saved_preview.working));
        assert_eq!(initial.working.encode(), b"before");
        // This adapter has no independent query producer. Its authorized
        // operation schema is available without exposing any document rows.
        let query = crate::ProjectDomainQuery::new(main);
        let schema = session
            .query_projected_document(
                initial.baseline,
                query.clone(),
                crate::ProjectDomainProjection {
                    include_schema: true,
                    schema_only: true,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(
            schema.schema.unwrap(),
            Adapter.document_operation_schema().unwrap()
        );
        assert!(schema.nodes.is_empty());
        assert!(matches!(
            session.query_document(initial.baseline, query).await,
            Err(error) if error.code() == ProjectSessionErrorCode::Unsupported
        ));
        let initial_saved_revision = initial.asset.current_revision;
        let command_id = SystemIdGenerator.generate();
        let command = ProjectCommand::ApplySemanticAction {
            asset: main,
            request: SemanticActionRequest {
                request_id: SystemIdGenerator.generate(),
                target: target(main),
                operation: "test.edit".parse().unwrap(),
                arguments: Default::default(),
                expected_revision: Some(initial.baseline.document_revision()),
                dry_run: false,
            },
        };
        let plan = session
            .prepare_document_command(initial.baseline, command_id, command.clone())
            .await
            .unwrap();
        assert_eq!(plan.preview().affected_assets, vec![main]);
        assert!(
            plan.authorization_requirements()
                .iter()
                .any(|requirement| requirement.capability.as_str() == "project.domain.edit")
        );
        assert_eq!(
            session
                .current_open_document(main)
                .unwrap()
                .working
                .encode(),
            b"before"
        );
        let accepted = session.apply_prepared_document_command(plan).await.unwrap();
        assert_eq!(
            accepted.result.status,
            ProjectCommandStatus::AcceptedInSession
        );
        assert_eq!(
            session
                .current_open_document(main)
                .unwrap()
                .working
                .encode(),
            b"after"
        );
        assert_eq!(
            (
                session.state().unwrap().author,
                session.state().unwrap().recovery_synced
            ),
            (1, 0)
        );

        let before_sync = provider
            .open_document_project(locator.clone(), ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        assert_eq!(
            before_sync
                .open_document(main)
                .await
                .unwrap()
                .working
                .encode(),
            b"before"
        );
        assert_eq!(session.flush_document_recovery().await.unwrap(), 1);
        assert!(session.state().unwrap().dirty);
        drop(before_sync);
        drop(session);

        let reopened = provider
            .open_document_project(locator.clone(), ProjectAccessMode::Writable)
            .await
            .unwrap();
        let execution = crate::ProjectAuthorDocumentRequest {
            project: reopened.manifest().project_id,
            asset: main,
            expected_project_revision: ProjectRevision::new(1),
            max_bytes: 64,
        };
        let author = reopened
            .read_execution_document(execution.clone(), None, OperationContext::default())
            .await
            .unwrap();
        assert_eq!(author.document.bytes.as_slice(), b"after");
        assert!(author.document.dirty);
        let saved = reopened
            .read_execution_document(
                execution.clone(),
                initial_saved_revision,
                OperationContext::default(),
            )
            .await
            .unwrap();
        assert_eq!(saved.document.bytes.as_slice(), b"before");
        assert!(!saved.document.dirty);
        assert_eq!(saved.saved_revision, initial_saved_revision);
        let missing = reopened
            .read_execution_document(
                execution,
                Some(SystemIdGenerator.generate()),
                OperationContext::default(),
            )
            .await;
        assert!(matches!(missing, Err(error) if error.code() == ProjectSessionErrorCode::NotFound));
        assert!(reopened.current_open_document(main).is_err());
        let recovered = reopened.open_document(main).await.unwrap();
        assert_eq!(recovered.working.encode(), b"after");
        assert_eq!(recovered.asset.current_revision, initial_saved_revision);
        assert!(recovered.dirty);
        let stale = reopened
            .prepare_document_command(accepted.baseline, command_id, command)
            .await;
        assert!(
            matches!(stale, Err(error) if error.code() == ProjectSessionErrorCode::RevisionConflict)
        );
        let saved_preview = reopened.open_saved_document(main).await.unwrap();
        assert_eq!(saved_preview.working.encode(), b"before");
        let saved = reopened
            .save_document_project(recovered.baseline, SystemIdGenerator.generate())
            .await
            .unwrap();
        assert_eq!(saved.result.status, ProjectCommandStatus::Applied);
        assert!(!reopened.state().unwrap().dirty);
        assert_eq!(reopened.state().unwrap().saved_through, 2);
        assert_ne!(
            reopened
                .current_open_document(main)
                .unwrap()
                .asset
                .current_revision,
            initial_saved_revision
        );
        drop(reopened);

        let final_read = provider
            .open_document_project(locator, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        assert_eq!(
            final_read
                .open_saved_document(main)
                .await
                .unwrap()
                .working
                .encode(),
            b"after"
        );
        assert!(final_read.open_document(unrelated).await.is_err());
    });
}

#[test]
fn save_all_reauthorizes_unsaved_changes_in_a_distinct_document_after_switch_and_reopen() {
    use cell_permission::{Effect, PolicyRule, SubjectSelector};

    pollster::block_on(async {
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("Distinct.cell");
        let provider =
            DesktopProjectStoreProvider::with_user_state_root(temporary.path().join("state"));
        let adapter: Arc<dyn ProjectDomainAdapter> = Arc::new(Adapter);
        provider
            .register_domain_adapters(vec![Arc::clone(&adapter)])
            .unwrap();

        let project: ProjectId = SystemIdGenerator.generate();
        let a: AssetId = SystemIdGenerator.generate();
        let b: AssetId = SystemIdGenerator.generate();
        let mut manifest = ProjectManifest::new(project, "Distinct");
        manifest.set_entrypoint("main", a);
        let staging = ProjectWorkspace::stage(&path, manifest.clone()).unwrap();
        manifest.format = db::DOCUMENT_STORAGE_FORMAT.into();
        manifest.format_version = db::DOCUMENT_STORAGE_VERSION;
        let principal = crate::host::local_principal(project, "desktop");
        let mut policies = PolicySet::new();
        crate::host::bootstrap_local_policy(project, &mut policies, &principal, "desktop").unwrap();
        policies
            .insert(PolicyRule::new(
                SystemIdGenerator.generate(),
                SubjectSelector::Principal(principal.principal()),
                "project.domain.commit".parse().unwrap(),
                db::asset_scope_for(project, b).unwrap(),
                Effect::Deny,
            ))
            .unwrap();
        let initial = ProjectDocumentInitialState {
            main: Some(a),
            assets: [("A", a), ("B", b)]
                .into_iter()
                .map(|(name, id)| AssetImport {
                    id,
                    kind: AssetKind::Document,
                    path: AssetPath::new(format!("{name}.test")).unwrap(),
                    display_name: name.into(),
                    tags: Default::default(),
                    message: String::new(),
                    bytes: b"before".to_vec(),
                })
                .collect(),
        };
        let storage = mount(staging.layout().root(), ProjectAccessMode::Writable).unwrap();
        let publisher = ProjectPublisher::new(storage);
        runtime::initialize(
            &publisher,
            manifest,
            initial,
            &[adapter],
            policies,
            SystemIdGenerator.generate(),
        )
        .await
        .unwrap();
        drop(publisher);
        staging.publish().unwrap();

        let locator = ProjectLocator::DesktopPath(path);
        let session = provider
            .open_document_project(locator.clone(), ProjectAccessMode::Writable)
            .await
            .unwrap();
        for asset in [b, a] {
            let opened = session.open_document(asset).await.unwrap();
            let receipt = session
                .execute_document_command(
                    opened.baseline,
                    ProjectCommand::ApplySemanticAction {
                        asset,
                        request: SemanticActionRequest {
                            request_id: SystemIdGenerator.generate(),
                            target: target(asset),
                            operation: "test.edit".parse().unwrap(),
                            arguments: Default::default(),
                            expected_revision: Some(opened.baseline.document_revision()),
                            dry_run: false,
                        },
                    },
                )
                .await
                .unwrap();
            session.flush_document_recovery().await.unwrap();
            let result = session
                .save_document_project(receipt.baseline, SystemIdGenerator.generate())
                .await;
            let expected = ProjectSessionErrorCode::PermissionDenied;
            assert!(matches!(result, Err(error) if error.code() == expected));
            assert_eq!(session.state().unwrap().saved_through, 0);
        }
        drop(session);

        let reopened = provider
            .open_document_project(locator, ProjectAccessMode::Writable)
            .await
            .unwrap();
        let a_author = reopened.open_document(a).await.unwrap();
        assert_eq!(a_author.working.encode(), b"after");
        assert_eq!(reopened.state().unwrap().recovery_synced, 2);
        let result = reopened
            .save_document_project(a_author.baseline, SystemIdGenerator.generate())
            .await;
        assert!(
            matches!(result, Err(error) if error.code() == ProjectSessionErrorCode::PermissionDenied)
        );
        assert_eq!(reopened.state().unwrap().saved_through, 0);
        assert!(reopened.state().unwrap().dirty);
        let b_saved = reopened.open_saved_document(b).await.unwrap();
        assert_eq!(b_saved.working.encode(), b"before");
        assert_eq!(
            reopened.open_document(b).await.unwrap().working.encode(),
            b"after"
        );
    });
}

fn edit(baseline: ProjectDocumentBaseline) -> ProjectCommand {
    ProjectCommand::ApplySemanticAction {
        asset: baseline.asset(),
        request: SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target: target(baseline.asset()),
            operation: "test.edit".parse().unwrap(),
            arguments: Default::default(),
            expected_revision: Some(baseline.document_revision()),
            dry_run: false,
        },
    }
}

#[test]
fn independent_view_epochs_history_limits_and_atomic_save() {
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let locator = ProjectLocator::DesktopPath(temp.path().join("History.cell"));
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
        provider
            .register_domain_adapters(vec![Arc::new(Adapter)])
            .unwrap();
        let a = SystemIdGenerator.generate();
        let b = SystemIdGenerator.generate();
        let session = ProjectLifecycleCommands::trusted_local(&provider)
            .create_document_project(
                ProjectCreateRequest {
                    name: "History".into(),
                    locator: Some(locator.clone()),
                },
                ProjectDocumentInitialState {
                    main: Some(a),
                    assets: [("A", a), ("B", b)]
                        .into_iter()
                        .map(|(name, id)| AssetImport {
                            id,
                            kind: AssetKind::Document,
                            path: AssetPath::new(format!("{name}.test")).unwrap(),
                            display_name: name.into(),
                            tags: Default::default(),
                            message: String::new(),
                            bytes: b"before".to_vec(),
                        })
                        .collect(),
                },
            )
            .await
            .unwrap();
        let a1 = session.open_document(a).await.unwrap().baseline;
        let b1 = session.open_document(b).await.unwrap().baseline;
        let second = session.open_document_view(a).await.unwrap().baseline;
        assert_ne!(a1, second);
        assert_eq!(a1, session.open_document(a).await.unwrap().baseline);

        let stale = session
            .prepare_document_command(b1, SystemIdGenerator.generate(), edit(b1))
            .await
            .unwrap();
        let accepted_a = session
            .execute_document_command(a1, edit(a1))
            .await
            .unwrap();
        assert_eq!(accepted_a.result.history.undo_len, 1);
        session.flush_document_recovery().await.unwrap();
        // B's frozen plan cannot publish over the newer directory, but the B
        // view can prepare a new operation against its unchanged document.
        assert!(
            matches!(session.apply_prepared_document_command(stale).await,Err(e) if e.code()==ProjectSessionErrorCode::RevisionConflict)
        );
        let accepted_b = session
            .execute_document_command(b1, edit(b1))
            .await
            .unwrap();
        session
            .close_document_view(accepted_b.baseline)
            .await
            .unwrap();
        assert!(session.current_open_document(b).is_err());

        session.close_document_view(a1).await.unwrap();
        assert!(
            session
                .authorize_document_view(accepted_a.baseline)
                .is_err()
        );
        let reopened_default = session.open_document(a).await.unwrap().baseline;
        assert_ne!(reopened_default.view_id(), second.view_id());
        session.try_close_document_view(reopened_default).unwrap();
        assert_eq!(
            session
                .current_document_view(second)
                .unwrap()
                .baseline
                .view_id(),
            second.view_id()
        );
        let a_live = session.current_open_document(a).unwrap().baseline;
        let saved = session
            .save_document_project(a_live, SystemIdGenerator.generate())
            .await
            .unwrap();
        assert_eq!(saved.result.history.undo_len, 1);
        let mut changed = saved
            .result
            .diff
            .changes
            .iter()
            .filter_map(|change| match change {
                ProjectChange::AssetRevisionChanged { asset, .. } => Some(*asset),
                _ => None,
            })
            .collect::<Vec<_>>();
        changed.sort();
        let mut both = vec![a, b];
        both.sort();
        assert_eq!(changed, both);

        let b2 = session.open_document(b).await.unwrap();
        assert_eq!(b2.working.encode(), b"after");
        assert_eq!(session.document_history(b2.baseline).unwrap().undo_len, 0);
        assert!(
            session
                .authorize_document_view(accepted_b.baseline)
                .is_err()
        );
        let undo = session
            .execute_document_command(saved.baseline, ProjectCommand::Undo)
            .await
            .unwrap();
        assert_eq!(undo.result.history.redo_len, 1);
        assert_eq!(
            session.current_open_document(a).unwrap().working.encode(),
            b"before"
        );
        session.flush_document_recovery().await.unwrap();
        assert_eq!(
            session
                .open_saved_document(a)
                .await
                .unwrap()
                .working
                .encode(),
            b"after"
        );

        let b3 = session
            .execute_document_command(b2.baseline, edit(b2.baseline))
            .await
            .unwrap();
        session.flush_document_recovery().await.unwrap();
        assert_eq!(session.document_history(undo.baseline).unwrap().redo_len, 1);
        let undo_b = session
            .execute_document_command(b3.baseline, ProjectCommand::Undo)
            .await
            .unwrap();
        session.flush_document_recovery().await.unwrap();
        let redone = session
            .execute_document_command(undo.baseline, ProjectCommand::Redo)
            .await
            .unwrap();
        assert_eq!(
            session.current_open_document(a).unwrap().working.encode(),
            b"after"
        );
        session.flush_document_recovery().await.unwrap();
        let undone = session
            .execute_document_command(redone.baseline, ProjectCommand::Undo)
            .await
            .unwrap();
        session.flush_document_recovery().await.unwrap();
        let branched = session
            .execute_document_command(undone.baseline, edit(undone.baseline))
            .await
            .unwrap();
        assert_eq!(branched.result.history.redo_len, 0);
        assert_eq!(
            session.document_history(undo_b.baseline).unwrap().redo_len,
            1
        );
        session.flush_document_recovery().await.unwrap();

        let mut last = branched.baseline;
        for _ in 0..100 {
            let r = session
                .execute_document_command(last, edit(last))
                .await
                .unwrap();
            last = r.baseline;
            session.flush_document_recovery().await.unwrap();
        }
        assert_eq!(session.document_history(last).unwrap().undo_len, 100);
        let one = session
            .execute_document_command(last, ProjectCommand::Undo)
            .await
            .unwrap();
        assert_eq!(
            (one.result.history.undo_len, one.result.history.redo_len),
            (99, 1)
        );
        session.flush_document_recovery().await.unwrap();
        let recovery = session.current_open_document(a).unwrap().working.encode();
        drop(session);
        let reopened = provider
            .open_document_project(locator, ProjectAccessMode::Writable)
            .await
            .unwrap();
        let a2 = reopened.open_document(a).await.unwrap();
        assert_eq!(a2.working.encode(), recovery);
        assert_eq!(
            reopened.document_history(a2.baseline).unwrap(),
            ProjectHistoryState::default()
        );
        assert_eq!(
            reopened
                .open_saved_document(a)
                .await
                .unwrap()
                .working
                .encode(),
            b"after"
        );
        assert!(
            reopened
                .execute_document_command(one.baseline, ProjectCommand::Redo)
                .await
                .is_err()
        );
    });
}

#[path = "document_session_fault_tests.rs"]
mod faults;

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[path = "document_session_gc_tests.rs"]
mod gc;
