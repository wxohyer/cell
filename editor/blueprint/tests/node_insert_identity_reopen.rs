//! Opt-in Native identity regression through the real Provider and Project Commands.
//! Recreating the Provider in this process is not a fresh OS-process acceptance.
#![cfg(all(feature = "memory-first-authoring", not(target_arch = "wasm32")))]

use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::*;
use cell_storage::OperationContext;
use std::{collections::BTreeMap, fmt::Debug, io::Write, path::PathBuf, sync::Arc};

const ROOT: &str = "/Volumes/App/codex/cell-blueprint-storage-700-20261030/s1/identity-reopen";
const PROFILE: &str = "qa.s1.identity-reopen.v1";
const LIMIT: usize = 32 * 1024 * 1024;

struct Backend {
    directory: PathBuf,
}

impl Backend {
    fn new(case: &str) -> Self {
        let root = std::env::var_os("CELL_NODE_INSERT_QA_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(ROOT));
        std::fs::create_dir_all(&root).unwrap();
        let unique: ProjectCommandId = SystemIdGenerator.generate();
        let directory = root.join(format!("{case}-{unique}"));
        // Never replace a prior run or project, including failed reproductions.
        std::fs::create_dir(&directory).unwrap();
        let backend = Self { directory };
        backend.record("artifact_directory", &backend.directory);
        backend
    }

    fn record(&self, label: &str, value: &impl Debug) {
        let line = format!("{label}: {value:#?}\n");
        print!("{line}");
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.directory.join("trace.txt"))
            .unwrap();
        file.write_all(line.as_bytes()).unwrap();
        file.flush().unwrap();
    }

    fn provider(&self) -> ProjectStoreProviderHandle {
        let provider: ProjectStoreProviderHandle = Arc::new(
            DesktopProjectStoreProvider::with_user_state_root(self.directory.join("user-state")),
        );
        provider
            .register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
            .unwrap();
        provider
            .register_creation_template(Arc::new(
                BlueprintCreationTemplate::new(
                    PROFILE,
                    vec![ProjectTemplateAsset {
                        kind: db::AssetKind::Blueprint,
                        path: db::AssetPath::new("Graphs/Identity.bp").unwrap(),
                        display_name: "Identity".into(),
                    }],
                )
                .unwrap(),
            ))
            .unwrap();
        provider
    }

    fn locator(&self) -> ProjectLocator {
        ProjectLocator::DesktopPath(self.directory.join("identity.cell"))
    }
}

fn bytes(author: &ProjectAuthorDocument) -> Vec<u8> {
    author.document.bytes.materialize(LIMIT).unwrap().to_vec()
}

async fn author(
    backend: &Backend,
    session: &ProjectSessionHandle,
    asset: db::AssetId,
    stage: &str,
) -> ProjectAuthorDocument {
    let source = session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                expected_project_revision: session.current_project_revision().unwrap(),
                max_bytes: LIMIT as u64,
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
    backend.record(
        stage,
        &(
            source.project,
            source.asset,
            source.project_revision,
            source.saved_revision,
            source.document.revision,
            source.document.dirty,
            session.edit_cursor().unwrap(),
            session.history_state().unwrap(),
        ),
    );
    source
}

async fn execute(
    backend: &Backend,
    session: &ProjectSessionHandle,
    cid: ProjectCommandId,
    command: ProjectCommand,
    stage: &str,
) -> Result<ProjectSessionEditResult, ProjectSessionPortError> {
    backend.record(
        stage,
        &(
            cid,
            &command,
            session.current_project_revision().unwrap(),
            session.edit_cursor().unwrap(),
        ),
    );
    let result = session
        .accept_session_edit(
            cid,
            command,
            stage.into(),
            session.current_project_revision().unwrap(),
            session.edit_cursor().unwrap(),
        )
        .await;
    backend.record("command_result", &result);
    if let Ok(receipt) = &result {
        assert_eq!(receipt.command_id, cid);
    }
    result
}

