#![cfg(all(not(target_arch = "wasm32"), feature = "memory-first-authoring"))]

#[path = "current_project_fixture.rs"]
mod current_project_fixture;
#[path = "support/import_graph.rs"]
mod support;

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use cell_semantics::{
    SemanticActionRequest, SemanticName, SemanticPath, SemanticRef, SemanticValue,
};
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::{AssetId, AssetKind};
use std::sync::Arc;

struct TextAdapter;
impl ProjectDomainAdapter for TextAdapter {
    fn domain(&self) -> SemanticName {
        "test.package.other".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(b"old".to_vec())
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        std::str::from_utf8(bytes).map(|_| ()).map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
        })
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
            panic!("missing text value");
        };
        Ok(ProjectDomainApplyResult {
            bytes: value.as_bytes().to_vec(),
            diff: Default::default(),
            reverse_diff: Default::default(),
        })
    }
}

async fn create(root: &std::path::Path, seed: u128) -> DesktopProjectSession {
    let mut ids = SequenceIdGenerator::new(seed);
    let project = ids.generate();
    let workspace =
        db::ProjectWorkspace::create(root, db::ProjectManifest::new(project, "Session package"))
            .unwrap();
    let storage = DesktopFsStorage::builder()
        .mount(
            StorageScheme::Project,
            workspace.layout().resource_storage_root(),
        )
        .build()
        .unwrap();
    drop(
        db::ResourceRepository::create(storage, SequenceIdGenerator::new(seed), "Session package")
            .await
            .unwrap(),
    );
    current_project_fixture::initialize(root);
    let session = DesktopProjectSession::open(root, ProjectAccessMode::Writable)
        .await
        .unwrap();
    session.register_domain_adapter(support::adapter()).unwrap();
    session
        .register_domain_adapter(Arc::new(TextAdapter))
        .unwrap();
    session
}

fn root(session: &DesktopProjectSession) -> ProjectEntryRef {
    ProjectEntryRef::Project {
        id: session.current_catalog().project_id,
    }
}

fn create_asset(session: &DesktopProjectSession, name: &str, kind: AssetKind) -> AssetId {
    let result = session
        .execute_command(
            ProjectCommand::CreateAsset {
                parent: root(session),
                name: name.into(),
                kind,
            },
            "Create fixture",
        )
        .unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
    session
        .current_catalog()
        .assets
        .values()
        .find(|asset| asset.path.as_str() == name)
        .unwrap()
        .id
}

async fn edit(
    session: &DesktopProjectSession,
    ids: &mut SequenceIdGenerator,
    asset: AssetId,
    value: &str,
) -> ProjectSessionEditResult {
    let project = session.current_catalog().project_id;
    let cursor = session.edit_cursor().unwrap();
    let body = session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project,
                asset,
                expected_project_revision: session.revision(),
                max_bytes: 64,
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
    let result = session
        .accept_session_edit(
            ids.generate(),
            ProjectCommand::ApplySemanticAction {
                asset,
                request: SemanticActionRequest {
                    request_id: ids.generate(),
                    target: SemanticRef::document_path(
                        "test.package.other".parse().unwrap(),
                        asset.into_raw(),
                        SemanticPath::new("value").unwrap(),
                    ),
                    operation: "test.set".parse().unwrap(),
                    arguments: [(
                        "test.value".parse().unwrap(),
                        SemanticValue::Text(value.into()),
                    )]
                    .into(),
                    expected_revision: Some(body.document.revision),
                    dry_run: false,
                },
            },
            "Other dirty author".into(),
            session.revision(),
            cursor,
        )
        .await
        .unwrap();
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{:?}",
        result.diagnostics
    );
    result
}

async fn history_move(
    session: &DesktopProjectSession,
    ids: &mut SequenceIdGenerator,
    command: ProjectCommand,
) {
    let result = session
        .accept_session_edit(
            ids.generate(),
            command,
            "Package history".into(),
            session.revision(),
            session.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{:?}",
        result.diagnostics
    );
}

