#![cfg(target_arch = "wasm32")]

use std::{rc::Rc, sync::Arc};

use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    ProjectAccessMode, ProjectAuthorDocumentRequest, ProjectCommand, ProjectCommandError,
    ProjectCommandStatus, ProjectDomainAdapter, ProjectDomainApplyResult, ProjectEntryRef,
    ProjectErrorCode, ProjectExplorerSnapshot, ProjectHistoryState, ProjectRevision,
    ProjectSessionErrorCode, ProjectSessionQueryPort, WebProjectSession, WebProjectSessionRegistry,
    publication::ProjectPublisher,
};
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticRef};
use cell_storage::{AsyncStorage, OperationContext, WebHybridStorage};
use db::{AssetId, AssetKind, ResourceCatalog};
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

const DOMAIN: &str = "test.author_read";
const INITIAL: &[u8] = b"initial author document";
const EDIT: &[u8] = b" edited";

struct AuthorAdapter;

impl ProjectDomainAdapter for AuthorAdapter {
    fn domain(&self) -> SemanticName {
        DOMAIN.parse().unwrap()
    }

    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }

    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(INITIAL.to_vec())
    }

    fn apply_action(
        &self,
        _: AssetId,
        bytes: &[u8],
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        let mut bytes = bytes.to_vec();
        bytes.extend_from_slice(EDIT);
        Ok(ProjectDomainApplyResult {
            bytes,
            diff: Default::default(),
            reverse_diff: Default::default(),
        })
    }

    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        if bytes.starts_with(INITIAL) {
            Ok(())
        } else {
            Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "invalid test author document",
            ))
        }
    }
}

#[derive(Debug, PartialEq)]
struct SessionImage {
    revision: ProjectRevision,
    catalog: ResourceCatalog,
    history: ProjectHistoryState,
    snapshot: ProjectExplorerSnapshot,
}

impl SessionImage {
    fn capture(session: &WebProjectSession) -> Self {
        Self {
            revision: session.revision().unwrap(),
            catalog: session.current_catalog().unwrap(),
            history: session.history_state().unwrap(),
            snapshot: session.current_explorer_snapshot().unwrap(),
        }
    }
}

async fn initial_project(
    label: &str,
) -> (WebProjectSessionRegistry, Rc<WebProjectSession>, AssetId) {
    let registry = WebProjectSessionRegistry::open().await.unwrap();
    let session = registry
        .create_project(&format!("Author read {label} {}", js_sys::Date::now()))
        .await
        .unwrap();
    session
        .register_domain_adapter(Arc::new(AuthorAdapter))
        .unwrap();
    applied(
        &session,
        ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Project {
                id: session.manifest().project_id,
            },
            name: "author.bin".into(),
            kind: AssetKind::Binary,
        },
    )
    .await;
    let asset = session
        .current_catalog()
        .unwrap()
        .assets
        .values()
        .find(|asset| asset.display_name == "author.bin")
        .unwrap()
        .id;
    (registry, session, asset)
}

async fn applied(session: &WebProjectSession, command: ProjectCommand) {
    let result = session
        .execute_command(command, "Author read fixture")
        .await
        .unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
}

async fn edit(session: &WebProjectSession, asset: AssetId) {
    applied(
        session,
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: SystemIdGenerator.generate(),
                target: SemanticRef::persistent(DOMAIN.parse().unwrap(), asset.into_raw()),
                operation: "test.edit".parse().unwrap(),
                arguments: Default::default(),
                expected_revision: None,
                dry_run: false,
            },
        },
    )
    .await;
}

fn request(session: &WebProjectSession, asset: AssetId) -> ProjectAuthorDocumentRequest {
    ProjectAuthorDocumentRequest {
        project: session.manifest().project_id,
        asset,
        expected_project_revision: session.revision().unwrap(),
        max_bytes: 1024,
    }
}

async fn head_bytes(session: &WebProjectSession) -> Vec<u8> {
    let storage = WebHybridStorage::open(&format!(
        "cell-baseline-1-project-{}",
        session.manifest().project_id
    ))
    .await
    .unwrap();
    storage
        .read_async(
            &"project://.cell/HEAD.json".parse().unwrap(),
            &OperationContext::default(),
        )
        .await
        .unwrap()
}

async fn assert_no_working_copy(session: &WebProjectSession, asset: AssetId) {
    let before = SessionImage::capture(session);
    let result = session
        .execute_command(
            ProjectCommand::CommitWorkingCopy {
                asset,
                message: "Read must not create a working copy".into(),
            },
            "Probe absent working copy",
        )
        .await
        .unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Rejected, "{result:?}");
    assert!(
        result
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == ProjectErrorCode::TargetNotFound),
        "{result:?}"
    );
    assert_eq!(SessionImage::capture(session), before);
}

