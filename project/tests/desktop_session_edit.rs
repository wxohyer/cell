#![cfg(not(target_arch = "wasm32"))]
#![cfg(all(not(target_arch = "wasm32"), feature = "memory-first-authoring"))]

use std::sync::Arc;

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    DesktopProjectSession, ProjectAccessMode, ProjectAuthorDocumentRequest, ProjectCommand,
    ProjectCommandError, ProjectCommandStatus, ProjectDomainAdapter, ProjectDomainApplyResult,
    ProjectResourceSession, ProjectResourceState, ProjectRevision, ProjectSessionCommandPort,
    ProjectSessionEditStatus, ProjectSessionQueryPort, ProjectWorkingCopy,
};
use cell_semantics::{
    SemanticActionRequest, SemanticName, SemanticPath, SemanticRef, SemanticValue,
};
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::{
    AssetId, AssetKind, AssetPath, AssetRecord, ProjectManifest, ProjectWorkspace, ResourceCatalog,
};

struct TextAdapter;
impl ProjectDomainAdapter for TextAdapter {
    fn domain(&self) -> SemanticName {
        "test.text".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(b"old".to_vec())
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        assert_eq!(request.expected_revision, Some(revision));
        let Some(SemanticValue::Text(value)) =
            request.arguments.get(&"test.value".parse().unwrap())
        else {
            panic!("fixture value missing");
        };
        Ok(ProjectDomainApplyResult {
            bytes: value.as_bytes().to_vec(),
            diff: Default::default(),
            reverse_diff: Default::default(),
        })
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        assert!(std::str::from_utf8(bytes).is_ok());
        Ok(())
    }
}