async fn assert_other(
    session: &DesktopProjectSession,
    asset: AssetId,
    expected: &[u8],
    dirty: bool,
) {
    let image = session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: session.current_catalog().project_id,
                asset,
                expected_project_revision: session.revision(),
                max_bytes: 64,
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
    assert_eq!(image.document.bytes.as_slice(), expected);
    assert_eq!(image.document.dirty, dirty);
}

#[test]
fn resource_package_source_evidence_uses_actual_closure_current_metadata_and_original_session() {
    pollster::block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source-evidence.cell");
        let session = create(&path, 26_100_000).await;
        let asset = create_asset(&session, "selected.celltest", AssetKind::Material);
        let unrelated = create_asset(&session, "unrelated.bin", AssetKind::Binary);
        assert_eq!(
            session
                .execute_command(
                    ProjectCommand::ReplaceAssetContent {
                        asset,
                        role: "content".into(),
                        bytes: support::adapter().create_document(asset).unwrap()
                    },
                    "Save selected"
                )
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let original = session
            .read_author_document(
                ProjectAuthorDocumentRequest {
                    project: session.manifest().project_id,
                    asset,
                    expected_project_revision: session.revision(),
                    max_bytes: 2 * 1024 * 1024,
                },
                Default::default(),
            )
            .await
            .unwrap();
        let mut ids = SequenceIdGenerator::new(26_200_000);
        let rename = session
            .accept_session_edit(
                ids.generate(),
                ProjectCommand::RenameEntry {
                    target: ProjectEntryRef::Asset { id: asset },
                    name: "renamed.celltest".into(),
                },
                "Unpublished metadata".into(),
                session.revision(),
                session.edit_cursor().unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(rename.status, ProjectSessionEditStatus::AcceptedInSession);
        let before = (
            session.current_catalog(),
            session.history_state(),
            session.edit_cursor().unwrap(),
            std::fs::read(path.join(".cell/HEAD.json")).unwrap(),
        );
        let selection = [ProjectEntryRef::Asset { id: asset }];
        let author = export_resource_package(&session, &selection, Default::default())
            .await
            .unwrap();
        let saved = export_saved_resource_package(
            &session,
            &selection,
            session.revision(),
            Default::default(),
        )
        .await
        .unwrap();
        assert_eq!(author.source.assets(), &[asset]);
        assert!(!author.source.assets().contains(&unrelated));
        assert_eq!(
            author.source.policy(),
            ResourcePackageSourcePolicy::ConfirmedAuthor
        );
        assert_eq!(
            saved.package.source.policy(),
            ResourcePackageSourcePolicy::Saved
        );
        assert_eq!(saved.package.source.author_cursor(), Some(before.2));
        author.source.verify_current(&session).unwrap();
        author
            .source
            .verify_fresh(&session, &Default::default())
            .await
            .unwrap();
        saved
            .package
            .source
            .verify_fresh(&session, &Default::default())
            .await
            .unwrap();
        let readonly = DesktopProjectSession::open(&path, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        assert_eq!(
            author.source.verify_current(&readonly).unwrap_err().code(),
            ProjectSessionErrorCode::InvalidTarget
        );
        let cancel = OperationContext::default();
        cancel.cancellation.cancel();
        assert_eq!(
            saved
                .package
                .source
                .verify_fresh(&session, &cancel)
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::Cancelled
        );
        assert_eq!(
            (
                session.current_catalog(),
                session.history_state(),
                session.edit_cursor().unwrap(),
                std::fs::read(path.join(".cell/HEAD.json")).unwrap()
            ),
            before
        );
        // The Saved exchange still carries current selection metadata. Importing
        // its actual bytes must preserve the renamed path, never the older Saved path.
        let target = create(&dir.path().join("target-evidence.cell"), 26_300_000).await;
        let (run, plan) = prepare_resource_package_import(
            &target,
            &saved.package.bytes,
            root(&target),
            target.revision(),
            Default::default(),
        )
        .await
        .unwrap();
        assert!(plan.preview().changes.iter().any(|change| matches!(change, ProjectChange::EntryCreated { entry } if entry.relative_path.as_ref().is_some_and(|p| p.as_str().ends_with("renamed.celltest")))));
        target
            .cancel_import(&run, Default::default())
            .await
            .unwrap();
        session
            .accept_session_edit(
                ids.generate(),
                ProjectCommand::RenameEntry {
                    target: ProjectEntryRef::Asset { id: asset },
                    name: "later.celltest".into(),
                },
                "Later metadata".into(),
                session.revision(),
                session.edit_cursor().unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            author.source.verify_current(&session).unwrap_err().code(),
            ProjectSessionErrorCode::RevisionConflict
        );
        assert_eq!(
            original.document.bytes.as_slice(),
            session
                .read_author_document(
                    ProjectAuthorDocumentRequest {
                        project: session.manifest().project_id,
                        asset,
                        expected_project_revision: session.revision(),
                        max_bytes: 2 * 1024 * 1024
                    },
                    Default::default()
                )
                .await
                .unwrap()
                .document
                .bytes
                .as_slice()
        );
    });
}

#[test]
fn resource_package_source_fresh_check_rejects_corrupt_saved_content_without_author_changes() {
    pollster::block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("corrupt-source.cell");
        let session = create(&path, 26_400_000).await;
        let asset = create_asset(&session, "selected.celltest", AssetKind::Material);
        let saved_body = session
            .execute_command(
                ProjectCommand::ReplaceAssetContent {
                    asset,
                    role: "content".into(),
                    bytes: support::adapter().create_document(asset).unwrap(),
                },
                "Save source",
            )
            .unwrap();
        assert_eq!(
            saved_body.status,
            ProjectCommandStatus::Applied,
            "{saved_body:?}"
        );
        let saved = export_saved_resource_package(
            &session,
            &[ProjectEntryRef::Asset { id: asset }],
            session.revision(),
            Default::default(),
        )
        .await
        .unwrap();
        saved
            .package
            .source
            .verify_fresh(&session, &Default::default())
            .await
            .unwrap();
        let hash = saved.versions[0].document;
        let hex = hash.hex();
        let object = path.join(format!(".cell/objects/{}/{hex}", &hex[..2]));
        let before = (
            session.current_catalog(),
            session.history_state(),
            session.edit_cursor().unwrap(),
            std::fs::read(path.join(".cell/HEAD.json")).unwrap(),
        );
        std::fs::write(&object, b"corrupt exact source CAS").unwrap();
        assert!(
            saved
                .package
                .source
                .verify_fresh(&session, &Default::default())
                .await
                .is_err()
        );
        assert_eq!(
            (
                session.current_catalog(),
                session.history_state(),
                session.edit_cursor().unwrap(),
                std::fs::read(path.join(".cell/HEAD.json")).unwrap()
            ),
            before
        );
    });
}

