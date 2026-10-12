#![cfg(not(target_arch = "wasm32"))]

use std::sync::{Arc, Mutex};

#[path = "current_project_fixture.rs"]
mod current_project_fixture;

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_storage::{
    ByteRange, MemoryStorage, OperationContext, Storage, StorageCapabilities, StorageError,
    StorageMetadata, StorageMutation, StorageScheme, VirtualPath,
};
use db::{
    AssetId, AssetKind, AssetPath, AssetRecord, AssetRevision, AssetRevisionId, BlobId,
    BlobReference, ResourceCatalog,
};

const DOMAIN: &str = "test.author_read";
const INITIAL: &[u8] = b"initial complete author document";
const SAVED: &[u8] = b"saved complete author document";
const DRAFT: &[u8] = b"unsaved complete author document with every field";
const HEAD: &str = ".cell/HEAD.json";

struct AuthorAdapter;
impl ProjectDomainAdapter for AuthorAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        DOMAIN.parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(INITIAL.to_vec())
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        if std::str::from_utf8(bytes).is_err() || bytes.is_empty() {
            Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "invalid test author document",
            ))
        } else {
            Ok(())
        }
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        Ok(ProjectDomainApplyResult {
            bytes: DRAFT.to_vec(),
            diff: Default::default(),
            reverse_diff: Default::default(),
        })
    }
}

fn path(value: &str) -> VirtualPath {
    VirtualPath::new(StorageScheme::Project, value).unwrap()
}
fn object_path(bytes: &[u8]) -> VirtualPath {
    let hex = BlobId::for_bytes(bytes).hex();
    path(&format!(".cell/objects/{}/{hex}", &hex[..2]))
}

enum Injection {
    Grow,
    CancelAfterRead,
    ChangeHead(Vec<u8>),
}

type ReadLog = Arc<Mutex<Vec<(String, Option<u64>)>>>;

/// Uses real storage behavior and injects races exactly at the saved-body read boundary.
#[derive(Clone, Default)]
struct ProbeStorage {
    inner: Arc<MemoryStorage>,
    reads: ReadLog,
    injection: Arc<Mutex<Option<Injection>>>,
}
impl Storage for ProbeStorage {
    fn capabilities(&self, scheme: StorageScheme) -> Result<StorageCapabilities, StorageError> {
        self.inner.capabilities(scheme)
    }
    fn read(
        &self,
        target: &VirtualPath,
        context: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        self.reads
            .lock()
            .unwrap()
            .push((target.path().into(), context.byte_budget));
        let injection = if target == &object_path(SAVED) {
            self.injection.lock().unwrap().take()
        } else {
            None
        };
        match &injection {
            Some(Injection::Grow) => {
                let mut bytes = self.inner.read(target, &OperationContext::default())?;
                bytes.push(b'!');
                self.inner
                    .write_atomic(target, &bytes, &OperationContext::default())?;
            }
            Some(Injection::ChangeHead(bytes)) => {
                self.inner
                    .write_atomic(&path(HEAD), bytes, &OperationContext::default())?;
            }
            _ => {}
        }
        let bytes = self.inner.read(target, context)?;
        if matches!(injection, Some(Injection::CancelAfterRead)) {
            context.cancellation.cancel();
        }
        Ok(bytes)
    }
    fn read_range(
        &self,
        target: &VirtualPath,
        range: ByteRange,
        context: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        self.inner.read_range(target, range, context)
    }
    fn write_atomic(
        &self,
        target: &VirtualPath,
        bytes: &[u8],
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        self.inner.write_atomic(target, bytes, context)
    }
    fn apply_batch_atomic(
        &self,
        mutations: &[StorageMutation],
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        self.inner.apply_batch_atomic(mutations, context)
    }
    fn metadata(&self, target: &VirtualPath) -> Result<StorageMetadata, StorageError> {
        self.inner.metadata(target)
    }
    fn list(&self, directory: &VirtualPath) -> Result<Vec<StorageMetadata>, StorageError> {
        self.inner.list(directory)
    }
    fn copy(
        &self,
        source: &VirtualPath,
        destination: &VirtualPath,
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        self.inner.copy(source, destination, context)
    }
    fn move_path(
        &self,
        source: &VirtualPath,
        destination: &VirtualPath,
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        self.inner.move_path(source, destination, context)
    }
    fn remove(&self, target: &VirtualPath) -> Result<(), StorageError> {
        self.inner.remove(target)
    }
    fn flush(&self, scheme: StorageScheme) -> Result<(), StorageError> {
        self.inner.flush(scheme)
    }
}