#[test]
fn desktop_port_keeps_edits_in_session_until_one_explicit_save() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("Memory.cell");
    let mut ids = SequenceIdGenerator::new(900_000);
    let project = ids.generate();
    let asset: AssetId = ids.generate();
    let workspace =
        ProjectWorkspace::create(&root, ProjectManifest::new(project, "Memory")).unwrap();
    let storage = DesktopFsStorage::builder()
        .mount(StorageScheme::Project, workspace.layout().root())
        .build()
        .unwrap();
    let mut catalog = ResourceCatalog::new(project, "Memory");
    let now = chrono::Utc::now();
    catalog.assets.insert(
        asset,
        AssetRecord {
            id: asset,
            kind: AssetKind::Binary,
            path: AssetPath::new("Blueprints/Memory.bin").unwrap(),
            display_name: "Memory".into(),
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
            domain: "test.text".into(),
            revision: 0,
            bytes: b"old".to_vec().into(),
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

    let session = pollster::block_on(DesktopProjectSession::open(
        &root,
        ProjectAccessMode::Writable,
    ))
    .unwrap();
    session
        .register_domain_adapter(Arc::new(TextAdapter))
        .unwrap();
    let published = ProjectRevision::new(session.current_explorer_snapshot().generation);
    let cursor = session.edit_cursor().unwrap();
    let command = ProjectCommand::ApplySemanticAction {
        asset,
        request: SemanticActionRequest {
            request_id: ids.generate(),
            target: SemanticRef::document_path(
                "test.text".parse().unwrap(),
                asset.into_raw(),
                SemanticPath::new("value").unwrap(),
            ),
            operation: "test.set".parse().unwrap(),
            arguments: [(
                "test.value".parse().unwrap(),
                SemanticValue::Text("new".into()),
            )]
            .into(),
            expected_revision: Some(0),
            dry_run: false,
        },
    };
    let accepted = pollster::block_on(ProjectSessionCommandPort::accept_session_edit(
        &session,
        ids.generate(),
        command,
        "Edit".into(),
        published,
        cursor,
    ))
    .unwrap();
    assert_eq!(accepted.status, ProjectSessionEditStatus::AcceptedInSession);
    assert_eq!(accepted.published_revision, published);
    let live = session
        .session_author_image(project, asset, published, accepted.to, 32)
        .unwrap();
    assert_eq!(live.document.bytes.as_slice(), b"new");
    assert_eq!(live.cursor, accepted.to);
    assert!(
        session
            .session_author_image(project, asset, published, cursor, 32)
            .is_err()
    );
    assert_eq!(
        session.current_explorer_snapshot().generation,
        published.value()
    );
    let author = pollster::block_on(session.read_author_document(
        ProjectAuthorDocumentRequest {
            project,
            asset,
            expected_project_revision: published,
            max_bytes: 32,
        },
        OperationContext::default(),
    ))
    .unwrap();
    assert_eq!(author.document.bytes.as_slice(), b"new");
    let saved = pollster::block_on(ProjectSessionCommandPort::save_all_session_edits(
        &session,
        ids.generate(),
        "Save All".into(),
        published,
        accepted.to,
    ))
    .unwrap();
    assert_eq!(
        saved.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        saved.command.diagnostics
    );
    assert_eq!(saved.saved_through.seq, accepted.to.seq);
    drop(session);
    let reopened = pollster::block_on(DesktopProjectSession::open(
        &root,
        ProjectAccessMode::ReadOnly,
    ))
    .unwrap();
    reopened
        .register_domain_adapter(Arc::new(TextAdapter))
        .unwrap();
    let author = pollster::block_on(reopened.read_author_document(
        ProjectAuthorDocumentRequest {
            project,
            asset,
            expected_project_revision: saved.command.revision,
            max_bytes: 32,
        },
        OperationContext::default(),
    ))
    .unwrap();
    assert_eq!(author.document.bytes.as_slice(), b"new");
    assert!(!author.document.dirty);

    // A later unsaved session is discovered and explicitly restored after reopening.
    let saved_document_revision = author.document.revision;
    drop(reopened);
    let editing = pollster::block_on(DesktopProjectSession::open(
        &root,
        ProjectAccessMode::Writable,
    ))
    .unwrap();
    editing
        .register_domain_adapter(Arc::new(TextAdapter))
        .unwrap();
    let next = pollster::block_on(ProjectSessionCommandPort::accept_session_edit(
        &editing,
        ids.generate(),
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: ids.generate(),
                target: SemanticRef::document_path(
                    "test.text".parse().unwrap(),
                    asset.into_raw(),
                    SemanticPath::new("value").unwrap(),
                ),
                operation: "test.set".parse().unwrap(),
                arguments: [(
                    "test.value".parse().unwrap(),
                    SemanticValue::Text("recovered".into()),
                )]
                .into(),
                expected_revision: Some(saved_document_revision),
                dry_run: false,
            },
        },
        "Edit before crash".into(),
        saved.command.revision,
        editing.edit_cursor().unwrap(),
    ))
    .unwrap();
    assert_eq!(next.status, ProjectSessionEditStatus::AcceptedInSession);
    assert_eq!(
        pollster::block_on(editing.flush_session_recovery()).unwrap(),
        next.to.seq
    );
    drop(editing);

    let recovery = pollster::block_on(DesktopProjectSession::open(
        &root,
        ProjectAccessMode::Writable,
    ))
    .unwrap();
    recovery
        .register_domain_adapter(Arc::new(TextAdapter))
        .unwrap();
    let candidates = pollster::block_on(recovery.recovery_candidates()).unwrap();
    let candidate = candidates
        .iter()
        .find(|candidate| candidate.base_matches_current_head)
        .unwrap();
    assert_eq!(candidate.last_seq, next.to.seq);
    let restored =
        pollster::block_on(recovery.restore_session_recovery(candidate.paths.clone())).unwrap();
    assert_eq!(restored.restored_through_seq, next.to.seq);
    assert_eq!(recovery.edit_cursor().unwrap(), next.to);
    let author = pollster::block_on(recovery.read_author_document(
        ProjectAuthorDocumentRequest {
            project,
            asset,
            expected_project_revision: saved.command.revision,
            max_bytes: 32,
        },
        OperationContext::default(),
    ))
    .unwrap();
    assert_eq!(author.document.bytes.as_slice(), b"recovered");
    assert!(author.document.dirty);
    let recovered_save = pollster::block_on(recovery.save_all_session_edits(
        ids.generate(),
        "Save recovered edit".into(),
        saved.command.revision,
        next.to,
    ))
    .unwrap();
    assert_eq!(recovered_save.command.status, ProjectCommandStatus::Applied);
    drop(recovery);
    let final_open = pollster::block_on(DesktopProjectSession::open(
        &root,
        ProjectAccessMode::ReadOnly,
    ))
    .unwrap();
    assert!(
        pollster::block_on(final_open.recovery_candidates())
            .unwrap()
            .is_empty()
    );
}
