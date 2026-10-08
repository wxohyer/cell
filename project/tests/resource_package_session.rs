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
