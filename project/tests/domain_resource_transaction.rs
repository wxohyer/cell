#![cfg(not(target_arch = "wasm32"))]
#[path = "support/domain_resource.rs"]
mod support;
use cell_id::IdGeneratorExt;
use cell_project::*;
const ARTIFACT: &str = "/Volumes/App/codex/cell-blueprint-storage-700-20261030/core-domain-transaction-20261101/native";
#[test]
fn native_existing_owner_body_and_exact_dependencies_are_one_recoverable_transaction() {
    pollster::block_on(async {
        if let Some(root) = std::env::var_os("CELL_NEUTRAL_FRESH_PROCESS_ROOT") {
            let root = std::path::PathBuf::from(root);
            let (asset, body, deps): (db::AssetId, support::Body, Vec<db::DependencyEdge>) =
                serde_json::from_slice(
                    &std::fs::read(root.parent().unwrap().join("expected.json")).unwrap(),
                )
                .unwrap();
            let provider = DesktopProjectStoreProvider::with_user_state_root(
                root.parent().unwrap().join("fresh-process-state"),
            );
            provider
                .register_domain_adapters(vec![support::adapter()])
                .unwrap();
            let parent_pid: u32 = std::env::var("CELL_NEUTRAL_PARENT_PID")
                .unwrap()
                .parse()
                .unwrap();
            assert_ne!(parent_pid, std::process::id());
            let session = provider
                .open_project(
                    ProjectLocator::DesktopPath(root),
                    ProjectAccessMode::Writable,
                )
                .await
                .unwrap();
            assert_eq!(session.access_mode().unwrap(), ProjectAccessMode::Writable);
            support::assert_reopened(&session, asset, &body, &deps).await;
            println!("NEUTRAL_FRESH_PROCESS_WRITABLE=true");
            println!("NEUTRAL_FRESH_PROCESS_PID={}", std::process::id());
            return;
        }
        std::fs::create_dir_all(ARTIFACT).unwrap();
        let temporary = tempfile::tempdir_in(ARTIFACT).unwrap();
        let root = temporary.path().join("neutral.cell");
        let provider =
            DesktopProjectStoreProvider::with_user_state_root(temporary.path().join("state"));
        provider
            .register_domain_adapters(vec![support::adapter()])
            .unwrap();
        let session = ProjectLifecycleCommands::trusted_local(&provider)
            .execute(ProjectLifecycleRequest::create(ProjectCreateRequest {
                name: "neutral domain dependency edit".into(),
                locator: Some(ProjectLocator::DesktopPath(root.clone())),
            }))
            .await
            .into_session()
            .unwrap();
        let (asset, body, deps) = support::exercise(&session).await;
        let catalog = session.current_catalog().unwrap();
        let source = body.target.unwrap().0;
        let revision = catalog.assets[&source].current_revision.unwrap();
        let auxiliary = catalog.revisions[&revision]
            .blobs
            .iter()
            .find(|blob| blob.role == "attachment")
            .unwrap();
        let hex = auxiliary.blob.hex();
        let path = root.join(".cell/objects").join(&hex[..2]).join(&hex);
        let original = std::fs::read(&path).unwrap();
        let before = support::read(&session, asset).await;
        let cursor = session.edit_cursor().unwrap();
        let history = session.history_state().unwrap();
        let command = support::action(
            &session,
            asset,
            support::Body {
                value: 6,
                ..body.clone()
            },
            "body.bind",
        )
        .await;
        let mut corrupt = original.clone();
        corrupt[0] ^= 1;
        std::fs::write(&path, corrupt).unwrap();
        let rejected = session
            .accept_session_edit(
                cell_id::SystemIdGenerator.generate(),
                command.clone(),
                "corrupt actual source auxiliary".into(),
                session.current_project_revision().unwrap(),
                cursor,
            )
            .await
            .unwrap();
        std::fs::write(&path, original).unwrap();
        assert_ne!(
            rejected.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{rejected:?}"
        );
        assert_eq!(session.edit_cursor().unwrap(), cursor);
        assert_eq!(session.history_state().unwrap(), history);
        assert_eq!(
            support::read(&session, asset).await.document,
            before.document
        );
        support::edit(&session, command).await;
        support::edit(&session, ProjectCommand::Undo).await;
        // Undo restores the already Saved image. This particular Save is clean;
        // every dirty Save in the shared fixture still requires Applied.
        let restored = support::read(&session, asset).await;
        assert!(!restored.document.dirty);
        assert_eq!(restored.document, before.document);
        let clean_cursor = session.edit_cursor().unwrap();
        let clean_revision = session.current_project_revision().unwrap();
        let clean_history = session.history_state().unwrap();
        let clean_save = session
            .prepare_session_save_scoped_with_history(
                cell_id::SystemIdGenerator.generate(),
                ProjectSessionSaveScope::Project,
                ProjectSessionSaveHistory::Preserve,
                "already Saved after auxiliary recovery Undo".into(),
                clean_revision,
                clean_cursor,
            )
            .await
            .unwrap();
        let clean_saved = session
            .apply_prepared_session_save(clean_save)
            .await
            .unwrap();
        assert_eq!(
            clean_saved.command.status,
            ProjectCommandStatus::Validated,
            "{clean_saved:?}"
        );
        assert!(clean_saved.command.diagnostics.is_empty());
        assert!(clean_saved.command.diff.changes.is_empty());
        assert_eq!(clean_saved.command.revision, clean_revision);
        assert_eq!(session.edit_cursor().unwrap(), clean_cursor);
        assert_eq!(session.history_state().unwrap(), clean_history);
        assert_eq!(
            session.flush_session_recovery().await.unwrap(),
            clean_cursor.seq
        );
        assert!(
            session
                .session_is_fully_published(session.manifest().project_id, clean_cursor)
                .unwrap()
        );
        let saved = session
            .saved_publication_snapshot(session.manifest().project_id, clean_revision)
            .await
            .unwrap();
        for record in saved.catalog.assets.values() {
            let author = support::read(&session, record.id).await;
            assert!(!author.document.dirty);
            let saved = session
                .read_saved_author_document(
                    ProjectSavedAuthorDocumentRequest {
                        project: session.manifest().project_id,
                        asset: record.id,
                        revision: record.current_revision.unwrap(),
                        expected_project_revision: clean_revision,
                        max_bytes: 65536,
                    },
                    cell_storage::OperationContext::default(),
                )
                .await
                .unwrap();
            assert_eq!(
                author.document.bytes.materialize(65536).unwrap(),
                saved.bytes
            );
            assert_eq!(author.references, saved.references);
        }
        println!("NEUTRAL_MULTIROLE_SOURCE_AUX_CORRUPTION_REJECTED=true");
        let cold =
            DesktopProjectStoreProvider::with_user_state_root(temporary.path().join("cold-state"));
        cold.register_domain_adapters(vec![support::adapter()])
            .unwrap();
        let reopened = cold
            .open_project(
                ProjectLocator::DesktopPath(root.clone()),
                ProjectAccessMode::ReadOnly,
            )
            .await
            .unwrap();
        support::assert_reopened(&reopened, asset, &body, &deps).await;
        assert_eq!(
            reopened.edit_cursor().unwrap(),
            session.edit_cursor().unwrap()
        );
        assert_eq!(
            reopened.history_state().unwrap(),
            session.history_state().unwrap()
        );
        drop(reopened);
        std::fs::write(
            temporary.path().join("expected.json"),
            serde_json::to_vec(&(asset, &body, &deps)).unwrap(),
        )
        .unwrap();
        // The Core release contract is checked publication plus release of its
        // only writer handle. Host session_close is outside this provider fixture.
        let closing_cursor = session.edit_cursor().unwrap();
        let closing = session
            .query_session_lifecycle(
                session.manifest().project_id,
                session.current_project_revision().unwrap(),
                closing_cursor,
            )
            .unwrap();
        assert!(closing.fully_published && !closing.unpublished);
        assert!(
            !closing.save_in_flight && !closing.publication_uncertain && !closing.recovery_required
        );
        assert_eq!(closing.recovery_synced, closing_cursor);
        assert!(
            session
                .session_is_fully_published(session.manifest().project_id, closing_cursor)
                .unwrap()
        );
        drop(session);
        drop(provider);
        drop(cold);
        println!("NEUTRAL_CHECKED_WRITER_RELEASED=true");
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "native_existing_owner_body_and_exact_dependencies_are_one_recoverable_transaction",
                "--nocapture",
            ])
            .env("CELL_NEUTRAL_FRESH_PROCESS_ROOT", &root)
            .env("CELL_NEUTRAL_PARENT_PID", std::process::id().to_string())
            .output()
            .unwrap();
        println!(
            "NEUTRAL_PARENT_PID={}\n{}",
            std::process::id(),
            String::from_utf8_lossy(&child.stdout)
        );
        assert!(
            child.status.success(),
            "fresh process failed: {}",
            String::from_utf8_lossy(&child.stderr)
        );
        assert!(String::from_utf8_lossy(&child.stdout).contains("NEUTRAL_FRESH_PROCESS_PID="));
        assert!(
            String::from_utf8_lossy(&child.stdout).contains("NEUTRAL_FRESH_PROCESS_WRITABLE=true")
        );
    });
}
