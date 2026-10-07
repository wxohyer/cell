#![cfg(all(not(target_arch = "wasm32"), feature = "memory-first-authoring"))]
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    DesktopProjectSession, ProjectAccessMode, ProjectCommand, ProjectCommandError,
    ProjectDomainAdapter, ProjectDomainApplyResult, ProjectResourceSession, ProjectResourceState,
    ProjectRevision, ProjectSessionCommandPort, ProjectSessionEditStatus, ProjectSessionQueryPort,
    ProjectWorkingCopy, session_recovery::RecoveryReconciliationRequest,
};
use cell_semantics::{SemanticActionRequest, SemanticPath, SemanticRef};
use cell_storage::{DesktopFsStorage, OperationContext, Storage, StorageScheme, VirtualPath};
use db::{
    AssetId, AssetKind, AssetPath, AssetRecord, ProjectManifest, ProjectWorkspace, ResourceCatalog,
};
use std::sync::Arc;

struct TextAdapter;
impl ProjectDomainAdapter for TextAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        "test.reconcile".parse().unwrap()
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
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        Ok(ProjectDomainApplyResult {
            bytes: (revision + 1).to_string().into_bytes(),
            diff: Default::default(),
            reverse_diff: Default::default(),
        })
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        assert!(std::str::from_utf8(bytes).unwrap().parse::<u64>().is_ok());
        Ok(())
    }
}

#[test]
fn native_reconciliation_reads_real_provider_without_reissuing_restore() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Recovery.cell");
    let mut ids = SequenceIdGenerator::new(10_200_000);
    let project = ids.generate();
    let asset: AssetId = ids.generate();
    let workspace =
        ProjectWorkspace::create(&root, ProjectManifest::new(project, "Recovery")).unwrap();
    let storage = DesktopFsStorage::builder()
        .mount(StorageScheme::Project, workspace.layout().root())
        .build()
        .unwrap();
    let mut catalog = ResourceCatalog::new(project, "Recovery");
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
        ProjectWorkingCopy {
            domain: "test.reconcile".into(),
            revision: 0,
            bytes: b"0".to_vec().into(),
            dirty: false,
        },
    );
    drop(
        pollster::block_on(ProjectResourceSession::create_with_system_ids(
            storage,
            state,
            ProjectAccessMode::Writable,
        ))
        .unwrap(),
    );
    let source = pollster::block_on(DesktopProjectSession::open(
        &root,
        ProjectAccessMode::Writable,
    ))
    .unwrap();
    source
        .register_domain_adapter(Arc::new(TextAdapter))
        .unwrap();
    let revision = ProjectRevision::new(source.current_explorer_snapshot().generation);
    let accepted = pollster::block_on(source.accept_session_edit(
        ids.generate(),
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: ids.generate(),
                target: SemanticRef::document_path(
                    "test.reconcile".parse().unwrap(),
                    asset.into_raw(),
                    SemanticPath::new("value").unwrap(),
                ),
                operation: "test.edit".parse().unwrap(),
                arguments: Default::default(),
                expected_revision: Some(0),
                dry_run: false,
            },
        },
        "Edit".into(),
        revision,
        source.edit_cursor().unwrap(),
    ))
    .unwrap();
    assert_eq!(accepted.status, ProjectSessionEditStatus::AcceptedInSession);
    let saved = pollster::block_on(source.save_all_session_edits(
        ids.generate(),
        "Materialize saved baseline".into(),
        revision,
        accepted.to,
    ))
    .unwrap();
    assert_eq!(
        saved.command.status,
        cell_project::ProjectCommandStatus::Applied
    );
    let revision = ProjectRevision::new(source.current_explorer_snapshot().generation);
    let accepted = pollster::block_on(source.accept_session_edit(
        ids.generate(),
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: ids.generate(),
                target: SemanticRef::document_path(
                    "test.reconcile".parse().unwrap(),
                    asset.into_raw(),
                    SemanticPath::new("value").unwrap(),
                ),
                operation: "test.edit".parse().unwrap(),
                arguments: Default::default(),
                expected_revision: Some(1),
                dry_run: false,
            },
        },
        "Edit recoverable suffix".into(),
        revision,
        source.edit_cursor().unwrap(),
    ))
    .unwrap();
    assert_eq!(accepted.status, ProjectSessionEditStatus::AcceptedInSession);
    pollster::block_on(source.flush_session_recovery()).unwrap();
    let candidate = pollster::block_on(source.recovery_candidates())
        .unwrap()
        .into_iter()
        .find(|c| c.base_matches_current_head)
        .unwrap();
    drop(source);
    let session = pollster::block_on(DesktopProjectSession::open(
        &root,
        ProjectAccessMode::Writable,
    ))
    .unwrap();
    session
        .register_domain_adapter(Arc::new(TextAdapter))
        .unwrap();
    let request = RecoveryReconciliationRequest {
        project,
        expected_published_revision: revision,
        before_cursor: session.edit_cursor().unwrap(),
        expected_cursor: accepted.to,
        base_head: candidate.base_head,
        first_seq: candidate.first_seq,
        segment_count: candidate.paths.len(),
        trailing_bytes: candidate.trailing_bytes,
    };
    assert!(pollster::block_on(session.reconcile_session_recovery(request.clone())).is_err());
    // The Core completes, but the application may lose this completion delivery.
    let actual =
        pollster::block_on(session.restore_session_recovery(candidate.paths.clone())).unwrap();
    let cursor = session.edit_cursor().unwrap();
    let history = session.history_state();
    let reader = DesktopFsStorage::builder()
        .mount(StorageScheme::Project, &root)
        .build()
        .unwrap();
    let head_path = VirtualPath::new(
        StorageScheme::Project,
        cell_project::publication::PROJECT_HEAD_PATH,
    )
    .unwrap();
    let head = reader
        .read(&head_path, &OperationContext::default())
        .unwrap();
    for _ in 0..2 {
        assert_eq!(
            pollster::block_on(session.reconcile_session_recovery(request.clone())).unwrap(),
            actual
        );
    }
    assert_eq!(session.edit_cursor().unwrap(), cursor);
    assert_eq!(session.history_state(), history);
    assert_eq!(
        reader
            .read(&head_path, &OperationContext::default())
            .unwrap(),
        head
    );
    assert_eq!(
        session
            .session_author_image(project, asset, revision, cursor, 32)
            .unwrap()
            .document
            .bytes
            .as_slice(),
        b"2"
    );
}
