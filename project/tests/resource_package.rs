#![cfg(not(target_arch = "wasm32"))]

#[path = "support/import_graph.rs"]
mod support;

#[path = "current_project_fixture.rs"]
mod current_project_fixture;

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::{AssetKind, AssetPath};

async fn create(root: &std::path::Path, seed: u128) -> DesktopProjectSession {
    let mut ids = SequenceIdGenerator::new(seed);
    let project = ids.generate();
    let workspace =
        db::ProjectWorkspace::create(root, db::ProjectManifest::new(project, "Package test"))
            .unwrap();
    let storage = DesktopFsStorage::builder()
        .mount(
            StorageScheme::Project,
            workspace.layout().resource_storage_root(),
        )
        .build()
        .unwrap();
    let repository =
        db::ResourceRepository::create(storage, SequenceIdGenerator::new(seed), "Package test")
            .await
            .unwrap();
    drop(repository);
    crate::current_project_fixture::initialize(&root);
    let session = DesktopProjectSession::open(root, ProjectAccessMode::Writable)
        .await
        .unwrap();
    session
        .register_domain_adapter(std::sync::Arc::new(support::TestAdapter {
            package_owner: true,
            ..Default::default()
        }))
        .unwrap();
    session
}

fn root(session: &DesktopProjectSession) -> ProjectEntryRef {
    ProjectEntryRef::Project {
        id: session.current_catalog().project_id,
    }
}

