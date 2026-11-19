//! Bounded QA client of the public Project Session ports used by the editor CLI.
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_storage::OperationContext;
use serde_json::{Value, json};
use std::{
    io::{BufRead, Write},
    path::PathBuf,
    sync::Arc,
};

const MAX_BODY: usize = 8 << 20;

async fn request(session: &ProjectSessionHandle, input: Value) -> Value {
    let project = session.manifest().project_id;
    let revision = session.current_project_revision().unwrap();
    let cursor = session.edit_cursor().unwrap();
    let history = session.history_state().unwrap();
    match input["op"].as_str().unwrap() {
        "state" => {
            json!({"project":project, "revision":revision, "cursor":cursor, "history":history})
        }
        "command" => {
            assert_eq!(json!(cursor.seq), input["sequence"]);
            assert_eq!(json!(revision), input["revision"]);
            let command: ProjectCommand = serde_json::from_value(input["command"].clone()).unwrap();
            let id = SystemIdGenerator.generate();
            json!(
                session
                    .accept_session_edit(
                        id,
                        command,
                        input["label"].as_str().unwrap().into(),
                        revision,
                        cursor
                    )
                    .await
                    .unwrap()
            )
        }
        "flush" => {
            let synced = session.flush_session_recovery().await.unwrap();
            assert_eq!(synced, cursor.seq);
            assert_eq!(session.edit_cursor().unwrap(), cursor);
            assert_eq!(session.current_project_revision().unwrap(), revision);
            assert_eq!(session.history_state().unwrap(), history);
            json!({"recovery_synced":synced, "cursor":cursor, "revision":revision, "history":history})
        }
        "save" => {
            assert_eq!(json!(cursor.seq), input["sequence"]);
            assert_eq!(json!(revision), input["revision"]);
            let save = session
                .prepare_session_save_scoped_with_history(
                    SystemIdGenerator.generate(),
                    ProjectSessionSaveScope::Project,
                    ProjectSessionSaveHistory::Preserve,
                    format!("保存阶段 {}", input["phase"].as_str().unwrap()),
                    revision,
                    cursor,
                )
                .await
                .unwrap();
            let result = session.apply_prepared_session_save(save).await.unwrap();
            assert_eq!(result.saved_through, cursor);
            assert_eq!(session.edit_cursor().unwrap(), cursor);
            assert_eq!(session.history_state().unwrap(), history);
            json!(result)
        }
        "document" => {
            let catalog = session.current_catalog().unwrap();
            assert_eq!(catalog.assets.len(), 1);
            let (asset, _) = catalog.assets.iter().next().unwrap();
            let author = session
                .read_author_document(
                    ProjectAuthorDocumentRequest {
                        project,
                        asset: *asset,
                        expected_project_revision: revision,
                        max_bytes: MAX_BODY as u64,
                    },
                    OperationContext::default(),
                )
                .await
                .unwrap();
            let author_bytes = author.document.bytes.materialize(MAX_BODY).unwrap();
            let body: Value = serde_json::from_slice(author_bytes).unwrap();
            let state = json!({"project":project, "asset":asset, "revision":revision, "cursor":cursor,
                "history":history, "dirty":author.document.dirty,"document_revision":author.document.revision,
                "author_hash":db::BlobId::for_bytes(author_bytes), "author":body});
            if input["include_saved"] != true {
                return state;
            }
            let publication = session
                .saved_publication_snapshot(project, revision)
                .await
                .unwrap();
            assert_eq!(publication.entrypoints.get("main"), Some(asset));
            let saved_revision = author.saved_revision.unwrap();
            let saved = session
                .read_saved_author_document(
                    ProjectSavedAuthorDocumentRequest {
                        project,
                        asset: *asset,
                        revision: saved_revision,
                        expected_project_revision: revision,
                        max_bytes: MAX_BODY as u64,
                    },
                    OperationContext::default(),
                )
                .await
                .unwrap();
            json!({"state":state, "main":asset, "saved_revision":saved_revision,
                "saved_hash":saved.hash, "saved_references":saved.references,
                "saved":serde_json::from_slice::<Value>(&saved.bytes).unwrap()})
        }
        _ => panic!("unsupported course QA request"),
    }
}

fn main() {
    let mut args = std::env::args_os().skip(1);
    let root = PathBuf::from(args.next().unwrap());
    let user_state = PathBuf::from(args.next().unwrap());
    let access = match args.next().unwrap().to_str().unwrap() {
        "read" => ProjectAccessMode::ReadOnly,
        "write" => ProjectAccessMode::Writable,
        _ => panic!("expected read or write"),
    };
    assert!(args.next().is_none());
    let provider: ProjectStoreProviderHandle = Arc::new(
        DesktopProjectStoreProvider::with_user_state_root(user_state),
    );
    provider
        .register_domain_adapters(vec![
            Arc::new(ui_editor::UiProjectAdapter::new()),
            Arc::new(blueprint_editor::BlueprintProjectAdapter::new()),
        ])
        .unwrap();
    let session =
        pollster::block_on(provider.open_project(ProjectLocator::DesktopPath(root), access))
            .unwrap();
    let mut stdout = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let input: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let reply = pollster::block_on(request(&session, input));
        writeln!(stdout, "{reply}").unwrap();
        stdout.flush().unwrap();
    }
    let close = std::time::Instant::now();
    drop(session);
    drop(provider);
    let maintenance = std::time::Instant::now();
    finish_idle_project_object_collection();
    let receipt = json!({"close_s": (maintenance - close).as_secs_f64(),
        "maintenance_drain_s": maintenance.elapsed().as_secs_f64()});
    writeln!(stdout, "{receipt}").unwrap();
    stdout.flush().unwrap();
}