#[test]
fn resource_package_source_fresh_check_accepts_exact_empty_raw_content() {
    pollster::block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("empty-source.cell");
        let session = create(&path, 26_500_000).await;
        let asset = create_asset(&session, "empty.bin", AssetKind::Binary);
        let saved = session
            .execute_command(
                ProjectCommand::ReplaceAssetContent {
                    asset,
                    role: "content".into(),
                    bytes: vec![],
                },
                "Save empty raw source",
            )
            .unwrap();
        assert_eq!(saved.status, ProjectCommandStatus::Applied, "{saved:?}");
        let before = (
            session.current_catalog(),
            session.history_state(),
            session.edit_cursor().unwrap(),
            std::fs::read(path.join(".cell/HEAD.json")).unwrap(),
        );
        let selection = [ProjectEntryRef::Asset { id: asset }];
        let author = export_resource_package(&session, &selection, Default::default())
            .await
            .unwrap();
        let saved = export_saved_resource_package(
            &session,
            &selection,
            session.revision(),
            Default::default(),
        )
        .await
        .unwrap();
        assert_eq!(saved.versions[0].document, db::BlobId::for_bytes(b""));
        assert_eq!(saved.versions[0].document_bytes, 0);
        assert_eq!(saved.versions[0].blobs[0].len, 0);
        author
            .source
            .verify_fresh(&session, &Default::default())
            .await
            .unwrap();
        saved
            .package
            .source
            .verify_fresh(&session, &Default::default())
            .await
            .unwrap();
        assert_eq!(
            (
                session.current_catalog(),
                session.history_state(),
                session.edit_cursor().unwrap(),
                std::fs::read(path.join(".cell/HEAD.json")).unwrap()
            ),
            before
        );
    });
}