struct Fixture {
    session: ProjectResourceSession<ProbeStorage, SequenceIdGenerator>,
    storage: ProbeStorage,
    principal: PrincipalContext,
    stranger: PrincipalContext,
    initial: AssetId,
    saved: AssetId,
    draft: AssetId,
    unsupported: AssetId,
}
impl Fixture {
    async fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(710_000);
        let project = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let stranger = PrincipalContext::new(ids.generate());
        let [initial, saved, draft, unsupported] =
            std::array::from_fn(|_| ids.generate::<AssetId>());
        let mut catalog = ResourceCatalog::new(project, "Author read regression");
        catalog
            .policies
            .insert(PolicyRule::new(
                ids.generate(),
                SubjectSelector::Principal(principal.principal()),
                "asset.view".parse().unwrap(),
                db::project_scope(&catalog).unwrap(),
                Effect::Allow,
            ))
            .unwrap();
        let now = chrono::Utc::now();
        for (asset, name, kind, has_saved) in [
            (initial, "initial.bin", AssetKind::Binary, false),
            (saved, "saved.bin", AssetKind::Binary, true),
            (draft, "draft.bin", AssetKind::Binary, true),
            (unsupported, "unsupported.png", AssetKind::Image, false),
        ] {
            let revision = has_saved.then(|| ids.generate::<AssetRevisionId>());
            catalog.assets.insert(
                asset,
                AssetRecord {
                    id: asset,
                    kind,
                    path: AssetPath::new(name).unwrap(),
                    display_name: name.into(),
                    tags: Default::default(),
                    current_revision: revision,
                    created_at: now,
                    updated_at: now,
                },
            );
            if let Some(id) = revision {
                catalog.revisions.insert(
                    id,
                    AssetRevision {
                        id,
                        asset_id: asset,
                        parent: None,
                        author: principal.principal(),
                        created_at: now,
                        message: "saved fixture".into(),
                        blobs: vec![BlobReference {
                            role: "content".into(),
                            blob: BlobId::for_bytes(SAVED),
                            len: SAVED.len() as u64,
                        }],
                    },
                );
            }
        }
        let storage = ProbeStorage::default();
        storage
            .write_atomic(&object_path(SAVED), SAVED, &OperationContext::default())
            .unwrap();
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        state.working_copies.insert(
            draft,
            ProjectWorkingCopy {
                domain: DOMAIN.into(),
                revision: 7,
                bytes: DRAFT.to_vec().into(),
                dirty: true,
            },
        );
        let mut session = ProjectResourceSession::create(
            storage.clone(),
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(720_000),
            Default::default(),
        )
        .await
        .unwrap();
        session
            .register_domain_adapter(Arc::new(AuthorAdapter))
            .unwrap();
        storage.reads.lock().unwrap().clear();
        Self {
            session,
            storage,
            principal,
            stranger,
            initial,
            saved,
            draft,
            unsupported,
        }
    }
    fn request(&self, asset: AssetId) -> ProjectAuthorDocumentRequest {
        ProjectAuthorDocumentRequest {
            project: self.session.state().catalog.project_id,
            asset,
            expected_project_revision: self.session.revision(),
            max_bytes: 4096,
        }
    }
    fn changed_head(&self) -> Vec<u8> {
        let bytes = self
            .storage
            .inner
            .read(&path(HEAD), &OperationContext::default())
            .unwrap();
        let mut head: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        head["generation"] = serde_json::json!(self.session.revision().value() + 1);
        serde_json::to_vec(&head).unwrap()
    }
}