#[wasm_bindgen_test(async)]
async fn browser_initial_author_reads_do_not_create_working_copies_or_history() {
    let (_registry, session, asset) = initial_project("initial").await;
    assert!(!session.has_unsaved_author_changes().unwrap());
    let before = SessionImage::capture(&session);
    let before_head = head_bytes(&session).await;
    let mut bounded = request(&session, asset);
    bounded.max_bytes = INITIAL.len() as u64;
    let mut first = session
        .read_author_document(
            bounded.clone(),
            OperationContext::default().with_budget(INITIAL.len() as u64),
        )
        .await
        .unwrap();
    assert_eq!(first.project, session.manifest().project_id);
    assert_eq!(first.project_revision, before.revision);
    assert_eq!(first.asset, asset);
    assert_eq!(first.saved_revision, None);
    assert_eq!(first.document.domain, DOMAIN);
    assert_eq!(first.document.revision, 0);
    assert!(!first.document.dirty);
    assert_eq!(first.document.bytes.as_slice(), INITIAL);

    // The returned value is independently owned and must not become a write entry point.
    Arc::make_mut(&mut first.document.bytes).clear();
    let second = session
        .read_author_document(bounded, OperationContext::default())
        .await
        .unwrap();
    assert_eq!(second.document.bytes.as_slice(), INITIAL);
    assert_eq!(SessionImage::capture(&session), before);
    assert_no_working_copy(&session, asset).await;
    assert_eq!(head_bytes(&session).await, before_head);
}

#[wasm_bindgen_test(async)]
async fn browser_author_reads_saved_baseline_then_draft_and_reopens_read_only() {
    let (registry, session, asset) = initial_project("saved and draft").await;
    edit(&session, asset).await;
    assert!(session.has_unsaved_author_changes().unwrap());
    applied(
        &session,
        ProjectCommand::CommitWorkingCopy {
            asset,
            message: "Saved author baseline".into(),
        },
    )
    .await;
    assert!(session.history_state().unwrap().can_undo);
    assert!(!session.has_unsaved_author_changes().unwrap());
    let project = session.manifest().project_id;
    let saved_revision = session.current_catalog().unwrap().assets[&asset]
        .current_revision
        .unwrap();
    let saved_bytes = [INITIAL, EDIT].concat();
    drop(session);
    drop(registry);

    // Publish a valid saved-only fixture, as in the native external_changes regression.
    // Ordinary save/import deliberately retains clean working copies, which would hide
    // the browser's immutable saved-blob read path from this test.
    let storage = WebHybridStorage::open(&format!("cell-baseline-1-project-{project}"))
        .await
        .unwrap();
    let publisher = ProjectPublisher::new(storage);
    let (head, catalog, session_bytes) = publisher.load_state().await.unwrap().unwrap();
    let mut persisted: serde_json::Value = serde_json::from_slice(&session_bytes).unwrap();
    persisted["working_copies"] = serde_json::json!({});
    persisted["revision"] = (head.generation + 1).into();
    let prepared = publisher
        .prepare(
            SystemIdGenerator.generate(),
            Some(&head),
            head.generation + 1,
            &catalog,
            &serde_json::to_vec(&persisted).unwrap(),
            &[],
        )
        .await
        .unwrap();
    publisher.publish(prepared).await.unwrap();
    drop(publisher);

    let registry = WebProjectSessionRegistry::open().await.unwrap();
    let session = registry
        .open_project(project, ProjectAccessMode::Writable)
        .await
        .unwrap();
    session
        .register_domain_adapter(Arc::new(AuthorAdapter))
        .unwrap();
    let before_saved_read = SessionImage::capture(&session);
    let before_saved_head = head_bytes(&session).await;
    let saved = session
        .read_author_document(request(&session, asset), OperationContext::default())
        .await
        .unwrap();
    assert_eq!(saved.saved_revision, Some(saved_revision));
    assert_eq!(saved.document.bytes.as_slice(), saved_bytes);
    assert_eq!(saved.document.revision, 0);
    assert!(!saved.document.dirty);
    assert_eq!(SessionImage::capture(&session), before_saved_read);
    assert_no_working_copy(&session, asset).await;
    assert_eq!(head_bytes(&session).await, before_saved_head);

    edit(&session, asset).await;
    let before_draft_read = SessionImage::capture(&session);
    let before_draft_head = head_bytes(&session).await;
    let draft = session
        .read_author_document(request(&session, asset), OperationContext::default())
        .await
        .unwrap();
    assert_eq!(draft.project, project);
    assert_eq!(draft.project_revision, before_draft_read.revision);
    assert_eq!(draft.asset, asset);
    assert_eq!(draft.saved_revision, Some(saved_revision));
    assert_eq!(
        draft.document.bytes.as_slice(),
        [INITIAL, EDIT, EDIT].concat()
    );
    assert_eq!(draft.document.revision, 1);
    assert!(draft.document.dirty);
    assert!(session.has_unsaved_author_changes().unwrap());
    assert_eq!(SessionImage::capture(&session), before_draft_read);
    assert_eq!(head_bytes(&session).await, before_draft_head);
    drop(session);
    drop(registry);

    let registry = WebProjectSessionRegistry::open().await.unwrap();
    let reopened = registry
        .open_project(project, ProjectAccessMode::ReadOnly)
        .await
        .unwrap();
    reopened
        .register_domain_adapter(Arc::new(AuthorAdapter))
        .unwrap();
    assert_eq!(reopened.access_mode().unwrap(), ProjectAccessMode::ReadOnly);
    let before_reopened_read = SessionImage::capture(&reopened);
    let before_reopened_head = head_bytes(&reopened).await;
    let restored = reopened
        .read_author_document(request(&reopened, asset), OperationContext::default())
        .await
        .unwrap();
    assert_eq!(restored, draft);
    assert!(reopened.has_unsaved_author_changes().unwrap());
    assert_eq!(SessionImage::capture(&reopened), before_reopened_read);
    assert_eq!(head_bytes(&reopened).await, before_reopened_head);
}