#[test]
fn prepared_package_acceptance_keeps_dirty_root_and_original_ids_until_explicit_save_reopen() {
    pollster::block_on(async {
        let temporary = tempfile::Builder::new()
            .prefix("package-session-")
            .tempdir()
            .unwrap();
        let source = create(&temporary.path().join("source.cell"), 24_100_000).await;
        create_asset(&source, "material.celltest", AssetKind::Material);
        let package = export_resource_package(&source, &[root(&source)], Default::default())
            .await
            .unwrap();
        let target_path = temporary.path().join("target.cell");
        let target = create(&target_path, 24_200_000).await;
        let other = create_asset(&target, "other.bin", AssetKind::Binary);
        let mut ids = SequenceIdGenerator::new(24_300_000);
        edit(&target, &mut ids, other, "new").await;
        let before = target.current_catalog();
        let published = target.revision();
        let cursor = target.edit_cursor().unwrap();
        let history = target.history_state();
        let head = std::fs::read(target_path.join(".cell/HEAD.json")).unwrap();
        let (_run, prepared) = prepare_resource_package_import(
            &target,
            &package.bytes,
            root(&target),
            published,
            Default::default(),
        )
        .await
        .unwrap();
        let reviewed = prepared.preview().clone();
        assert_eq!(reviewed.imported_assets.len(), 1);
        assert_eq!(target.current_catalog(), before);
        assert_eq!(target.edit_cursor().unwrap(), cursor);
        assert_eq!(target.history_state(), history);
        let accepted = target
            .accept_prepared_session_edit(prepared, cursor)
            .await
            .unwrap();
        assert_eq!(
            accepted.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            accepted.diagnostics
        );
        assert_eq!(accepted.command_id, reviewed.command_id);
        assert_eq!(accepted.changes, reviewed.changes);
        assert_eq!(accepted.from, cursor);
        assert_eq!(accepted.to.seq, cursor.seq + 1);
        assert_eq!(accepted.published_revision, published);
        assert_eq!(accepted.history.undo_len, history.undo_len + 1);
        assert_eq!(target.revision(), published);
        assert_eq!(
            std::fs::read(target_path.join(".cell/HEAD.json")).unwrap(),
            head
        );
        assert_other(&target, other, b"new", true).await;
        assert_eq!(
            target.current_catalog().assets[&other].current_revision,
            before.assets[&other].current_revision
        );
        for identity in reviewed.imported_assets.values() {
            assert_eq!(
                target.current_catalog().assets[&identity.asset].current_revision,
                identity.revision
            );
            assert!(
                !source
                    .current_catalog()
                    .assets
                    .contains_key(&identity.asset)
            );
        }
        history_move(&target, &mut ids, ProjectCommand::Undo).await;
        assert_eq!(target.current_catalog().assets, before.assets);
        assert_other(&target, other, b"new", true).await;
        history_move(&target, &mut ids, ProjectCommand::Redo).await;
        for identity in reviewed.imported_assets.values() {
            assert_eq!(
                target.current_catalog().assets[&identity.asset].current_revision,
                identity.revision
            );
        }
        assert_eq!(target.history_state().undo_len, history.undo_len + 1);
        assert_eq!(
            std::fs::read(target_path.join(".cell/HEAD.json")).unwrap(),
            head
        );
        let cursor = target.edit_cursor().unwrap();
        let saved = target
            .save_all_session_edits(
                ids.generate(),
                "Save package and author".into(),
                published,
                cursor,
            )
            .await
            .unwrap();
        assert_eq!(
            saved.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            saved.command.diagnostics
        );
        assert_eq!(saved.saved_through, cursor);
        assert_other(&target, other, b"new", false).await;
        let saved_catalog = target.current_catalog();
        drop(target);
        let reopened = DesktopProjectSession::open(&target_path, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        reopened
            .register_domain_adapter(support::adapter())
            .unwrap();
        reopened
            .register_domain_adapter(Arc::new(TextAdapter))
            .unwrap();
        assert_eq!(reopened.current_catalog(), saved_catalog);
        assert_other(&reopened, other, b"new", false).await;
    });
}

#[test]
fn prepared_package_rejects_stale_author_cursor_without_losing_newer_dirty_edits() {
    pollster::block_on(async {
        let temporary = tempfile::Builder::new()
            .prefix("package-stale-")
            .tempdir()
            .unwrap();
        let source = create(&temporary.path().join("source.cell"), 24_400_000).await;
        create_asset(&source, "material.celltest", AssetKind::Material);
        let package = export_resource_package(&source, &[root(&source)], Default::default())
            .await
            .unwrap();
        let target_path = temporary.path().join("target.cell");
        let target = create(&target_path, 24_500_000).await;
        let other = create_asset(&target, "other.bin", AssetKind::Binary);
        let mut ids = SequenceIdGenerator::new(24_600_000);
        edit(&target, &mut ids, other, "first").await;
        let stale = target.edit_cursor().unwrap();
        let published = target.revision();
        let (run, prepared) = prepare_resource_package_import(
            &target,
            &package.bytes,
            root(&target),
            published,
            Default::default(),
        )
        .await
        .unwrap();
        edit(&target, &mut ids, other, "newer").await;
        let before = target.current_catalog();
        let cursor = target.edit_cursor().unwrap();
        let history = target.history_state();
        let head = std::fs::read(target_path.join(".cell/HEAD.json")).unwrap();
        let result = target
            .accept_prepared_session_edit(prepared, stale)
            .await
            .unwrap();
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::Conflict,
            "{:?}",
            result.diagnostics
        );
        assert!(
            result
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == ProjectErrorCode::RevisionConflict)
        );
        assert_eq!(target.current_catalog(), before);
        assert_eq!(target.edit_cursor().unwrap(), cursor);
        assert_eq!(target.history_state(), history);
        assert_eq!(target.revision(), published);
        assert_eq!(
            std::fs::read(target_path.join(".cell/HEAD.json")).unwrap(),
            head
        );
        assert_other(&target, other, b"newer", true).await;
        target
            .cancel_import(&run, OperationContext::default())
            .await
            .unwrap();
    });
}