#[test]
fn complete_initial_saved_and_dirty_documents_preserve_authority_and_publication() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let before = f.session.state().clone();
        let history = f.session.history_state();
        let head = f
            .storage
            .inner
            .read(&path(HEAD), &OperationContext::default())
            .unwrap();
        for (asset, bytes, revision, dirty) in [
            (f.initial, INITIAL, 0, false),
            (f.saved, SAVED, 0, false),
            (f.draft, DRAFT, 7, true),
        ] {
            f.storage.reads.lock().unwrap().clear();
            let mut request = f.request(asset);
            request.max_bytes = bytes.len() as u64;
            let response = f
                .session
                .read_author_document(
                    &f.principal,
                    &request,
                    &OperationContext::default().with_budget(bytes.len() as u64),
                )
                .await
                .unwrap();
            assert_eq!(response.project, request.project);
            assert_eq!(response.project_revision, request.expected_project_revision);
            assert_eq!(response.asset, asset);
            assert_eq!(
                response.saved_revision,
                before.catalog.assets[&asset].current_revision
            );
            assert_eq!(
                response.document,
                ProjectWorkingCopy {
                    domain: DOMAIN.into(),
                    revision,
                    bytes: bytes.to_vec().into(),
                    dirty
                }
            );
            let payloads: Vec<_> = f
                .storage
                .reads
                .lock()
                .unwrap()
                .iter()
                .filter(|(path, _)| path.starts_with(".cell/objects/"))
                .cloned()
                .collect();
            if asset == f.saved {
                assert_eq!(
                    payloads,
                    vec![(object_path(SAVED).path().into(), Some(SAVED.len() as u64))]
                );
            } else {
                assert!(
                    payloads.is_empty(),
                    "initial/draft read must not load the saved body"
                );
            }
            assert_eq!(f.session.state(), &before);
            assert_eq!(f.session.history_state(), history);
            assert_eq!(
                f.storage
                    .inner
                    .read(&path(HEAD), &OperationContext::default())
                    .unwrap(),
                head
            );
        }
        assert_eq!(f.session.state().working_copies.len(), 1);
        assert!(!f.session.state().working_copies.contains_key(&f.initial));
        assert!(!f.session.state().working_copies.contains_key(&f.saved));
    });
}

#[test]
fn budgets_cancellation_permissions_and_identity_reject_without_payload_reads() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let before = f.session.state().clone();
        let history = f.session.history_state();
        for (asset, bytes) in [(f.initial, INITIAL), (f.saved, SAVED), (f.draft, DRAFT)] {
            for smaller_context in [false, true] {
                let mut request = f.request(asset);
                let context = if smaller_context {
                    OperationContext::default().with_budget(bytes.len() as u64 - 1)
                } else {
                    request.max_bytes = bytes.len() as u64 - 1;
                    OperationContext::default()
                };
                let error = f
                    .session
                    .read_author_document(&f.principal, &request, &context)
                    .await
                    .unwrap_err();
                assert_eq!(
                    error.code(),
                    ProjectSessionErrorCode::BudgetExceeded,
                    "{error}"
                );
            }
        }
        let mut ids = SequenceIdGenerator::new(730_000);
        let mut wrong_project = f.request(f.saved);
        wrong_project.project = ids.generate();
        let mut stale = f.request(f.saved);
        stale.expected_project_revision = ProjectRevision::new(f.session.revision().value() + 1);
        let missing = f.request(ids.generate());
        let cancelled = OperationContext::default();
        cancelled.cancellation.cancel();
        for (request, principal, context, expected) in [
            (
                wrong_project,
                &f.principal,
                OperationContext::default(),
                ProjectSessionErrorCode::InvalidTarget,
            ),
            (
                stale,
                &f.principal,
                OperationContext::default(),
                ProjectSessionErrorCode::RevisionConflict,
            ),
            (
                f.request(f.saved),
                &f.principal,
                cancelled,
                ProjectSessionErrorCode::Cancelled,
            ),
            (
                f.request(f.saved),
                &f.stranger,
                OperationContext::default(),
                ProjectSessionErrorCode::PermissionDenied,
            ),
            (
                missing.clone(),
                &f.stranger,
                OperationContext::default(),
                ProjectSessionErrorCode::PermissionDenied,
            ),
            (
                missing,
                &f.principal,
                OperationContext::default(),
                ProjectSessionErrorCode::NotFound,
            ),
            (
                f.request(f.unsupported),
                &f.principal,
                OperationContext::default(),
                ProjectSessionErrorCode::Unsupported,
            ),
        ] {
            let error = f
                .session
                .read_author_document(principal, &request, &context)
                .await
                .unwrap_err();
            assert_eq!(error.code(), expected, "{error}");
        }
        assert!(
            f.storage
                .reads
                .lock()
                .unwrap()
                .iter()
                .all(|(path, _)| !path.starts_with(".cell/objects/"))
        );
        assert_eq!(f.session.state(), &before);
        assert_eq!(f.session.history_state(), history);
    });
}