async fn preserve(backend: &Backend, session: &ProjectSessionHandle, dirty: bool) {
    let cid = SystemIdGenerator.generate();
    let revision = session.current_project_revision().unwrap();
    let cursor = session.edit_cursor().unwrap();
    backend.record("preserve_request", &(cid, revision, cursor, dirty));
    let plan = session
        .prepare_session_save_scoped_with_history(
            cid,
            ProjectSessionSaveScope::Project,
            ProjectSessionSaveHistory::Preserve,
            "S1 identity Preserve".into(),
            revision,
            cursor,
        )
        .await
        .unwrap();
    let result = session.apply_prepared_session_save(plan).await;
    backend.record("preserve_result", &result);
    let result = result.unwrap();
    assert_eq!(result.command.command_id, cid);
    // Undo can leave the exact saved body clean: that Save legitimately validates.
    assert!(matches!(
        result.command.status,
        ProjectCommandStatus::Applied | ProjectCommandStatus::Validated
    ));
    if dirty {
        assert_eq!(result.command.status, ProjectCommandStatus::Applied);
    }
}

async fn identity_lifecycle(reopen: bool) {
    let backend = Backend::new(if reopen {
        "fresh-provider"
    } else {
        "hot-provider"
    });
    let provider = backend.provider();
    let create = ProjectLifecycleRequest::create_with_profile(
        ProjectCreateRequest {
            name: "S1 node identity".into(),
            locator: Some(backend.locator()),
        },
        PROFILE.into(),
    );
    let cid = create.command_id;
    backend.record("create_command_id", &cid);
    let created = ProjectLifecycleCommands::trusted_local(provider.as_ref())
        .execute(create)
        .await;
    assert_eq!(created.command_id, cid);
    let session = match created.outcome {
        ProjectLifecycleOutcome::Created(session) => session,
        ProjectLifecycleOutcome::Rejected(error)
        | ProjectLifecycleOutcome::Unknown(error)
        | ProjectLifecycleOutcome::CreatedNeedsOpen { error, .. } => {
            backend.record("create_lifecycle_error", &error);
            panic!("formal create did not return Created: {error:?}");
        }
    };
    let asset = *session
        .current_catalog()
        .unwrap()
        .assets
        .keys()
        .next()
        .unwrap();
    let baseline = author(&backend, &session, asset, "baseline_source").await;
    let baseline_bytes = bytes(&baseline);
    let document = decode_program(&baseline_bytes).unwrap();
    let definition = document.attachment.inline_definition().unwrap();
    let baseline_nodes = definition.graph(document.main_graph).unwrap().nodes.clone();
    let request = SemanticActionRequest {
        request_id: SystemIdGenerator.generate(),
        target: graph_semantic_ref(
            asset.into_raw(),
            GraphTarget::Definition {
                definition: definition.id,
                graph: document.main_graph,
            },
        ),
        operation: "blueprint.node_create".parse().unwrap(),
        arguments: BTreeMap::from([(
            "blueprint.node_kind".parse().unwrap(),
            SemanticValue::Text("blueprint.data.float".into()),
        )]),
        expected_revision: Some(baseline.document.revision),
        dry_run: false,
    };
    backend.record("original_semantic_request", &request);
    let original_cid = SystemIdGenerator.generate();
    let first = execute(
        &backend,
        &session,
        original_cid,
        ProjectCommand::ApplySemanticAction {
            asset,
            request: request.clone(),
        },
        "create_A",
    )
    .await
    .unwrap();
    assert_eq!(first.status, ProjectSessionEditStatus::AcceptedInSession);
    let made = author(&backend, &session, asset, "after_A_source").await;
    let made = decode_program(&bytes(&made)).unwrap();
    let nodes = &made
        .attachment
        .inline_definition()
        .unwrap()
        .graph(made.main_graph)
        .unwrap()
        .nodes;
    let originals: Vec<_> = nodes
        .iter()
        .filter(|node| !baseline_nodes.iter().any(|old| old.id == node.id))
        .cloned()
        .collect();
    assert_eq!(originals.len(), 1);
    let original = &originals[0];
    backend.record("original_A_including_Node_and_Pin_IDs", original);
    assert!(!original.pins.is_empty());

    let undo = execute(
        &backend,
        &session,
        SystemIdGenerator.generate(),
        ProjectCommand::Undo,
        "undo_A",
    )
    .await
    .unwrap();
    assert_eq!(undo.status, ProjectSessionEditStatus::AcceptedInSession);
    let undone = author(&backend, &session, asset, "after_undo_source").await;
    assert_eq!(bytes(&undone), baseline_bytes);

    let (session, _provider) = if reopen {
        preserve(&backend, &session, undone.document.dirty).await;
        let cursor = session.edit_cursor().unwrap();
        let flushed = session.flush_session_recovery().await;
        backend.record("recovery_flush", &flushed);
        assert_eq!(flushed.unwrap(), cursor.seq);
        drop(session);
        drop(provider);
        let provider = backend.provider();
        let session = provider
            .open_project(backend.locator(), ProjectAccessMode::Writable)
            .await
            .unwrap();
        (session, provider)
    } else {
        (session, provider)
    };
    let current = author(&backend, &session, asset, "retry_source").await;
    assert_eq!(bytes(&current), baseline_bytes);
    backend.record(
        "author_revision_returned_to_original_premise",
        &(baseline.document.revision == current.document.revision),
    );
    // Re-read the actual public author revision; never forge a stale precondition.
    let mut retry = request;
    retry.expected_revision = Some(current.document.revision);
    let retry_cid = SystemIdGenerator.generate();
    assert_ne!(retry_cid, original_cid);
    let before_cursor = session.edit_cursor().unwrap();
    let before_history = session.history_state().unwrap();
    let result = execute(
        &backend,
        &session,
        retry_cid,
        ProjectCommand::ApplySemanticAction {
            asset,
            request: retry,
        },
        "same_semantic_request_new_project_command",
    )
    .await;
    let rejected = match result {
        Err(error) => {
            assert_eq!(error.code(), ProjectSessionErrorCode::InvalidRequest);
            assert!(
                error
                    .provider_message()
                    .contains("create request identity already known"),
                "only an explicit identity rejection proves this gate: {error:?}"
            );
            true
        }
        Ok(result) if result.status == ProjectSessionEditStatus::Rejected => {
            assert!(
                result.diagnostics.iter().any(|diagnostic| diagnostic.code
                    == ProjectErrorCode::InvalidRequest
                    && diagnostic
                        .message
                        .contains("create request identity already known")),
                "unrelated rejection is not identity evidence: {result:?}"
            );
            true
        }
        Ok(result) => {
            assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
            assert_eq!(result.from, before_cursor);
            assert_eq!(result.to.seq, before_cursor.seq + 1);
            false
        }
    };
    let after = author(&backend, &session, asset, "after_retry_source").await;
    if rejected {
        assert_eq!(bytes(&after), baseline_bytes);
        assert_eq!(after.document.revision, current.document.revision);
        assert_eq!(session.edit_cursor().unwrap(), before_cursor);
        assert_eq!(session.history_state().unwrap(), before_history);
        backend.record(
            "identity_gate",
            &"explicitly rejected retired identity reuse",
        );
        return;
    }
    let after = decode_program(&bytes(&after)).unwrap();
    let nodes = &after
        .attachment
        .inline_definition()
        .unwrap()
        .graph(after.main_graph)
        .unwrap()
        .nodes;
    let new_nodes: Vec<_> = nodes
        .iter()
        .filter(|node| !baseline_nodes.iter().any(|old| old.id == node.id))
        .collect();
    backend.record("accepted_new_nodes_including_Node_and_Pin_IDs", &new_nodes);
    assert_eq!(new_nodes.len(), 1);
    for node in new_nodes {
        assert_ne!(node.id, original.id, "new command reused undone A NodeId");
        for pin in &node.pins {
            assert!(
                !original.pins.contains(pin),
                "new command reused undone A PinId: {pin}"
            );
        }
    }
}

#[test]
#[ignore = "Native opt-in; real filesystem project and fresh Provider, not fresh OS process"]
fn formal_node_insert_identity_after_undo_preserve_fresh_provider() {
    pollster::block_on(identity_lifecycle(true));
}

#[test]
#[ignore = "Native opt-in hot retired-identity control using the real Provider"]
fn formal_node_insert_identity_after_undo_hot_provider() {
    pollster::block_on(identity_lifecycle(false));
}