#[derive(Clone, Debug, PartialEq)]
enum ExportReadInput {
    Empty,
    Source(db::ProjectId, ProjectRevision, Option<ProjectEditCursor>),
    Author(ProjectAuthorDocumentRequest),
    Saved(ProjectSavedAuthorDocumentRequest),
    Blob(ProjectResourceBlobRequest),
    Assets(db::ProjectId, Vec<AssetId>, ProjectRevision),
    Companions(Vec<AssetId>, ProjectRevision),
}
enum ExportReadFailure {
    OncePerPort,
    Always(&'static str),
    Reject(&'static str, ProjectSessionErrorCode),
    Cancel(&'static str),
}
struct ExportReadProbe<'a> {
    session: &'a DesktopProjectSession,
    failure: ExportReadFailure,
    reads: std::sync::Mutex<std::collections::BTreeMap<&'static str, Vec<ExportReadInput>>>,
}
impl ExportReadProbe<'_> {
    fn gate(
        &self,
        operation: &'static str,
        input: ExportReadInput,
        context: Option<&OperationContext>,
    ) -> Result<(), ProjectSessionPortError> {
        let mut reads = self.reads.lock().unwrap();
        let calls = reads.entry(operation).or_default();
        calls.push(input);
        let code = match &self.failure {
            ExportReadFailure::OncePerPort if calls.len() == 1 => {
                Some(ProjectSessionErrorCode::Busy)
            }
            ExportReadFailure::Always(target) if *target == operation => {
                Some(ProjectSessionErrorCode::Busy)
            }
            ExportReadFailure::Reject(target, code) if *target == operation => Some(*code),
            ExportReadFailure::Cancel(target) if *target == operation => {
                context.unwrap().cancellation.cancel();
                Some(ProjectSessionErrorCode::Busy)
            }
            _ => None,
        };
        match code {
            Some(code) => Err(ProjectSessionPortError::new(
                code,
                operation,
                "controlled immutable-reader contention",
            )),
            None => Ok(()),
        }
    }
}
impl ProjectSessionQueryPort for ExportReadProbe<'_> {
    fn manifest(&self) -> &db::ProjectManifest {
        self.session.manifest()
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        self.gate("snapshot", ExportReadInput::Empty, None)?;
        Ok(self.session.current_explorer_snapshot())
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        self.gate("catalog", ExportReadInput::Empty, None)?;
        Ok(self.session.current_catalog())
    }
    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        Ok(self.session.history_state())
    }
    fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError> {
        self.gate("cursor", ExportReadInput::Empty, None)?;
        ProjectSessionQueryPort::author_cursor(self.session)
    }
    fn capture_resource_package_source(
        &self,
        project: db::ProjectId,
        revision: ProjectRevision,
        cursor: Option<ProjectEditCursor>,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ResourcePackageSourceHead> {
        Box::pin(async move {
            self.gate(
                "capture",
                ExportReadInput::Source(project, revision, cursor),
                Some(&context),
            )?;
            self.session
                .capture_resource_package_source(project, revision, cursor, context)
                .await
        })
    }
    fn verify_resource_package_source(
        &self,
        source: &ResourcePackageSourceEvidence,
    ) -> Result<(), ProjectSessionPortError> {
        self.gate(
            "verify",
            ExportReadInput::Source(
                source.project(),
                source.project_revision(),
                source.author_cursor(),
            ),
            None,
        )?;
        self.session.verify_resource_package_source(source)
    }
    fn authorize_asset_views(
        &self,
        project: db::ProjectId,
        assets: &[AssetId],
        revision: ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        self.gate(
            "authorize",
            ExportReadInput::Assets(project, assets.to_vec(), revision),
            None,
        )?;
        self.session
            .authorize_asset_views(project, assets, revision)
    }
    fn resource_package_companions(
        &self,
        assets: &[AssetId],
        revision: ProjectRevision,
    ) -> Result<Vec<AssetId>, ProjectSessionPortError> {
        self.gate(
            "companions",
            ExportReadInput::Companions(assets.to_vec(), revision),
            None,
        )?;
        self.session.resource_package_companions(assets, revision)
    }
    fn read_author_document(
        &self,
        request: ProjectAuthorDocumentRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
        Box::pin(async move {
            self.gate(
                "author",
                ExportReadInput::Author(request.clone()),
                Some(&context),
            )?;
            self.session.read_author_document(request, context).await
        })
    }
    fn read_saved_author_document(
        &self,
        request: ProjectSavedAuthorDocumentRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectSavedAuthorDocument> {
        Box::pin(async move {
            self.gate(
                "saved",
                ExportReadInput::Saved(request.clone()),
                Some(&context),
            )?;
            self.session
                .read_saved_author_document(request, context)
                .await
        })
    }
    fn read_resource_blob(
        &self,
        request: ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        Box::pin(async move {
            self.gate(
                "blob",
                ExportReadInput::Blob(request.clone()),
                Some(&context),
            )?;
            self.session.read_resource_blob(request, context).await
        })
    }
}
impl ProjectSessionAdapterPort for ExportReadProbe<'_> {
    fn register_domain_adapter(
        &self,
        _: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        panic!("an immutable export must not register adapters")
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        Ok(self.session.registered_domain_adapter_count())
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        self.session.registered_domain_names()
    }
}
impl ProjectSessionCommandPort for ExportReadProbe<'_> {
    fn execute_command<'a>(
        &'a self,
        _: ProjectCommand,
        _: String,
    ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
        panic!("an immutable export must not execute author Commands")
    }
}
impl ProjectSessionExternalPort for ExportReadProbe<'_> {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        panic!("an immutable export must not reload or replace original authority")
    }
}