#[test]
fn saved_document_integrity_and_stale_head_are_checked_before_returning_author_bytes() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let state = f.session.state().clone();
        let history = f.session.history_state();
        for bad_bytes in [vec![b'x'; SAVED.len()], vec![b'x'; SAVED.len() - 1]] {
            f.storage
                .write_atomic(
                    &object_path(SAVED),
                    &bad_bytes,
                    &OperationContext::default(),
                )
                .unwrap();
            let error = f
                .session
                .read_author_document(
                    &f.principal,
                    &f.request(f.saved),
                    &OperationContext::default(),
                )
                .await
                .unwrap_err();
            assert_eq!(
                error.code(),
                ProjectSessionErrorCode::InvalidRequest,
                "{error}"
            );
        }
        f.storage
            .write_atomic(&object_path(SAVED), SAVED, &OperationContext::default())
            .unwrap();
        f.storage
            .write_atomic(&path(HEAD), &f.changed_head(), &OperationContext::default())
            .unwrap();
        f.storage.reads.lock().unwrap().clear();
        let error = f
            .session
            .read_author_document(
                &f.principal,
                &f.request(f.saved),
                &OperationContext::default(),
            )
            .await
            .unwrap_err();
        assert_eq!(
            error.code(),
            ProjectSessionErrorCode::RevisionConflict,
            "{error}"
        );
        assert!(
            f.storage
                .reads
                .lock()
                .unwrap()
                .iter()
                .all(|(path, _)| path == HEAD)
        );
        assert_eq!(f.session.state(), &state);
        assert_eq!(f.session.history_state(), history);
    });
}

#[test]
fn saved_body_races_recheck_allocation_cancel_and_head_after_io() {
    pollster::block_on(async {
        for case in 0..3 {
            let f = Fixture::new().await;
            let state = f.session.state().clone();
            let (injection, expected) = match case {
                0 => (Injection::Grow, ProjectSessionErrorCode::BudgetExceeded),
                1 => (
                    Injection::CancelAfterRead,
                    ProjectSessionErrorCode::Cancelled,
                ),
                _ => (
                    Injection::ChangeHead(f.changed_head()),
                    ProjectSessionErrorCode::RevisionConflict,
                ),
            };
            *f.storage.injection.lock().unwrap() = Some(injection);
            let error = f
                .session
                .read_author_document(
                    &f.principal,
                    &f.request(f.saved),
                    &OperationContext::default(),
                )
                .await
                .unwrap_err();
            assert_eq!(error.code(), expected, "{error}");
            assert_eq!(f.session.state(), &state);
            assert!(!f.session.history_state().can_undo);
            assert!(
                f.storage
                    .reads
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|(path, _)| path.starts_with(".cell/objects/"))
                    .all(|(_, budget)| *budget == Some(SAVED.len() as u64))
            );
        }
    });
}

#[test]
fn managed_read_only_reopen_keeps_saved_and_unsaved_author_revisions_separate() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let state = f.session.state().clone();
        let requests = [f.request(f.initial), f.request(f.saved), f.request(f.draft)];
        let mut reopened = ProjectResourceSession::open(
            f.session.into_storage(),
            ProjectAccessMode::ReadOnly,
            SequenceIdGenerator::new(740_000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(AuthorAdapter))
            .unwrap();
        let history = reopened.history_state();
        for (request, expected_bytes) in requests.into_iter().zip([INITIAL, SAVED, DRAFT]) {
            let response = reopened
                .read_author_document(&f.principal, &request, &OperationContext::default())
                .await
                .unwrap();
            assert_eq!(response.document.bytes.as_slice(), expected_bytes);
            assert_eq!(
                response.saved_revision,
                state.catalog.assets[&request.asset].current_revision
            );
            assert_eq!(response.document.dirty, request.asset == f.draft);
        }
        assert_eq!(reopened.access_mode(), ProjectAccessMode::ReadOnly);
        assert_eq!(reopened.state(), &state);
        assert_eq!(reopened.history_state(), history);
    });
}

