#![cfg(not(target_arch = "wasm32"))]

#[path = "support/import_graph.rs"]
mod graph_support;

#[path = "current_project_fixture.rs"]
mod current_project_fixture;

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    DesktopProjectSession, ImportBudget, ProjectAccessMode, ProjectCommand, ProjectCommandStatus,
    ProjectEntryRef, ProjectExternalChangeState, ProjectSessionCommandPort,
    ProjectSessionErrorCode,
};
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::{ProjectManifest, ProjectWorkspace, ResourceRepository};

fn fixture() -> (tempfile::TempDir, std::path::PathBuf) {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("Import.cell");
    let mut ids = SequenceIdGenerator::default();
    let project = ids.generate();
    let workspace =
        ProjectWorkspace::create(&root, ProjectManifest::new(project, "Import")).unwrap();
    let storage = DesktopFsStorage::builder()
        .mount(
            StorageScheme::Project,
            workspace.layout().resource_storage_root(),
        )
        .build()
        .unwrap();
    let repository = pollster::block_on(ResourceRepository::create(
        storage,
        SequenceIdGenerator::default(),
        "Import",
    ))
    .unwrap();
    assert_eq!(repository.catalog().project_id, project);
    crate::current_project_fixture::initialize(&root);
    (temporary, root)
}