#[test]
fn package_preserves_transitive_pins_blocks_and_single_undo_across_reopen() {
    pollster::block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let source = create(&dir.path().join("source.cell"), 920_000).await;
        let target_path = dir.path().join("target.cell");
        let target = create(&target_path, 930_000).await;
        let context = OperationContext::default();
        let run = source
            .begin_import(ImportBudget::default(), source.revision(), context.clone())
            .await
            .unwrap();
        let block = source
            .stage_import_blob(&run, &[support::BLOCK_BYTE; 8192], context.clone())
            .await
            .unwrap();
        let seal = source.seal_import(&run, context.clone()).await.unwrap();
        let plan = source
            .prepare_import_graph(
                seal,
                support::graph(block),
                root(&source),
                "Initial graph".into(),
                source.revision(),
                context.clone(),
            )
            .await
            .unwrap();
        assert_eq!(
            source.apply_prepared(plan).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        let selected = source
            .current_catalog()
            .asset_by_path(&AssetPath::new("Imported/model.celltest").unwrap())
            .unwrap()
            .id;
        let companions = source
            .resource_package_companions(&[selected], source.revision())
            .unwrap();
        assert_eq!(companions.len(), 1);
        assert_eq!(
            source.current_catalog().assets[&companions[0]].display_name,
            "source"
        );
        assert_eq!(
            source
                .resource_package_companions(&[selected], ProjectRevision::INITIAL)
                .err()
                .unwrap()
                .code(),
            ProjectSessionErrorCode::RevisionConflict
        );
        let package = export_resource_package(
            &source,
            &[ProjectEntryRef::Asset { id: selected }],
            context.clone(),
        )
        .await
        .unwrap();
        assert_eq!(package.asset_count, 4);
        let history = target.history_state();
        let result = import_resource_package(
            &target,
            &package.bytes,
            root(&target),
            target.revision(),
            context.clone(),
        )
        .await
        .unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        assert_eq!(target.history_state().undo_len, history.undo_len + 1);
        let catalog = target.current_catalog();
        assert_eq!(catalog.assets.len(), 4);
        assert_eq!(catalog.dependencies.len(), 3);
        assert_eq!(
            catalog
                .dependencies
                .iter()
                .filter(|edge| edge.pinned_revision.is_some())
                .count(),
            2
        );
        assert!(
            catalog
                .assets
                .keys()
                .all(|id| !source.current_catalog().assets.contains_key(id))
        );
        for edge in &catalog.dependencies {
            if let Some(revision) = edge.pinned_revision {
                assert_eq!(catalog.revisions[&revision].asset_id, edge.target);
            }
        }
        assert_eq!(
            target
                .execute_command(ProjectCommand::Undo, "Undo package")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert!(target.current_catalog().assets.is_empty());
        assert_eq!(
            target
                .execute_command(ProjectCommand::Redo, "Redo package")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        drop(target);
        let reopened = DesktopProjectSession::open(&target_path, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        reopened
            .register_domain_adapter(support::adapter())
            .unwrap();
        let again = export_resource_package(&reopened, &[root(&reopened)], context.clone())
            .await
            .unwrap();
        assert_eq!(again.asset_count, 4);
        assert_eq!(reopened.current_catalog().assets, catalog.assets);
    });
}

#[test]
fn package_roundtrips_large_raw_gaussian_without_domain_adapter_and_rejects_corruption() {
    pollster::block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let source = create(&dir.path().join("source.cell"), 940_000).await;
        let target = create(&dir.path().join("target.cell"), 950_000).await;
        let bytes = vec![37; 8 * 1024 * 1024];
        let result = source
            .execute_command(
                ProjectCommand::ImportFiles {
                    destination: root(&source),
                    files: vec![ProjectImportFile {
                        name: "cloud.ksplat".into(),
                        bytes: bytes.clone(),
                    }],
                },
                "Raw import",
            )
            .unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        let package =
            export_resource_package(&source, &[root(&source)], OperationContext::default())
                .await
                .unwrap();
        if let Ok(path) = std::env::var("CELL_PACKAGE_TEST_OUTPUT") {
            std::fs::write(path, &package.bytes).unwrap();
        }
        let before = target.current_catalog();
        let mut corrupt = package.bytes.clone();
        let last = corrupt.len() - 1;
        corrupt[last] ^= 128;
        assert!(
            import_resource_package(
                &target,
                &corrupt,
                root(&target),
                target.revision(),
                OperationContext::default()
            )
            .await
            .is_err()
        );
        assert_eq!(target.current_catalog(), before);
        let result = import_resource_package(
            &target,
            &package.bytes,
            root(&target),
            target.revision(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        let catalog = target.current_catalog();
        let asset = catalog.assets.values().next().unwrap();
        assert_eq!(asset.kind, AssetKind::Custom("gaussian-splat".into()));
        assert!(target.working_copy(asset.id).is_none());
        let body = ProjectSessionQueryPort::read_resource_blob(
            &target,
            ProjectResourceBlobRequest {
                project: catalog.project_id,
                asset: asset.id,
                revision: asset.current_revision.unwrap(),
                role: "content".into(),
                max_bytes: bytes.len() as u64,
                expected_project_revision: Some(target.revision()),
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
        assert_eq!(body.bytes, bytes);
    });
}

#[test]
fn package_remaps_runtime_self_reference_without_treating_it_as_containment() {
    pollster::block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let source = create(&dir.path().join("source.cell"), 9801000).await;
        let path = dir.path().join("target.cell");
        let target = create(&path, 9802000).await;
        source
            .configure_domain_adapter(std::sync::Arc::new(support::TestAdapter {
                self_reference: true,
                ..Default::default()
            }))
            .unwrap();
        let created = source
            .execute_command(
                ProjectCommand::CreateAsset {
                    parent: root(&source),
                    name: "self.celltest".into(),
                    kind: AssetKind::Material,
                },
                "创建自引用作者资源",
            )
            .unwrap();
        assert_eq!(created.status, ProjectCommandStatus::Applied);
        let package = export_resource_package(&source, &[root(&source)], Default::default())
            .await
            .unwrap();
        assert_eq!(package.asset_count, 1);
        let before = target.history_state();
        let result = import_resource_package(
            &target,
            &package.bytes,
            root(&target),
            target.revision(),
            Default::default(),
        )
        .await
        .unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied);
        assert_eq!(target.history_state().undo_len, before.undo_len + 1);
        let asset = *target.current_catalog().assets.keys().next().unwrap();
        let author = ProjectSessionQueryPort::read_author_document(
            &target,
            ProjectAuthorDocumentRequest {
                project: target.current_catalog().project_id,
                asset,
                expected_project_revision: target.revision(),
                max_bytes: 65536,
            },
            Default::default(),
        )
        .await
        .unwrap();
        let document: support::TestDocument =
            serde_json::from_slice(&author.document.bytes).unwrap();
        assert_eq!(document.asset, Some(asset));
        assert_eq!(document.direct_assets, vec![asset]);
        drop(target);
        let reopened = DesktopProjectSession::open(&path, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        reopened
            .register_domain_adapter(support::adapter())
            .unwrap();
        let again = export_resource_package(&reopened, &[root(&reopened)], Default::default())
            .await
            .unwrap();
        assert_eq!(again.asset_count, 1);
    });
}