#[test]
fn desktop_query_port_reads_actual_edits_save_and_read_only_reopen_without_side_effects() {
    pollster::block_on(async {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("AuthorRead.cell");
        let mut ids = SequenceIdGenerator::new(750_000);
        let project = ids.generate();
        let workspace =
            db::ProjectWorkspace::create(&root, db::ProjectManifest::new(project, "Author read"))
                .unwrap();
        let storage = cell_storage::DesktopFsStorage::builder()
            .mount(
                StorageScheme::Project,
                workspace.layout().resource_storage_root(),
            )
            .build()
            .unwrap();
        let repository = db::ResourceRepository::create(
            storage,
            SequenceIdGenerator::new(750_000),
            "Author read",
        )
        .await
        .unwrap();
        assert_eq!(repository.catalog().project_id, project);
        drop(repository);
        crate::current_project_fixture::initialize(&root);
        let session = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        session
            .register_domain_adapter(Arc::new(AuthorAdapter))
            .unwrap();
        let result = session
            .execute_command(
                ProjectCommand::CreateAsset {
                    parent: ProjectEntryRef::Project { id: project },
                    name: "author.bin".into(),
                    kind: AssetKind::Binary,
                },
                "Create author document",
            )
            .unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        let asset = session
            .current_catalog()
            .asset_by_path(&AssetPath::new("author.bin").unwrap())
            .unwrap()
            .id;
        async fn read(session: &DesktopProjectSession, asset: AssetId) -> ProjectAuthorDocument {
            let catalog = session.current_catalog();
            let history = session.history_state();
            let revision = session.revision();
            let copy = session.working_copy(asset);
            let response = ProjectSessionQueryPort::read_author_document(
                session,
                ProjectAuthorDocumentRequest {
                    project: catalog.project_id,
                    asset,
                    expected_project_revision: revision,
                    max_bytes: 4096,
                },
                OperationContext::default(),
            )
            .await
            .unwrap();
            assert_eq!(response.project_revision, revision);
            assert_eq!(
                response.saved_revision,
                catalog.assets[&asset].current_revision
            );
            assert_eq!(session.current_catalog(), catalog);
            assert_eq!(session.history_state(), history);
            assert_eq!(session.working_copy(asset), copy);
            response
        }
        let initial = read(&session, asset).await;
        assert_eq!(initial.document.bytes.as_slice(), INITIAL);
        assert_eq!(initial.document.revision, 0);
        assert!(!initial.document.dirty);
        assert_eq!(initial.saved_revision, None);
        assert!(session.working_copy(asset).is_none());
        let action = cell_semantics::SemanticActionRequest {
            request_id: ids.generate(),
            target: cell_semantics::SemanticRef::persistent(
                DOMAIN.parse().unwrap(),
                asset.into_raw(),
            ),
            operation: "test.replace".parse().unwrap(),
            arguments: Default::default(),
            expected_revision: None,
            dry_run: false,
        };
        let edited = session
            .execute_command(
                ProjectCommand::ApplySemanticAction {
                    asset,
                    request: action,
                },
                "Edit author document",
            )
            .unwrap();
        assert_eq!(edited.status, ProjectCommandStatus::Applied, "{edited:?}");
        let draft = read(&session, asset).await;
        assert_eq!(draft.document.bytes.as_slice(), DRAFT);
        assert!(draft.document.dirty);
        assert!(draft.document.revision > 0);
        assert_eq!(draft.saved_revision, None);
        let committed = session
            .execute_command(
                ProjectCommand::CommitWorkingCopy {
                    asset,
                    message: "Save author".into(),
                },
                "Save author document",
            )
            .unwrap();
        assert_eq!(
            committed.status,
            ProjectCommandStatus::Applied,
            "{committed:?}"
        );
        let saved = read(&session, asset).await;
        assert_eq!(saved.document.bytes.as_slice(), DRAFT);
        assert!(!saved.document.dirty);
        assert!(saved.saved_revision.is_some());
        let head = std::fs::read(root.join(HEAD)).unwrap();
        drop(session);
        let reopened = DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        reopened
            .register_domain_adapter(Arc::new(AuthorAdapter))
            .unwrap();
        let result = read(&reopened, asset).await;
        assert_eq!(
            result.document.bytes.as_slice(),
            saved.document.bytes.as_slice()
        );
        assert_eq!(result.saved_revision, saved.saved_revision);
        assert!(!result.document.dirty);
        assert_eq!(std::fs::read(root.join(HEAD)).unwrap(), head);
    });
}