#[test]
fn resource_package_export_busy_reads_keep_exact_inputs_and_do_not_retry_source_failures() {
    pollster::block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("export-contention.cell");
        let session = create(&path, 29_700_000).await;
        let asset = create_asset(&session, "selected.celltest", AssetKind::Material);
        let raw = create_asset(&session, "selected.bin", AssetKind::Binary);
        for (asset, bytes) in [
            (asset, support::adapter().create_document(asset).unwrap()),
            (raw, b"complete raw immutable content".to_vec()),
        ] {
            assert_eq!(
                session
                    .execute_command(
                        ProjectCommand::ReplaceAssetContent {
                            asset,
                            role: "content".into(),
                            bytes,
                        },
                        "Save exact export fixture"
                    )
                    .unwrap()
                    .status,
                ProjectCommandStatus::Applied
            );
        }
        let selection = [root(&session)];
        let before = (
            session.current_catalog(),
            session.history_state(),
            session.edit_cursor().unwrap(),
            std::fs::read(path.join(".cell/HEAD.json")).unwrap(),
        );
        for saved in [false, true] {
            let baseline = if saved {
                export_saved_resource_package(
                    &session,
                    &selection,
                    session.revision(),
                    Default::default(),
                )
                .await
                .unwrap()
                .package
            } else {
                export_resource_package(&session, &selection, Default::default())
                    .await
                    .unwrap()
            };
            let probe = ExportReadProbe {
                session: &session,
                failure: ExportReadFailure::OncePerPort,
                reads: Default::default(),
            };
            let package = if saved {
                export_saved_resource_package(
                    &probe,
                    &selection,
                    session.revision(),
                    Default::default(),
                )
                .await
                .unwrap()
                .package
            } else {
                export_resource_package(&probe, &selection, Default::default())
                    .await
                    .unwrap()
            };
            assert_eq!(
                package.bytes, baseline.bytes,
                "all full bodies/roles/pins/metadata remain the same original package"
            );
            assert_eq!(package.asset_count, 2);
            assert_eq!(package.source.assets(), baseline.source.assets());
            assert_eq!(
                package.source.author_cursor(),
                baseline.source.author_cursor()
            );
            assert_eq!(
                package.source.project_revision(),
                baseline.source.project_revision()
            );
            let reads = probe.reads.lock().unwrap();
            for key in [
                "cursor",
                "snapshot",
                "catalog",
                "capture",
                "blob",
                "saved",
                "companions",
                "verify",
            ] {
                let calls = &reads[key];
                assert!(calls.len() >= 2, "{key} must survive one Busy");
                assert_eq!(
                    calls[0], calls[1],
                    "{key} must retry the SAME exact read, not recapture or use latest"
                );
            }
            let key = if saved { "authorize" } else { "author" };
            assert_eq!(reads[key][0], reads[key][1]);
        }
        for (failure, expected, calls) in [
            (
                ExportReadFailure::Always("saved"),
                ProjectSessionErrorCode::Busy,
                9,
            ),
            (
                ExportReadFailure::Reject("saved", ProjectSessionErrorCode::RevisionConflict),
                ProjectSessionErrorCode::RevisionConflict,
                1,
            ),
            (
                ExportReadFailure::Reject("saved", ProjectSessionErrorCode::PermissionDenied),
                ProjectSessionErrorCode::PermissionDenied,
                1,
            ),
            (
                ExportReadFailure::Cancel("saved"),
                ProjectSessionErrorCode::Cancelled,
                1,
            ),
        ] {
            let probe = ExportReadProbe {
                session: &session,
                failure,
                reads: Default::default(),
            };
            let result =
                export_resource_package(&probe, &selection, OperationContext::default()).await;
            assert_eq!(
                result
                    .err()
                    .expect("failed read cannot return export bytes or an output candidate")
                    .code(),
                expected
            );
            assert_eq!(probe.reads.lock().unwrap()["saved"].len(), calls);
        }
        assert_eq!(
            (
                session.current_catalog(),
                session.history_state(),
                session.edit_cursor().unwrap(),
                std::fs::read(path.join(".cell/HEAD.json")).unwrap()
            ),
            before,
            "Busy, rejection and cancellation must preserve complete original authority"
        );
    });
}