#[test]
fn desktop_graph_publishes_once_undoes_redoes_and_reopens_with_all_roles() {
    pollster::block_on(async {
        let (_temporary, root) = fixture();
        crate::current_project_fixture::initialize(&root);
        let session = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        session
            .register_domain_adapter(graph_support::adapter())
            .unwrap();
        let context = OperationContext::default();
        let revision = session.revision();
        let run = session
            .begin_import(ImportBudget::default(), revision, context.clone())
            .await
            .unwrap();
        let bytes = vec![graph_support::BLOCK_BYTE; 3 * 1024 * 1024];
        let blob = session
            .stage_import_blob(&run, &bytes, context.clone())
            .await
            .unwrap();
        let seal = session.seal_import(&run, context.clone()).await.unwrap();
        let plan = session
            .prepare_import_graph(
                seal,
                graph_support::graph(blob),
                ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                "Import graph".into(),
                revision,
                context,
            )
            .await
            .unwrap();
        let preview = plan.preview().clone();
        assert_eq!(preview.imported_assets.len(), 4);
        assert_eq!(session.revision(), revision);
        assert!(session.current_catalog().assets.is_empty());
        let result = session.apply_prepared(plan).await.unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        assert_eq!(result.diff.changes, preview.changes);
        assert_eq!(session.revision().value(), revision.value() + 1);
        assert_eq!(
            session.poll_external_changes().unwrap(),
            ProjectExternalChangeState::Unchanged
        );
        let catalog = session.current_catalog();
        assert_eq!(catalog.dependencies.len(), 3);
        assert_eq!(catalog.assets.len(), 4);
        assert_eq!(
            session
                .execute_command(ProjectCommand::Undo, "Undo import")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert!(session.current_catalog().assets.is_empty());
        assert_eq!(
            session
                .execute_command(ProjectCommand::Redo, "Redo import")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(
            session.poll_external_changes().unwrap(),
            ProjectExternalChangeState::Unchanged
        );
        drop(session);
        let reopened = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert_eq!(reopened.current_catalog().assets, catalog.assets);
        assert_eq!(reopened.current_catalog().revisions, catalog.revisions);
        assert_eq!(
            reopened.current_catalog().dependencies,
            catalog.dependencies
        );
        for asset in catalog.assets.values() {
            for block in &catalog.revisions[&asset.current_revision.unwrap()].blobs {
                let hex = block.blob.hex();
                let data =
                    std::fs::read(root.join(format!(".cell/objects/{}/{hex}", &hex[..2]))).unwrap();
                assert_eq!(data.len() as u64, block.len);
                assert_eq!(db::BlobId::for_bytes(&data), block.blob);
            }
        }
    });
}

#[test]
fn desktop_cancel_after_prepare_and_another_session_reject_the_token() {
    pollster::block_on(async {
        let (_temporary, root) = fixture();
        let session = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        session
            .register_domain_adapter(graph_support::adapter())
            .unwrap();
        let context = OperationContext::default();
        let destination = ProjectEntryRef::Project {
            id: session.manifest().project_id,
        };
        {
            let run = session
                .begin_import(ImportBudget::default(), session.revision(), context.clone())
                .await
                .unwrap();
            let blob = session
                .stage_import_blob(&run, &[graph_support::BLOCK_BYTE; 16], context.clone())
                .await
                .unwrap();
            let seal = session.seal_import(&run, context.clone()).await.unwrap();
            let plan = session
                .prepare_import_graph(
                    seal,
                    graph_support::graph(blob),
                    destination.clone(),
                    "Prepared import".into(),
                    session.revision(),
                    context.clone(),
                )
                .await
                .unwrap();
            session.cancel_import(&run, context.clone()).await.unwrap();
            assert_ne!(
                session.apply_prepared(plan).await.unwrap().status,
                ProjectCommandStatus::Applied
            );
            assert!(session.current_catalog().assets.is_empty());
        }
        let run = session
            .begin_import(ImportBudget::default(), session.revision(), context.clone())
            .await
            .unwrap();
        let blob = session
            .stage_import_blob(&run, &[graph_support::BLOCK_BYTE; 16], context.clone())
            .await
            .unwrap();
        let seal = session.seal_import(&run, context.clone()).await.unwrap();
        let plan = session
            .prepare_import_graph(
                seal,
                graph_support::graph(blob),
                destination,
                "Foreign import".into(),
                session.revision(),
                context.clone(),
            )
            .await
            .unwrap();
        let revision = session.revision();
        drop(session);
        let other = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        other
            .register_domain_adapter(graph_support::adapter())
            .unwrap();
        assert!(
            !matches!(other.apply_prepared(plan).await, Ok(result) if result.status == ProjectCommandStatus::Applied)
        );
        assert_eq!(other.revision(), revision);
        assert!(other.current_catalog().assets.is_empty());
    });
}

#[test]
fn desktop_import_errors_keep_the_session_usable_and_cancel_survives_external_changes() {
    pollster::block_on(async {
        let (_temporary, root) = fixture();
        let session = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        let context = OperationContext::default();
        let cancelled = OperationContext::default();
        cancelled.cancellation.cancel();
        let error = session
            .begin_import(ImportBudget::default(), session.revision(), cancelled)
            .await;
        assert_eq!(
            error.err().unwrap().code(),
            ProjectSessionErrorCode::Cancelled
        );
        let run = session
            .begin_import(ImportBudget::default(), session.revision(), context.clone())
            .await
            .unwrap();
        let error = session
            .stage_import_blob(&run, &[7; 16], context.clone().with_budget(8))
            .await;
        assert_eq!(
            error.err().unwrap().code(),
            ProjectSessionErrorCode::BudgetExceeded
        );
        session
            .stage_import_blob(&run, &[7; 16], context.clone())
            .await
            .unwrap();
        assert_eq!(
            session.poll_external_changes().unwrap(),
            ProjectExternalChangeState::Unchanged
        );
        std::fs::create_dir_all(root.join("Content")).unwrap();
        std::fs::write(
            root.join("Content/external.txt"),
            b"keep this external input",
        )
        .unwrap();
        assert_ne!(
            session.poll_external_changes().unwrap(),
            ProjectExternalChangeState::Unchanged
        );
        assert!(session.seal_import(&run, context.clone()).await.is_err());
        session.cancel_import(&run, context.clone()).await.unwrap();
        assert_eq!(
            std::fs::read(root.join("Content/external.txt")).unwrap(),
            b"keep this external input"
        );
        drop(session);
        let read_only = DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        assert_eq!(
            read_only
                .begin_import(ImportBudget::default(), read_only.revision(), context)
                .await
                .err()
                .unwrap()
                .code(),
            ProjectSessionErrorCode::ReadOnly
        );
    });
}

/// Run the test binary under the platform RSS sampler; opt-in to avoid large CI fixtures.
#[test]
#[ignore = "explicit native import working-set measurement"]
fn native_import_graph_working_set_profile() {
    pollster::block_on(async {
        let chunks: usize = std::env::var("CELL_IMPORT_PROFILE_CHUNKS")
            .unwrap_or_else(|_| "64".into())
            .parse()
            .unwrap();
        assert!((1..=128).contains(&chunks));
        let (_temporary, root) = fixture();
        let session = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        session
            .register_domain_adapter(graph_support::adapter())
            .unwrap();
        let context = OperationContext::default();
        let revision = session.revision();
        let started = std::time::Instant::now();
        let run = session
            .begin_import(ImportBudget::default(), revision, context.clone())
            .await
            .unwrap();
        let mut bytes = vec![graph_support::BLOCK_BYTE; 4 * 1024 * 1024];
        let mut graph = cell_project::ImportCandidateGraph::default();
        for index in 0..chunks {
            // Distinct sizes provide unique hashes without allocating another payload buffer.
            bytes.truncate(4 * 1024 * 1024 - index);
            let blob = session
                .stage_import_blob(&run, &bytes, context.clone())
                .await
                .unwrap();
            for mut node in graph_support::graph(blob).assets {
                node.key = graph_support::key(&format!("{index}/{}", node.key.as_str()));
                node.path =
                    db::AssetPath::new(format!("Group{index}/{}", node.path.as_str())).unwrap();
                for target in node.bindings.values_mut() {
                    if let cell_project::ImportAssetTarget::Candidate { key, .. } = target {
                        *key = graph_support::key(&format!("{index}/{}", key.as_str()));
                    }
                }
                graph.assets.push(node);
            }
        }
        drop(bytes);
        let stage_ms = started.elapsed().as_millis();
        let seal = session.seal_import(&run, context.clone()).await.unwrap();
        let stats = seal.stats();
        let seal_ms = started.elapsed().as_millis() - stage_ms;
        let plan = session
            .prepare_import_graph(
                seal,
                graph,
                ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                "Measured graph".into(),
                revision,
                context,
            )
            .await
            .unwrap();
        let preview_bytes = serde_json::to_vec(plan.preview()).unwrap().len();
        let prepare_ms = started.elapsed().as_millis() - stage_ms - seal_ms;
        let result = session.apply_prepared(plan).await.unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        let publish_ms = started.elapsed().as_millis() - stage_ms - seal_ms - prepare_ms;
        assert_eq!(session.history_state().undo_len, 1);
        assert_eq!(session.current_catalog().assets.len(), chunks * 4);
        assert_eq!(
            session
                .execute_command(ProjectCommand::Undo, "Undo measured graph")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(
            session
                .execute_command(ProjectCommand::Redo, "Redo measured graph")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let undo_redo_ms =
            started.elapsed().as_millis() - stage_ms - seal_ms - prepare_ms - publish_ms;
        drop(session);
        let reopened = DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        assert_eq!(reopened.current_catalog().assets.len(), chunks * 4);
        println!(
            "{}",
            serde_json::json!({"chunks": chunks, "stats": stats, "preview_bytes": preview_bytes,
            "stage_ms": stage_ms, "seal_ms": seal_ms, "prepare_ms": prepare_ms, "publish_ms": publish_ms,
            "undo_redo_ms": undo_redo_ms, "total_ms": started.elapsed().as_millis(),
            "scope": "native synthetic domain graph staging, preparation, publication, undo/redo and reopen; no source decoder or GPU"})
        );
    });
}