#[wasm_bindgen_test(async)]
async fn browser_author_reads_reject_identity_budget_cancellation_and_stale_revision() {
    let (_registry, session, asset) = initial_project("reject").await;
    let stale = request(&session, asset);
    edit(&session, asset).await;
    let before = SessionImage::capture(&session);
    let before_head = head_bytes(&session).await;
    let valid = request(&session, asset);
    let bytes = [INITIAL, EDIT].concat();
    let mut wrong_project = valid.clone();
    wrong_project.project = SystemIdGenerator.generate();
    let mut small_request = valid.clone();
    small_request.max_bytes = bytes.len() as u64 - 1;
    let cancelled = OperationContext::default();
    cancelled.cancellation.cancel();

    for (request, context, expected) in [
        (
            wrong_project,
            OperationContext::default(),
            ProjectSessionErrorCode::InvalidTarget,
        ),
        (
            small_request,
            OperationContext::default(),
            ProjectSessionErrorCode::BudgetExceeded,
        ),
        (
            valid.clone(),
            OperationContext::default().with_budget(bytes.len() as u64 - 1),
            ProjectSessionErrorCode::BudgetExceeded,
        ),
        (valid.clone(), cancelled, ProjectSessionErrorCode::Cancelled),
        (
            stale,
            OperationContext::default(),
            ProjectSessionErrorCode::RevisionConflict,
        ),
    ] {
        let error = session
            .read_author_document(request, context)
            .await
            .unwrap_err();
        assert_eq!(error.code(), expected, "{error}");
        assert_eq!(SessionImage::capture(&session), before);
        assert_eq!(head_bytes(&session).await, before_head);
    }
    let result = session
        .read_author_document(valid, OperationContext::default())
        .await
        .unwrap();
    assert_eq!(result.document.bytes.as_slice(), bytes);
    assert!(result.document.dirty);
    assert_eq!(SessionImage::capture(&session), before);
    assert_eq!(head_bytes(&session).await, before_head);
}

#[wasm_bindgen_test(async)]
async fn browser_pending_author_reads_release_busy_slot_after_cancellation_or_drop() {
    use std::{
        future::Future,
        pin::Pin,
        task::{Context, Poll, Waker},
    };

    let (_registry, session, asset) = initial_project("pending").await;
    let before = SessionImage::capture(&session);
    let before_head = head_bytes(&session).await;
    let valid = request(&session, asset);
    let mut poll_context = Context::from_waker(Waker::noop());
    let cancellation = OperationContext::default();
    let mut pending = session.read_author_document(valid.clone(), cancellation.clone());
    assert!(matches!(
        Pin::new(&mut pending).poll(&mut poll_context),
        Poll::Pending
    ));
    let busy = session
        .read_author_document(valid.clone(), OperationContext::default())
        .await
        .unwrap_err();
    assert_eq!(busy.code(), ProjectSessionErrorCode::Busy, "{busy}");
    cancellation.cancellation.cancel();
    let cancelled = pending.await.unwrap_err();
    assert_eq!(
        cancelled.code(),
        ProjectSessionErrorCode::Cancelled,
        "{cancelled}"
    );
    assert_eq!(SessionImage::capture(&session), before);
    let recovered = session
        .read_author_document(valid.clone(), OperationContext::default())
        .await
        .unwrap();
    assert_eq!(recovered.document.bytes.as_slice(), INITIAL);
    assert_eq!(SessionImage::capture(&session), before);
    assert_eq!(head_bytes(&session).await, before_head);

    let mut pending = session.read_author_document(valid.clone(), OperationContext::default());
    assert!(matches!(
        Pin::new(&mut pending).poll(&mut poll_context),
        Poll::Pending
    ));
    drop(pending);
    let result = session
        .read_author_document(valid, OperationContext::default())
        .await
        .unwrap();
    assert_eq!(result.document.bytes.as_slice(), INITIAL);
    assert_eq!(result.saved_revision, None);
    assert!(!result.document.dirty);
    assert_eq!(SessionImage::capture(&session), before);
    assert_no_working_copy(&session, asset).await;
    assert_eq!(head_bytes(&session).await, before_head);
}
